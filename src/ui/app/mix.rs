//! Beat on beat: when the next song may come in by itself, and what the screen and the queue do when it has.
use super::*;

/// The engine is asked so many seconds before the ordinary fade would begin, and again every second until it knows enough.
const EARLY: f64 = 14.0;
const AGAIN: f64 = 1000.0;

#[derive(Default)]
pub struct Mixing {
    /// The song that comes in, and the second of the playing one at which it does.
    next: Option<(Track, f64)>,
    asked: f64,
    /// The playing song, when its sound spoke against it. It isn't asked about again.
    no: Option<Arc<str>>,
    /// The playing song came in like that, so its tempo may still be on the way back to its own.
    came: bool,
    /// How often it was worked out whether anything speaks against it.
    #[cfg(test)]
    looked: std::cell::Cell<u32>,
}

impl App {
    pub(super) fn mixing(&self) -> bool {
        self.mixing.next.is_some()
    }

    /// What the settings say about it.
    pub(super) fn mix_row(&self) -> (&'static str, String, &'static str) {
        let about = if self.mixing() {
            "the next song is about to come in on the beat"
        } else if self.set.fade == 0 {
            "counts when \"Smooth change\" is on"
        } else {
            "the next song comes in on a beat of this one, when both have a clear one"
        };
        ("On the beat", if self.set.beat { "on" } else { "off" }.into(), about)
    }

    /// The song that may come in on a beat of the playing one, as far as it is known here. Every doubt leaves the ordinary fade.
    fn may_mix(&self) -> Option<Track> {
        let fade = self.set.fade as u32;
        let now = self.now()?;
        let changed = self.pace() != 1.0 || self.practice.pitch != 0 || self.practice.part.is_some();
        let away = self.in_room() || self.follows() || self.testing() || self.resting() || self.focus_holds() || self.focus_fades();
        let ends = self.queue.repeat == Repeat::Song || self.sleep == Some(Sleep::AfterSong);
        #[cfg(test)]
        self.mixing.looked.set(self.mixing.looked.get() + 1);
        if !self.set.mixes() || changed || away || ends || !self.loaded || self.ended || self.over || self.borrowed || self.pending.is_some() {
            return None;
        }
        // Where talking is left out, the song ends at another place.
        let end = now.secs.saturating_sub(fade + 6) as f32;
        if now.secs < crate::mix::SHORTEST.max(fade * 3) || (self.set.skip && self.talk.iter().any(|p| p.to > end)) {
            return None;
        }
        let next = self.next_up()?.track;
        if [now, &next].iter().any(|t| t.service == Service::Podcast) {
            return None;
        }
        // Spotify has only one player.
        let own = |t: &Track| t.service == Service::Spotify;
        (next.secs >= crate::mix::SHORTEST && next != *now && !(own(now) && own(&next))).then_some(next)
    }

    /// The next song of the same album can go on without a gap, and a fade with a beat of its own would spoil that.
    fn on_one_album(&self, now: &Track, next: &Track) -> bool {
        let of = |t: &Track| (t.service == Service::Local).then(|| self.music.iter().find(|s| s.path.as_os_str() == &*t.id)).flatten();
        let (Some(a), Some(b)) = (of(now), of(next)) else { return false };
        !a.album.is_empty() && a.album == b.album && a.number > 0 && b.number == a.number + 1
    }

    /// Takes it back when something has changed, such as the queue, or a room that was opened. Songs can be changed in a pause too.
    pub fn mix_check(&mut self) {
        // Others in a room would run after another tempo.
        if (self.in_room() || self.follows()) && std::mem::take(&mut self.mixing.came) {
            self.cmds.push(Cmd::Steady);
        }
        // It should have come in long ago: the speakers may be gone.
        if self.mixing.next.as_ref().is_some_and(|(next, at)| self.may_mix().as_ref() != Some(next) || self.at > at + 0.5) {
            self.unmix();
        }
    }

