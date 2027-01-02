use super::*;
use crate::ui::draw::draw;

fn song(id: &str, secs: u32) -> Track {
    Track { service: Service::YouTube, id: id.into(), title: format!("Song {id}").into(), artist: "b".into(), secs, cover: None }
}

fn playing(secs: u32) -> App {
    let mut a = App::new(Settings::default(), Library { saved: vec![song("a", secs), song("b", 200)], ..Default::default() }, 7);
    a.resize(160, 42);
    a.clock = 1_800_000_000;
    a.open_list(0);
    a.go(1);
    a.key(Key::Enter);
    a.hear(Event::Started(song("a", secs)));
    a.cmds.clear();
    a
}

/// So many seconds pass. Returns what is sent.
fn pass(a: &mut App, secs: u32) -> Vec<Play> {
    for _ in 0..secs {
        a.clock += 1;
        a.at += 1.0;
        a.advance(1000.0, &[0.0; BANDS]);
    }
    std::mem::take(&mut a.cmds).into_iter().filter_map(|c| if let Cmd::Scrobble(Order::Heard(p)) = c { Some(p) } else { None }).collect()
}

fn choose(a: &mut App, text: &str) {
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(_, t, _) if t.starts_with(text))).unwrap_or_else(|| panic!("no row {text}"));
    a.key(Key::Enter);
}

fn orders(a: &mut App) -> Vec<Order> {
    std::mem::take(&mut a.cmds).into_iter().filter_map(|c| if let Cmd::Scrobble(o) = c { Some(o) } else { None }).collect()
}

fn text(a: &App) -> String {
    let s = draw(a, true);
    (0..s.h).map(|y| s.row(y) + "\n").collect()
}

fn open(a: &mut App) {
    a.key(Key::Char('i'));
    choose(a, "ListenBrainz and Last.fm");
    assert!(a.mode == Mode::Scrobble);
}

#[test]
fn a_song_counts_after_half_of_it_once() {
    for (secs, need) in [(200, 100), (31, 30), (600, 240), (0, 240)] {
        let mut a = playing(secs);
        assert!(pass(&mut a, need - 2).is_empty(), "{secs}");
        let p = pass(&mut a, 4);
        assert_eq!(p, [Play { title: "Song a".into(), artist: "b".into(), album: String::new(), secs, spans: p[0].spans.clone() }], "{secs}");
        assert!(p[0].spans.len() == 1 && p[0].spans[0].0 == 1_800_000_000);
        assert!(pass(&mut a, 20).is_empty());
    }
    let mut a = playing(30);
    assert!(pass(&mut a, 30).is_empty(), "too short");
    assert_eq!(a.history.recent(1).len(), 1);
}

#[test]
fn a_song_that_is_repeated_whole_counts_each_time() {
    let mut a = playing(200);
    a.queue.repeat = Repeat::Song;
    assert_eq!(pass(&mut a, 199).len(), 1);
    a.hear(Event::Ended);
    assert!(pass(&mut a, 95).is_empty());
    let p = pass(&mut a, 10);
    assert_eq!((p.len(), p[0].spans[0].0), (1, 1_800_000_199));
}

#[test]
fn a_repeated_part_does_not_count() {
    let mut a = playing(200);
    pass(&mut a, 40);
    a.practice.part = Some((10.0, Some(40.0)));
    for _ in 0..10 {
        a.at = 10.0;
        assert!(pass(&mut a, 29).is_empty());
    }
    a.practice.part = None;
    a.at = 40.0;
    assert!(pass(&mut a, 55).is_empty());
    assert_eq!(pass(&mut a, 10).len(), 1);
}

#[test]
fn nothing_of_a_song_heard_in_private() {
    let s = Shared::new();
    let mut w = Win::new(&s);
    w.pass(10);
    w.private(true);
    w.private(false);
    w.pass(180);
    assert!(s.waiting().is_empty(), "a part of it was private");
    w.press('n');
    w.pass(110);
    assert_eq!(s.waiting(), ["Song b"]);
}

