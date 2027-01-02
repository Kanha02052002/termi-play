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
        assert_eq!(p, [Play { title: "Song a".into(), artist: "b".into(), album: String::new(), secs, began: 1_800_000_000 }], "{secs}");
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
    assert_eq!((p.len(), p[0].began), (1, 1_800_000_199));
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
    let mut a = playing(200);
    open(&mut a);
    pass(&mut a, 10);
    choose(&mut a, "Private: off");
    assert_eq!(orders(&mut a), [Order::Private(true)]);
    choose(&mut a, "Private: on");
    assert_eq!(orders(&mut a), [Order::Private(false)]);
    assert!(pass(&mut a, 180).is_empty(), "a part of it was private");
    a.key(Key::Char('n'));
    a.hear(Event::Started(song("b", 200)));
    assert_eq!(pass(&mut a, 110).len(), 1);
}

#[test]
fn the_album_of_a_file_is_known() {
    let mut a = playing(200);
    let path = PathBuf::from("C:\\m\\x.flac");
    a.music = vec![local::Song { path: path.clone(), title: "T".into(), artist: "A".into(), album: "The Album".into(), number: 1, secs: 200, size: 1, changed: 1 }];
    let t = track_of(&a.music[0]);
    a.scrobble_fresh();
    (a.listened, a.scrobble.owed) = (150.0, true);
    a.scrobble_along(&t, 0.0);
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