    /// Asks for it in time.
    pub(super) fn mix_step(&mut self) {
        let was = self.mixing();
        self.mix_check();
        if was {
            return;
        }
        // The time first: this is asked with every picture, and the rest takes longer.
        let (Some(now), fade) = (self.now(), self.set.fade as f64) else { return };
        let left = now.secs as f64 - self.at;
        if !self.set.mixes() || !(fade..fade + EARLY).contains(&left) || !self.sounding() || self.t - self.mixing.asked < AGAIN || self.mixing.no.as_ref() == Some(&now.id) {
            return;
        }
        let ready = |t: &Track| matches!(&self.prep, Some((p, Ready::Yes)) if p == t);
        let next = self.may_mix().filter(|n| ready(n) && !self.on_one_album(now, n));
        self.mixing.asked = self.t;
        if let Some(next) = next {
            self.cmds.push(Cmd::Mix(next, self.set.fade as f32));
        }
    }

    pub(super) fn unmix(&mut self) {
        if self.mixing.next.take().is_some() {
            self.cmds.push(Cmd::Unmix);
        }
    }

    /// Another song, or another place in this one: it can be tried again.
    pub(super) fn mix_anew(&mut self) {
        (self.mixing.next, self.mixing.no, self.mixing.came) = (None, None, false);
    }

    pub(super) fn mix_news(&mut self, t: Track, at: Option<f64>) {
        match at {
            Some(at) => self.mixing.next = Some((t, at)),
            None => {
                // Taken back here, it may come again.
                if self.mixing.next.take_if(|n| n.0 == t).is_some() {
                    self.mixing.no = self.now().map(|n| n.id.clone());
                }
            }
        }
    }

    /// The next song has come in. From here on everything is as when an ordinary fade begins.
    pub(super) fn mixed(&mut self, t: Track) {
        self.mix_anew();
        // A jump that still waits was meant for the song before.
        self.cmds.retain(|c| !matches!(c, Cmd::Seek(_) | Cmd::Mark(_) | Cmd::Part(..)));
        let other = self.pending.take_if(|p| p.track != t);
        let mut astray = false;
        if self.pending.is_none() {
            let pick = self.next_up().filter(|p| p.track == t);
            // It was taken out of the queue in this very moment.
            astray = pick.is_none();
            self.pending = Some(Pending { track: t.clone(), pick, at: 0.0, hold: self.paused, since: self.t, auto: true });
        }
        self.hear_now(Event::Started(t));
        self.mixing.came = true;
        if other.is_some() {
            self.pending = other;
        } else if astray {
            self.fade_over();
            self.advance_song(true);
        }
    }

    /// Milliseconds until it comes in, so that the screen shows the new song at once.
    pub(super) fn mix_due(&self) -> f64 {
        match &self.mixing.next {
            Some((_, at)) if self.sounding() => ((at - self.at) * 1000.0 + 5.0).max(10.0),
            _ => 1000.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::draw::draw;

    fn song(id: &str, secs: u32) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: id.into(), artist: "b".into(), secs, cover: None }
    }

    /// A song near its end, with the next one ready and a smooth change of 5 seconds.
    fn near_end() -> App {
        let mut a = App::new(Settings::default(), Library { saved: vec![song("a", 200), song("b", 200), song("c", 200)], playlists: vec![], ..Default::default() }, 7);
        a.resize(160, 42);
        a.set.fade = 5;
        a.open_list(0);
        a.go(1);
        a.key(Key::Enter);
        a.hear(Event::Started(song("a", 200)));
        a.t = 50_000.0;
        a.at = 185.0;
        a.prep = Some((song("b", 200), Ready::Yes));
        a.cmds.clear();
        a
    }
    fn pass(a: &mut App, ms: f64) -> Vec<Cmd> {
        a.advance(ms, &[0.0; BANDS]);
        std::mem::take(&mut a.cmds)
    }
    fn asks(c: &[Cmd]) -> bool {
        c.iter().any(|c| matches!(c, Cmd::Mix(..)))
    }
    fn fades(c: &[Cmd]) -> bool {
        matches!(c.iter().filter(|c| matches!(c, Cmd::Fade(_) | Cmd::Start(..))).collect::<Vec<_>>()[..], [Cmd::Fade(s), Cmd::Start(t, at)] if (*s - 4.9).abs() < 0.11 && *t == song("b", 200) && *at == 0.0)
    }

