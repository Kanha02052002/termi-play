use super::*;
use crate::podcast::tests::{a_cast, a_found};
use crate::ui::draw::draw;

fn song(id: &str) -> Track {
    Track { service: Service::YouTube, id: id.into(), title: id.into(), artist: "b".into(), secs: 200, cover: None }
}

fn app() -> App {
    let mut a = App::new(Settings { switch: 2, fade: 5, ..Settings::default() }, Library { saved: vec![song("a"), song("b")], ..Default::default() }, 7);
    a.resize(160, 42);
    a.clock = 10_000;
    a.show_page(Page::Podcasts);
    a.cmds.clear();
    a
}

fn text(a: &App) -> String {
    (0..a.h).map(|y| line(a, y) + "\n").collect()
}

fn line(a: &App, y: usize) -> String {
    let s = draw(a, false);
    (0..a.w).map(|x| match s.cells[y * a.w + x].glyph { crate::ui::paint::Glyph::Ch(c) => c, _ => ' ' }).collect()
}

fn orders(a: &mut App) -> Vec<Order> {
    std::mem::take(&mut a.cmds).into_iter().filter_map(|c| if let Cmd::Pod(o) = c { Some(o) } else { None }).collect()
}

fn type_in(a: &mut App, s: &str) {
    a.key(Key::Char('/'));
    assert_eq!(a.typing, Typing::Line(Ask::Podcast));
    a.path = s.into();
    a.key(Key::Enter);
}

/// The podcast "Tea" is open, with so many episodes.
fn open(a: &mut App, n: usize) -> Cast {
    type_in(a, "https://a.test/tea");
    let Some(Order::Open(k, Which::Feed(_), 0)) = orders(a).pop() else { panic!("not asked for") };
    let c = a_cast("tea", "Tea", n);
    a.hear(Event::Pod(News::Opened(k, Ok((Box::new(c.clone()), None)))));
    c
}

fn choose(a: &mut App, want: impl Fn(&Row) -> bool) {
    a.sel[1] = a.rows(1).iter().position(want).expect("no such row");
    a.focus = 1;
    a.fix(1);
}

fn job(a: &mut App, j: PodJob) {
    choose(a, |r| matches!(r, Row::Do(Job::Pod(k), ..) if *k == j));
    a.key(Key::Enter);
}

/// Plays this episode of the open podcast. Returns where it starts.
fn play(a: &mut App, i: usize) -> f64 {
    choose(a, |r| matches!(r, Row::Song(_, From::Episode(k)) if *k == i));
    a.cmds.clear();
    a.key(Key::Enter);
    started(a)
}

fn started(a: &mut App) -> f64 {
    let Some(Cmd::Start(t, at)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!("nothing starts: {} {:?}", a.msg, a.cmds) };
    a.cmds.clear();
    a.hear(Event::Started(t));
    at
}

/// The song "z" is chosen.
fn play_song(a: &mut App) {
    let p = a.queue.pick_single(&song("z"));
    a.play(p);
}

fn pass(a: &mut App, ms: f64) {
    a.advance(ms, &[0.0; BANDS]);
}

#[test]
fn somebody_new_is_told_what_this_is() {
    let a = app();
    let t = text(&a);
    assert!(t.contains("Podcasts are free") && t.contains("Find a podcast") && t.contains("Apple's list of podcasts"), "{t}");
    // Every width shows the page.
    for (w, h) in [(64, 18), (84, 24), (120, 30), (240, 60)] {
        let mut a = app();
        a.resize(w, h);
        open(&mut a, 30);
        text(&a);
    }
}