#[test]
fn the_album_of_a_file_is_known() {
    let mut a = playing(200);
    let path = PathBuf::from("C:\\m\\x.flac");
    a.music = vec![local::Song { path: path.clone(), title: "T".into(), artist: "A".into(), album: "The Album".into(), number: 1, secs: 200, size: 1, changed: 1 }];
    let t = track_of(&a.music[0]);
    a.scrobble_start(&t, 0.0);
    a.scrobble.now.as_mut().unwrap().heard = 150.0;
    a.scrobble_along(&t, 1.0);
    assert!(matches!(orders(&mut a)[..], [Order::Heard(ref p)] if p.album == "The Album"));
}

#[test]
fn the_page_says_what_is_sent_and_signs_in() {
    let mut a = playing(200);
    open(&mut a);
    let t = text(&a) + &a.rows(1).iter().filter_map(|r| if let Row::Note(t) = r { Some(t.as_str()) } else { None }).collect::<Vec<_>>().join(" ");
    for s in ["Send what you play", "off until you sign in", "title, artist, album if it is known, length, and when it began. Nothing else."] {
        assert!(t.contains(s), "{s}\n{t}");
    }
    orders(&mut a);
    choose(&mut a, "Paste the token");
    a.paste("not a token!");
    assert!(!text(&a).contains("not a token"), "only dots");
    a.key(Key::Enter);
    assert!(a.bad && orders(&mut a).is_empty() && a.path.is_empty());
    choose(&mut a, "Paste the token");
    a.paste("11111111-2222-3333-4444-555555555555");
    a.key(Key::Enter);
    assert!(matches!(orders(&mut a)[..], [Order::Token(_)]) && text(&a).contains("signing in..."));
    a.hear(Event::Scrobble(News::Failed(Site::ListenBrainz, "No connection.".into())));
    assert!(text(&a).contains("No connection."));
    choose(&mut a, "Paste the token");
    a.paste("11111111-2222-3333-4444-555555555555");
    a.key(Key::Enter);
    orders(&mut a);
    a.hear(Event::Scrobble(News::State(State { names: [Some("ana".into()), None], waiting: [3, 0], ..Default::default() })));
    a.hear(Event::Scrobble(News::In(Site::ListenBrainz)));
    assert!(text(&a).contains("on, as ana, 3 songs waiting"), "{}", text(&a));
    // Last.fm: first the key, then its secret.
    choose(&mut a, "Paste the API key");
    a.paste(&"a1".repeat(16));
    a.key(Key::Enter);
    assert_eq!(a.typing, Typing::Line(Ask::ScrobbleSecret));
    a.paste(&"b2".repeat(16));
    assert!(!text(&a).contains("b2b2"));
    a.key(Key::Enter);
    assert_eq!(orders(&mut a), [Order::Key("a1".repeat(16), Secret("b2".repeat(16)))]);
    choose(&mut a, "Stop signing in");
    choose(&mut a, "Sign out of ListenBrainz");
    assert_eq!(orders(&mut a), [Order::Stop(Site::LastFm), Order::Out(Site::ListenBrainz)]);
    a.hear(Event::Scrobble(News::State(State { names: [Some("ana".into()), None], refused: [true, false], ..Default::default() })));
    a.hear(Event::Scrobble(News::Refused(Site::ListenBrainz)));
    assert!(a.bad && text(&a).contains("doesn't accept this login any more"));
    a.key(Key::Esc);
    assert!(a.mode == Mode::Accounts && a.rows(1).iter().any(|r| matches!(r, Row::Do(_, t, _) if t.ends_with("on for ListenBrainz"))));
}

