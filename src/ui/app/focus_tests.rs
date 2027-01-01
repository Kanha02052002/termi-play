use super::*;
use crate::ui::draw::draw;

const T: u64 = 1_800_000_000;
const MIN: u64 = 60;

fn song(name: &str) -> Track {
    Track { service: Service::YouTube, id: name.into(), title: format!("Song {name}").into(), artist: "Somebody".into(), secs: 200, cover: None }
}

fn songs(of: &str, n: usize) -> Vec<Track> {
    (0..n).map(|i| song(&format!("{of}{i}"))).collect()
}

/// A player that does what it is told and remembers it.
#[derive(Default)]
struct Fake {
    volume: Option<u16>,
    paused: bool,
    starts: Vec<(String, f64)>,
    stops: usize,
    /// Every volume that was heard.
    heard: Vec<u16>,
    /// Songs that can't be played.
    broken: Vec<&'static str>,
    /// Nothing gets ready.
    slow: bool,
}

struct Desk {
    a: App,
    p: Fake,
}

impl Desk {
    /// The third song of the saved ones plays, at 1:17, with one song added to the queue.
    fn new() -> Desk {
        let mut a = App::new(Settings::default(), Library { saved: songs("own", 8), playlists: vec![] }, 7);
        a.clock = T;
        a.resize(120, 30);
        a.open_list(0);
        let mut d = Desk { a, p: Fake::default() };
        let pick = d.a.queue.pick_in_list(&d.a.list.clone(), 2).unwrap();
        d.a.play(pick);
        d.pass(0.1);
        d.a.at = 77.0;
        d.a.add(&song("added"), false);
        d
    }

    fn calm(&mut self, n: usize) -> u64 {
        let id = self.a.own.create("Calm");
        songs("calm", n).iter().for_each(|t| _ = self.a.own.add(id, t));
        self.a.show_own();
        self.a.set.focus.list = Some(id);
        id
    }

    fn answer(&mut self) {
        while !self.a.cmds.is_empty() {
            for c in std::mem::take(&mut self.a.cmds) {
                match c {
                    Cmd::Start(t, at) => {
                        self.p.starts.push((t.id.to_string(), at));
                        if self.p.broken.contains(&&*t.id) {
                            self.a.hear(Event::Failed(t, "It is gone.".into(), true));
                        } else if !self.p.slow {
                            self.p.paused = false;
                            self.a.hear(Event::Started(t));
                        }
                    }
                    Cmd::Pause(p) => self.p.paused = p,
                    Cmd::Volume(v) => {
                        self.p.volume = Some(v);
                        self.p.heard.push(v);
                    }
                    Cmd::Stop => self.p.stops += 1,
                    _ => {}
                }
            }
        }
    }

    /// Time as the program sees it, without waiting for it.
    fn pass(&mut self, secs: f64) {
        for _ in 0..(secs * 20.0) as usize {
            self.a.advance(50.0, &[0.2; BANDS]);
            self.answer();
        }
    }

    /// The clock on the wall moves on, and the program notices at once.
    fn clock(&mut self, secs: u64) {
        self.a.clock += secs;
        self.a.advance(10.0, &[0.2; BANDS]);
        self.answer();
    }

    fn press(&mut self, text: &str) {
        self.a.key(Key::Char('N'));
        let at = self.a.rows(1).iter().position(|r| matches!(r, Row::Do(_, t, _) if t.starts_with(text))).unwrap_or_else(|| panic!("no row {text}"));
        self.a.sel[1] = at;
        self.a.key(Key::Enter);
        if self.a.mode == Mode::Focus {
            self.a.key(Key::Esc);
        }
        self.answer();
    }

    fn now(&self) -> String {
        self.a.now().map_or(String::new(), |t| t.id.to_string())
    }

    fn queue(&self) -> Vec<String> {
        let q = &self.a.queue;
        q.added.iter().map(|e| e.track.id.to_string()).chain(q.upcoming().map(|u| u.1.id.to_string())).collect()
    }

    fn phase(&self) -> Option<Phase> {
        self.a.rounds.run.map(|r| r.phase)
    }
}