#[test]
fn a_podcast_is_found_by_name_and_followed() {
    let mut a = app();
    type_in(&mut a, "tea");
    let Some(Order::Find(n, w)) = orders(&mut a).pop() else { panic!() };
    assert_eq!(w, "tea");
    assert!(text(&a).contains("Looking for podcasts"));
    a.hear(Event::Pod(News::Found(n, Ok(vec![a_found("Tea", "Ann"), a_found("Tea time", "Tea time")]))));
    assert!(text(&a).contains("Tea   by Ann"));
    a.key(Key::Enter);
    let Some(Order::Open(n, Which::Found(f), _)) = orders(&mut a).pop() else { panic!() };
    assert_eq!(f, a_found("Tea", "Ann"));
    // An answer to an older question is no answer.
    a.hear(Event::Pod(News::Opened(n - 1, Err("old".into()))));
    a.hear(Event::Pod(News::Opened(n, Ok((Box::new(a_cast("tea", "Tea", 3)), None)))));
    assert!(text(&a).contains("Episode 3") && text(&a).contains("14 Nov 2023 · About number 3"), "{}", text(&a));
    // The cursor is on "Follow".
    a.key(Key::Enter);
    assert!(matches!(&orders(&mut a)[..], [Order::Keep(b)] if b.followed().len() == 1));
    a.key(Key::Esc);
    assert!(text(&a).contains("Tea   by Ann"));
    a.key(Key::Esc);
    assert!(text(&a).contains("YOU FOLLOW"));
    job(&mut a, PodJob::Show(0));
    assert!(matches!(&orders(&mut a)[..], [Order::Open(_, Which::Kept(..), STALE)]));
    a.key(Key::Esc);
    a.key(Key::Esc);
    assert_eq!(a.mode, Mode::Page(Page::Home));
}

#[test]
fn an_error_says_what_happened_and_keeps_what_was_there() {
    let mut a = app();
    type_in(&mut a, "a.test/x");
    let Some(Order::Open(n, ..)) = orders(&mut a).pop() else { panic!() };
    a.hear(Event::Pod(News::Opened(n, Err("No podcast was found at this address.".into()))));
    assert!(text(&a).contains("No podcast was found"));
    a.key(Key::Esc);
    open(&mut a, 2);
    a.key(Key::Char('R'));
    let Some(Order::Open(n, _, 0)) = orders(&mut a).pop() else { panic!() };
    a.hear(Event::Pod(News::Opened(n, Err("No connection.".into()))));
    assert!(text(&a).contains("No connection. These are the episodes from the last time.") && text(&a).contains("Episode 2"));
}

#[test]
fn an_episode_goes_on_where_it_stopped_and_is_marked_when_finished() {
    let mut a = app();
    let c = open(&mut a, 3);
    assert_eq!(play(&mut a, 0), 0.0);
    a.at = 600.0;
    a.key(Key::Char(' '));
    pass(&mut a, 30.0);
    pass(&mut a, MARK);
    assert!(matches!(orders(&mut a).last(), Some(Order::Keep(b)) if b.begun().next().unwrap().at == 600.0), "noted at the pause");
    assert!(text(&a).contains("20 min left"));
    // Another one, and back.
    assert_eq!(play(&mut a, 1), 0.0);
    a.at = 300.0;
    assert_eq!(play(&mut a, 0), 597.0);
    // While it plays it is noted every 15 seconds.
    a.at = 700.0;
    pass(&mut a, MARK + 1.0);
    assert_eq!(a.pods.book.place(&c.track(&c.feed.episodes[0])).unwrap().at, 700.0);
    a.key(Key::Esc);
    assert!(text(&a).contains("GO ON LISTENING"));
    assert_eq!(a.pods.book.begun().count(), 2);
    // At its end it is finished, and nothing similar follows.
    a.at = 1800.0;
    a.cmds.clear();
    a.hear(Event::Ended);
    assert!(a.ended && !a.cmds.iter().any(|c| matches!(c, Cmd::Similar(_) | Cmd::Start(..))));
    pass(&mut a, 30.0);
    assert!(a.pods.book.place(&c.track(&c.feed.episodes[0])).unwrap().done);
    assert_eq!(a.pods.book.begun().count(), 1);
    open(&mut a, 3);
    assert!(text(&a).contains("Finished"));
    assert_eq!(play(&mut a, 0), 0.0, "a finished one starts anew");
}

#[test]
fn what_plays_when_the_program_ends_is_written_down() {
    let mut a = app();
    open(&mut a, 1);
    play(&mut a, 0);
    a.pods.changed = false;
    a.at = 61.0;
    assert_eq!(a.pod_last().unwrap().begun().next().unwrap().at, 61.0);
    assert!(a.pod_last().is_none());
}

#[test]
fn a_disk_that_refuses_is_told_once_and_tried_again() {
    let mut a = app();
    open(&mut a, 1);
    job(&mut a, PodJob::Follow);
    a.hear(Event::Pod(News::Kept(Err("Not saved.".into()))));
    assert!(a.msg.contains("Not saved."));
    a.say("x");
    a.cmds.clear();
    pass(&mut a, MARK + 1.0);
    assert!(matches!(&orders(&mut a)[..], [Order::Keep(_)]));
    a.hear(Event::Pod(News::Kept(Err("Not saved.".into()))));
    assert!(!a.msg.contains("Not saved."));
}