#[test]
fn the_page_fits_every_window() {
    for (w, h) in [(64, 18), (84, 24), (160, 42)] {
        let mut a = playing(200);
        a.resize(w, h);
        open(&mut a);
        a.scrobble.state = State { names: [Some("n".repeat(200)), Some("bob".into())], refused: [false, true], waiting: [1000, 1], private: true };
        for _ in 0..40 {
            a.key(Key::Down);
            text(&a);
        }
    }
}

// ---- what a review found: windows with the file they share ----

use crate::scrobble::{Desk, tests::Shared};
use crate::together::{Moment, News as Told, Song};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

struct Win<'a> {
    a: App,
    d: Desk,
    shared: &'a Shared,
    tx: Sender<News>,
    rx: Receiver<News>,
}

impl<'a> Win<'a> {
    fn of(a: App, shared: &'a Shared) -> Win<'a> {
        let (tx, rx) = channel();
        let mut w = Win { a, d: shared.desk(), shared, tx, rx };
        w.order(Order::Look);
        w
    }
    /// Song "a" of 200 seconds plays.
    fn new(shared: &'a Shared) -> Win<'a> {
        Win::of(playing(200), shared)
    }
    fn order(&mut self, o: Order) {
        let tx = std::sync::Mutex::new(self.tx.clone());
        self.d.order(o, move |n| _ = tx.lock().unwrap().send(n));
        // Each order has one answer.
        if let Ok(n) = self.rx.recv_timeout(Duration::from_secs(2)) {
            self.a.hear(Event::Scrobble(n));
        }
    }
    /// Songs start at once.
    fn obey(&mut self) {
        while !self.a.cmds.is_empty() {
            for c in std::mem::take(&mut self.a.cmds) {
                match c {
                    Cmd::Start(t, _) => self.a.hear(Event::Started(t)),
                    Cmd::Scrobble(o) => self.order(o),
                    _ => {}
                }
            }
        }
    }
    fn pass(&mut self, secs: u32) {
        for _ in 0..secs {
            self.a.clock += 1;
            if self.a.sounding() {
                self.a.at += 1.0;
            }
            self.a.advance(1000.0, &[0.0; BANDS]);
            self.obey();
        }
    }
    fn press(&mut self, c: char) {
        self.a.key(Key::Char(c));
        self.obey();
    }
    fn private(&mut self, on: bool) {
        self.a.scrobble_job(ScrobbleJob::Private);
        assert_eq!(self.a.scrobble.state.private, on);
        self.obey();
    }
    fn waiting(&self) -> Vec<String> {
        self.shared.waiting()
    }
    fn breaks_off(&mut self) {
        let t = self.a.now().cloned().unwrap();
        self.a.hear(Event::Failed(t, "No connection.".into(), false));
        assert!(!self.a.sounding());
    }
}

/// Two windows at the same time.
fn both(a: &mut Win, b: &mut Win, secs: u32) {
    for _ in 0..secs {
        a.pass(1);
        b.pass(1);
    }
}

#[test]
fn private_stays_with_a_song_that_broke_off() {
    let s = Shared::new();
    let mut w = Win::new(&s);
    w.private(true);
    w.pass(60);
    w.breaks_off();
    w.private(false);
    w.press(' ');
    assert!(w.a.sounding() && w.a.at == 60.0);
    w.pass(135);
    assert!(w.waiting().is_empty(), "{:?}", w.waiting());
    // The next one counts.
    w.press('n');
    w.pass(110);
    assert_eq!(w.waiting(), ["Song b"]);
}

#[test]
fn a_song_that_goes_on_after_breaking_off_counts_once_and_in_all() {
    let s = Shared::new();
    for (before, after) in [(80, 25), (105, 90)] {
        let mut w = Win::new(&s);
        w.pass(before);
        w.breaks_off();
        w.pass(50);
        w.press(' ');
        w.pass(after);
    }
    assert_eq!(s.waiting(), ["Song a", "Song a"]);
}

#[test]
fn a_long_song_that_was_sent_is_not_sent_again_after_breaking_off() {
    let s = Shared::new();
    let mut w = Win::of(playing(600), &s);
    w.pass(250);
    assert_eq!(s.waiting(), ["Song a"]);
    w.breaks_off();
    w.pass(5);
    w.press(' ');
    assert!(w.a.sounding() && w.a.at == 250.0);
    w.pass(300);
    assert_eq!(s.waiting(), ["Song a"]);
}

#[test]
fn private_stays_with_a_song_through_a_break() {
    let s = Shared::new();
    let mut w = Win::new(&s);
    let id = w.a.own.create("Calm");
    for i in 0..3 {
        w.a.own.add(id, &song(&format!("calm{i}"), 300));
    }
    w.a.show_own();
    w.a.set.focus.list = Some(id);
    let turn = |w: &mut Win, text: &str| {
        w.a.key(Key::Char('N'));
        choose(&mut w.a, text);
        w.a.key(Key::Esc);
        w.pass(8);
    };
    w.private(true);
    w.pass(60);
    turn(&mut w, "Start");
    turn(&mut w, "Take the break now");
    assert_eq!(&*w.a.now().unwrap().id, "calm0");
    w.private(false);
    w.pass(5);
    turn(&mut w, "Back to work now");
    assert_eq!(&*w.a.now().unwrap().id, "a");
    w.pass(120);
    assert!(w.waiting().is_empty(), "{:?}", w.waiting());
}

#[test]
fn private_only_in_the_break_is_no_matter_for_the_song_of_the_work() {
    let s = Shared::new();
    let mut w = Win::new(&s);
    w.pass(60);
    w.breaks_off();
    w.pass(10);
    w.private(true);
    w.pass(10);
    w.private(false);
    w.pass(10);
    w.press(' ');
    w.pass(60);
    assert_eq!(w.waiting(), ["Song a"]);
}

/// Joins a room that plays another song, and returns its number.
fn in_a_room(w: &mut Win) {
    w.a.key(Key::Char('C'));
    w.a.together_job(together::Near::Join);
    w.a.paste("acde fghj kmnp qrtw");
    w.a.key(Key::Enter);
    let n = w.a.cmds.iter().filter_map(|c| if let Cmd::Together(n, _) = c { Some(*n) } else { None }).next_back().unwrap();
    w.a.hear(Event::Together(n, Told::In));
    let t = Track { id: "00000000070".into(), ..song("r", 200) };
    w.a.hear(Event::Together(n, Told::Now(Moment { turn: 1, song: Song::of(&t), at: 60.0, when: Instant::now(), playing: true, loads: false, next: Vec::new() })));
    w.a.advance(800.0, &[0.0; BANDS]);
    w.a.together_step(Instant::now(), None);
    w.obey();
    assert_eq!(&*w.a.now().unwrap().id, "00000000070");
}

#[test]
fn private_stays_with_a_song_through_a_room() {
    let s = Shared::new();
    let mut w = Win::new(&s);
    w.private(true);
    w.pass(60);
    in_a_room(&mut w);
    w.private(false);
    w.pass(5);
    w.a.together_job(together::Near::Leave);
    w.obey();
    // The room's song goes on alone, and the own one comes after it.
    w.press('n');
    assert_eq!((&*w.a.now().unwrap().id, w.a.at), ("a", 60.0));
    w.pass(135);
    assert!(w.waiting().is_empty(), "{:?}", w.waiting());
}

#[test]
fn private_stays_with_a_song_through_a_restart() {
    for (private, title) in [(true, None), (false, Some("Song a"))] {
        let s = Shared::new();
        let mut w = Win::new(&s);
        if private {
            w.private(true);
        }
        w.pass(60);
        let text = serde_json::to_string(&w.a.session()).unwrap();
        let mut a = App::new(Settings::default(), Library::default(), 7);
        a.clock = w.a.clock + 100;
        a.restore(serde_json::from_str(&text).unwrap());
        let mut w = Win::of(a, &s);
        if private {
            w.private(false);
        }
        w.press(' ');
        assert!(w.a.sounding() && w.a.at == 60.0);
        // What was heard before the restart counts too.
        w.pass(50);
        assert_eq!(w.waiting().first().map(String::as_str), title);
        w.pass(80);
        assert_eq!(w.waiting().len(), title.iter().len());
    }
}

#[test]
fn private_in_one_window_holds_for_the_other() {
    let s = Shared::new();
    let (mut a, mut b) = (Win::new(&s), Win::new(&s));
    both(&mut a, &mut b, 10);
    // Twice during one song, and both are remembered.
    for _ in 0..2 {
        a.private(true);
        both(&mut a, &mut b, 10);
        a.private(false);
        both(&mut a, &mut b, 10);
    }
    both(&mut a, &mut b, 120);
    assert!(s.waiting().is_empty(), "{:?}", s.waiting());
}

#[test]
fn a_window_that_saw_private_learns_that_it_is_off() {
    let s = Shared::new();
    let (mut a, mut b) = (Win::new(&s), Win::new(&s));
    a.private(true);
    b.order(Order::Look);
    assert!(b.a.scrobble.state.private);
    both(&mut a, &mut b, 5);
    a.private(false);
    b.pass(3);
    b.press('n');
    b.pass(110);
    assert_eq!(s.waiting(), ["Song b"]);
    assert!(!b.a.scrobble.state.private);
    // Everybody is signed out in the first window.
    a.order(Order::Out(Site::ListenBrainz));
    b.order(Order::Look);
    assert_eq!(b.a.scrobble.state, State::default());
}

#[test]
fn a_pc_that_slept_heard_nothing() {
    let s = Shared::new();
    let mut w = Win::new(&s);
    w.pass(20);
    w.a.clock += 3600;
    w.a.advance(3_600_000.0, &[0.0; BANDS]);
    w.obey();
    assert!(w.waiting().is_empty() && w.a.history.recent(1).is_empty());
    w.pass(60);
    assert!(w.a.history.recent(1).is_empty());
    w.pass(25);
    assert_eq!((w.waiting().len(), w.a.history.recent(1).len()), (1, 1));
}

#[test]
fn stopped_at_the_last_moment_is_stopped() {
    let mut a = playing(200);
    a.scrobble.state.names[0] = Some("ana".into());
    a.scrobble.busy[1] = true;
    a.scrobble_job(ScrobbleJob::Stop(Site::LastFm));
    orders(&mut a);
    // The sign-in was done just before.
    a.hear(Event::Scrobble(News::In(Site::LastFm)));
    assert_eq!(orders(&mut a), [Order::Out(Site::LastFm)]);
    assert!(!a.msg.contains("Signed in"), "{}", a.msg);
}

#[test]
fn the_page_without_and_with_somebody() {
    let mut a = playing(200);
    open(&mut a);
    let has = |a: &App, t: &str| a.rows(1).iter().any(|r| matches!(r, Row::Do(_, s, _) if s.starts_with(t)));
    let notes = |a: &App| a.scrobble_rows().iter().filter_map(|r| if let Row::Note(t) = r { Some(t.clone()) } else { None }).collect::<Vec<_>>().join(" ");
    assert!(!has(&a, "Private"));
    for t in ["This includes YouTube videos and names taken from your files.", "1. ", "2. ", "3. ", "\"Callback URL\" empty", "\"API key\"", "\"Shared secret\""] {
        assert!(notes(&a).contains(t), "{t}");
    }
    a.scrobble.state.names[0] = Some("ana".into());
    assert!(has(&a, "Private: off"));
    choose(&mut a, "Paste the API key");
    a.paste(&"a1".repeat(16));
    assert!(!text(&a).contains("a1a1"), "the key is shown as dots");
}