#[test]
fn a_silent_break_fades_down_and_the_same_song_goes_on() {
    let mut d = Desk::new();
    let before = d.queue();
    d.press("Start");
    assert_eq!((d.phase(), d.a.msg.as_str()), (Some(Phase::Work), "Work for 25 minutes."));
    d.clock(25 * MIN - 1);
    assert!(d.a.sounding() && d.p.heard.is_empty());
    d.clock(1);
    assert!(d.a.msg.starts_with("Break for 5 minutes."), "{}", d.a.msg);
    d.pass(2.0);
    assert!(d.a.sounding() && d.p.volume.is_some_and(|v| (30..70).contains(&v)), "{:?}", d.p.volume);
    d.pass(3.0);
    assert!(d.p.paused && !d.a.sounding());
    assert!(d.p.heard.windows(2).rev().skip(1).all(|w| w[1] <= w[0]), "{:?}", d.p.heard);
    // The user's volume is there for whoever presses play.
    assert_eq!((d.p.volume, d.a.set.volume), (Some(100), 100));
    d.clock(5 * MIN);
    d.p.heard.clear();
    assert!(!d.a.sounding());
    d.pass(0.2);
    assert!(d.a.sounding() && !d.p.paused);
    d.pass(3.0);
    assert!(d.p.heard.windows(2).all(|w| w[1] >= w[0]), "{:?}", d.p.heard);
    assert_eq!((d.p.volume, d.now().as_str(), d.a.at, d.queue()), (Some(100), "own2", 77.0, before));
    assert_eq!(d.p.starts.len(), 1, "it was only paused");
}

#[test]
fn a_break_playlist_leaves_the_queue_alone() {
    let mut d = Desk::new();
    d.calm(3);
    let before = d.queue();
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(5.0);
    assert_eq!((d.now().as_str(), d.p.stops, d.p.volume), ("calm0", 1, Some(100)));
    assert!(d.a.sounding());
    // Closing the program now keeps the queue of the work.
    let s = d.a.session();
    assert_eq!((s.now.unwrap().id.to_string(), s.at), ("own2".to_string(), 77.0));
    // Another song of the break, one that is added for later, and shuffle.
    d.a.key(Key::Char('n'));
    d.answer();
    assert_eq!(d.now(), "calm1");
    d.a.add(&song("later"), false);
    d.a.key(Key::Char('s'));
    assert_eq!(d.a.session().added.iter().map(|e| (e.uid, &*e.track.id)).collect::<Vec<_>>(), [(1, "added"), (2, "later")]);
    d.clock(5 * MIN);
    d.pass(5.0);
    assert_eq!((d.now().as_str(), d.a.shown.floor()), ("own2", 77.0));
    assert_eq!(d.p.starts.last().unwrap(), &("own2".to_string(), 77.0));
    assert!(d.a.sounding() && !d.a.queue.shuffle);
    assert_eq!(d.queue(), [&before[..1], &["later".to_string()], &before[1..]].concat());
    d.a.key(Key::Char('u'));
    assert_eq!(d.queue(), before);
    d.a.key(Key::Char('u'));
    assert_eq!(d.queue(), before[1..]);
    // The next break goes on in the playlist.
    d.clock(25 * MIN);
    d.pass(5.0);
    assert_eq!(d.now(), "calm2");
}

#[test]
fn a_song_counts_as_played_once_although_a_break_cut_it() {
    let mut d = Desk::new();
    d.calm(1);
    (d.a.listened, d.a.counted) = (77.0, true);
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(5.0);
    d.clock(5 * MIN);
    d.pass(6.0);
    assert!(d.now() == "own2" && d.a.counted && d.a.listened > 77.0);
    assert_eq!(d.p.starts.len(), 3, "there was a break in between");
}

#[test]
fn music_paused_by_hand_stays_paused() {
    for list in [false, true] {
        let mut d = Desk::new();
        if list {
            d.calm(2);
        }
        d.press("Start");
        d.a.key(Key::Char(' '));
        d.answer();
        d.clock(25 * MIN);
        assert!(d.a.msg.contains("stays quiet"), "{}", d.a.msg);
        d.pass(5.0);
        assert!(!d.a.sounding() && d.now() == "own2");
        d.clock(5 * MIN);
        d.pass(5.0);
        assert!(!d.a.sounding() && d.now() == "own2" && d.p.starts.len() == 1);
    }
}