#[test]
fn nothing_for_songs_happens_to_an_episode() {
    let mut a = app();
    let c = open(&mut a, 2);
    play(&mut a, 0);
    let t = c.track(&c.feed.episodes[0]);
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Lyrics(_) | Cmd::Parts(_))));
    a.set.endless = true;
    a.add(&song("x"), false);
    a.prep = Some((song("x"), Ready::Yes));
    for at in [900.0, 1760.0, 1796.0] {
        a.at = at;
        a.listened = 2000.0;
        pass(&mut a, 30.0);
    }
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::SaveHistory | Cmd::Similar(_) | Cmd::Fade(_) | Cmd::Mix(..) | Cmd::Start(..) | Cmd::Seek(_))), "{:?}", a.cmds);
    assert!(a.recent.is_empty());
    for (k, said) in [('f', "stay on the Podcasts page"), ('o', "stay on the Podcasts page"), ('d', "can't be saved"), ('B', "no other versions"), ('M', "YouTube songs")] {
        choose(&mut a, |r| matches!(r, Row::Song(_, From::Episode(0))));
        a.key(Key::Char(k));
        assert!(a.msg.contains(said), "{k}: {}", a.msg);
        assert!(a.pod_page());
    }
    a.put_into(1, vec![t.clone()]);
    assert!(a.library.saved.len() == 2 && !a.in_queue().contains(&t) && a.in_queue().contains(&song("x")));
    // The resting cursor fetches nothing.
    a.cmds.clear();
    a.rest = None;
    (0..20).for_each(|_| pass(&mut a, 100.0));
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Prepare(p) if p.service == Service::Podcast)));
    assert!(text(&a).contains("An episode has no lyrics."));
}

#[test]
fn an_episode_after_a_song_is_not_faded_in() {
    let mut a = app();
    let c = open(&mut a, 1);
    a.open_list(0);
    a.go(1);
    a.key(Key::Enter);
    started(&mut a);
    let t = c.track(&c.feed.episodes[0]);
    a.add(&t, true);
    a.prep = Some((t.clone(), Ready::Yes));
    a.cmds.clear();
    a.at = 197.0;
    pass(&mut a, 30.0);
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Fade(_) | Cmd::Start(..))));
    a.pods.book.mark(&t, 500.0, false);
    a.hear(Event::Ended);
    assert_eq!(started(&mut a), 497.0, "also by itself it goes on where it stopped");
    // And the song after it has its lyrics again.
    play_song(&mut a);
    a.hear(Event::Started(song("z")));
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Lyrics(_))));
}

#[test]
fn each_podcast_has_its_speed_and_songs_keep_theirs() {
    let mut a = app();
    (a.practice.speed, a.practice.pitch) = (90, 1);
    let c = open(&mut a, 2);
    choose(&mut a, |r| matches!(r, Row::Set(SetRow::Talk)));
    (0..4).for_each(|_| a.key(Key::Right));
    assert_eq!((a.pods.book.speed(&c.key), a.practice.speed), (120, 90));
    play(&mut a, 0);
    assert_eq!((a.practice.speed, a.practice.pitch), (120, 0));
    assert!(a.cmds.contains(&Cmd::Pace(120, 0)));
    // Changed where it is for songs, it is the podcast's too.
    a.practice_change(SetRow::Speed, 1);
    assert_eq!(a.pods.book.speed(&c.key), 125);
    play_song(&mut a);
    a.cmds.clear();
    a.hear(Event::Started(song("z")));
    assert!(a.cmds.contains(&Cmd::Pace(90, 1)));
    a.practice_change(SetRow::Speed, 1);
    assert_eq!((a.practice.speed, a.pods.book.speed(&c.key)), (95, 125));
}

#[test]
fn the_keys_jump_further_in_an_episode() {
    let mut a = app();
    open(&mut a, 1);
    play(&mut a, 0);
    a.at = 100.0;
    a.key(Key::Char('.'));
    assert_eq!(a.at, 130.0);
    a.key(Key::Char(','));
    assert_eq!(a.at, 115.0);
    play_song(&mut a);
    a.hear(Event::Started(song("z")));
    a.at = 100.0;
    a.key(Key::Char('.'));
    assert_eq!(a.at, 110.0);
}