    #[test]
    fn the_engine_is_asked_in_time_and_again() {
        let mut a = near_end();
        assert_eq!(pass(&mut a, 30.0), [Cmd::Mix(song("b", 200), 5.0)]);
        assert!(!asks(&pass(&mut a, 30.0)), "not with every picture");
        assert!(asks(&pass(&mut a, 1000.0)), "more may be known now");
        let mut a = near_end();
        a.at = 150.0;
        assert!(!asks(&pass(&mut a, 30.0)), "too early");
        let mut a = near_end();
        a.prep = Some((song("b", 200), Ready::Working));
        assert!(!asks(&pass(&mut a, 30.0)), "not ready");
    }

    #[test]
    fn for_most_of_a_song_nothing_is_worked_out() {
        let mut a = near_end();
        a.at = 10.0;
        for _ in 0..100 {
            pass(&mut a, 30.0);
        }
        assert_eq!(a.mixing.looked.get(), 0);
        a.at = 185.0;
        for _ in 0..100 {
            pass(&mut a, 30.0);
        }
        assert!((1..6).contains(&a.mixing.looked.get()), "{}", a.mixing.looked.get());
    }

    #[test]
    fn a_jump_for_the_song_before_is_dropped() {
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        // What is skipped at the end of the song, in the very pass in which the next one comes in.
        a.talk = vec![Part { from: 184.0, to: 190.0 }];
        a.advance(30.0, &[0.0; BANDS]);
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Seek(_))));
        a.hear(Event::Mixed(song("b", 200)));
        assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Seek(_))) && a.at == 0.0);
    }

    #[test]
    fn the_reader_hears_when_songs_may_be_mixed() {
        let mut a = near_end();
        let learns = |a: &mut App, r: SetRow, d: i32| {
            a.cmds.clear();
            a.set_change(r, d);
            a.cmds.contains(&Cmd::Learn)
        };
        assert!(learns(&mut a, SetRow::Beat, 1) && !a.set.mixes() && !learns(&mut a, SetRow::Fade, 1));
        assert!(learns(&mut a, SetRow::Beat, 1) && a.set.mixes() && !learns(&mut a, SetRow::Fade, 1));
        a.set.fade = 1;
        assert!(learns(&mut a, SetRow::Fade, -1) && !a.set.mixes() && learns(&mut a, SetRow::Fade, 1));
    }

    #[test]
    fn without_it_everything_is_as_before() {
        for (beat, fade) in [(false, 5), (true, 0), (false, 0)] {
            let mut a = near_end();
            (a.set.beat, a.set.fade) = (beat, fade);
            for at in [180.0, 190.0, 194.9] {
                a.at = at;
                assert!(pass(&mut a, 1000.0).is_empty(), "{beat} {fade} {at}");
            }
            a.at = 195.1;
            let c = pass(&mut a, 30.0);
            assert!(if fade == 0 { c.is_empty() } else { fades(&c) }, "{c:?}");
        }
        // When the engine has no answer, the ordinary fade comes at its usual place.
        let mut a = near_end();
        pass(&mut a, 30.0);
        a.at = 195.1;
        assert!(fades(&pass(&mut a, 30.0)));
    }

    #[test]
    fn some_things_speak_against_it() {
        let cases: [(&str, fn(&mut App)); 14] = [
            ("a room", |a| a.in_a_room()),
            ("speed", |a| a.practice.speed = 95),
            ("pitch", |a| a.practice.pitch = 1),
            ("a part", |a| a.practice.part = Some((190.0, None))),
            ("a repeated song", |a| a.queue.repeat = Repeat::Song),
            ("the last song", |a| a.sleep = Some(Sleep::AfterSong)),
            ("talking at the end", |a| a.talk = vec![Part { from: 192.0, to: 200.0 }]),
            ("a borrowed song", |a| a.borrowed = true),
            ("a short next song", |a| { a.queue.add(&song("s", 59), true); a.prep = Some((song("s", 59), Ready::Yes)); }),
            ("a length that isn't known", |a| { a.queue.add(&song("s", 0), true); a.prep = Some((song("s", 0), Ready::Yes)); }),
            ("a short song", |a| { a.queue.now.as_mut().unwrap().track.secs = 59; a.at = 45.0; }),
            ("a pause", |a| a.paused = true),
            ("a hearing test", |a| a.in_a_test()),
            ("a break", |a| a.rounds.run = Some(crate::focus::Run::start(&a.set.focus, crate::focus::Phase::Rest, a.clock))),
        ];
        for (name, f) in cases {
            let mut a = near_end();
            f(&mut a);
            a.cmds.clear();
            assert!(!asks(&pass(&mut a, 30.0)), "{name}");
            if name == "a pause" {
                continue;
            }
            // And when it comes up later, it is taken back.
            let mut a = near_end();
            a.hear(Event::Mixing(song("b", 200), Some(193.0)));
            f(&mut a);
            a.cmds.clear();
            a.at = a.at.min(185.0);
            assert!(pass(&mut a, 30.0).contains(&Cmd::Unmix) && !a.mixing(), "{name}");
        }
    }

    #[test]
    fn the_next_track_of_an_album_goes_on_as_it_is() {
        let file = |n: u32, album: &str| local::Song { path: format!("C:\\m\\{album}{n}.mp3").into(), title: "".into(), artist: "".into(), album: album.into(), number: n, secs: 200, size: 0, changed: 0 };
        let mut a = near_end();
        a.music = Arc::new(vec![file(1, "x"), file(2, "x"), file(3, "x"), file(2, "y"), file(1, ""), file(2, "")]);
        let of = |a: &App, i: usize| Track { service: Service::Local, id: a.music[i].path.to_str().unwrap().into(), ..song("", 200) };
        for (i, j, yes) in [(0, 1, true), (0, 2, false), (0, 3, false), (1, 0, false), (4, 5, false)] {
            assert_eq!(a.on_one_album(&of(&a, i), &of(&a, j)), yes, "{i} {j}");
        }
    }

    #[test]
    fn the_change_is_seen_as_with_an_ordinary_fade() {
        let see = |a: &App| (a.now().cloned(), a.at, a.paused, a.ended, a.loaded, a.pending.is_none(), a.queue.upcoming().map(|t| t.1.id.to_string()).collect::<Vec<_>>(), a.counted, a.listened, a.lyrics.is_none(), a.undo.len(), a.msg.clone());
        let mut a = near_end();
        a.set.beat = false;
        a.at = 195.1;
        assert!(fades(&pass(&mut a, 30.0)));
        a.hear(Event::Started(song("b", 200)));
        let mut b = near_end();
        pass(&mut b, 30.0);
        b.hear(Event::Mixing(song("b", 200), Some(194.0)));
        b.at = 193.99;
        assert!(pass(&mut b, 30.0).is_empty() && b.due() < 60.0);
        // The engine is a little later than planned: nothing else begins meanwhile.
        b.at = 195.2;
        b.mixing.next.as_mut().unwrap().1 = 195.1;
        assert!(pass(&mut b, 30.0).is_empty());
        b.hear(Event::Mixed(song("b", 200)));
        assert_eq!(see(&a), see(&b));
        assert_eq!(a.cmds, b.cmds);
        assert!(!b.mixing() && b.now() == Some(&song("b", 200)));
    }

    #[test]
    fn a_room_hears_the_song_at_its_own_tempo() {
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.hear(Event::Mixed(song("b", 200)));
        assert!(!pass(&mut a, 30.0).contains(&Cmd::Steady));
        a.in_a_room();
        assert!(pass(&mut a, 30.0).contains(&Cmd::Steady) && !pass(&mut a, 30.0).contains(&Cmd::Steady));
    }

    #[test]
    fn stopping_after_this_song_takes_it_back_and_a_timer_does_not() {
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.key(Key::Char('T'));
        a.mix_check();
        assert!(a.sleep == Some(Sleep::AfterSong) && a.cmds.contains(&Cmd::Unmix) && !a.mixing());
        a.cmds.clear();
        a.at = 195.1;
        assert!(pass(&mut a, 30.0).is_empty(), "no fade either");
        a.hear(Event::Ended);
        assert!(a.paused && a.now() == Some(&song("a", 200)) && a.pending.is_none());
        // Pressed once more it is a timer, and the next song may come.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.key(Key::Char('T'));
        a.key(Key::Char('T'));
        a.mix_check();
        assert!(a.mixing());
        // It runs out: everything waits, the next song too.
        a.sleep = Some(Sleep::At(a.t));
        let c = pass(&mut a, 30.0);
        assert!(a.paused && a.mixing() && c.contains(&Cmd::Pause(true)) && !c.contains(&Cmd::Unmix), "{c:?}");
        // It runs out after the change: the new song stops.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.sleep = Some(Sleep::At(a.t + 20.0));
        a.hear(Event::Mixed(song("b", 200)));
        assert!(!a.paused && pass(&mut a, 30.0).contains(&Cmd::Pause(true)) && a.paused && a.now() == Some(&song("b", 200)));
    }

    /// What u does is the same after both kinds of change.
    #[test]
    fn undo_right_after_it_is_as_after_an_ordinary_fade() {
        let described = || Arc::new(List { from: crate::queue::DESCRIBED.into(), name: "calm".into(), tracks: vec![song("x", 200), song("y", 200)] });
        for what in ["nothing", "the song itself", "a later song", "a description"] {
            let end = |mix: bool| {
                let mut a = near_end();
                let next = match what {
                    "the song itself" => { a.add(&song("x", 200), true); song("x", 200) }
                    "a later song" => { a.add(&song("x", 200), true); a.add(&song("y", 200), false); song("x", 200) }
                    "a description" => {
                        let p = a.queue.pick_in_list(&described(), 0).unwrap();
                        a.queue.commit(p);
                        a.queue_step();
                        song("y", 200)
                    }
                    _ => song("b", 200),
                };
                a.at = 195.1;
                if mix {
                    a.hear(Event::Mixing(next.clone(), Some(195.0)));
                    a.hear(Event::Mixed(next.clone()));
                } else {
                    a.advance_song(true);
                    a.hear(Event::Started(next.clone()));
                }
                assert_eq!(a.now(), Some(&next), "{what} {mix}");
                a.cmds.clear();
                let mut all = Vec::new();
                for _ in 0..3 {
                    a.key(Key::Char('u'));
                    all.push((a.msg.clone(), a.now().cloned(), a.pending.as_ref().map(|p| p.track.clone()), a.undo.len(), std::mem::take(&mut a.cmds), a.queue.upcoming().map(|t| t.1.id.to_string()).collect::<Vec<_>>()));
                }
                all
            };
            assert_eq!(end(true), end(false), "{what}");
        }
    }

    /// The change on the beat can begin later than the ordinary fade would. After a refusal that one takes what is left.
    #[test]
    fn a_refusal_leaves_the_ordinary_fade_all_the_time_there_is() {
        for (fade, start, refused, long) in [(12, 191.6, 186.5, 12.0), (12, 191.6, 191.2, 8.8), (8, 191.6, 191.2, 8.0), (2, 197.1, 196.7, 2.0)] {
            let mut a = near_end();
            a.set.fade = fade;
            a.hear(Event::Mixing(song("b", 200), Some(start)));
            for at in [185.0, 188.1, refused - 0.1] {
                a.at = at;
                assert!(pass(&mut a, 30.0).is_empty(), "{fade} at {at}: it waits for the beat");
            }
            a.at = refused;
            a.hear(Event::Mixing(song("b", 200), None));
            let mut c = pass(&mut a, 30.0);
            if c.is_empty() {
                a.at = 200.0 - fade as f64;
                c = pass(&mut a, 30.0);
            }
            assert!(matches!(c[..], [Cmd::Fade(s), Cmd::Start(..)] if (s - long).abs() < 0.05), "{fade}: {c:?}");
        }
    }

    #[test]
    fn what_was_heard_to_be_wrong_is_not_tried_again() {
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.hear(Event::Mixing(song("b", 200), None));
        assert!(!a.mixing() && !asks(&pass(&mut a, 2000.0)));
        a.at = 195.1;
        assert!(fades(&pass(&mut a, 30.0)), "the ordinary fade comes");
        // After a jump it is another try.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.hear(Event::Mixing(song("b", 200), None));
        a.seek(184.0);
        assert!(asks(&pass(&mut a, 2000.0)));
        // Nothing comes although it was promised.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(194.0)));
        a.at = 195.1;
        let c = pass(&mut a, 30.0);
        assert!(c[0] == Cmd::Unmix && fades(&c), "{c:?}");
    }

    #[test]
    fn a_change_of_the_queue_takes_it_back() {
        for paused in [false, true] {
            let mut a = near_end();
            a.hear(Event::Mixing(song("b", 200), Some(193.0)));
            a.paused = paused;
            a.add(&song("x", 200), true);
            let c = pass(&mut a, 30.0);
            assert!(c.contains(&Cmd::Unmix), "{c:?}");
        }
        // In the very moment in which it came in: the right one follows, and the queue stays as it was made.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.add(&song("x", 200), true);
        a.cmds.clear();
        a.hear(Event::Mixed(song("b", 200)));
        assert!(a.pending.as_ref().is_some_and(|p| p.track == song("x", 200)) && a.cmds.iter().any(|c| matches!(c, Cmd::Start(t, _) if *t == song("x", 200))));
    }

    #[test]
    fn a_choice_or_a_pause_in_the_same_moment_counts() {
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.key(Key::Char(' '));
        a.hear(Event::Mixed(song("b", 200)));
        assert!(a.paused && a.cmds.last().is_some() && a.cmds.iter().filter(|c| matches!(c, Cmd::Pause(true))).count() == 2);
        // Next was pressed: it is that very song.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        a.key(Key::Char('n'));
        a.hear(Event::Mixed(song("b", 200)));
        assert!(a.pending.is_none() && a.now() == Some(&song("b", 200)));
        // Another one was chosen.
        let mut a = near_end();
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        let other = Arc::new(List { from: "own:9".into(), name: "Other".into(), tracks: vec![song("z", 200)] });
        let p = a.queue.pick_in_list(&other, 0).unwrap();
        a.play(p);
        a.hear(Event::Mixed(song("b", 200)));
        assert!(a.pending.as_ref().is_some_and(|p| p.track == song("z", 200)) && a.now() == Some(&song("b", 200)));
    }

    #[test]
    fn it_has_one_row_and_old_settings_load() {
        let s: Settings = serde_json::from_str(r#"{"fade":4}"#).unwrap();
        assert!(s.beat && s.fade == 4 && Settings::default().fade == 0);
        let s: Settings = serde_json::from_str(r#"{"beat":false}"#).unwrap();
        assert!(!s.beat);
        let mut a = near_end();
        a.show_page(Page::Settings);
        let at = |a: &App, s: SetRow| a.rows(1).iter().position(|r| matches!(r, Row::Set(x) if *x == s)).unwrap();
        assert_eq!(at(&a, SetRow::Beat), at(&a, SetRow::Fade) + 1);
        a.sel[1] = at(&a, SetRow::Beat);
        a.cmds.clear();
        a.key(Key::Right);
        assert!(!a.set.beat && a.cmds.contains(&Cmd::Save) && a.msg == "On the beat: off.");
        a.key(Key::Enter);
        assert!(a.set.beat);
        // What the help line says, and nothing else on the screen moves.
        a.hush();
        let rows = |a: &App| { let s = draw(a, false); (0..42).map(|y| s.row(y)).collect::<Vec<_>>() };
        let was = rows(&a);
        a.hear(Event::Mixing(song("b", 200), Some(193.0)));
        let now = rows(&a);
        let other: Vec<usize> = (0..42).filter(|y| was[*y] != now[*y]).collect();
        assert!(other.len() == 1 && now[other[0]].contains("about to come in on the beat"), "{other:?}");
    }
}