#[test]
fn pausing_in_the_break_is_heeded_too() {
    // The playlist of the break is paused: the work's song is there again, and waits.
    let mut d = Desk::new();
    d.calm(2);
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(5.0);
    d.a.key(Key::Char(' '));
    d.answer();
    d.clock(5 * MIN);
    d.pass(5.0);
    assert!(!d.a.sounding() && d.now() == "own2" && d.a.at == 77.0);
    d.a.key(Key::Char(' '));
    d.answer();
    assert_eq!(d.p.starts.last().unwrap(), &("own2".to_string(), 77.0));
    // A silent break: played and paused again by hand.
    let mut d = Desk::new();
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(5.0);
    d.a.key(Key::Char(' '));
    d.pass(0.2);
    d.a.key(Key::Char(' '));
    d.clock(5 * MIN);
    d.pass(5.0);
    assert!(!d.a.sounding());
    // And paused while it still faded.
    let mut d = Desk::new();
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(1.0);
    d.a.key(Key::Char(' '));
    d.pass(1.0);
    assert_eq!((d.a.sounding(), d.p.volume), (false, Some(100)));
    d.clock(5 * MIN);
    d.pass(5.0);
    assert!(!d.a.sounding());
}

#[test]
fn a_missing_empty_or_broken_break_playlist_means_silence() {
    for kind in 0..3 {
        let mut d = Desk::new();
        let id = d.calm(if kind == 0 { 0 } else { 2 });
        match kind {
            1 => _ = d.a.own.all.retain(|p| p.id != id),
            2 => d.p.broken = vec!["calm0", "calm1"],
            _ => {}
        }
        d.a.show_own();
        d.press("Start");
        d.clock(25 * MIN);
        if kind < 2 {
            assert!(d.a.msg.contains("gone or has no songs"), "{}", d.a.msg);
        }
        d.pass(5.0);
        assert!(!d.a.sounding(), "{kind}");
        d.clock(5 * MIN);
        d.pass(6.0);
        assert!(d.a.sounding() && d.now() == "own2" && d.a.shown >= 77.0, "{kind} {} {}", d.now(), d.a.msg);
    }
}

#[test]
fn a_song_that_is_loading_when_the_time_ends_comes_after_the_break() {
    for list in [false, true] {
        let mut d = Desk::new();
        if list {
            d.calm(2);
        }
        d.press("Start");
        d.p.slow = true;
        d.a.key(Key::Char('n'));
        d.answer();
        assert!(d.a.pending.is_some());
        d.clock(25 * MIN);
        d.pass(5.0);
        assert!(!d.a.sounding());
        d.p.slow = false;
        match d.a.pending.as_ref().map(|p| p.track.clone()) {
            Some(t) => d.a.hear(Event::Started(t)),
            None => panic!("nothing is coming"),
        }
        d.answer();
        assert_eq!((d.now().as_str(), d.a.sounding()), if list { ("calm0", true) } else { ("added", false) });
        d.clock(5 * MIN);
        d.pass(6.0);
        assert_eq!((d.now().as_str(), d.a.sounding()), ("added", true), "list {list}");
        assert_eq!(d.queue()[0], "own3");
    }
}

#[test]
fn a_pc_that_slept_brings_no_surprise() {
    // In the work: the rest of the break only.
    let mut d = Desk::new();
    d.press("Start");
    d.clock(27 * MIN);
    assert_eq!((d.phase(), d.a.focus_time().unwrap().1.as_str()), (Some(Phase::Rest), "3:00"));
    // For an hour: one message, no break, and what played still plays.
    let mut d = Desk::new();
    d.press("Start");
    d.clock(10 * MIN);
    d.clock(60 * MIN);
    assert!(d.phase().is_none() && d.a.sounding() && d.a.msg.contains("asleep"), "{}", d.a.msg);
    // In a break: the queue of the work is back, and quiet.
    for list in [false, true] {
        let mut d = Desk::new();
        if list {
            d.calm(2);
        }
        d.press("Start");
        d.clock(25 * MIN);
        d.pass(5.0);
        d.clock(60 * MIN);
        // The break's song ended in that very moment.
        if list {
            d.a.hear(Event::Ended);
        }
        d.pass(5.0);
        assert!(d.phase().is_none() && !d.a.sounding() && d.now() == "own2" && d.a.at == 77.0);
    }
}

