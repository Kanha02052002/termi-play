//! The page of the hearing profile, beside the equalizer: what to know first, the test, and what came of it.
use super::*;
use crate::hearing::{AGAIN, ALL, Desk, NAMES, Profile, Step as Heard, Test};

/// Said after every test: the volume may have been turned up for it.
const BACK: &str = "Set the volume back before you play music.";

#[derive(Default)]
pub struct Hear {
    pub desk: Arc<Desk>,
    test: Option<Test>,
    /// A test was made, and no music was heard since.
    back: bool,
    /// What came of the last test.
    said: Option<String>,
    /// Delete was pressed once.
    sure: bool,
    /// When space or enter was last pressed, while a test or the end of its last key was on.
    pressed: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HearJob {
    Open,
    Switch,
    Start,
    Heard,
    Delete,
}

impl App {
    pub fn testing(&self) -> bool {
        self.hear.test.is_some()
    }

    #[cfg(test)]
    pub(super) fn in_a_test(&mut self) {
        (self.hear.test, self.mode, self.focus, self.paused) = (Some(Test::new(1)), Mode::Hearing, 1, true);
    }

    /// The volume may still be high from a test.
    pub(super) fn just_tested(&self) -> bool {
        self.hear.back
    }

    /// The line on the page of the equalizer.
    pub(super) fn hear_line(&self) -> Row<'_> {
        let h = &self.set.hearing;
        Row::Do(Job::Hearing(HearJob::Open), format!("Hearing profile: {}", if h.made.is_none() { "not made yet" } else if h.on { "on" } else { "off" }), None)
    }