#[test]
fn x_marks_an_episode_by_hand() {
    let mut a = app();
    let c = open(&mut a, 2);
    let t = c.track(&c.feed.episodes[1]);
    choose(&mut a, |r| matches!(r, Row::Song(_, From::Episode(1))));
    a.key(Key::Char('x'));
    assert!(a.pod_done(&t) && text(&a).contains("Finished"));
    a.key(Key::Char('x'));
    assert!(!a.pod_done(&t) && !text(&a).contains("Finished") && a.pods.book.begun().count() == 0);
}

#[test]
fn new_episodes_are_looked_for_now_and_then() {
    let mut a = app();
    let c = open(&mut a, 2);
    job(&mut a, PodJob::Follow);
    a.key(Key::Esc);
    a.cmds.clear();
    a.clock = c.at + STALE - 1;
    a.show_page(Page::Podcasts);
    assert!(orders(&mut a).is_empty(), "looked at a moment ago");
    a.clock = c.at + STALE;
    a.show_page(Page::Podcasts);
    assert!(matches!(&orders(&mut a)[..], [Order::Look(v, false)] if v.len() == 1));
    a.show_page(Page::Podcasts);
    assert!(orders(&mut a).is_empty(), "it is under way");
    // A failed one isn't asked again and again.
    a.hear(Event::Pod(News::Looked(c.key.clone(), None)));
    a.hear(Event::Pod(News::LookedAll));
    a.show_page(Page::Podcasts);
    assert!(orders(&mut a).is_empty());
    // By itself once a day.
    a.clock = c.at + DAILY;
    pass(&mut a, FIRST);
    assert!(orders(&mut a).iter().any(|o| matches!(o, Order::Look(_, true))));
    let mut more = c.feed.clone();
    more.episodes.insert(0, crate::podcast::Episode { id: "x".into(), date: 1_700_500_000, ..Default::default() });
    a.hear(Event::Pod(News::Looked(c.key.clone(), Some(Box::new(more)))));
    a.hear(Event::Pod(News::LookedAll));
    assert!(text(&a).contains("Tea   1 new"), "{}", text(&a));
}

#[test]
fn another_address_in_the_search_opens_as_a_podcast() {
    let mut a = app();
    a.show_page(Page::Home);
    a.paste("https://feeds.a.test/tea");
    assert!(text(&a).contains("Open it as a podcast"));
    a.cmds.clear();
    a.key(Key::Enter);
    assert!(matches!(&orders(&mut a)[..], [Order::Open(_, Which::Feed(u), 0)] if u == "https://feeds.a.test/tea"));
    assert!(a.pod_page());
    // One of another kind isn't searched for on YouTube either.
    a.show_page(Page::Home);
    a.paste("feed://feeds.a.test/tea?secret=1");
    (0..20).for_each(|_| pass(&mut a, 100.0));
    assert!(text(&a).contains("Open it as a podcast") && !a.cmds.iter().any(|c| matches!(c, Cmd::Search(..) | Cmd::Hint(..))));
}

#[test]
fn the_length_of_the_sound_counts_not_that_of_the_feed() {
    let mut a = app();
    let c = open(&mut a, 1);
    choose(&mut a, |r| matches!(r, Row::Song(..)));
    a.key(Key::Enter);
    a.hear(Event::Started(Track { secs: 2000, ..c.track(&c.feed.episodes[0]) }));
    assert_eq!(a.now().unwrap().secs, 2000);
}

#[test]
fn long_titles_and_many_episodes_fit() {
    let mut a = app();
    open(&mut a, 300);
    let t = std::time::Instant::now();
    a.key(Key::End);
    for w in [64, 90, 160] {
        a.resize(w, 30);
        a.fix(1);
        text(&a);
    }
    assert!(t.elapsed().as_secs() < 5);
    assert_eq!(day(0), "1 Jan 1970");
    assert_eq!((day(1_709_164_800), day(1_798_869_600)), ("29 Feb 2024".into(), "2 Jan 2027".into()));
    assert_eq!((long(1.0), long(3600.0), long(3901.0)), ("1 min".into(), "1 h 0 min".into(), "1 h 6 min".into()));
}

// ---- found in review ----