#[test]
fn a_restart_goes_on_with_the_time_but_plays_nothing() {
    let mut d = Desk::new();
    d.calm(2);
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(5.0);
    let kept = serde_json::to_string(&d.a.session()).unwrap();
    let again = |later: u64| {
        let mut a = App::new(Settings::default(), Library::default(), 7);
        a.clock = T + later;
        a.restore(serde_json::from_str(&kept).unwrap());
        Desk { a, p: Fake::default() }
    };
    let mut n = again(27 * MIN);
    assert_eq!((n.now().as_str(), n.a.focus_time()), ("own2", Some(("break", "3:00".into()))));
    n.clock(3 * MIN);
    n.pass(5.0);
    assert!(n.phase() == Some(Phase::Work) && n.p.starts.is_empty());
    assert!(again(40 * MIN).phase().is_none());
    // A session from before there was a focus timer.
    assert!(serde_json::from_str::<Session>("{}").unwrap().focus.is_none());
}

#[test]
fn no_music_at_all_is_fine() {
    let mut a = App::new(Settings::default(), Library::default(), 7);
    a.clock = T;
    a.resize(120, 30);
    let mut d = Desk { a, p: Fake::default() };
    d.calm(2);
    d.press("Start");
    for _ in 0..3 {
        d.clock(25 * MIN);
        assert_eq!(d.phase(), Some(Phase::Rest));
        d.pass(5.0);
        d.clock(5 * MIN);
        assert_eq!(d.phase(), Some(Phase::Work));
        d.pass(5.0);
    }
    assert!(d.p.starts.is_empty() && d.a.now().is_none());
}

#[test]
fn the_sleep_timer_has_the_last_word() {
    // It stops the music in the work, in a silent break and in one with a playlist; nothing starts afterwards.
    for (list, after) in [(false, 10), (false, 26), (true, 26)] {
        let mut d = Desk::new();
        if list {
            d.calm(2);
        }
        d.press("Start");
        d.a.sleep = Some(Sleep::At(d.a.t + 30_000.0));
        d.clock(after * MIN);
        d.pass(5.0);
        assert_eq!(d.a.sleep.is_some(), true, "focus doesn't end it");
        d.pass(26.0);
        assert!(d.a.sleep.is_none() && d.phase().is_none() && !d.a.sounding(), "{list} {after}");
        assert!(d.a.msg.contains("focus timer is off too"), "{}", d.a.msg);
        let n = d.p.starts.len();
        d.clock(60 * MIN);
        d.pass(5.0);
        assert!(!d.a.sounding() && d.now() == "own2" && d.p.starts.len() == n);
    }
    // "After this song" means the song of the work, not the first one of the break.
    let mut d = Desk::new();
    d.calm(2);
    d.press("Start");
    d.a.key(Key::Char('T'));
    d.clock(25 * MIN);
    d.pass(5.0);
    d.a.hear(Event::Ended);
    d.answer();
    assert_eq!((d.now().as_str(), d.a.sounding()), ("calm1", true));
    d.clock(5 * MIN);
    d.pass(6.0);
    assert!(d.now() == "own2" && d.a.sounding());
    d.a.hear(Event::Ended);
    d.answer();
    assert!(!d.a.sounding() && d.phase().is_none());
}

#[test]
fn skipping_and_turning_off_by_hand() {
    let mut d = Desk::new();
    d.calm(2);
    d.press("Start");
    d.press("Take the break");
    // Back at once, while it still fades: nothing has happened to the music.
    d.pass(1.0);
    d.press("Back to work");
    d.pass(5.0);
    assert!(d.now() == "own2" && d.a.sounding() && d.p.starts.len() == 1 && d.p.volume == Some(100));
    d.press("Take the break");
    d.pass(5.0);
    assert_eq!(d.now(), "calm0");
    d.press("Turn the timer off");
    d.pass(6.0);
    assert!(d.phase().is_none() && d.now() == "own2" && d.a.sounding() && d.p.volume == Some(100));
}