    pub(super) fn hear_rows(&self) -> Vec<Row<'_>> {
        let note = |t: &str| Row::Note(t.into());
        let head = |t: &str| Row::Head(t.into(), String::new());
        let job = |j: HearJob, t: &str| Row::Do(Job::Hearing(j), t.into(), None);
        if let Some(t) = &self.hear.test {
            let (ear, n, of) = t.place();
            return vec![Row::Head(["LEFT EAR", "RIGHT EAR"][ear].into(), format!("tone {n} of {of}")), job(HearJob::Heard, "I hear it"), note("Press space each time you begin to hear a tone, however quiet."), note("Any other key stops the test.")];
        }
        let h = &self.set.hearing;
        let mut o = Vec::new();
        if let Some(s) = &self.hear.said {
            o.push(Row::Note(s.clone()));
        }
        if self.hear.back {
            o.push(Row::Warn(if self.now().is_some() { format!("{BACK} Then press space.") } else { BACK.into() }));
        }
        if !o.is_empty() {
            o.push(Row::Blank);
        }
        if let Some(p) = &h.made {
            o.push(job(HearJob::Switch, if h.on { "Profile: on" } else { "Profile: off" }));
            o.extend(made(p).into_iter().map(Row::Note));
            o.push(Row::Blank);
        } else {
            o.extend([note("Quiet tones, first in the left ear and then in the right, for about a minute. TermiPlay then lifts the pitches you hear less well than others, a little, and for each ear by itself."), Row::Blank]);
        }
        o.extend([
            head("BEFORE THE TEST"),
            note("This isn't a medical test. It can't say how good your hearing is."),
            note("Headphones are best, the right way round, in a quiet room. They and the noise in the room count too, not only your ears."),
            note("Switch off sound effects in Windows, such as Loudness Equalization."),
            note("Each tone begins silent and rises slowly. Your music pauses, and waits afterwards until you start it."),
            note("Turn the volume of Windows or your headphones low first. TermiPlay's own volume doesn't change the tones."),
        ]);
        o.extend(self.room_test().map(note));
        o.extend([
            job(HearJob::Start, if h.made.is_some() { "Do the test again" } else { "Start the test" }),
        ]);
        if h.made.is_some() {
            o.push(job(HearJob::Delete, if self.hear.sure { "Press again to delete the profile" } else { "Delete the profile" }));
        }
        o
    }

    pub(super) fn hear_job(&mut self, j: HearJob) {
        let sure = std::mem::take(&mut self.hear.sure);
        match j {
            HearJob::Open => {
                self.hear.said = None;
                self.overlay(Mode::Hearing);
            }
            HearJob::Switch => {
                let h = &mut self.set.hearing;
                h.on = !h.on;
                let m = if h.on { "The hearing profile is on." } else { "The hearing profile is off." };
                self.say(m);
                self.cmds.extend([Cmd::Hearing, Cmd::Save]);
            }
            HearJob::Start if self.muted || self.set.volume == 0 => self.say("TermiPlay is muted. Press m first."),
            HearJob::Start => {
                self.hear.said = None;
                self.set_playing(false);
                self.hear.pressed = Some(self.t);
                self.hear.desk.begin();
                self.hear.test = Some(Test::new((self.t * 1000.0) as u64 ^ self.clock));
                self.hush();
                self.cmds.push(Cmd::HearingTest);
                self.top();
            }
            HearJob::Heard => self.hear_press(),
            HearJob::Delete if sure => {
                self.set.hearing = Default::default();
                self.hear.said = None;
                self.cmds.extend([Cmd::Hearing, Cmd::Save]);
                self.top();
                self.say("The hearing profile is deleted.");
            }
            HearJob::Delete => self.hear.sure = true,
        }
    }

    /// A key during the test: space and enter answer, every other one only stops it. True when the key is used up.
    pub(super) fn hear_key(&mut self, k: Key) -> bool {
        let answer = matches!(k, Key::Char(' ') | Key::Enter);
        if !self.testing() {
            // Somebody who still holds the key of the last tone. It must not start the music.
            let held = answer && self.hear.pressed.is_some_and(|p| self.t - p < AGAIN);
            self.hear.pressed = held.then_some(self.t);
            return held;
        }
        if answer {
            self.hear.pressed = Some(self.t);
            self.hear_press();
            return true;
        }
        self.end_test();
        k != Key::Ctrl('c')
    }

    /// A click during the test: the answer, or the end of it. True when that is all it does.
    pub(super) fn hear_click(&mut self, act: Act) -> bool {
        if !self.testing() {
            return false;
        }
        let answer = match act {
            Act::Key(k) => return self.hear_key(k),
            Act::Pick(1, i) | Act::Start(1, i) => matches!(self.rows(1).get(i), Some(Row::Do(Job::Hearing(HearJob::Heard), ..))),
            _ => false,
        };
        if answer { self.hear_press() } else { _ = self.end_test() }
        true
    }

    /// The mouse was pressed or turned during the test, on something or on an empty place. True when that is all it does.
    pub fn hear_mouse(&mut self, on: Option<Act>) -> bool {
        match on {
            Some(act) => self.hear_click(act),
            None => self.end_test(),
        }
    }

    fn hear_press(&mut self) {
        let Some(t) = &mut self.hear.test else { return };
        let s = t.press(&self.hear.desk);
        self.hear_step(s);
    }

    pub(super) fn hear_tick(&mut self, ms: f64) {
        if !self.testing() {
            self.hear.back &= !self.sounding();
            return;
        }
        // After a sleep of the PC no tone may come out of nowhere.
        if ms > 3000.0 || self.mode != Mode::Hearing || self.focus != 1 || self.wide || self.small() || self.means_to_play() {
            self.end_test();
            return;
        }
        if self.hear.desk.lost() {
            return self.hear_step(Heard::Lost);
        }
        if let Some(t) = &mut self.hear.test {
            let s = t.tick(ms, &self.hear.desk);
            self.hear_step(s);
        }
    }

    fn hear_step(&mut self, s: Heard) {
        match s {
            Heard::Go => {}
            Heard::Lost => self.test_lost("The headphones or speakers changed.".into()),
            Heard::Over(r) => {
                self.end_test();
                self.say(BACK);
                match r {
                    Ok(p) => {
                        self.hear.said = Some(if p.missed.iter().flatten().any(|m| *m) && p.flat() { "Done. Some pitches were not heard, so how much is missing there isn't known.".into() } else if p.flat() { "Done. No clear difference was found, so nothing is changed.".into() } else { "Done. Switch the profile off and on to compare.".into() });
                        self.set.hearing = crate::hearing::Hearing { on: true, made: Some(p) };
                        self.cmds.extend([Cmd::Hearing, Cmd::Save]);
                    }
                    Err(e) => self.hear.said = Some(e.into()),
                }
                self.top();
            }
        }
    }

    /// The sound can't go on.
    pub fn test_lost(&mut self, why: String) {
        self.end_test();
        self.warn(format!("{why} The test was stopped. {BACK}"));
    }

    /// Silence at once. The music stays paused, because the volume may be high now. False when there was no test.
    pub(super) fn end_test(&mut self) -> bool {
        if self.hear.test.take().is_none() {
            return false;
        }
        self.hear.desk.end();
        self.hear.back = true;
        self.fix(1);
        self.say(format!("The test was stopped. {BACK}"));
        true
    }
}