#[test]
fn a_window_that_only_stands_there_keeps_its_hands_off() {
    let mut a = app();
    let c = open(&mut a, 1);
    let t = c.track(&c.feed.episodes[0]);
    play(&mut a, 0);
    a.at = 100.0;
    a.key(Key::Char(' '));
    pass(&mut a, 30.0);
    assert_eq!(a.pods.book.place(&t).unwrap().at, 100.0);
    // Another window played on.
    let mut b = a.pods.book.clone();
    b.mark(&t, 500.0, false);
    a.hear(Event::Pod(News::Kept(Ok(b.clone()))));
    a.pod_last();
    assert_eq!(a.pods.book.place(&t).unwrap().at, 500.0, "closing it");
    play_song(&mut a);
    a.hear(Event::Started(song("z")));
    assert_eq!(a.pods.book.place(&t).unwrap().at, 500.0, "another song");
    // Opened again, it goes on where the other one stopped, whatever the session says.
    let mut a = app();
    a.pods.book = b;
    a.restore(crate::store::Session { now: Some(t.clone()), at: 100.0, ..Default::default() });
    assert_eq!(a.at, 500.0);
    a.pod_last();
    assert_eq!(a.pods.book.place(&t).unwrap().at, 500.0);
}

#[test]
fn an_end_that_nobody_can_know_keeps_the_place() {
    let mut a = app();
    open(&mut a, 1);
    let mut c = a_cast("tea", "Tea", 1);
    c.feed.episodes[0].secs = 0;
    let t = c.track(&c.feed.episodes[0]);
    a.hear(Event::Pod(News::Opened(a.pods.asked, Ok((Box::new(c), None)))));
    play(&mut a, 0);
    a.at = 400.0;
    a.hear(Event::Ended);
    let p = a.pods.book.place(&t).unwrap();
    assert_eq!((p.at, p.done), (400.0, false));
}

#[test]
fn a_break_in_the_middle_keeps_the_place() {
    let mut a = app();
    let c = open(&mut a, 1);
    let t = c.track(&c.feed.episodes[0]);
    play(&mut a, 0);
    a.at = 400.0;
    a.hear(Event::Failed(t.clone(), "The connection broke off.".into(), false));
    let p = a.pods.book.place(&t).unwrap();
    assert_eq!((p.at, p.done), (400.0, false));
}

#[test]
fn an_address_that_is_too_long_says_so() {
    let long = format!("https://a.test/{}", "x".repeat(500));
    let mut a = app();
    a.key(Key::Char('/'));
    a.paste(&long);
    assert!(a.msg.contains("400") && a.path.is_empty(), "{}", a.msg);
    let mut a = app();
    a.show_page(Page::Home);
    a.paste(&long);
    assert!(a.msg.contains("400") && a.text.is_empty(), "{}", a.msg);
    // Words may be as long as they like.
    a.paste(&"word ".repeat(200));
    assert!(!a.text.is_empty());
}

#[test]
fn a_song_does_not_fade_into_an_episode() {
    let mut a = app();
    open(&mut a, 1);
    play_song(&mut a);
    started(&mut a);
    a.at = 50.0;
    choose(&mut a, |r| matches!(r, Row::Song(_, From::Episode(0))));
    a.key(Key::Enter);
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))) && !a.cmds.iter().any(|c| matches!(c, Cmd::Fade(_))), "{:?}", a.cmds);
}

#[test]
fn keys_are_for_what_the_cursor_is_on_while_an_episode_plays() {
    let mut a = app();
    open(&mut a, 1);
    play(&mut a, 0);
    a.cmds.clear();
    assert!(a.pod_stays('d') && a.pod_stays('B'), "the episode itself");
    a.items.push(crate::save::Item { n: 1, track: song("a"), list: String::new(), state: crate::save::State::Failed("no".into()) });
    a.show_page(Page::Pc);
    choose(&mut a, |r| matches!(r, Row::Save(_)));
    assert!(!a.pod_stays('d'), "a download that failed is tried again");
    a.mode = Mode::Best;
    assert!(!a.pod_stays('B'), "the search for the best version too");
}

#[test]
fn all_pages_have_room_beside_an_open_side() {
    let mut a = app();
    for w in 84..100 {
        a.resize(w, 30);
        assert!(text(&a).lines().take(6).any(|l| l.contains(" Set")), "{w}");
        let s = draw(&a, false);
        let n = PAGES.iter().filter(|p| s.hits.iter().any(|h| matches!(h.act, Act::Page(q) if q == p.0))).count();
        assert_eq!(n, PAGES.len(), "{w}");
    }
}