#[test]
fn a_changed_volume_holds_through_a_fade() {
    let mut d = Desk::new();
    d.press("Start");
    d.clock(25 * MIN);
    d.pass(2.0);
    d.a.key(Key::Char('-'));
    d.pass(3.0);
    assert_eq!((d.p.volume, d.a.set.volume), (Some(95), 95));
    assert!(d.p.paused && d.p.heard.iter().any(|v| *v < 30));
}

#[test]
fn the_time_has_its_place_and_moves_nothing() {
    for (w, h) in [(64, 18), (80, 24), (84, 24), (100, 30), (120, 30), (160, 42), (209, 52)] {
        for pics in [true, false] {
            let mut d = Desk::new();
            d.a.resize(w, h);
            d.pass(1.0);
            d.a.hear(Event::Say(String::new(), false));
            let hits = |a: &App| draw(a, pics).hits.iter().filter(|h| !matches!(h.act, Act::Key(Key::Char('N')))).map(|h| (h.x, h.y)).collect::<Vec<_>>();
            let idle = hits(&d.a);
            let run = Run::start(&d.a.set.focus, Phase::Work, T);
            d.a.rounds.run = Some(run);
            assert_eq!(hits(&d.a), idle, "{w}x{h}");
            let seen = |a: &App, t: &str| {
                let s = draw(a, pics);
                let y = (0..s.h).find(|y| s.row(*y).contains(t)).unwrap_or_else(|| panic!("{w}x{h} {pics}: no {t}"));
                let hit = s.hits.iter().any(|h| h.y == y && h.act == Act::Key(Key::Char('N')));
                // Where the last digit is, in cells.
                let r = s.row(y);
                let end = super::super::super::paint::width(&r[..r.find(t).unwrap() + t.len()]);
                assert!(hit);
                (y, end)
            };
            let at = seen(&d.a, "25:00");
            d.a.clock = T + 901;
            assert_eq!(seen(&d.a, " 9:59"), at);
            d.a.clock = T + 1493;
            assert_eq!(seen(&d.a, " 0:07"), at);
            let mut run = run;
            run.phase = Phase::Rest;
            d.a.rounds.run = Some(run);
            assert!(draw(&d.a, pics).row(if w >= 120 { at.0 - 1 } else { at.0 }).contains("break"));
        }
    }
}

#[test]
fn the_page_chooses_lengths_and_the_playlist() {
    let mut d = Desk::new();
    d.calm(2);
    d.a.set.focus.list = None;
    d.a.resize(80, 24);
    d.press("Play Calm");
    assert!(d.a.set.focus.list.is_some());
    d.a.key(Key::Char('N'));
    assert!(d.a.rows(1).iter().any(|r| matches!(r, Row::Do(_, t, _) if t.starts_with("Play Calm") && t.ends_with("chosen"))));
    d.a.sel[1] = d.a.rows(1).iter().position(|r| matches!(r, Row::Set(SetRow::Focus(Length::Both)))).unwrap();
    d.a.key(Key::Right);
    assert_eq!((d.a.set.focus.work, d.a.set.focus.rest), (50, 10));
}

/// cargo test -- --ignored --nocapture show_the_timer
#[test]
#[ignore]
fn show_the_timer() {
    for (w, h) in [(64, 18), (80, 24), (120, 30)] {
        let mut d = Desk::new();
        d.a.resize(w, h);
        d.press("Start");
        d.a.clock += 61;
        d.a.key(Key::Char('N'));
        let s = draw(&d.a, false);
        (0..h).for_each(|y| println!("{}", s.row(y)));
    }
    let mut d = Desk::new();
    d.calm(3);
    d.press("Start");
    let from = std::time::Instant::now();
    (0..100_000).for_each(|_| d.a.focus_tick());
    println!("a look at the timer: {:?}; it holds {} bytes", from.elapsed() / 100_000, std::mem::size_of::<Rounds>() + std::mem::size_of::<Aside>());
}