/// What a profile does, in words.
fn made(p: &Profile) -> Vec<String> {
    let mut o = Vec::new();
    if p.flat() {
        o.push("It changes nothing.".into());
    } else {
        let by = p.lower.round() as i32;
        o.push(format!("Off is up to {by} dB louder: with the profile everything is that much lower, so that no pitch gets louder than it was."));
        o.extend((0..6).map(|i| format!("{:<6}  left {:>5}  right {:>5}", NAMES[i], format!("{:+} dB", p.gain[0][i] as i32).replace("+0", "0"), format!("{:+} dB", p.gain[1][i] as i32).replace("+0", "0"))));
    }
    if let Some(e) = p.silent.iter().position(|s| *s) {
        o.push(format!("Hardly any tone was heard on the {}, so nothing is added there.", ["left", "right"][e]));
    }
    for e in (0..2).filter(|e| !p.silent[*e] && p.missed[*e].contains(&true)) {
        let all: Vec<&str> = (0..8).filter(|i| p.missed[e][*i]).map(|i| ALL[i]).collect();
        o.push(format!("Not heard on the {}: {}. How much is missing there isn't known.", ["left", "right"][e], all.join(", ")));
    }
    if p.differ {
        o.push("Your ears heard quite differently. Often it is only the headphones: turn them round and do the test again. If the same ear hears less, a doctor can look at it; soon, if it is new.".into());
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Output, RATE};
    use crate::dsp::Dsp;
    use crate::hearing::Tone;
    use crate::ui::draw::draw;

    fn song(i: usize) -> Track {
        Track { service: Service::YouTube, id: format!("s{i}").into(), title: format!("Song {i}").into(), artist: "A".into(), secs: 200, cover: None }
    }

    /// The page is open and a song plays. With the device that the app talks to.
    fn page() -> (App, Output, Dsp, Tone) {
        let out = Output::new();
        let mut a = App::new(Settings::default(), Library { saved: (0..9).map(song).collect(), playlists: Vec::new(), ..Library::default() }, 7);
        a.hear.desk = out.desk();
        a.open_list(0);
        a.key(Key::Enter);
        let t = a.cmds.drain(..).find_map(|c| if let Cmd::Start(t, _) = c { Some(t) } else { None }).unwrap();
        a.hear(Event::Started(t));
        assert!(a.sounding());
        a.key(Key::Char('E'));
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(_), ..))).expect("a row beside the equalizer");
        a.key(Key::Enter);
        assert_eq!(a.mode, Mode::Hearing);
        a.cmds.clear();
        let tone = Tone::new(&out.desk());
        (a, out, Dsp::new(RATE), tone)
    }

    fn start(a: &mut App) {
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Start), ..))).unwrap();
        a.key(Key::Enter);
        assert!(a.testing() && !a.sounding());
    }

    /// Ten milliseconds pass. How loud it was.
    fn pass(a: &mut App, out: &Output, d: &mut Dsp, t: &mut Tone) -> f32 {
        let mut b = [0.0; 882];
        out.pull(d, t, &mut b);
        a.advance(10.0, &[0.0; BANDS]);
        b.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    fn until_loud(a: &mut App, out: &Output, d: &mut Dsp, t: &mut Tone) {
        for _ in 0..1000 {
            if pass(a, out, d, t) > 3e-4 {
                return;
            }
        }
        panic!("no tone");
    }

    #[test]
    fn nothing_sounds_until_it_is_asked_for() {
        let (mut a, out, mut d, mut t) = page();
        (0..1000).for_each(|_| assert_eq!(pass(&mut a, &out, &mut d, &mut t), 0.0));
        assert!(a.sounding() && !out.desk().on());
        a.key(Key::Char('m'));
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Start), ..))).unwrap();
        a.key(Key::Enter);
        assert!(!a.testing(), "not while it is muted");
    }

    #[test]
    fn the_test_makes_a_profile_and_the_music_waits() {
        let (mut a, out, mut d, mut t) = page();
        start(&mut a);
        assert!(a.cmds.contains(&Cmd::Pause(true)) && a.cmds.contains(&Cmd::HearingTest));
        let mut n = 0;
        while a.testing() {
            until_loud(&mut a, &out, &mut d, &mut t);
            a.key(Key::Char(' '));
            n += 1;
            // The key is held for a while and repeats, which isn't meant for the music either.
            for _ in 0..20 {
                (0..3).for_each(|_| _ = pass(&mut a, &out, &mut d, &mut t));
                a.key(Key::Char(' '));
            }
        }
        assert_eq!(n, 18, "8 pitches and one of them again, for each ear");
        assert!(!a.sounding() && !a.cmds.contains(&Cmd::Pause(false)) && a.cmds.contains(&Cmd::Hearing) && a.cmds.contains(&Cmd::Save));
        assert!(a.set.hearing.on && a.set.hearing.made.is_some() && !out.desk().on());
        // Compare, and delete with two presses.
        (0..200).for_each(|_| _ = pass(&mut a, &out, &mut d, &mut t));
        a.key(Key::Enter);
        assert!(!a.set.hearing.on && a.set.hearing.made.is_some());
        a.key(Key::End);
        a.key(Key::Enter);
        assert!(a.set.hearing.made.is_some());
        a.key(Key::Enter);
        assert_eq!(a.set.hearing, Default::default());
    }

    #[test]
    fn every_key_click_and_way_out_stops_the_tone_at_once() {
        type Way = (&'static str, bool, fn(&mut App));
        let mut all: Vec<Way> = vec![
            ("click elsewhere", false, |a| a.click(Act::Volume, 0.4)),
            ("another page", false, |a| a.click(Act::Page(Page::Home), 0.0)),
            ("wheel", false, |a| a.wheel(50, 5, true)),
            ("paste", false, |a| a.paste("words")),
            ("a small window", false, |a| a.resize(40, 10)),
            ("the PC slept", false, |a| a.advance(60_000.0, &[0.0; BANDS])),
            ("play from outside", true, |a| a.set_playing(true)),
            ("pause from outside", false, |a| a.set_playing(false)),
            ("next from outside", false, |a| a.media_key('n')),
            ("another device", false, |a| a.hear.desk.lose()),
            ("the page is gone", false, |a| a.show_page(Page::Home)),
        ];
        const KEYS: [fn(&mut App); 10] = [|a| a.key(Key::Esc), |a| a.key(Key::Char('q')), |a| a.key(Key::Char('z')), |a| a.key(Key::Char('=')), |a| a.key(Key::Up), |a| a.key(Key::Tab), |a| a.key(Key::Char('E')), |a| a.key(Key::Char('n')), |a| a.key(Key::Char('/')), |a| a.key(Key::Ctrl('c'))];
        all.extend(KEYS.map(|f| ("a key", false, f)));
        for (what, plays, f) in all {
            let (mut a, out, mut d, mut t) = page();
            start(&mut a);
            until_loud(&mut a, &out, &mut d, &mut t);
            f(&mut a);
            a.resize(a.w.max(40), a.h.max(10));
            pass(&mut a, &out, &mut d, &mut t);
            assert!(!a.testing() && !out.desk().on(), "{what}");
            pass(&mut a, &out, &mut d, &mut t);
            (0..500).for_each(|_| assert_eq!(pass(&mut a, &out, &mut d, &mut t), 0.0, "{what}"));
            assert_eq!(a.sounding(), plays, "{what}: the music");
            assert!(a.set.hearing.made.is_none(), "{what}");
        }
    }

    /// What the main loop and the engine do with what the app asks for. Every song is as loud as can be.
    fn serve(a: &mut App, out: &Output) {
        for c in std::mem::take(&mut a.cmds) {
            match c {
                Cmd::Pause(p) => out.set_paused(p),
                Cmd::Volume(v) => out.set_volume(v),
                Cmd::Start(..) | Cmd::Seek(_) => {
                    let turn = out.start(0.0);
                    let s: Vec<f32> = (0..RATE as usize).flat_map(|i| [if i / 50 % 2 == 0 { 1.0 } else { -1.0 }; 2]).collect();
                    assert!(out.feed().push(turn, &s));
                    if let Cmd::Start(t, _) = c {
                        out.set_paused(false);
                        a.hear(Event::Started(t));
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn music_after_a_test_waits_and_comes_back_softly() {
        type Do = (&'static str, fn(&mut App));
        let ends: [Do; 5] = [("esc", |a| a.key(Key::Esc)), ("click", |a| a.click(Act::Page(Page::Home), 0.0)), ("wheel", |a| a.wheel(50, 5, true)), ("lost", |a| a.hear.desk.lose()), ("slept", |a| a.advance(60_000.0, &[0.0; BANDS]))];
        let starts: [Do; 7] = [("space", |a| a.key(Key::Char(' '))), ("click", |a| a.click(Act::Key(Key::Char(' ')), 0.0)), ("media play, order", |a| a.set_playing(true)), ("media next", |a| a.media_key('n')), ("media previous, then play", |a| { a.media_key('p'); a.set_playing(true) }), ("n", |a| a.key(Key::Char('n'))), ("another song", |a| { let p = a.queue.next(&|_| false).unwrap(); a.play(p) })];
        // A test that is done, and one where nothing was heard.
        let whole = [("done", true), ("failed", false)];
        let cases = ends.iter().map(|e| (e.0, Some(e.1), false)).chain(whole.iter().map(|w| (w.0, None, w.1)));
        for (n, (end, stop, hears)) in cases.enumerate() {
            for (start_by, go) in starts.iter().skip(if n == 0 { 0 } else { n % 7 }).take(if n == 0 { 7 } else { 1 }) {
                let (mut a, out, mut d, mut t) = page();
                a.set.volume = 200;
                out.set_volume(200);
                d.start_at(200);
                a.cmds.push(Cmd::Start(song(0), 0.0));
                serve(&mut a, &out);
                start(&mut a);
                serve(&mut a, &out);
                match stop {
                    Some(f) => {
                        until_loud(&mut a, &out, &mut d, &mut t);
                        f(&mut a);
                    }
                    None => while a.testing() {
                        if pass(&mut a, &out, &mut d, &mut t) > 3e-4 && hears {
                            a.key(Key::Char(' '));
                        }
                    },
                }
                serve(&mut a, &out);
                // The tone fades, then nothing.
                (0..3).for_each(|_| _ = pass(&mut a, &out, &mut d, &mut t));
                for _ in 0..200 {
                    serve(&mut a, &out);
                    assert_eq!(pass(&mut a, &out, &mut d, &mut t), 0.0, "{end}: the music waits");
                }
                assert!(!a.sounding() && a.msg.contains(BACK), "{end}: {}", a.msg);
                let told = |a: &App| a.hear_rows().iter().any(|r| matches!(r, Row::Warn(t) if t.contains(BACK) && t.contains("press space")));
                assert!(told(&a), "{end}: on the page too");
                go(&mut a);
                serve(&mut a, &out);
                let most = (0..10).map(|_| pass(&mut a, &out, &mut d, &mut t)).fold(0.0, f32::max);
                println!("{end}, {start_by}: {:.1} dB at most in the first 100 ms", 20.0 * most.log10());
                assert!(most > 0.0 && most < 0.036, "{end}, {start_by}: {most}");
            }
        }
    }

    #[test]
    fn a_click_on_an_empty_place_stops_the_tone() {
        let (mut a, out, mut d, mut t) = page();
        assert!(!a.hear_mouse(None), "only during a test");
        start(&mut a);
        until_loud(&mut a, &out, &mut d, &mut t);
        assert!(a.hear_mouse(None) && !a.testing() && a.msg.contains("stopped"));
    }

    #[test]
    fn a_paused_song_stays_paused() {
        let (mut a, out, mut d, mut t) = page();
        a.key(Key::Char(' '));
        start(&mut a);
        until_loud(&mut a, &out, &mut d, &mut t);
        a.key(Key::Esc);
        assert!(!a.sounding() && !a.testing() && a.mode == Mode::Hearing);
    }

    #[test]
    fn the_answer_can_be_clicked() {
        let (mut a, out, mut d, mut t) = page();
        start(&mut a);
        until_loud(&mut a, &out, &mut d, &mut t);
        let i = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Heard), ..))).unwrap();
        a.click(Act::Pick(1, i), 0.1);
        assert_eq!(a.hear.test.as_ref().map(|t| t.place()), Some((0, 2, 9)));
    }

    #[test]
    fn the_page_fits_every_window() {
        let p = Profile { gain: [[0.0, 0.0, 1.0, 3.0, 6.0, 9.0], [0.0; 6]], differ: true, silent: [false, true], missed: [[false, false, false, false, false, false, true, true], [true; 8]], lower: 9.1 };
        for (w, h) in [(64, 18), (80, 24), (84, 24), (120, 30), (209, 52)] {
            for made in [None, Some(p.clone())] {
                let (mut a, ..) = page();
                a.resize(w, h);
                a.set.hearing = crate::hearing::Hearing { on: true, made };
                a.fix(1);
                let all = |a: &App| { let s = draw(a, false); (0..h).map(|y| s.row(y) + "\n").collect::<String>() };
                println!("{}", all(&a));
                a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Hearing(HearJob::Start), ..))).unwrap();
                a.fix(1);
                a.glide[1] = a.off[1] as f32;
                let s = all(&a);
                // Whoever can start the test sees this first.
                assert!(s.contains("Turn the volume of") && s.contains("the test"), "{w}x{h}\n{s}");
                a.key(Key::Enter);
                let s = all(&a);
                assert!(s.contains("LEFT EAR") && s.contains("I hear it") && s.contains("stops the test"), "{w}x{h}\n{s}");
                println!("{s}");
            }
        }
    }
}
