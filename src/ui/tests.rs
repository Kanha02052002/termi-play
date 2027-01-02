use super::app::*;
use super::draw::draw;
use super::paint::{Glyph, Painter, Screen, width};
use super::pic::{Pic, Pictures};
use super::vis::{self, BANDS};
use crate::explore;
use crate::lyrics::{Line, Lyrics};
use crate::queue::Repeat;
use crate::repair::{Copies, Copy, Found, Swap};
use crate::save::State;
use crate::skip::Part;
use crate::model::{List, Service, Track};
use crate::store::{Library, Session, Settings};
use std::sync::Arc;

const SIZES: [(usize, usize); 7] = [(64, 18), (84, 24), (100, 28), (120, 30), (160, 42), (209, 52), (70, 50)];

fn t(s: Service, i: usize) -> Track {
    let names = ["Nightcall", "केसरिया तेरा इश्क़ है पिया", "夜に駆ける", "A very long title that goes on and on, far past the end of any column in any window (Official Video, Remastered)", "Emoji 🎵👩‍👩‍👧 song", "\x1b[2J\x07 bad\u{202e}", "é"];
    Track { service: s, id: format!("{:?}{i}", s).into(), title: names[i % names.len()].into(), artist: ["Kavinsky", "अरिजीत सिंह", "YOASOBI"][i % 3].into(), secs: if i == 5 { 7300 } else { 60 + i as u32 * 37 }, cover: None }
}

fn app() -> App {
    let saved = (0..40).map(|i| t(if i % 3 == 0 { Service::Spotify } else { Service::YouTube }, i)).collect();
    let mut a = App::new(Settings::default(), Library { saved, playlists: vec![("PLx".into(), "Mix".into())], ..Library::default() }, 7);
    a.open_list(0);
    a
}

/// Open the list with this number, as its row on the Playlists page does.
fn open(a: &mut App, i: usize) {
    a.show_page(Page::Playlists);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Shelf(n) if *n == i)).unwrap();
    a.key(Key::Enter);
}

fn fresh() -> Vec<explore::Shelf> {
    (0..3).map(|s| explore::Shelf { name: format!("Shelf {s} 夜"), items: (0..8).map(|i| if s == 1 { explore::Item::List { id: format!("RDCLAK{i}"), name: format!("A list with quite a long name {i}"), by: "YouTube Music".into(), cover: None } } else { explore::Item::Song(t(Service::YouTube, 30 + i)) }).collect() }).collect()
}

fn pass(a: &mut App, ms: f64) {
    a.advance(ms, &[0.4; BANDS]);
}

/// Answer what the app asks for, as the real program would.
fn answer(a: &mut App) {
    for c in std::mem::take(&mut a.cmds) {
        match c {
            Cmd::Start(t, _) => a.hear(Event::Started(t)),
            Cmd::Prepare(t) => a.hear(Event::Prepared(t)),
            Cmd::Search(n, _) => {
                a.hear(Event::Found(n, Service::YouTube, Ok((50..60).map(|i| t(Service::YouTube, i)).collect())));
            }
            Cmd::Explore(None) => {
                a.hear(Event::Explore(None, Ok(fresh())));
                a.hear(Event::Moods((0..30).map(|i| crate::explore::Mood { name: format!("Mood {i}"), key: format!("k{i}") }).collect()));
            }
            Cmd::Together(n, o) => together::made_up(a, n, o),
            Cmd::Front(s, _) => a.hear(Event::Front(s, Ok(fresh()))),
            Cmd::Tube(n, what, more) => a.hear(Event::Tube(n, super::app::tube::made_up(&what, more.as_deref()))),
            Cmd::Explore(Some(k)) => a.hear(Event::Explore(Some(k), Ok(fresh()))),
            Cmd::Lyrics(t) => {
                let l = match t.secs % 4 {
                    0 => Lyrics::None,
                    1 => Lyrics::Plain((0..60).map(|i| format!("Words of line {i}, long enough to need more than one row in a narrow pane")).collect()),
                    _ => Lyrics::Timed((0..60).map(|i| Line { at: i as f32 * 2.0, text: if i % 7 == 0 { String::new() } else { format!("केसरिया तेरा line {i} 夜に駆ける") } }).collect()),
                };
                a.hear(Event::Lyrics(t, Ok(l)));
            }
            Cmd::Parts(t) => a.hear(Event::Parts(t, vec![Part { from: 1.0, to: 9.0 }])),
            Cmd::Similar(s) => a.hear(Event::Similar(s, Ok((90..95).map(|i| t(Service::YouTube, i)).collect()))),
            Cmd::Download(n, ..) => {
                a.hear(Event::Download(n, State::Running { done: 1 << 20, all: 3 << 20 }));
                match n % 3 {
                    0 => a.hear(Event::Download(n, State::Done("D:\\Music\\a.m4a".into()))),
                    1 => a.hear(Event::Download(n, State::Failed("No connection.".into()))),
                    _ => {}
                }
            }
            Cmd::Versions(v, list) => a.hear(Event::Versions((0..v.len()).map(|i| t(Service::YouTube, 70 + i)).collect(), list, 1)),
            Cmd::Repair(n, p, _) => a.hear(Event::Repaired(n, broken(&p))),
            Cmd::Best(s) => {
                let found = (40..44).map(|i| Copy { track: t(Service::YouTube, i), yours: false, why: "official audio, same length, AAC 128 kbps".into() }).chain([Copy { track: s.clone(), yours: true, why: "someone's upload, AAC 128 kbps".into() }]).collect();
                a.hear(Event::Best(s, Ok(Copies { all: found, note: None })));
            }
            Cmd::Scan => a.hear(Event::Music(vec![])),
            Cmd::Describe(l, songs) => {
                let known = a.tastes.clone();
                a.hear(Event::Described(Box::new(crate::mood::words::answer(&l, &songs, |t| known.of(t), |t| t.service == Service::Local, true, 1))));
            }
            Cmd::Load(id) => a.hear(Event::Loaded(id, Ok(List { from: String::new(), name: "Mix".into(), tracks: (60..80).map(|i| t(Service::YouTube, i)).collect() }))),
            _ => {}
        }
    }
}

/// Every YouTube song of a playlist is gone; each second one has a copy.
fn broken(p: &crate::playlist::Playlist) -> Found {
    let swaps: Vec<Swap> = p.tracks.iter().filter(|t| t.service == Service::YouTube).enumerate().map(|(i, s)| Swap { was: s.clone(), why: "it is private now", now: (i % 2 == 0).then(|| t(Service::YouTube, 80 + i)), sure: i % 4 == 0 || i % 2 == 0 && p.name == "Road trip", searched: true }).collect();
    Found { id: p.id, checked: swaps.len() + 2, unsure: 1, left: Vec::new(), end: None, swaps }
}

fn keys(a: &mut App, s: &str) {
    s.chars().for_each(|c| a.key(Key::Char(c)));
}

fn sound(s: &Screen) {
    for y in 0..s.h {
        let row = &s.cells[y * s.w..(y + 1) * s.w];
        let mut x = 0;
        while x < s.w {
            let n = match &row[x].glyph {
                Glyph::Ch(c) => {
                    assert!(!c.is_control());
                    1
                }
                Glyph::Joined(t) => {
                    assert!(!t.chars().any(char::is_control));
                    width(t).max(1)
                }
                Glyph::Pic(_, w, ..) => *w as usize,
                Glyph::Tail => panic!("loose tail at {x},{y}: {}", s.row(y)),
            };
            assert!((x + 1..x + n).all(|i| row[i].glyph == Glyph::Tail), "broken cell at {x},{y}: {}", s.row(y));
            x += n;
        }
    }
}

/// Where the things that must never move are.
fn fixed(s: &Screen) -> Vec<(usize, usize, usize)> {
    let of = |k: Act| s.hits.iter().filter(|h| h.act == k && h.y >= s.h / 2).map(|h| (h.x, h.y, h.w)).collect::<Vec<_>>();
    let y = of(Act::Key(Key::Char(' '))).first().map_or(0, |h| h.1);
    [Act::Key(Key::Char('p')), Act::Key(Key::Char(' ')), Act::Key(Key::Char('n')), Act::Seek, Act::Volume, Act::Key(Key::Char('s')), Act::Key(Key::Char('r')), Act::Key(Key::Char('m'))].into_iter().flat_map(of).filter(|h| h.1 == y || h.2 == s.w).collect()
}

#[test]
fn nothing_breaks_or_moves_over_many_actions() {
    // Every size on its own thread: one after the other they take most of a minute.
    std::thread::scope(|all| {
        for (pics, &(w, h)) in [true, false].into_iter().cycle().zip(SIZES.iter().chain(&SIZES)) {
            all.spawn(move || many_actions(pics, w, h));
        }
    });
}

fn many_actions(pics: bool, w: usize, h: usize) {
    const LETTERS: &[u8] = b"jkjkjkjkhl123aAxJKcungGPB/wtvVbzeEi?dDsr,.-=m pnqfSoOMTSLH[][]{}RNyXXXYCWU";
    let mut a = app();
    // Half of the runs show all of YouTube on its page.
    a.set.tube.all = pics;
    let id = a.own.create("Road trip 夜");
    (0..9).for_each(|i| assert!(a.own.add(id, &t(if i % 2 == 0 { Service::Spotify } else { Service::YouTube }, i))));
    assert!(a.own.add(id, &t(Service::Apple, 9)));
    a.show_own();
    a.apple.can = w % 2 == 0;
    a.hear(Event::Shelves(Service::Apple, Ok(vec![(ListId::Apple("apple:me/loved".into()), "Loved songs 夜".into())])));
    a.resize(w, h);
    a.key(Key::Enter);
    answer(&mut a);
    a.energy = std::array::from_fn(|i| (i % 27) as u8);
    let home = fixed(&draw(&a, pics));
    assert!(home.len() >= if pics { 6 } else { 4 }, "{w}x{h}: {home:?}");
    let mut n = 99u64 + w as u64;
    a.clock = 1_800_000_000;
    for step in 0..1200 {
        n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let r = (n >> 33) as usize;
        match r % 10 {
            0..6 => a.key(Key::Char(LETTERS[r / 10 % LETTERS.len()] as char)),
            6 => a.key([Key::Enter, Key::Esc, Key::Tab, Key::PageDown, Key::PageUp, Key::Left, Key::Right, Key::Backspace][r / 10 % 8]),
            7 => a.wheel(r / 10 % w, r / 7 % h, r % 3 > 0),
            _ => {
                let s = draw(&a, pics);
                if !s.hits.is_empty() {
                    let h = &s.hits[r / 10 % s.hits.len()];
                    let (act, along) = (h.act, (r % 97) as f32 / 97.0);
                    // A song row may also be taken, and dropped somewhere.
                    if let (Act::Pick(p, i) | Act::Start(p, i) | Act::Button(p, i), true) = (act, r % 2 == 0) {
                        a.grab(p, i, h.x, h.y);
                        let to = &s.hits[r / 13 % s.hits.len()];
                        let on = if let Act::Pick(p, i) | Act::Start(p, i) | Act::Button(p, i) = to.act { Some((p, i)) } else { None };
                        a.carry_to(to.x, to.y, on);
                        sound(&draw(&a, pics));
                        a.let_go();
                    } else {
                        a.click(act, along);
                    }
                }
            }
        }
        a.quit = false;
        if step % 3 > 0 {
            answer(&mut a);
        }
        // Now and then minutes go by, so that rounds of work and breaks end.
        a.clock += if step % 40 == 0 { 290 } else { 1 };
        pass(&mut a, 30.0);
        a.together_step(std::time::Instant::now(), None);
        let s = draw(&a, pics);
        sound(&s);
        // The Terminal theme has words in place of pictures.
        if super::theme::THEMES[a.theme].own == !pics || !pics {
            assert_eq!(fixed(&s), home, "{w}x{h} step {step}");
        }
        for p in 0..2 {
            assert!(a.rows(p).is_empty() || a.sel[p] < a.rows(p).len(), "pane {p} {:?} sel {} of {} step {step} r {r} {w}x{h} {:?} {}", a.mode, a.sel[p], a.rows(p).len(), LETTERS[r / 10 % LETTERS.len()] as char, r % 10);
        }
    }
}

/// Choose the row that does this, and press enter, as somebody who looks first.
fn press(a: &mut App, j: Job) {
    pass(a, 600.0);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(k, ..) if *k == j)).unwrap_or_else(|| panic!("no row for {j:?}"));
    a.key(Key::Enter);
}

fn says(a: &App, t: &str) -> bool {
    // Long notes stand in several rows.
    a.rows(1).iter().filter_map(|r| if let Row::Note(n) | Row::Warn(n) = r { Some(n.as_str()) } else { None }).collect::<Vec<_>>().join(" ").contains(t)
}

fn mended() -> (App, u64) {
    let mut a = app();
    let id = a.own.create("Road trip");
    (0..6).for_each(|i| assert!(a.own.add(id, &t(if i < 2 { Service::Spotify } else { Service::YouTube }, i))));
    a.show_own();
    open(&mut a, 1);
    a.cmds.clear();
    (a, id)
}

#[test]
fn a_playlist_is_repaired_after_a_yes_and_undone() {
    let (mut a, id) = mended();
    let was = a.own.get(id).unwrap().tracks.clone();
    a.key(Key::Char('O'));
    press(&mut a, Job::Repair);
    assert!(a.work.is_some() && matches!(&a.cmds[..], [Cmd::Repair(_, p, None)] if p.id == id));
    press(&mut a, Job::Repair);
    assert_eq!(a.cmds.len(), 1, "only one look at a time");
    answer(&mut a);
    assert!(a.mode == Mode::Broken && a.work.is_none());
    assert!(says(&a, "4 of 6 YouTube songs no longer play. Nothing is changed without a yes.") && says(&a, "1 song couldn't be checked"));
    assert!(!matches!(a.rows(1)[a.sel[1]], Row::Do(Job::SwapAll, ..)), "an enter too many must not be a yes");
    assert_eq!(a.own.get(id).unwrap().tracks, was);
    // Closing changes nothing, and it can be opened again.
    a.key(Key::Esc);
    press(&mut a, Job::ShowBroken);
    // One is left out.
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
    a.key(Key::Char('x'));
    press(&mut a, Job::SwapAll);
    let now = a.own.get(id).unwrap().tracks.clone();
    let changed: Vec<usize> = (0..6).filter(|i| now[*i] != was[*i]).collect();
    assert_eq!((changed, now.len()), (vec![4], 6));
    assert!(a.cmds.contains(&Cmd::SaveLists) && a.msg.contains("u to undo"), "{}", a.msg);
    while a.mode != Mode::List {
        a.key(Key::Esc);
    }
    a.key(Key::Char('u'));
    let back = a.own.get(id).unwrap().tracks.clone();
    assert!(back == was && back[4].title == was[4].title);
}

/// A playlist whose first two YouTube songs are gone, as a check would tell it.
fn two_gone(a: &App, id: u64, sure: [bool; 2]) -> Found {
    let p = a.own.get(id).unwrap();
    let swaps = (0..2).map(|i| Swap { was: p.tracks[2 + i].clone(), why: "it is private now", now: Some(t(Service::YouTube, 80 + i)), sure: sure[i], searched: true }).collect();
    Found { id, swaps, checked: 4, unsure: 0, left: Vec::new(), end: None }
}

/// Start a check by hand and give its number.
fn check(a: &mut App) -> u64 {
    if a.mode != Mode::Manage {
        a.key(Key::Char('O'));
    }
    press(a, Job::Repair);
    a.cmds.iter().rev().find_map(|c| if let Cmd::Repair(n, ..) = c { Some(*n) } else { None }).expect("no check")
}

fn row_is(a: &App, j: Job) -> bool {
    matches!(a.rows(1)[a.sel[1]], Row::Do(k, ..) if k == j)
}

#[test]
fn leaving_the_last_song_out_never_selects_the_yes() {
    let (mut a, id) = mended();
    let n = check(&mut a);
    a.hear(Event::Repaired(n, two_gone(&a, id, [true; 2])));
    let was = a.own.get(id).unwrap().tracks.clone();
    // From the bottom up: what is left is above.
    a.sel[1] = a.rows(1).iter().rposition(|r| matches!(r, Row::Song(..))).unwrap();
    a.key(Key::Char('x'));
    assert!(matches!(a.rows(1)[a.sel[1]], Row::Song(..)));
    pass(&mut a, 600.0);
    a.key(Key::Char('x'));
    assert!(row_is(&a, Job::KeepAll));
    pass(&mut a, 600.0);
    a.key(Key::Enter);
    assert!(a.own.get(id).unwrap().tracks == was && a.mode == Mode::Manage);
}

#[test]
fn the_second_of_two_enters_hits_nothing() {
    let (mut a, id) = mended();
    a.key(Key::Char('O'));
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Repair, ..))).unwrap();
    a.key(Key::Enter);
    pass(&mut a, 100.0);
    a.key(Key::Enter);
    // The rows of the work came above, and the selection went along.
    assert!(row_is(&a, Job::Repair) && a.cmds.len() == 1 && a.typing == Typing::No && a.work.is_some());
    let Some(Cmd::Repair(n, ..)) = a.cmds.pop() else { panic!() };
    // The view opens under an enter that was meant for the page before, even with the yes selected.
    a.hear(Event::Repaired(n, two_gone(&a, id, [true; 2])));
    let was = a.own.get(id).unwrap().tracks.clone();
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::SwapAll, ..))).unwrap();
    a.key(Key::Enter);
    assert!(a.own.get(id).unwrap().tracks == was && a.mode == Mode::Broken);
    pass(&mut a, 600.0);
    a.key(Key::Enter);
    let now = a.own.get(id).unwrap().tracks.clone();
    assert!(now != was && a.mode == Mode::Manage && row_is(&a, Job::Repair));
    a.cmds.clear();
    a.key(Key::Enter);
    assert!(a.cmds.is_empty() && a.own.get(id).unwrap().tracks == now, "the second enter of the yes");
}

/// Click where this row is, and once more on the same spot.
fn click_twice(a: &mut App, j: Job) {
    let i = a.rows(1).iter().position(|r| matches!(r, Row::Do(k, ..) if *k == j)).unwrap();
    a.sel[1] = i;
    a.fix(1);
    // The list glides to its place.
    (0..60).for_each(|_| pass(a, 30.0));
    let s = draw(a, false);
    let (x, y) = s.hits.iter().find(|h| matches!(h.act, Act::Pick(1, n) | Act::Start(1, n) if n == i)).map(|h| (h.x + 8, h.y)).expect("the row isn't on screen");
    for _ in 0..2 {
        let s = draw(a, false);
        if let Some((act, dx, w)) = s.act_at(x, y) {
            a.click(act, dx as f32 / w.max(1) as f32);
        }
        pass(a, 120.0);
    }
}

#[test]
fn the_second_of_two_clicks_hits_nothing() {
    let (mut a, id) = mended();
    a.resize(80, 24);
    a.key(Key::Char('O'));
    click_twice(&mut a, Job::Repair);
    assert!(a.cmds.len() == 1 && a.mode == Mode::Manage && a.typing == Typing::No && a.own.get(id).is_some(), "{:?}", a.cmds);
    let Some(Cmd::Repair(n, ..)) = a.cmds.pop() else { panic!() };
    a.hear(Event::Repaired(n, two_gone(&a, id, [true; 2])));
    pass(&mut a, 600.0);
    a.cmds.clear();
    click_twice(&mut a, Job::SwapAll);
    assert!(a.cmds == [Cmd::SaveLists] && a.mode == Mode::Manage && a.own.get(id).is_some(), "{:?} {:?}", a.cmds, a.mode);
    a.key(Key::Esc);
    pass(&mut a, 600.0);
    a.cmds.clear();
    a.sel[1] = 2;
    a.key(Key::Char('B'));
    answer(&mut a);
    pass(&mut a, 600.0);
    a.cmds.clear();
    click_twice(&mut a, Job::UseCopy(0));
    assert!(a.cmds == [Cmd::SaveLists] && a.mode == Mode::List, "{:?}", a.cmds);
}

#[test]
fn a_copy_of_unknown_length_is_only_replaced_by_itself() {
    let (mut a, id) = mended();
    let was = a.own.get(id).unwrap().tracks.clone();
    let n = check(&mut a);
    a.hear(Event::Repaired(n, two_gone(&a, id, [true, false])));
    assert!(a.rows(1).iter().any(|r| matches!(r, Row::Head(h, _) if h == "LENGTH NOT KNOWN, LISTEN FIRST")));
    press(&mut a, Job::SwapAll);
    let now = a.own.get(id).unwrap().tracks.clone();
    assert!(now[2] == t(Service::YouTube, 80) && now[3] == was[3]);
    press(&mut a, Job::ShowBroken);
    press(&mut a, Job::SwapOne(0));
    assert!(a.own.get(id).unwrap().tracks[3] == t(Service::YouTube, 81) && a.mode == Mode::Manage);
    a.key(Key::Char('u'));
    a.key(Key::Char('u'));
    assert_eq!(a.own.get(id).unwrap().tracks, was);
}

#[test]
fn undo_after_a_song_was_put_back_by_hand_is_told_right() {
    let (mut a, id) = mended();
    a.sel[1] = 0;
    a.key(Key::Char('x'));
    let first = a.own.get(id).unwrap().tracks.clone();
    a.sel[1] = 2;
    a.key(Key::Char('B'));
    answer(&mut a);
    press(&mut a, Job::UseCopy(0));
    a.own.add(id, &first[2]);
    let now = a.own.get(id).unwrap().tracks.clone();
    a.key(Key::Char('u'));
    assert!(a.msg.contains("in the list again already") && a.own.get(id).unwrap().tracks == now, "{}", a.msg);
    a.key(Key::Char('u'));
    assert!(a.msg.contains("The song is back in the playlist") && a.own.get(id).unwrap().tracks.len() == now.len() + 1, "{}", a.msg);
}

#[test]
fn a_refused_check_goes_on_later() {
    let (mut a, id) = mended();
    let n = check(&mut a);
    let mut f = two_gone(&a, id, [true; 2]);
    f.swaps.truncate(1);
    (f.end, f.left) = (Some("YouTube doesn't want to answer."), vec![t(Service::YouTube, 5)]);
    a.hear(Event::Repaired(n, f.clone()));
    assert!(a.bad && a.msg.contains("doesn't want to answer") && a.mode == Mode::Broken && a.work.is_none());
    // What was found can be used at once, and the rest is still there to go on with.
    press(&mut a, Job::SwapAll);
    a.cmds.clear();
    press(&mut a, Job::GoOn);
    assert!(matches!(&a.cmds[..], [Cmd::Repair(m, _, Some(b))] if *m != n && b.left == f.left && b.swaps.is_empty()), "{:?}", a.cmds);
}

#[test]
fn the_yes_counts_only_what_it_replaces() {
    let (mut a, id) = mended();
    let n = check(&mut a);
    a.hear(Event::Repaired(n, two_gone(&a, id, [true; 2])));
    let yes = |a: &App| a.rows(1).iter().find_map(|r| if let Row::Do(Job::SwapAll, t, _) = r { Some(t.clone()) } else { None });
    assert_eq!(yes(&a).as_deref(), Some("Yes, replace these 2 songs"));
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
    a.key(Key::Char('x'));
    assert_eq!(yes(&a).as_deref(), Some("Yes, replace this song"));
    a.key(Key::Char('x'));
    assert_eq!(yes(&a), None);
}

#[test]
fn choices_made_while_the_check_goes_on_stay() {
    let (mut a, id) = mended();
    (6..8).for_each(|i| assert!(a.own.add(id, &t(Service::YouTube, i))));
    a.show_own();
    let n = check(&mut a);
    let mut f = two_gone(&a, id, [true, false]);
    (f.end, f.left) = (Some("Refused."), vec![t(Service::YouTube, 6)]);
    a.hear(Event::Repaired(n, f.clone()));
    a.key(Key::Esc);
    press(&mut a, Job::GoOn);
    let Some(Cmd::Repair(n, _, Some(mut f))) = a.cmds.pop() else { panic!("no check") };
    // Meanwhile one is replaced by itself and the other is left out.
    press(&mut a, Job::ShowBroken);
    press(&mut a, Job::SwapOne(1));
    let now = a.own.get(id).unwrap().tracks.clone();
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
    a.key(Key::Char('x'));
    // The answer knows nothing of that.
    (f.end, f.left) = (None, Vec::new());
    f.swaps.push(Swap { was: t(Service::YouTube, 6), why: "it is private now", now: Some(t(Service::YouTube, 86)), sure: true, searched: true });
    a.hear(Event::Repaired(n, f));
    let songs: Vec<Track> = a.rows(1).iter().filter_map(|r| if let Row::Song(t, _) = r { Some((*t).clone()) } else { None }).collect();
    assert_eq!(songs, [t(Service::YouTube, 86)]);
    press(&mut a, Job::SwapAll);
    let then = a.own.get(id).unwrap().tracks.clone();
    assert!(then[..6] == now[..6] && then[6] == t(Service::YouTube, 86));
}

#[test]
fn songs_added_since_are_not_promised_to_play() {
    let (mut a, id) = mended();
    let n = check(&mut a);
    a.own.add(id, &t(Service::YouTube, 30));
    a.hear(Event::Repaired(n, Found { swaps: Vec::new(), ..two_gone(&a, id, [true; 2]) }));
    assert!(a.msg.contains("song that was checked"), "{}", a.msg);
}

#[test]
fn the_pause_is_only_where_rows_moved_and_keeps_the_message() {
    let (mut a, id) = mended();
    let n = check(&mut a);
    a.open_list(0);
    a.sel[1] = 1;
    pass(&mut a, 600.0);
    a.cmds.clear();
    a.hear(Event::Repaired(n, two_gone(&a, id, [true; 2])));
    a.key(Key::Enter);
    assert!(matches!(&a.cmds[..], [Cmd::Start(..)]), "on another page enter works at once: {:?}", a.cmds);
    // Two enters for a yes: the second leaves the message alone.
    open(&mut a, 1);
    a.key(Key::Char('O'));
    press(&mut a, Job::ShowBroken);
    press(&mut a, Job::SwapAll);
    a.key(Key::Enter);
    assert!(a.msg.contains("Press u to undo"), "{}", a.msg);
    a.click(Act::Pick(1, a.sel[1]), 0.0);
    assert!(a.msg.contains("Press u to undo"), "{}", a.msg);
}

#[test]
fn an_answer_after_a_stop_changes_nothing() {
    let (mut a, id) = mended();
    let old = check(&mut a);
    press(&mut a, Job::StopWork);
    a.hear(Event::Work(Some("Checking songs: 3 of 4, 1 left".into())));
    assert!(a.work.is_none(), "late progress");
    let found = two_gone(&a, id, [true; 2]);
    let stopped = Found { left: vec![t(Service::YouTube, 5)], end: Some("You stopped it."), ..found.clone() };
    a.hear(Event::Repaired(old, stopped));
    // No view opens, but what was found is there to go on with.
    let has = |a: &App, j: Job| a.rows(1).iter().any(|r| matches!(r, Row::Do(k, ..) if *k == j));
    assert!(a.mode == Mode::Manage && has(&a, Job::ShowBroken) && has(&a, Job::GoOn) && a.msg == "You stopped it.", "{}", a.msg);
    let new = check(&mut a);
    a.hear(Event::Repaired(old, found.clone()));
    assert!(a.work.is_some() && a.mode == Mode::Manage, "a newer check runs");
    a.hear(Event::Repaired(new, found));
    assert!(a.work.is_none() && a.mode == Mode::Broken);
}

#[test]
fn a_repair_that_ends_elsewhere_only_says_so() {
    let (mut a, _) = mended();
    a.key(Key::Char('O'));
    press(&mut a, Job::Repair);
    a.key(Key::Char('/'));
    answer(&mut a);
    assert!(a.mode == Mode::Search && a.msg.contains("press O to see more"), "{}", a.msg);
    // The playlist may be deleted before the answer comes.
    let (mut a, id) = mended();
    a.key(Key::Char('O'));
    press(&mut a, Job::Repair);
    a.own.remove(id);
    answer(&mut a);
    assert!(a.mode != Mode::Broken && a.work.is_none());
}

#[test]
fn the_best_version_plays_or_takes_the_songs_place() {
    let (mut a, id) = mended();
    a.sel[1] = 3;
    let was = a.own.get(id).unwrap().tracks.clone();
    a.key(Key::Char('B'));
    assert!(a.mode == Mode::Best && says(&a, "Looking for other copies") && a.cmds == [Cmd::Best(was[3].clone())]);
    // Asked twice, looked for once.
    a.key(Key::Esc);
    a.key(Key::Char('B'));
    assert_eq!(a.cmds.len(), 1);
    answer(&mut a);
    a.key(Key::Enter);
    assert!(a.cmds.is_empty(), "the rows have only just come");
    pass(&mut a, 600.0);
    a.cmds.clear();
    a.key(Key::Enter);
    assert!(matches!(&a.cmds[..], [Cmd::Start(s, _)] if *s == t(Service::YouTube, 40)), "enter plays the best one");
    press(&mut a, Job::UseCopy(1));
    let now = a.own.get(id).unwrap().tracks.clone();
    assert!(now[3] == t(Service::YouTube, 41) && now.len() == 6 && a.mode == Mode::List);
    a.key(Key::Char('u'));
    assert_eq!(a.own.get(id).unwrap().tracks, was);
    // In Saved songs too.
    a.open_list(0);
    let was = a.library.saved.clone();
    a.key(Key::Char('B'));
    answer(&mut a);
    press(&mut a, Job::UseCopy(0));
    assert!(a.library.saved[0] == t(Service::YouTube, 40) && a.list.tracks[0] == a.library.saved[0] && a.cmds.contains(&Cmd::Save));
    a.key(Key::Char('u'));
    assert_eq!(a.library.saved, was);
}

#[test]
fn a_search_result_has_no_place_to_take_and_a_failure_can_be_tried_again() {
    let mut a = app();
    a.key(Key::Char('/'));
    a.paste("some words that are in no list");
    pass(&mut a, 400.0);
    answer(&mut a);
    a.key(Key::Tab);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
    a.key(Key::Char('B'));
    let Some(Cmd::Best(s)) = a.cmds.pop() else { panic!("not asked") };
    a.hear(Event::Best(t(Service::YouTube, 3), Ok(Copies { all: Vec::new(), note: None })));
    assert!(says(&a, "Looking for"), "an answer about another song is ignored");
    a.hear(Event::Best(s.clone(), Err("No connection.".into())));
    assert!(says(&a, "No connection."));
    press(&mut a, Job::Press('B'));
    assert_eq!(a.cmds.pop(), Some(Cmd::Best(s)));
    answer(&mut a);
    a.hear(Event::Best(t(Service::YouTube, 50), Ok(Copies { all: Vec::new(), note: None })));
    assert!(!a.rows(1).iter().any(|r| matches!(r, Row::Do(Job::UseCopy(_), ..))));
}

/// A terminal just good enough to replay what the painter sends.
fn replay(grid: &mut [String], w: usize, bytes: &str) {
    let (mut x, mut y) = (0usize, 0usize);
    let mut rest = bytes;
    while let Some(c) = rest.chars().next() {
        if let Some(r) = rest.strip_prefix("\x1bP") {
            rest = r.split_once("\x1b\\").unwrap().1;
            continue;
        }
        if let Some(r) = rest.strip_prefix("\x1b[") {
            let end = r.find(|c: char| c.is_ascii_alphabetic()).unwrap();
            let n: Vec<usize> = r[..end].split(';').filter_map(|v| v.parse().ok()).collect();
            match &r[end..end + 1] {
                "H" => (y, x) = (n[0] - 1, n[1] - 1),
                "G" => x = n[0] - 1,
                _ => {}
            }
            rest = &r[end + 1..];
            continue;
        }
        use unicode_segmentation::UnicodeSegmentation;
        let g = rest.graphemes(true).next().unwrap();
        let n = width(g).max(1);
        grid[y * w + x] = g.into();
        (1..n).for_each(|i| grid[y * w + x + i] = String::new());
        x += n;
        rest = &rest[g.len()..];
        let _ = c;
    }
}

#[test]
fn the_painter_sends_exactly_the_screen() {
    for (w, h) in [(84, 24), (160, 42)] {
        let mut a = app();
        a.resize(w, h);
        let (mut p, mut pics) = (Painter::default(), Pictures::new((10, 20)));
        let mut grid = vec![String::new(); w * h];
        for k in [None, Some(Key::Enter), Some(Key::Down), Some(Key::Char('d')), Some(Key::PageDown), Some(Key::Char('E')), Some(Key::Esc), Some(Key::Char('z')), Some(Key::Char('z')), Some(Key::Char('?'))] {
            k.into_iter().for_each(|k| a.key(k));
            answer(&mut a);
            for ms in [0.0, 120.0, 900.0] {
                pass(&mut a, ms);
                let s = draw(&a, true);
                replay(&mut grid, w, p.paint(&s, &mut pics));
                for (i, c) in s.cells.iter().enumerate() {
                    let want = match &c.glyph {
                        Glyph::Ch(c) => c.to_string(),
                        Glyph::Joined(t) => t.to_string(),
                        Glyph::Tail if grid[i] == " " => " ".into(), // under a picture
                        Glyph::Tail => String::new(),
                        Glyph::Pic(..) => " ".into(),
                    };
                    assert_eq!(grid[i], want, "{k:?} cell {},{}", i % w, i / w);
                }
            }
        }
        let s = draw(&a, true);
        assert_eq!(p.paint(&s, &mut pics), "", "an unchanged screen sends nothing");
    }
}

#[test]
fn the_newest_choice_wins() {
    let mut a = app();
    a.key(Key::Enter);
    let first = a.pending.as_ref().unwrap().track.clone();
    a.key(Key::Down);
    a.key(Key::Enter);
    let second = a.pending.as_ref().unwrap().track.clone();
    assert_ne!(first, second);
    a.hear(Event::Started(first));
    assert!(a.now().is_none());
    a.hear(Event::Started(second.clone()));
    assert_eq!(a.now(), Some(&second));
}

#[test]
fn the_song_goes_on_while_the_next_one_gets_ready() {
    let mut a = app();
    a.key(Key::Enter);
    answer(&mut a);
    let first = a.now().cloned().unwrap();
    a.key(Key::Char('n'));
    assert_eq!(a.now(), Some(&first));
    assert!(a.sounding());
    a.key(Key::Esc);
    assert!(a.pending.is_none() && a.cmds.contains(&Cmd::Cancel));
    assert!(a.msg.contains("keeps playing"), "{}", a.msg);
}

#[test]
fn broken_songs_are_skipped_but_not_for_ever() {
    let mut a = app();
    a.key(Key::Enter);
    answer(&mut a);
    a.hear(Event::Ended);
    let mut tries = 0;
    while let Some(t) = a.pending.as_ref().map(|p| p.track.clone()) {
        tries += 1;
        assert!(tries < 10);
        a.hear(Event::Failed(t, "YouTube no longer has this song.".into(), true));
    }
    assert_eq!(tries, 4);
    assert!(a.bad && a.paused);
}

#[test]
fn a_lost_connection_keeps_the_place() {
    let mut a = app();
    a.key(Key::Enter);
    answer(&mut a);
    a.at = 42.0;
    let t = a.now().cloned().unwrap();
    a.hear(Event::Failed(t.clone(), "No connection.".into(), false));
    assert!(a.bad && !a.sounding());
    a.key(Key::Char(' '));
    assert!(a.cmds.contains(&Cmd::Start(t, 42.0)));
}

#[test]
fn search_types_asks_once_and_plays_the_first_result() {
    let mut a = app();
    keys(&mut a, "/zzz q");
    assert_eq!(a.text, "zzz q");
    pass(&mut a, 100.0);
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Search(..))));
    a.key(Key::Enter);
    pass(&mut a, 400.0);
    let asked: Vec<_> = a.cmds.iter().filter(|c| matches!(c, Cmd::Search(..))).cloned().collect();
    assert_eq!(asked.len(), 1);
    answer(&mut a);
    assert!(a.pending.as_ref().is_some_and(|p| *p.track.id == *"YouTube50"), "{:?}", a.msg);
}

#[test]
fn late_answers_to_an_old_search_are_dropped() {
    let mut a = app();
    keys(&mut a, "/aaa");
    pass(&mut a, 400.0);
    let Some(Cmd::Search(old, _)) = a.cmds.pop() else { panic!() };
    keys(&mut a, "b");
    a.hear(Event::Found(old, Service::YouTube, Ok(vec![t(Service::YouTube, 1)])));
    assert!(a.found[1].songs.is_none());
}

#[test]
fn pasted_text_never_runs_commands() {
    let mut a = app();
    a.paste("quit now");
    assert!(!a.quit && a.text == "quit now" && a.mode == Mode::Search, "it becomes a search instead");
    a.paste("https://music.youtube.com/playlist?list=PLabcdef\n");
    a.key(Key::Enter);
    assert!(a.cmds.contains(&Cmd::Load(ListId::YouTube("PLabcdef".into()))));
    answer(&mut a);
    assert_eq!(a.library.playlists.len(), 2);
    assert_eq!(a.mode, Mode::List);
}

/// Everything asked for since the last call, after this much time.
fn asked(a: &mut App, ms: f64) -> Vec<Cmd> {
    pass(a, ms);
    std::mem::take(&mut a.cmds)
}

#[test]
fn links_open_from_anywhere() {
    for (link, song, list) in [
        ("https://www.youtube.com/watch?v=NJAv_7lHUIU", true, None),
        ("youtu.be/NJAv_7lHUIU?si=x", true, None),
        ("https://www.youtube.com/watch?v=NJAv_7lHUIU&list=RDNJAv_7lHUIU&start_radio=1", true, Some(ListId::YouTube("RDNJAv_7lHUIU".into()))),
        ("https://open.spotify.com/intl-de/track/2RsAajgo0g7bMCHxwH3Sk0?si=1", true, None),
        ("https://open.spotify.com/album/2UJcKiJxNryhL050F5Z1Fk?si=1", false, Some(ListId::Spotify("spotify:album:2UJcKiJxNryhL050F5Z1Fk".into()))),
        ("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M", false, Some(ListId::Spotify("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M".into()))),
    ] {
        let mut a = app();
        a.accounts[0] = Account::In("me".into());
        a.paste(link);
        assert!(a.is_link() && a.mode == Mode::Search, "{link}");
        let c = asked(&mut a, 20.0);
        assert_eq!(c.iter().any(|c| matches!(c, Cmd::Search(_, t) if t == link)), song, "asked at once: {link}");
        assert!(!c.iter().any(|c| matches!(c, Cmd::Hint(..))));
        if song {
            a.key(Key::Enter); // before the answer
            assert!(a.pending.is_none());
            let s = if link.contains("spotify") { Service::Spotify } else { Service::YouTube };
            let seq = c.iter().find_map(|c| if let Cmd::Search(n, _) = c { Some(*n) } else { None }).unwrap();
            a.hear(Event::Found(seq, s, Ok(vec![t(s, 5)])));
            assert!(a.pending.is_some(), "plays when it arrives: {link}");
        } else {
            a.key(Key::Enter);
            assert!(a.cmds.contains(&Cmd::Load(list.unwrap())), "{link}");
        }
    }
    let mut a = app();
    a.paste("https://example.com/x");
    assert!(asked(&mut a, 900.0).iter().all(|c| !matches!(c, Cmd::Search(..))));
}

#[test]
fn quick_answers_come_first_and_stay_in_place() {
    let mut a = app();
    keys(&mut a, "/zz");
    let seq = asked(&mut a, 100.0).into_iter().find_map(|c| if let Cmd::Hint(n, _) = c { Some(n) } else { None }).expect("asked soon after typing");
    let quick = |i: usize| Track { secs: 0, ..t(Service::YouTube, i) };
    a.hear(Event::Hint(seq, vec![quick(4), quick(2)]));
    assert!(asked(&mut a, 210.0).iter().any(|c| matches!(c, Cmd::Search(..))));
    assert!(a.cmds.is_empty());
    a.hear(Event::Found(seq, Service::YouTube, Ok((1..5).map(|i| t(Service::YouTube, i)).collect())));
    let Some(Ok(v)) = &a.found[1].songs else { panic!() };
    assert_eq!(v.iter().map(|t| &*t.id).collect::<Vec<_>>(), ["YouTube4", "YouTube2", "YouTube1", "YouTube3"]);
    assert!(v.iter().all(|t| t.secs > 0), "lengths are filled in");
    // A quick answer that comes late changes nothing.
    a.hear(Event::Hint(seq, vec![quick(9)]));
    assert_eq!(a.found[1].songs.as_ref().unwrap().as_ref().unwrap().len(), 4);
}

#[test]
fn the_song_under_the_cursor_gets_ready() {
    let mut a = app();
    keys(&mut a, "/zz");
    let seq = asked(&mut a, 100.0).into_iter().find_map(|c| if let Cmd::Hint(n, _) = c { Some(n) } else { None }).unwrap();
    a.hear(Event::Hint(seq, (50..55).map(|i| t(Service::YouTube, i)).collect()));
    let ready = |c: Vec<Cmd>| c.into_iter().filter_map(|c| if let Cmd::Prepare(t) = c { Some(t.id.to_string()) } else { None }).collect::<Vec<_>>();
    assert!(ready(asked(&mut a, 20.0)).is_empty());
    assert_eq!(ready(asked(&mut a, 220.0)), ["YouTube50"]);
    // Only where the cursor stops, not on the way.
    for _ in 0..3 {
        a.key(Key::Down);
        assert!(ready(asked(&mut a, 80.0)).is_empty());
    }
    assert_eq!(ready(asked(&mut a, 220.0)), ["YouTube53"]);
    assert!(ready(asked(&mut a, 900.0)).is_empty(), "once is enough");
}

#[test]
fn equalizer_lines_change_undo_and_click() {
    let mut a = app();
    a.key(Key::Char('E'));
    (0..2).for_each(|_| a.key(Key::Down));
    (0..3).for_each(|_| a.key(Key::Right));
    assert_eq!((a.set.equalizer.gain[0], a.set.equalizer.on), (3.0, true));
    assert_eq!(a.set.equalizer.preset, "My settings");
    let band = a.rows(1).iter().position(|r| matches!(r, Row::Eq(EqRow::Band(4)))).unwrap();
    a.click(Act::Slide(band), 0.5);
    assert_eq!(a.set.equalizer.gain[4], 0.0);
    a.click(Act::Slide(band), 1.0);
    assert_eq!(a.set.equalizer.gain[4], 12.0);
    let before = a.set.equalizer.clone();
    a.key(Key::End);
    a.key(Key::Enter);
    assert_eq!(a.set.equalizer.gain, [0.0; 10]);
    a.key(Key::Char('u'));
    assert_eq!(a.set.equalizer, before);
}

#[test]
fn the_queue_cursor_stays_on_its_song() {
    let mut a = app();
    a.key(Key::Enter);
    answer(&mut a);
    a.key(Key::Char('a'));
    a.key(Key::Down);
    a.key(Key::Char('a'));
    a.key(Key::Char('1'));
    a.key(Key::Home);
    a.key(Key::Down);
    let id = |a: &App| match &a.rows(0)[a.sel[0]] {
        Row::Song(t, From::Added(_)) => t.id.clone(),
        _ => panic!("not on an added song"),
    };
    let was = id(&a);
    a.key(Key::Char('K'));
    assert_eq!(id(&a), was);
    a.hear(Event::Ended);
    answer(&mut a);
}

#[test]
fn the_restored_session_waits_for_you() {
    let mut a = app();
    a.key(Key::Enter);
    answer(&mut a);
    a.at = 30.0;
    let s = a.session();
    let s = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut b = app();
    b.restore(s);
    assert_eq!(b.now(), a.now());
    assert!(!b.sounding() && b.at == 30.0);
    b.key(Key::Char(' '));
    assert!(b.cmds.iter().any(|c| matches!(c, Cmd::Start(_, at) if *at == 30.0)));
}

#[test]
fn quiet_screens_do_not_redraw() {
    let mut a = app();
    (0..200).for_each(|_| pass(&mut a, 50.0));
    assert_eq!(a.rate(), 0);
    a.key(Key::Enter);
    answer(&mut a);
    pass(&mut a, 30.0);
    assert_eq!(a.rate(), 30);
}

#[test]
fn the_progress_line_grows_dot_by_dot() {
    let mut a = app();
    a.resize(120, 30);
    a.key(Key::Enter);
    answer(&mut a);
    let secs = a.now().unwrap().secs as f64;
    let played = |a: &App| draw(a, true).cells.iter().filter_map(|c| if let Glyph::Pic(Pic::Line(n, ..), ..) = c.glyph { Some(n as usize) } else { None }).sum::<usize>();
    let mut before = 0;
    for dot in 0..=1200 {
        a.shown = secs * dot as f64 / 1200.0;
        let n = played(&a);
        assert!(n == dot && n - before <= 1, "{dot}: {n}");
        before = n;
    }
}

/// The song as loud as the number of its place, from unknown to the loudest.
fn with_energy(theme: &str) -> App {
    let mut a = app();
    a.resize(120, 30);
    a.key(Key::Enter);
    answer(&mut a);
    a.theme = super::theme::find(theme);
    (0..40).for_each(|_| pass(&mut a, 30.0));
    a.energy = std::array::from_fn(|i| (i * 27 / 120) as u8);
    a
}

#[test]
fn the_progress_line_shows_how_loud_the_song_is() {
    let mut a = with_energy("Festival");
    let secs = a.now().unwrap().secs as f64;
    let y = a.player_top();
    for part in [0.0, 1.0] {
        a.shown = secs * part;
        let s = draw(&a, true);
        let mut p = Pictures::new((10, 20));
        // Dots drawn in each cell: an unknown place looks as it did before, the others grow.
        let cells: Vec<(u8, String)> = (0..120).map(|x| match s.cells[y * 120 + x].glyph {
            Glyph::Pic(pic @ Pic::Line(_, _, level), ..) => {
                let mut o = String::new();
                p.row(&mut o, pic, 1, 1, 0, s.cells[y * 120 + x].pen);
                (level, o)
            }
            _ => panic!("no line at {x}"),
        }).collect();
        assert!(cells[0].0 == 0 && cells[119].0 == crate::energy::LEVELS && cells[4..].windows(2).all(|w| w[0].0 <= w[1].0));
        // The same place at another loudness, so the colours along the line can't be what differs.
        a.energy = [crate::energy::QUIET; crate::energy::STEPS];
        let quiet = draw(&a, true);
        for x in [50, 110] {
            let (mut o, c) = (String::new(), &quiet.cells[y * 120 + x]);
            let Glyph::Pic(pic, ..) = c.glyph else { panic!("no line at {x}") };
            p.row(&mut o, pic, 1, 1, 0, c.pen);
            let dots = |s: &str| s.matches('#').count();
            assert!(o != cells[x].1 && dots(&o) > 0, "{part} {x}");
        }
        a.energy = std::array::from_fn(|i| (i * 27 / 120) as u8);
        // The place that is clicked stays the same.
        assert!(matches!(s.act_at(70, y), Some((Act::Seek, 70, 120))));
    }
    // Without pictures: three weights, and the played part is told from the rest without colours.
    let mut a = with_energy("Terminal");
    let signs = |a: &App| draw(a, true).row(y).chars().collect::<Vec<_>>();
    a.shown = 0.0;
    let rest = signs(&a);
    a.shown = secs;
    let played = signs(&a);
    assert_eq!([rest[0], rest[10], rest[60], rest[119]], ['─', '╌', '─', '═']);
    assert_eq!([played[0], played[10], played[60], played[119]], ['━', '╍', '━', '■']);
}

/// Bytes for the terminal during a song's worth of frames, without the visualizer.
fn traffic(energy: bool) -> usize {
    let mut a = with_energy("Festival");
    let secs = a.now().unwrap().secs as f64;
    let mut n = 77u32;
    a.energy = std::array::from_fn(|_| {
        n = n.wrapping_mul(1103515245).wrapping_add(12345);
        if energy { 1 + (n >> 16) as u8 % 26 } else { 0 }
    });
    a.hear(Event::Say(String::new(), false));
    let (mut p, mut pics, mut sum) = (Painter::default(), Pictures::new((10, 20)), 0);
    a.shown = 0.0;
    p.paint(&draw(&a, true), &mut pics);
    for dot in 1..=1200 {
        a.shown = secs * dot as f64 / 1200.0;
        sum += p.paint(&draw(&a, true), &mut pics).len();
    }
    sum
}

#[test]
fn the_loudness_costs_the_terminal_little() {
    let (without, with) = (traffic(false), traffic(true));
    println!("bytes for one song's line: {without} without loudness, {with} with");
    assert!(with < without * 3 / 2, "{without} {with}");
}

/// Look at the screen: cargo test show -- --ignored --nocapture
/// Choose the row with this text in the middle pane.
fn choose(a: &mut App, text: &str) {
    a.click(Act::Focus(1), 0.0);
    let at = a.rows(1).iter().position(|r| match r {
        Row::Do(_, t, _) => t.starts_with(text),
        Row::Theme(i) => super::theme::THEMES[*i].name == text,
        Row::Sur(SurRow::Kind(k)) => crate::spatial::KINDS[*k].1 == text,
        Row::Sur(r) => format!("{r:?}") == text,
        _ => false,
    });
    a.sel[1] = at.unwrap_or_else(|| panic!("no row {text}"));
    a.fix(1);
}

#[test]
fn a_playlist_from_both_services_is_made_changed_and_undone() {
    let mut a = app();
    a.resize(160, 42);
    a.key(Key::Enter);
    answer(&mut a);
    // The first song goes into a new playlist, the second into the same one.
    keys(&mut a, "gg");
    keys(&mut a, "o");
    choose(&mut a, "New playlist");
    a.key(Key::Enter);
    keys(&mut a, "qS mix");
    a.key(Key::Enter);
    assert_eq!((a.own.all.len(), &*a.own.all[0].name, a.own.all[0].tracks.len()), (1, "qS mix", 1));
    assert!(a.cmds.contains(&Cmd::SaveLists));
    a.key(Key::Down);
    keys(&mut a, "o");
    choose(&mut a, "qS mix");
    a.key(Key::Enter);
    let both = a.own.all[0].tracks.clone();
    assert!(both.len() == 2 && both[0].service != both[1].service);
    // Open it, move a song, take one out, and bring it back.
    let i = a.shelves.iter().position(|f| f.name == "qS mix").unwrap();
    open(&mut a, i);
    keys(&mut a, "gJ");
    assert_eq!(a.own.all[0].tracks[1], both[0]);
    keys(&mut a, "x");
    assert_eq!(a.own.all[0].tracks.len(), 1);
    assert_eq!(a.list.tracks.len(), 1);
    keys(&mut a, "u");
    assert_eq!(a.own.all[0].tracks.len(), 2);
    // Files, and the other service.
    a.cmds.clear();
    keys(&mut a, "O");
    choose(&mut a, "Table");
    a.key(Key::Enter);
    choose(&mut a, "Make a copy with every song from YouTube");
    a.key(Key::Enter);
    assert!(matches!(&a.cmds[..], [Cmd::Export(p, crate::playlist::Format::Csv), Cmd::Carry(q, Service::YouTube)] if p.tracks.len() == 2 && q.name == "qS mix"));
    choose(&mut a, "Stop this");
    a.key(Key::Enter);
    assert!(a.work.is_none() && a.cmds.contains(&Cmd::StopWork));
    // Delete, and undo that too.
    choose(&mut a, "Delete");
    a.key(Key::Enter);
    assert!(a.own.all.is_empty() && a.shelves.iter().all(|f| f.name != "qS mix"));
    keys(&mut a, "u");
    assert_eq!(a.own.all[0].tracks.len(), 2);
}

#[test]
fn saving_to_an_account_asks_for_the_link_first() {
    let mut a = app();
    a.resize(160, 42);
    a.key(Key::Enter);
    answer(&mut a);
    a.cmds.clear();
    a.hear(Event::Account(Service::Spotify, Account::In(String::new())));
    a.cmds.clear();
    keys(&mut a, "O");
    choose(&mut a, "Save it to my YouTube");
    a.key(Key::Enter);
    assert_eq!(a.mode, Mode::Link(Service::YouTube));
    choose(&mut a, "Enter the Client ID");
    a.key(Key::Enter);
    a.paste("not an id");
    a.key(Key::Enter);
    assert!(a.bad && !a.cmds.iter().any(|c| matches!(c, Cmd::Link(..))));
    choose(&mut a, "Enter the Client ID");
    a.key(Key::Enter);
    a.paste("123456789012-abcdefghijklmnopqrstuvwxyz012345.apps.googleusercontent.com");
    a.key(Key::Enter);
    a.paste("GOCSPX-secret");
    // The secret is not readable on the screen.
    assert!(!(0..42).any(|y| draw(&a, true).row(y).contains("GOCSPX")));
    a.key(Key::Enter);
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Link(Service::YouTube, _))), "{}", a.msg);
    a.hear(Event::Linked(Service::YouTube, Ok(())));
    a.key(Key::Esc);
    choose(&mut a, "Save it to my YouTube");
    a.key(Key::Enter);
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Upload(_, Service::YouTube))));
}

#[test]
fn sounds_are_placed_with_keys_and_mouse() {
    use crate::spatial::Kind;
    let mut a = app();
    a.resize(160, 42);
    keys(&mut a, "S");
    choose(&mut a, "8D");
    a.key(Key::Enter);
    assert_eq!(a.set.surround.kind, Kind::EightD);
    assert!(a.cmds.contains(&Cmd::Surround));
    choose(&mut a, "Map");
    a.key(Key::Enter);
    let was = a.set.surround.spots[0];
    a.key(Key::Left);
    a.key(Key::Up);
    let now = a.set.surround.spots[0];
    assert!((was.x - 0.1 - now.x).abs() < 1e-4 && now.y >= was.y && a.set.surround.kind == Kind::Room);
    a.key(Key::Enter);
    // The mouse takes the nearest sound and brings it along.
    let s = draw(&a, true);
    let h = s.hits.iter().filter(|h| matches!(h.act, Act::Map(..))).map(|h| (h.act, h.y)).collect::<Vec<_>>();
    assert_eq!(h.len(), MAP);
    let near = crate::spatial::places(&a.set.surround, a.room_clock)[3];
    let line = (((1.0 - near.1) / 2.0 * MAP as f32) as usize).min(MAP - 1);
    a.click(h[line].0, (near.0 + 1.0) / 2.0);
    a.click(h[MAP - 1].0, 1.0);
    let bass = a.set.surround.spots[a.spot];
    assert!(a.spot == 3 && bass.x > 0.95 && bass.y < -0.8, "{} {bass:?}", a.spot);
}

#[test]
fn media_buttons_mean_what_they_say_while_a_song_loads() {
    let mut a = app();
    a.resize(120, 30);
    a.key(Key::Enter);
    answer(&mut a);
    a.media_key('n');
    assert!(a.pending.is_some() && a.sounding());
    // Pause twice: the old song stops, and the new one doesn't start by itself.
    a.set_playing(false);
    a.set_playing(false);
    assert!(a.paused && a.pending.as_ref().unwrap().hold && !a.means_to_play());
    a.set_playing(true);
    a.set_playing(true);
    assert!(!a.pending.as_ref().unwrap().hold && a.means_to_play());
    answer(&mut a);
    assert!(a.sounding());
    a.set_playing(true);
    assert!(a.sounding());
    a.set_playing(false);
    assert!(a.paused);
}

/// An app with the playlist "Old" of three songs open, and playing nothing.
fn with_list() -> (App, u64) {
    let mut a = app();
    a.resize(160, 42);
    let id = a.own.create("Old");
    (0..3).for_each(|i| assert!(a.own.add(id, &t(Service::YouTube, i))));
    a.show_own();
    open(&mut a, 1);
    answer(&mut a);
    assert_eq!(a.list.tracks.len(), 3);
    (a, id)
}

#[test]
fn a_playlist_in_an_account_is_used_again() {
    let mut a = app();
    a.resize(160, 42);
    let mix = ListId::YouTube("PLx".into());
    a.show_page(Page::Playlists);
    choose(&mut a, "From a playlist I already have");
    a.key(Key::Enter);
    assert_eq!(a.mode, Mode::Reuse);
    a.cmds.clear();
    choose(&mut a, "Mix");
    a.key(Key::Enter);
    assert!(a.cmds.contains(&Cmd::Load(mix.clone())));
    // The songs come; a copy of them is made and opened, and the first one stays.
    let songs: Vec<Track> = (0..3).map(|i| t(Service::YouTube, i)).collect();
    let came = |n: usize| Event::Loaded(ListId::YouTube("PLx".into()), Ok(List { from: String::new(), name: "Mix".into(), tracks: songs[..n].to_vec() }));
    a.hear(came(3));
    assert_eq!((a.own.all.len(), &*a.own.all[0].name, a.own.all[0].tracks.len()), (1, "Mix", 3));
    assert_eq!((a.mode, a.list.tracks.len()), (Mode::List, 3));
    assert_eq!(a.library.playlists.len(), 1);
    // The same answer again, for the list itself, makes no second copy.
    a.hear(came(3));
    assert_eq!(a.own.all.len(), 1);
    // A song goes straight into a copy of it.
    keys(&mut a, "go");
    choose(&mut a, "Mix");
    a.key(Key::Esc);
    a.hear(Event::Loaded(mix, Err("no connection".into())));
    assert_eq!(a.own.all.len(), 1);
}

#[test]
fn all_songs_of_a_playlist_go_into_another_one() {
    let (mut a, old) = with_list();
    keys(&mut a, "O");
    choose(&mut a, "Put all its songs into another playlist");
    a.key(Key::Enter);
    assert!(!a.rows(1).iter().any(|r| matches!(r, Row::Do(_, t, _) if t.starts_with("Old"))), "not into itself");
    choose(&mut a, "New playlist");
    a.key(Key::Enter);
    keys(&mut a, "Second");
    a.key(Key::Enter);
    assert_eq!((a.own.all.len(), a.own.all[1].tracks.len()), (2, 3));
    // An empty one offers to copy songs, and undo takes out only what came in.
    let third = a.own.create("Third");
    a.own.add(third, &t(Service::YouTube, 1));
    a.show_own();
    let i = a.shelves.iter().position(|f| f.name == "Third").unwrap();
    open(&mut a, i);
    a.own.take_out(third, &[t(Service::YouTube, 1)]);
    a.show_own();
    choose(&mut a, "Copy the songs of another playlist");
    a.key(Key::Enter);
    a.own.add(third, &t(Service::YouTube, 2));
    choose(&mut a, "Old");
    a.key(Key::Enter);
    assert_eq!(a.own.get(third).unwrap().tracks.len(), 3);
    keys(&mut a, "u");
    assert_eq!(a.own.get(third).unwrap().tracks, [t(Service::YouTube, 2)]);
    assert_eq!(a.own.get(old).unwrap().tracks.len(), 3);
}

/// The line of a row in the left pane.
fn left(a: &App, f: impl Fn(&Row) -> bool) -> Option<usize> {
    a.rows(0).iter().position(|r| f(r))
}

#[test]
fn playlists_stand_under_the_queue_and_fold() {
    let (mut a, _) = with_list();
    let own = |r: &Row| matches!(r, Row::Fold(0));
    let at = left(&a, own).unwrap();
    // More songs in the queue don't push them around while there is room.
    keys(&mut a, "aaa");
    assert_eq!(left(&a, own), Some(at));
    let names = |a: &App| a.rows(0).iter().filter_map(|r| if let Row::Shelf(n) = r { Some(a.shelves[*n].name.clone()) } else { None }).collect::<Vec<_>>();
    assert!(["Saved songs", "Old", "Mix"].iter().all(|n| names(&a).iter().any(|m| m == n)), "{:?}", names(&a));
    a.hear(Event::Shelves(Service::Spotify, Ok(vec![(ListId::Spotify("liked".into()), "Liked songs".into()), (ListId::Spotify("x".into()), "Road".into())])));
    assert!(names(&a).contains(&"Liked songs".into()));
    // Folding hides only its own group, is kept, and the selection stays on it.
    a.click(Act::Focus(0), 0.0);
    a.sel[0] = left(&a, |r| matches!(r, Row::Fold(1))).unwrap();
    a.cmds.clear();
    a.key(Key::Left);
    assert!(!names(&a).contains(&"Liked songs".into()) && names(&a).contains(&"Mix".into()));
    assert!(a.cmds.contains(&Cmd::Save) && a.set.closed == [false, true, false]);
    assert!(matches!(a.rows(0)[a.sel[0]], Row::Fold(1)));
    a.key(Key::Right);
    assert!(names(&a).contains(&"Road".into()));
}

#[test]
fn a_playlist_plays_from_the_left_in_order_and_starts_again() {
    let (mut a, _) = with_list();
    a.restore(Session::default());
    a.click(Act::Focus(0), 0.0);
    a.sel[0] = left(&a, |r| matches!(r, Row::Shelf(n) if *n == 1)).unwrap();
    keys(&mut a, "P");
    answer(&mut a);
    let now = |a: &App| a.now().unwrap().id.to_string();
    let first = now(&a);
    keys(&mut a, "n");
    answer(&mut a);
    // A song that was added goes first, and then the playlist goes on.
    let extra = t(Service::Spotify, 77);
    a.queue.add(&extra, false);
    a.hear(Event::Ended);
    answer(&mut a);
    assert_eq!(now(&a), &*extra.id);
    a.hear(Event::Ended);
    answer(&mut a);
    assert_eq!(now(&a), &*t(Service::YouTube, 2).id);
    a.hear(Event::Ended);
    answer(&mut a);
    assert_eq!(now(&a), first, "from the top again");
    // Somebody who turned it off keeps it off.
    while a.queue.repeat != Repeat::Off {
        keys(&mut a, "r");
    }
    let s = a.session();
    a.restore(s);
    assert_eq!(a.queue.repeat, Repeat::Off);
}

#[test]
fn a_playlist_in_an_account_plays_when_it_is_here() {
    let mut a = app();
    a.resize(160, 42);
    a.click(Act::Focus(0), 0.0);
    a.sel[0] = left(&a, |r| matches!(r, Row::Shelf(n) if a.shelves[*n].name == "Mix")).unwrap();
    keys(&mut a, "P");
    assert!(a.pending.is_none());
    a.hear(Event::Loaded(ListId::YouTube("PLx".into()), Ok(List { from: String::new(), name: "Mix".into(), tracks: (0..3).map(|i| t(Service::YouTube, i)).collect() })));
    assert_eq!(a.pending.as_ref().map(|p| p.track.clone()), Some(t(Service::YouTube, 0)));
}

#[test]
fn a_song_is_dropped_on_a_playlist_on_the_left() {
    let (mut a, id) = with_list();
    a.own.take_out(id, &[t(Service::YouTube, 0)]);
    let song = a.list.tracks.iter().position(|s| *s == t(Service::YouTube, 0)).unwrap();
    a.grab(1, song, 60, 9);
    let to = left(&a, |r| matches!(r, Row::Shelf(1))).unwrap();
    a.carry_to(5, 20, Some((0, to)));
    a.let_go();
    assert!(a.own.get(id).unwrap().tracks.contains(&t(Service::YouTube, 0)));
    assert!(a.queue.added.is_empty());
}

#[test]
fn a_playlist_starts_with_the_first_song_that_works() {
    let (mut a, _) = with_list();
    a.click(Act::Focus(0), 0.0);
    a.sel[0] = left(&a, |r| matches!(r, Row::Shelf(1))).unwrap();
    keys(&mut a, "P");
    a.hear(Event::Failed(t(Service::YouTube, 0), "Gone.".into(), true));
    assert_eq!(a.pending.as_ref().map(|p| p.track.clone()), Some(t(Service::YouTube, 1)));
    answer(&mut a);
    // Known to be broken now, so it isn't even tried.
    a.cmds.clear();
    keys(&mut a, "P");
    assert!(a.cmds.contains(&Cmd::Start(t(Service::YouTube, 1), 0.0)));
}

#[test]
fn a_later_choice_wins_over_a_playlist_that_still_loads() {
    let mut a = playing();
    let mix = ListId::YouTube("PLx".into());
    let songs = || Ok(List { from: String::new(), name: "Mix".into(), tracks: vec![t(Service::YouTube, 50)] });
    let i = a.shelves.iter().position(|f| f.id == mix).unwrap();
    open(&mut a, i);
    // P while it loads is remembered.
    keys(&mut a, "P");
    assert!(a.pending.is_none());
    keys(&mut a, "n");
    let chosen = a.pending.as_ref().unwrap().track.clone();
    a.hear(Event::Loaded(mix, songs()));
    assert_eq!(a.pending.as_ref().unwrap().track, chosen);
}

#[test]
fn two_playlists_are_copied_at_once() {
    let mut a = app();
    a.resize(160, 42);
    a.hear(Event::Shelves(Service::YouTube, Ok(vec![(ListId::YouTube("A".into()), "Aa".into()), (ListId::YouTube("B".into()), "Bb".into())])));
    for n in ["Aa", "Bb"] {
        a.show_page(Page::Playlists);
        choose(&mut a, "From a playlist I already have");
        a.key(Key::Enter);
        choose(&mut a, n);
        a.key(Key::Enter);
    }
    for n in ["A", "B"] {
        a.hear(Event::Loaded(ListId::YouTube(n.into()), Ok(List { from: String::new(), name: n.into(), tracks: vec![t(Service::YouTube, 1)] })));
    }
    assert_eq!(a.own.all.iter().map(|p| &*p.name).collect::<Vec<_>>(), ["Aa", "Bb"]);
}

#[test]
fn the_left_selection_stays_on_its_playlist() {
    let (mut a, _) = with_list();
    a.click(Act::Focus(0), 0.0);
    let name = |a: &App| match a.rows(0)[a.sel[0]] {
        Row::Shelf(n) => a.shelves[n].name.clone(),
        _ => String::new(),
    };
    a.sel[0] = left(&a, |r| matches!(r, Row::Shelf(n) if a.shelves[*n].name == "Mix")).unwrap();
    a.hear(Event::NewList("New one".into(), vec![t(Service::YouTube, 9)], 0));
    assert_eq!(name(&a), "Mix");
    a.hear(Event::Account(Service::Spotify, Account::In("me".into())));
    assert_eq!(name(&a), "Mix");
    a.resize(120, 24);
    assert_eq!(name(&a), "Mix");
    a.resize(160, 42);
    assert_eq!(name(&a), "Mix");
}

#[test]
fn similar_songs_of_an_older_version_do_not_start_again() {
    let mut a = playing();
    let mut s = a.session();
    Arc::make_mut(&mut s.context.as_mut().unwrap().list).from.clear();
    (s.looped, s.repeat) = (false, Repeat::Off);
    a.restore(s);
    assert!(a.queue.repeat == Repeat::List && !a.queue.loops());
}

#[test]
fn ctrl_e_opens_the_search() {
    let (mut a, _) = with_list();
    a.key(Key::Ctrl('e'));
    assert_eq!((a.mode, a.typing), (Mode::Search, Typing::Search));
}

#[test]
fn a_playlist_is_made_from_the_queue() {
    let (mut a, _) = with_list();
    a.key(Key::Enter);
    answer(&mut a);
    a.show_page(Page::Playlists);
    choose(&mut a, "From the songs in Up next");
    a.key(Key::Enter);
    assert_eq!((&*a.own.all[1].name, a.own.all[1].tracks.len()), ("Old 2", 3));
}

#[test]
fn undo_keeps_playlists_made_since() {
    let (mut a, id) = with_list();
    keys(&mut a, "x");
    a.hear(Event::NewList("Imported".into(), vec![t(Service::YouTube, 9)], 0));
    keys(&mut a, "u");
    assert_eq!(a.own.all.len(), 2);
    assert_eq!(a.own.get(id).unwrap().tracks.len(), 3);
    assert_eq!(a.own.get(id).unwrap().tracks[0], t(Service::YouTube, 0));
}

#[test]
fn a_finished_import_does_not_end_typing() {
    let (mut a, _) = with_list();
    keys(&mut a, "/ab");
    a.hear(Event::NewList("Imported".into(), (0..5).map(|i| t(Service::YouTube, i)).collect(), 0));
    keys(&mut a, "xx");
    assert_eq!(a.text, "abxx");
    assert_eq!(a.own.all[1].tracks.len(), 5);
}

fn links(v: std::ops::Range<usize>) -> String {
    v.map(|i| format!("https://open.spotify.com/track/{i:022}\n")).collect()
}

/// What the program would find for these links.
fn brought(songs: &[Track], note: &str) -> Event {
    let songs = songs.iter().map(|t| Track { title: format!("Song {}", t.id).into(), ..t.clone() }).collect();
    Event::Brought(crate::bring::Brought { lists: vec![("Spotify songs".into(), songs)], pasted: true, note: note.into(), ..Default::default() })
}

#[test]
fn many_spotify_links_become_a_playlist() {
    let (mut a, _) = with_list();
    a.paste(&links(0..3));
    let Some(Cmd::Links(v, 0)) = a.cmds.pop() else { panic!("no links") };
    assert!(v.len() == 3 && v.iter().all(|t| t.title.is_empty()) && a.work.is_some() && a.mode == Mode::List);
    // A second paste waits, and the work can be stopped.
    a.paste(&links(5..9));
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Links(..))) && a.msg.contains("Press O"));
    a.hear(Event::Work(None));
    a.hear(brought(&v, ""));
    assert!(a.own.all.len() == 2 && a.own.all[1].tracks.len() == 3 && a.list.name == "Spotify songs" && !a.bad, "{}", a.msg);
    // The same links and two more: only those two are unknown, and only they are added.
    a.paste(&links(0..5));
    let Some(Cmd::Links(v, 0)) = a.cmds.pop() else { panic!("no links") };
    assert_eq!(v.iter().filter(|t| t.title.is_empty()).count(), 2);
    a.hear(Event::Work(None));
    a.hear(brought(&v, "Spotify answers no more for now."));
    assert!(a.own.all.len() == 2 && a.own.all[1].tracks.len() == 5 && a.msg.starts_with("2 new songs in Spotify songs.") && a.bad, "{}", a.msg);
    keys(&mut a, "u");
    assert_eq!(a.own.all[1].tracks.len(), 3);
    keys(&mut a, "u");
    assert_eq!(a.own.all.len(), 1);
}

#[test]
fn a_song_taken_out_of_an_import_stays_out_until_undo() {
    let mut a = app();
    let v: Vec<Track> = (0..3).map(|i| t(Service::Spotify, i)).collect();
    a.hear(brought(&v, ""));
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
    keys(&mut a, "x");
    assert_eq!(a.own.all[0].tracks.len(), 2);
    a.hear(brought(&v, ""));
    assert!(a.own.all[0].tracks.len() == 2 && a.msg.starts_with("Nothing new"), "{}", a.msg);
    keys(&mut a, "u");
    assert!(a.own.all[0].tracks.len() == 3 && a.own.all[0].from.as_ref().unwrap().gone.is_empty());
}

#[test]
fn quitting_asks_while_a_lookup_runs() {
    for (work, says) in [("Looking up songs: 3 of 90", "running import is lost, but can start again"), ("Checking songs...", "running check is lost, but can start again"), ("Finding songs: 1 of 2", "running search is lost, but can start again"), ("Saving to YouTube: 3 of 9", "Only part is saved so far. It can be started again")] {
        let mut a = app();
        // Nothing plays, so only the work is in the way.
        a.paused = true;
        a.work = Some(work.into());
        keys(&mut a, "q");
        assert!(!a.quit && a.msg.contains(says) && a.msg.contains("Press q again") && a.msg.chars().count() <= 76, "{}", a.msg);
        // Another key takes the question back.
        keys(&mut a, "jq");
        assert!(!a.quit);
        keys(&mut a, "q");
        assert!(a.quit);
    }
    let mut a = app();
    a.paused = true;
    keys(&mut a, "q");
    assert!(a.quit);
}

/// The repair and the best version put another copy in; the next import must not bring the old one back beside it.
#[test]
fn a_replaced_song_of_an_import_does_not_come_back() {
    let mut a = app();
    let v: Vec<Track> = (0..3).map(|i| t(Service::Spotify, i)).collect();
    a.hear(brought(&v, ""));
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
    keys(&mut a, "B");
    let Some(Cmd::Best(song)) = a.cmds.iter().find(|c| matches!(c, Cmd::Best(_))).cloned() else { panic!("nothing asked") };
    let copy = |t: Track, yours| crate::repair::Copy { track: t, yours, why: String::new() };
    a.hear(Event::Best(song.clone(), Ok(crate::repair::Copies { all: vec![copy(t(Service::YouTube, 70), false), copy(song, true)], note: None })));
    // Enter counts only once the rows have been there for a moment.
    pass(&mut a, 2000.0);
    choose(&mut a, "Use this one in");
    a.key(Key::Enter);
    let ids = |a: &App| a.own.all[0].tracks.iter().map(|t| t.id.to_string()).collect::<Vec<_>>();
    assert_eq!(ids(&a)[0], "YouTube70");
    a.hear(brought(&v, ""));
    assert!(a.own.all.len() == 1 && ids(&a).len() == 3 && a.msg.starts_with("Nothing new"), "{}", a.msg);
    keys(&mut a, "u");
    assert!(ids(&a)[0] == "Spotify0" && a.own.all[0].from.as_ref().unwrap().gone.is_empty());
}

#[test]
fn one_link_and_a_name_stay_what_they_were() {
    let mut a = app();
    a.paste(links(0..1).trim());
    assert!(a.mode == Mode::Search && a.is_link() && a.work.is_none());
    // The same song twice is one song, and albums alone are no playlist.
    let mut a = app();
    a.paste(&links(0..1).repeat(2));
    assert!(a.mode == Mode::Search && a.is_link() && a.work.is_none());
    let mut a = app();
    a.paste(&"https://open.spotify.com/album/2UJcKiJxNryhL050F5Z1Fk\n".repeat(3));
    assert!(a.mode != Mode::Search && a.work.is_none() && a.msg.contains("one link at a time"));
    a.paste(&(links(0..3) + "https://open.spotify.com/album/2UJcKiJxNryhL050F5Z1Fk"));
    assert!(matches!(a.cmds.last(), Some(Cmd::Links(v, 1)) if v.len() == 3));
    let mut a = app();
    a.show_page(Page::Playlists);
    choose(&mut a, "New playlist");
    a.key(Key::Enter);
    a.paste(&links(0..3));
    assert!(a.work.is_none() && !a.cmds.iter().any(|c| matches!(c, Cmd::Links(..))), "the line asks for a name");
}

#[test]
fn many_playlists_come_in_at_once() {
    let mut a = app();
    let lists = || (0..40).map(|n| (format!("List {}", (b'a' + n as u8 % 26) as char), (0..3).map(|i| t(Service::Spotify, n * 3 + i)).collect())).collect();
    let b = |missing| Event::Brought(crate::bring::Brought { lists: lists(), missing, skipped: 2, files: 1, ..Default::default() });
    a.hear(b(1));
    assert_eq!(a.msg, "120 new songs in 40 playlists. 1 song could not be found. 2 items left out. 1 file held no playlist.");
    assert!(a.own.all.len() == 40 && a.mode == Mode::Page(Page::Playlists));
    a.hear(b(0));
    assert!(a.own.all.len() == 40 && a.msg.starts_with("Nothing new"), "{}", a.msg);
    keys(&mut a, "u");
    assert!(a.own.all.is_empty());
    // Typing goes on.
    keys(&mut a, "/ab");
    a.hear(b(0));
    keys(&mut a, "c");
    assert_eq!(a.text, "abc");
}

#[test]
fn a_song_that_was_not_put_anywhere_is_forgotten() {
    let (mut a, _) = with_list();
    keys(&mut a, "o");
    a.key(Key::Esc);
    a.show_page(Page::Playlists);
    choose(&mut a, "New playlist");
    a.key(Key::Enter);
    keys(&mut a, "New");
    a.key(Key::Enter);
    assert!(a.own.all.iter().find(|p| p.name == "New").unwrap().tracks.is_empty());
}

#[test]
fn music_goes_on_when_the_chosen_song_never_comes() {
    for cancel in [true, false] {
        let (mut a, _) = with_list();
        a.key(Key::Enter);
        answer(&mut a);
        keys(&mut a, "jj");
        a.key(Key::Enter);
        let chosen = a.pending.as_ref().unwrap().track.clone();
        a.hear(Event::Ended);
        a.cmds.clear();
        if cancel { a.key(Key::Esc) } else { a.hear(Event::Failed(chosen, "No connection.".into(), false)) }
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(n, _) if *n == t(Service::YouTube, 1))), "cancel {cancel}");
    }
}

#[test]
fn a_cancelled_next_song_can_be_played_again() {
    for twice in [false, true] {
        let (mut a, _) = with_list();
        a.key(Key::Enter);
        answer(&mut a);
        if twice {
            keys(&mut a, "jj");
            a.key(Key::Enter);
        }
        a.hear(Event::Ended);
        a.key(Key::Esc);
        if twice {
            a.key(Key::Esc);
        }
        assert!(a.pending.is_none() && a.paused, "twice {twice}: {}", a.msg);
        assert!(!a.msg.contains("keeps playing"));
        a.cmds.clear();
        keys(&mut a, " ");
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))));
    }
}

#[test]
fn stop_after_this_song_counts_when_the_chosen_one_is_cancelled() {
    let (mut a, _) = with_list();
    a.key(Key::Enter);
    answer(&mut a);
    keys(&mut a, "jjT");
    a.key(Key::Enter);
    a.hear(Event::Ended);
    a.key(Key::Esc);
    assert!(a.pending.is_none() && a.paused);
}

#[test]
fn the_cursor_stays_on_its_list_when_others_arrive() {
    let mut a = app();
    a.resize(160, 42);
    let yt = vec![(ListId::YouTube("PLa".into()), "A".into()), (ListId::YouTube("PLb".into()), "B".into())];
    a.hear(Event::Shelves(Service::YouTube, Ok(yt)));
    a.show_page(Page::Playlists);
    let on = |a: &App| match a.rows(1)[a.sel[1]] { Row::Shelf(i) => a.shelves[i].name.clone(), _ => String::new() };
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Shelf(i) if a.shelves[*i].name == "B")).unwrap();
    a.hear(Event::Shelves(Service::Spotify, Ok((0..3).map(|i| (ListId::Spotify(format!("spotify:playlist:{i}")), format!("S{i}"))).collect())));
    assert_eq!(on(&a), "B");
}

#[test]
fn lists_with_the_same_name_are_not_mixed_up() {
    let (mut a, id) = with_list();
    a.key(Key::Enter);
    answer(&mut a);
    a.hear(Event::Shelves(Service::Spotify, Ok(vec![(ListId::Spotify("spotify:playlist:x".into()), "Old".into())])));
    let i = a.shelves.iter().position(|f| matches!(f.id, ListId::Spotify(_))).unwrap();
    a.cmds.clear();
    open(&mut a, i);
    assert!(a.list.tracks.is_empty() && a.cmds.iter().any(|c| matches!(c, Cmd::Load(_))));
    // The list that plays has lost its first song since; what is shown is what is in it now.
    a.own.drop_song(id, 1);
    a.show_own();
    keys(&mut a, "w");
    assert_eq!(a.list.tracks.len(), 2);
    a.key(Key::Down);
    keys(&mut a, "x");
    assert_eq!(a.own.get(id).unwrap().tracks, [t(Service::YouTube, 0)]);
}

#[test]
fn the_whole_map_is_seen_when_it_is_chosen() {
    let mut a = app();
    a.resize(120, 30);
    keys(&mut a, "S");
    choose(&mut a, "Map");
    (0..30).for_each(|_| pass(&mut a, 30.0));
    let n = draw(&a, true).hits.iter().filter(|h| matches!(h.act, Act::Map(..))).count();
    assert_eq!(n, MAP);
}

#[test]
fn the_sleep_timer_stops_after_the_song() {
    let mut a = app();
    a.resize(120, 30);
    a.key(Key::Enter);
    answer(&mut a);
    keys(&mut a, "T");
    a.hear(Event::Ended);
    assert!(a.paused && !a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))));
}

#[test]
#[ignore]
fn show() {
    for (w, h) in [(120, 30), (160, 42)] {
        let mut a = app();
        a.resize(w, h);
        a.key(Key::Enter);
        answer(&mut a);
        a.key(Key::Down);
        a.key(Key::Char('a'));
        a.hear(Event::Say(String::new(), false));
        (0..60).for_each(|_| pass(&mut a, 30.0));
        for k in ["", "H", "]", "]", "]", "]", "]", "]", "]", "L"] {
            keys(&mut a, k);
            if k == "]" && a.mode == Mode::Page(Page::Playlists) {
                a.open_list(0);
                a.cmds.clear();
                (0..3).for_each(|_| keys(&mut a, "jd"));
                a.show_page(Page::Playlists);
            }
            answer(&mut a);
            a.at = 31.0;
            (0..60).for_each(|_| pass(&mut a, 30.0));
            let s = draw(&a, true);
            (0..h).for_each(|y| println!("{}", s.row(y)));
        }
    }
    let _ = Arc::new(0);
}

#[test]
fn a_song_that_was_all_but_over_starts_again() {
    for (at, want) in [(100.0, 100.0), (238.5, 0.0)] {
        let mut a = app();
        let mut song = t(Service::YouTube, 1);
        song.secs = 240;
        let s = crate::store::Session { now: Some(song), at, ..Default::default() };
        a.restore(s);
        assert_eq!(a.at, want);
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Warm)));
    }
}

/// Play the first songs of a list, with a next one that is ready.
fn playing() -> App {
    let (mut a, _) = with_list();
    a.key(Key::Enter);
    answer(&mut a);
    a.cmds.clear();
    a
}

#[test]
fn a_song_is_dragged_into_the_queue_and_moved_there() {
    let mut a = app();
    a.resize(160, 42);
    let row = |a: &App, p: usize, n: usize| {
        let s = draw(a, true);
        let h = s.hits.iter().filter(|h| matches!(h.act, Act::Pick(q, _) if q == p)).nth(n).unwrap();
        let Act::Pick(_, i) = h.act else { panic!() };
        (i, h.x + 9, h.y)
    };
    // Two songs from the middle, dropped anywhere on the left.
    for n in [2, 5] {
        let (i, x, y) = row(&a, 1, n);
        a.grab(1, i, x, y);
        a.carry_to(x + 1, y, Some((1, i)));
        assert!(a.carry.as_ref().unwrap().over.is_none());
        a.carry_to(5, 12, None);
        let n = a.queue.added.len();
        assert_eq!(a.carry.as_ref().unwrap().over, Some(Target::Queue(n)));
        a.let_go();
    }
    let ids = |a: &App| a.queue.added.iter().map(|e| e.track.id.to_string()).collect::<Vec<_>>();
    let was = ids(&a);
    assert_eq!(was.len(), 2);
    // The second one goes before the first.
    let (i, x, y) = row(&a, 0, 1);
    let (j, _, to) = row(&a, 0, 0);
    a.grab(0, i, x, y);
    a.carry_to(x, to, Some((0, j)));
    a.let_go();
    assert_eq!(ids(&a), [was[1].clone(), was[0].clone()]);
    // A click without moving does nothing of this, and neither does letting go elsewhere.
    a.grab(0, i, x, y);
    a.let_go();
    a.grab(0, i, x, y);
    a.carry_to(x, 41, None);
    a.let_go();
    assert_eq!(ids(&a), [was[1].clone(), was[0].clone()]);
}

#[test]
fn a_song_is_dropped_on_a_playlist() {
    let (mut a, id) = with_list();
    a.hear(Event::Explore(None, Ok(fresh())));
    a.show_page(Page::Home);
    let at = |a: &App, f: &dyn Fn(&Row) -> bool| a.rows(1).iter().position(f).unwrap();
    let song = at(&a, &|r| matches!(r, Row::Song(_, From::Shelf(..))));
    let list = at(&a, &|r| matches!(r, Row::Shelf(1)));
    a.grab(1, song, 60, 20);
    a.carry_to(60, 10, Some((1, list)));
    assert_eq!(a.carry.as_ref().unwrap().over, Some(Target::Own(id)));
    a.let_go();
    assert_eq!(a.own.get(id).unwrap().tracks.len(), 4);
}

#[test]
fn files_dropped_on_the_window_are_opened() {
    let dropped = |s: &str| {
        let mut a = app();
        a.paste(s);
        a.cmds.iter().find_map(|c| if let Cmd::Dropped(v) = c { Some(v.iter().map(|p| p.display().to_string()).collect::<Vec<_>>()) } else { None })
    };
    assert_eq!(dropped("D:\\My Music\\a song.mp3").unwrap(), ["D:\\My Music\\a song.mp3"]);
    assert_eq!(dropped("\"D:\\My Music\" C:\\b.flac").unwrap(), ["D:\\My Music", "C:\\b.flac"]);
    // What can't be opened tells nobody else about this PC.
    for s in ["sic\\a.mp3 C:\\Users\\me\\b.mp3", "\\\\server\\share\\a.mp3"] {
        let mut a = app();
        a.paste(s);
        assert!(!asked(&mut a, 1000.0).iter().any(|c| matches!(c, Cmd::Hint(..) | Cmd::Search(..))) && a.text.is_empty(), "{s}");
    }
    for other in ["\\\\server\\share\\a.mp3", "D: my song", "https://youtu.be/NJAv_7lHUIU", "a D:\\b.mp3"] {
        assert!(dropped(other).is_none(), "{other}");
    }
    let mut a = app();
    a.hear(Event::Bring("Folder".into(), (0..3).map(|i| t(Service::Local, i)).collect(), true));
    answer(&mut a);
    assert!(a.sounding() && a.queue.upcoming().count() == 2);
    a.hear(Event::Bring("More".into(), vec![t(Service::Local, 8)], false));
    assert_eq!(a.queue.added.len(), 1);
}

#[test]
fn songs_are_saved_once_and_spotify_songs_from_youtube() {
    let mut a = app();
    a.resize(160, 42);
    keys(&mut a, "O");
    choose(&mut a, "Save every song");
    a.key(Key::Enter);
    let n = a.cmds.iter().filter(|c| matches!(c, Cmd::Download(..))).count();
    assert_eq!(n, 26);
    assert!(matches!(a.cmds.iter().find(|c| matches!(c, Cmd::Versions(..))), Some(Cmd::Versions(v, _)) if v.len() == 14 && v.iter().all(|t| t.service == Service::Spotify)));
    a.cmds.clear();
    let first = a.items[0].clone();
    a.hear(Event::Download(first.n, State::Done(std::env::current_exe().unwrap())));
    assert_eq!(a.downloads[0].0, first.track);
    assert!(a.cmds.contains(&Cmd::SaveDownloads));
    // Stop one; what it still says afterwards changes nothing.
    a.show_page(Page::Pc);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Save(1))).unwrap();
    keys(&mut a, "x");
    let n = a.items[1].n;
    assert!(a.cmds.contains(&Cmd::StopDownload(n)));
    a.hear(Event::Download(n, State::Running { done: 1, all: 2 }));
    assert_eq!(a.items[1].state, State::Stopped);
    // Enter tries it again.
    let song = a.items[1].track.clone();
    a.cmds.clear();
    a.key(Key::Enter);
    assert!(matches!(&a.cmds[..], [Cmd::Download(_, t, list)] if *t == song && list == "Saved songs"), "{:?}", a.cmds);
    // The one that is here isn't saved again.
    a.open_list(0);
    a.cmds.clear();
    a.sel[1] = a.list.tracks.iter().position(|t| *t == first.track).unwrap();
    keys(&mut a, "d");
    assert!(a.cmds.is_empty() && a.msg.contains("already"), "{}", a.msg);
    // Unless its file is gone.
    a.downloads[0].1 = "D:\\no such folder\\a.m4a".into();
    keys(&mut a, "d");
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Download(..))));
}

#[test]
fn a_missing_file_is_passed_over_and_can_be_tried_again() {
    let mut a = app();
    let v: Vec<Track> = (0..3).map(|i| t(Service::Local, i)).collect();
    a.hear(Event::Bring("Folder".into(), v.clone(), true));
    answer(&mut a);
    a.hear(Event::Ended);
    a.hear(Event::Failed(v[1].clone(), "gone".into(), true));
    answer(&mut a);
    assert_eq!(a.now(), Some(&v[2]), "the next one plays");
    let pick = a.queue.pick_single(&v[1]);
    a.cmds.clear();
    a.play(pick);
    assert!(a.cmds.contains(&Cmd::Start(v[1].clone(), 0.0)));
}

#[test]
fn stop_after_this_song_holds_when_its_ending_is_skipped() {
    let mut a = playing();
    let now = a.now().cloned().unwrap();
    keys(&mut a, "T");
    a.hear(Event::Parts(now.clone(), vec![Part { from: 50.0, to: now.secs as f32 }]));
    a.at = 51.0;
    let c = asked(&mut a, 10.0);
    assert!(c.contains(&Cmd::Pause(true)) && !c.iter().any(|c| matches!(c, Cmd::Start(..))), "{c:?}");
    assert!(a.paused && a.now() == Some(&now));
}

#[test]
fn spotify_songs_are_not_cut_short_by_the_smooth_change() {
    for premium in [true, false] {
        let mut a = playing();
        a.set.fade = 5;
        a.accounts[0] = if premium { Account::In("x".into()) } else { Account::Out };
        let v: Vec<Track> = (200..203).map(|n| t(Service::Spotify, n)).collect();
        a.hear(Event::Bring("Spotify".into(), v.clone(), true));
        answer(&mut a);
        assert_eq!(a.now(), Some(&v[0]));
        a.at = v[0].secs as f64 - 20.0;
        asked(&mut a, 30.0);
        a.hear(Event::Prepared(v[1].clone()));
        a.at = v[0].secs as f64 - 4.0;
        assert_eq!(asked(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Fade(_))), !premium);
    }
}

#[test]
fn a_song_fades_into_the_next_when_that_is_ready() {
    let mut a = playing();
    a.set.fade = 5;
    let secs = a.now().unwrap().secs as f64;
    let second = a.next_up().unwrap().track;
    a.at = secs - 20.0;
    assert!(asked(&mut a, 30.0).contains(&Cmd::Prepare(second.clone())));
    // Not ready: the song is played to its end.
    a.at = secs - 4.0;
    assert!(!asked(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Fade(_))));
    a.hear(Event::Prepared(second.clone()));
    let c = asked(&mut a, 30.0);
    let (f, s) = (c.iter().position(|c| matches!(c, Cmd::Fade(s) if (3.0..5.0).contains(s))), c.iter().position(|c| *c == Cmd::Start(second.clone(), 0.0)));
    assert!(f.is_some() && f < s, "{c:?}");
    a.hear(Event::Started(second.clone()));
    assert_eq!((a.now(), a.at), (Some(&second), 0.0));
}

#[test]
fn similar_songs_follow_at_the_end_of_the_queue() {
    for late in [false, true] {
        let mut a = playing();
        keys(&mut a, "nn");
        answer(&mut a);
        while a.next_up().is_some() {
            keys(&mut a, "n");
            answer(&mut a);
        }
        let last = a.now().cloned().unwrap();
        a.cmds.clear();
        a.at = last.secs as f64 - 20.0;
        assert!(asked(&mut a, 30.0).contains(&Cmd::Similar(last.clone())));
        assert!(!asked(&mut a, 30.0).iter().any(|c| matches!(c, Cmd::Similar(_))), "asked once");
        let more = Event::Similar(last.clone(), Ok(vec![last.clone(), t(Service::YouTube, 90)]));
        if late {
            a.hear(Event::Ended);
            assert!(a.pending.is_none());
            a.hear(more);
        } else {
            a.hear(more);
            a.hear(Event::Ended);
        }
        assert_eq!(a.pending.as_ref().map(|p| &*p.track.id), Some("YouTube90"), "late {late}");
    }
}

#[test]
fn a_pause_holds_while_similar_songs_are_looked_for() {
    for how in 0..4 {
        let mut a = playing();
        a.resize(160, 42);
        while a.next_up().is_some() {
            keys(&mut a, "n");
            answer(&mut a);
        }
        let last = a.now().cloned().unwrap();
        a.cmds.clear();
        a.hear(Event::Ended);
        assert!(a.cmds.contains(&Cmd::Similar(last.clone())), "asked for at the end at the latest");
        if how == 0 {
            a.set_playing(false);
        } else if how == 1 {
            keys(&mut a, "TT");
            pass(&mut a, 16.0 * 60_000.0);
        }
        a.cmds.clear();
        let r = if how == 3 { Err("no".into()) } else { Ok(vec![t(Service::YouTube, 90)]) };
        a.hear(Event::Similar(last, r));
        assert_eq!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))), how == 2, "{how}");
        assert!(how != 3 || a.msg.contains("finished"), "{}", a.msg);
    }
}

#[test]
fn talking_is_skipped_once() {
    let mut a = playing();
    let now = a.now().cloned().unwrap();
    a.hear(Event::Parts(now.clone(), vec![Part { from: 10.0, to: 20.0 }, Part { from: 50.0, to: now.secs as f32 }]));
    a.at = 12.0;
    assert!(asked(&mut a, 10.0).contains(&Cmd::Seek(20.0)));
    a.at = 12.0;
    assert!(!asked(&mut a, 10.0).iter().any(|c| matches!(c, Cmd::Seek(_))), "who goes back wants to hear it");
    a.at = 51.0;
    assert!(asked(&mut a, 10.0).iter().any(|c| matches!(c, Cmd::Start(..))), "talking up to the end means the next song");
}

#[test]
fn lyrics_follow_the_song_and_lead_back_to_it() {
    let mut a = playing();
    let now = a.now().cloned().unwrap();
    let l = Lyrics::Timed((0..40).map(|i| Line { at: i as f32 * 3.0, text: format!("line {i}") }).collect());
    a.hear(Event::Lyrics(t(Service::YouTube, 77), Ok(Lyrics::Instrumental)));
    assert_ne!(a.lyrics, Some(Lyrics::Instrumental), "the lyrics of another song");
    a.hear(Event::Lyrics(now, Ok(l)));
    a.at = 45.5;
    (0..80).for_each(|_| pass(&mut a, 30.0));
    assert_eq!(a.lit(), Some(15));
    assert!((0..42).any(|y| draw(&a, true).row(y).contains("line 15")));
    // Scrolled by hand it stays, and after a while it follows again.
    a.key(Key::Char('3'));
    (0..20).for_each(|_| a.key(Key::Up));
    pass(&mut a, 1000.0);
    assert_eq!(a.off[2], 0);
    pass(&mut a, 5000.0);
    assert!(a.off[2] > 0);
    a.click(Act::Line(10), 0.0);
    assert!(a.cmds.contains(&Cmd::Seek(30.0)));
}

#[test]
fn karaoke_opens_the_words_and_says_when_it_cannot_work() {
    use crate::karaoke::Found;
    for (w, h) in [(80, 24), (160, 42)] {
        let mut a = playing();
        a.resize(w, h);
        let now = a.now().cloned().unwrap();
        let l = Lyrics::Timed((0..40).map(|i| Line { at: i as f32 * 3.0, text: format!("line {i}") }).collect());
        a.hear(Event::Lyrics(now, Ok(l)));
        let was = a.mode;
        a.at = 45.5;
        a.karaoke_found(Found::Mono);
        assert!(!a.msg.contains("No difference"), "karaoke is off");
        a.key(Key::Char('y'));
        assert!(a.set.karaoke.on && a.mode == Mode::Lyrics && a.cmds.contains(&Cmd::Karaoke));
        assert!(a.msg.contains("middle"), "{}", a.msg);
        (0..80).for_each(|_| pass(&mut a, 30.0));
        let s = draw(&a, true);
        assert!((0..h).any(|y| s.row(y).contains("line 15")) && (0..h).any(|y| s.row(y).contains("Karaoke")) && (0..h).any(|y| s.row(y).contains("karaoke off")));
        a.karaoke_found(Found::Good);
        a.karaoke_found(Found::Nothing);
        assert!(!a.msg.contains("can't work"));
        a.karaoke_found(Found::Mono);
        assert!(a.msg.contains("No difference"));
        a.say("something else");
        a.karaoke_found(Found::Mono);
        assert_eq!(a.msg, "something else", "said once");
        a.key(Key::Char('y'));
        assert!(!a.set.karaoke.on && a.mode == was);
        // Words that the user opened stay open, and where there are none nothing opens.
        a.key(Key::Char('L'));
        a.key(Key::Char('y'));
        a.key(Key::Char('y'));
        assert_eq!(a.mode, Mode::Lyrics);
        a.key(Key::Char('L'));
        a.lyrics = Some(Lyrics::None);
        a.key(Key::Char('y'));
        assert!(a.set.karaoke.on && a.mode == was && a.msg.contains("without words"));
    }
}

#[test]
fn the_player_shows_that_karaoke_is_on() {
    for pics in [true, false] {
        for (w, h) in SIZES.into_iter().chain([(80, 24), (119, 30), (150, 40)]) {
            for artist in ["Kavinsky", "An artist with a name that goes on and on until the end of the line and then some more"] {
                let mut a = app();
                a.resize(w, h);
                a.key(Key::Enter);
                answer(&mut a);
                a.queue.now.as_mut().unwrap().track.artist = artist.into();
                let line = |a: &App| { let s = draw(a, pics); (a.player_top()..h - 2).map(|y| s.row(y)).find(|r| r.contains("karaoke")) };
                let was = fixed(&draw(&a, pics));
                assert!(line(&a).is_none(), "{w}x{h}");
                a.set.karaoke.on = true;
                let s = draw(&a, pics);
                sound(&s);
                assert!(line(&a).is_some(), "{w}x{h} {pics}");
                assert!(s.hits.iter().any(|k| k.act == Act::Key(Key::Char('y')) && k.y >= a.player_top()), "{w}x{h}");
                assert_eq!(fixed(&s), was, "{w}x{h}");
            }
        }
    }
}

#[test]
fn karaoke_closes_only_the_words_it_opened() {
    let mut a = playing();
    let now = a.now().cloned().unwrap();
    a.lyrics = None;
    let was = a.mode;
    // Closed by the user and opened again: now they are the user's.
    a.key(Key::Char('y'));
    a.key(Key::Esc);
    a.key(Key::Char('L'));
    a.key(Key::Char('y'));
    assert_eq!(a.mode, Mode::Lyrics);
    // It turns out that there are none.
    a.key(Key::Char('L'));
    for r in [Ok(Lyrics::None), Ok(Lyrics::Instrumental), Err("No connection.".to_string())] {
        a.lyrics = None;
        a.key(Key::Char('y'));
        assert_eq!(a.mode, Mode::Lyrics);
        a.hear(Event::Lyrics(now.clone(), r));
        assert!(a.mode == was && a.set.karaoke.on, "{:?}", a.mode);
        a.key(Key::Char('y'));
    }
    a.lyrics = None;
    a.key(Key::Char('L'));
    a.key(Key::Char('y'));
    a.hear(Event::Lyrics(now, Ok(Lyrics::None)));
    assert_eq!(a.mode, Mode::Lyrics, "opened by the user");
}

#[test]
fn the_strength_of_karaoke_is_a_setting() {
    let mut a = playing();
    a.show_page(Page::Settings);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Set(SetRow::Singer))).unwrap();
    a.key(Key::Left);
    assert!(a.set.karaoke.strength == 80 && a.cmds.contains(&Cmd::Karaoke) && a.cmds.contains(&Cmd::Save));
    (0..20).for_each(|_| a.key(Key::Left));
    assert_eq!(a.set.karaoke.strength, 0);
    a.key(Key::Char('y'));
    assert!(a.msg.contains("0%"), "{}", a.msg);
    a.show_page(Page::Settings);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Set(SetRow::Singer))).unwrap();
    (0..20).for_each(|_| a.key(Key::Right));
    assert_eq!(a.set.karaoke.strength, 100);
}

#[test]
fn played_songs_are_counted_once_they_were_heard() {
    let mut a = playing();
    a.clock = 1_800_000_000;
    let now = a.now().cloned().unwrap();
    let heard = |a: &App| a.history.recent(5);
    (0..5).for_each(|_| pass(&mut a, 1000.0));
    assert!(heard(&a).is_empty());
    (0..40).for_each(|_| pass(&mut a, 1000.0));
    assert_eq!(heard(&a), [now.clone()]);
    assert_eq!(a.cmds.iter().filter(|c| **c == Cmd::SaveHistory).count(), 1);
    a.show_page(Page::Played);
    assert!(a.rows(1).iter().any(|r| matches!(r, Row::Song(t, From::Recent(0)) if **t == now)));
}

#[test]
fn escape_goes_back_page_by_page() {
    let mut a = app();
    a.resize(160, 42);
    a.show_page(Page::Explore);
    answer(&mut a);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Open(..))).unwrap();
    let was = a.sel[1];
    a.key(Key::Enter);
    assert!(a.mode == Mode::List && a.cmds.iter().any(|c| matches!(c, Cmd::Load(ListId::YouTube(_)))));
    answer(&mut a);
    assert_eq!(a.library.playlists.len(), 1, "only looked at, not kept");
    a.key(Key::Esc);
    assert_eq!((a.mode, a.sel[1]), (Mode::Page(Page::Explore), was));
    choose(&mut a, "Mood 3");
    a.key(Key::Enter);
    answer(&mut a);
    a.key(Key::Esc);
    assert!(a.rows(1).iter().any(|r| matches!(r, Row::Do(Job::Mood(3), ..))));
    a.key(Key::Esc);
    assert_eq!(a.mode, Mode::Page(Page::Home));
}

#[test]
fn choosing_another_song_fades_over() {
    let fade = |a: &App| a.cmds.iter().find_map(|c| if let Cmd::Fade(s) = c { Some(*s) } else { None });
    // Two seconds unless chosen otherwise, and before the new song is asked for.
    let mut a = playing();
    a.at = 30.0;
    a.cmds.clear();
    keys(&mut a, "n");
    assert_eq!(fade(&a), Some(2.0));
    assert!(matches!(a.cmds[..], [Cmd::Fade(_), Cmd::Start(..), ..]), "{:?}", a.cmds);
    // Never longer than what is left of the song.
    let mut a = playing();
    a.at = a.now().unwrap().secs as f64 - 1.0;
    a.cmds.clear();
    keys(&mut a, "n");
    assert!(fade(&a).is_some_and(|s| s <= 1.01));
    // Not when it is paused, when it is over, or when it is turned off.
    for how in 0..3 {
        let mut a = playing();
        a.at = 30.0;
        match how {
            0 => a.key(Key::Char(' ')),
            1 => a.hear(Event::Ended),
            _ => a.set.switch = 0,
        }
        if how != 1 {
            a.cmds.clear();
            keys(&mut a, "n");
        }
        assert!(fade(&a).is_none_or(|s| s == 0.0), "{how}");
    }
}

#[test]
fn settings_change_with_the_arrows() {
    let mut a = app();
    a.resize(160, 42);
    a.show_page(Page::Settings);
    let on = |a: &mut App, s: SetRow| a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Set(x) if *x == s)).unwrap();
    on(&mut a, SetRow::Fade);
    (0..20).for_each(|_| a.key(Key::Right));
    assert_eq!(a.set.fade, 12);
    a.key(Key::Left);
    assert_eq!((a.set.fade, a.focus), (11, 1));
    on(&mut a, SetRow::Name);
    a.key(Key::Enter);
    a.key(Key::Ctrl('u'));
    a.paste("no title");
    a.key(Key::Enter);
    assert!(a.bad && a.set.saving.name.contains("{title}"));
    assert!(a.cmds.contains(&Cmd::Save));
}

#[test]
fn the_sides_fold_away_and_come_back() {
    for (w, h) in [(209, 52), (120, 30), (100, 28)] {
        let mut a = app();
        a.resize(w, h);
        answer(&mut a);
        a.show_page(Page::Home);
        let whole = a.slots();
        a.key(Key::Char('1'));
        a.key(Key::Char('{'));
        assert!(a.focus == 1 && a.slots().iter().all(|s| s.0 != 0), "{w}");
        a.key(Key::Char('}'));
        assert_eq!(a.slots(), [(1, w)]);
        let s = draw(&a, true);
        sound(&s);
        assert!(s.hits.iter().any(|h| h.act == Act::Page(Page::YouTube)), "the page names stay");
        // The way back is always on the screen, and tab never lands on a side that isn't there.
        for k in ['{', '}'] {
            assert!(s.hits.iter().any(|h| h.y == 1 && h.act == Act::Key(Key::Char(k))));
        }
        a.key(Key::Tab);
        assert_eq!(a.focus, 1);
        // Going there opens it.
        a.key(Key::Char('1'));
        assert!(a.focus == 0 && !a.set.folded[0]);
        a.key(Key::Char('3'));
        a.key(Key::Char('2'));
        assert_eq!(a.slots(), whole);
    }
}

#[test]
fn a_page_is_refreshed_without_going_blank() {
    let mut a = app();
    a.resize(160, 42);
    a.show_page(Page::YouTube);
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Front(Service::YouTube, _))));
    answer(&mut a);
    let full = a.rows(1).len();
    let s = draw(&a, true);
    let button = s.hits.iter().find(|h| h.act == Act::Key(Key::Char('R'))).expect("a refresh button").act;
    a.click(button, 0.0);
    a.click(button, 0.0);
    assert_eq!(a.cmds.iter().filter(|c| matches!(c, Cmd::Front(..))).count(), 1, "asked once");
    assert_eq!(a.rows(1).len(), full, "the old rows stay");
    a.hear(Event::Front(Service::YouTube, Err("No connection.".into())));
    assert_eq!(a.rows(1).len(), full, "also when nothing new arrives");
    a.cmds.clear();
    // Another account gets another page.
    a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Front(Service::YouTube, _))));
    // Spotify is only asked with an account.
    a.cmds.clear();
    a.show_page(Page::Spotify);
    a.key(Key::Char('R'));
    assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Front(..))) && !a.rows(1).is_empty());
}

#[test]
fn a_page_is_there_at_once() {
    let mut a = app();
    a.resize(160, 42);
    answer(&mut a);
    (0..40).for_each(|_| pass(&mut a, 30.0));
    a.show_page(Page::Home);
    answer(&mut a);
    let pens = |a: &App| draw(a, true).cells.iter().map(|c| c.pen).collect::<Vec<_>>();
    let first = pens(&a);
    (0..5).for_each(|_| pass(&mut a, 30.0));
    let full = pens(&a);
    // Every row is half there in the first picture and whole after a few.
    let at = |y: usize| y * 160 + 40..y * 160 + 110;
    let far = |p: &super::theme::Pen| p.fg.unwrap().iter().zip(p.bg.unwrap()).map(|(a, b)| a.abs_diff(b) as i32).sum::<i32>();
    for y in 2..30 {
        for i in at(y) {
            assert!(far(&first[i]) * 2 + 8 >= far(&full[i]), "row {y}");
        }
    }
    (0..40).for_each(|_| pass(&mut a, 30.0));
    assert!((2..30).all(|y| at(y).all(|i| far(&pens(&a)[i]) <= far(&full[i]) + 3)));
}

#[test]
fn every_theme_can_be_chosen() {
    let mut a = app();
    a.resize(120, 30);
    a.key(Key::Char('t'));
    let all: Vec<usize> = a.rows(1).iter().filter_map(|r| if let Row::Theme(i) = r { Some(*i) } else { None }).collect();
    assert_eq!(all.len(), super::theme::THEMES.len());
    assert!(matches!(a.rows(1)[a.sel[1]], Row::Theme(i) if i == a.theme));
    for i in all {
        let name = super::theme::THEMES[i].name;
        choose(&mut a, name);
        a.key(Key::Enter);
        assert_eq!(a.set.theme, name);
        sound(&draw(&a, true));
        a.key(Key::Char('t'));
    }
}

#[test]
fn the_time_lines_up_with_the_buttons() {
    for (w, h) in [(120, 30), (160, 42), (209, 52)] {
        for (at, secs) in [(29.0, 317), (611.0, 7300)] {
            let mut a = app();
            a.resize(w, h);
            a.key(Key::Enter);
            answer(&mut a);
            a.queue.now.as_mut().unwrap().track.secs = secs;
            a.at = at;
            let s = draw(&a, true);
            let of = |c: char| s.hits.iter().filter(|h| h.act == Act::Key(Key::Char(c)) && h.y > 20).map(|h| (h.x, h.x + h.w, h.y)).next().unwrap();
            let ((left, _, y), (_, right, _)) = (of('p'), of('n'));
            let row: Vec<char> = (left..right).map(|x| if let Glyph::Ch(c) = s.cells[(y + 1) * w + x].glyph { c } else { '?' }).collect();
            assert!(row[0].is_ascii_digit() && row[row.len() - 1].is_ascii_digit(), "{row:?}");
        }
    }
}

/// The website's pictures come from the program itself. Writes its screens in every theme to the file named in SCREENS:
/// cargo test export_screens -- --ignored
#[test]
#[ignore]
fn export_screens() {
    use super::theme::THEMES;
    use serde_json::{Value, json};
    use std::collections::{BTreeMap, HashMap};
    const SONGS: [(&str, &str, u32); 14] = [("Paper Lanterns", "The Night Ferry", 228), ("Glasshouse", "Mira Vale", 201), ("Slow Tide", "Harbour Lights", 254), ("Copper Wire", "Static Gardens", 187), ("Monsoon Letters", "Anaya Rao", 242), ("Ninth Floor", "Lift Music Club", 176), ("Saffron Sky", "Kite Season", 219), ("Low Battery", "Pocket Radio", 163), ("Tin Roof", "Anaya Rao", 205), ("Long Exposure", "Mira Vale", 271), ("Orbit Street", "The Night Ferry", 233), ("Salt and Neon", "Harbour Lights", 198), ("Second Sunrise", "Kite Season", 246), ("Quiet Machines", "Static Gardens", 212)];
    let song = |i: usize| {
        let (title, artist, secs) = SONGS[i % SONGS.len()];
        Track { service: if i % 3 == 1 { Service::Spotify } else { Service::YouTube }, id: format!("song{i}").into(), title: title.into(), artist: artist.into(), secs, cover: None }
    };
    let make = |which: usize| {
        let mut a = App::new(Settings::default(), Library { saved: (0..14).map(song).collect(), playlists: vec![("PLa".into(), "Rainy evenings".into()), ("PLb".into(), "Focus".into())], ..Library::default() }, 7);
        a.resize(160, 42);
        let id = a.own.create("Road trip");
        // One file of the listener's own in the picture of the playlist.
        let mine = || Track { service: Service::Local, id: "D:/Music/Rooftop demo.mp3".into(), title: "Rooftop demo".into(), artist: "Kian".into(), secs: 172, cover: None };
        (0..14).for_each(|i| assert!(a.own.add(id, &if which == 3 && i == 4 { mine() } else { song(i) })));
        a.show_own();
        a.open_list(0);
        a.key(Key::Enter);
        for c in std::mem::take(&mut a.cmds) {
            match c {
                Cmd::Start(t, _) => a.hear(Event::Started(t)),
                _ => {}
            }
        }
        a.recent = (3..8).map(song).collect();
        a.most = (8..12).map(song).collect();
        a.hear(Event::Explore(None, Ok(vec![explore::Shelf { name: "New songs".into(), items: (9..14).map(|i| explore::Item::Song(Track { service: Service::YouTube, ..song(i) })).collect() }])));
        (2..5).for_each(|i| _ = a.queue.add(&song(i), false));
        a.cover = (1, 0, -9999.0);
        a.show_page(Page::Home);
        match which {
            1 => {
                a.key(Key::Char('S'));
                choose(&mut a, "My room");
                a.key(Key::Enter);
            }
            2 => a.key(Key::Char('y')),
            13 => {
                // Loud parts that come twice, as in a song with a chorus, and the second one repeats.
                a.energy = std::array::from_fn(|i| [7, 8, 11, 12, 20, 24, 23, 25, 22, 10, 9, 12, 11, 21, 25, 24, 26, 23, 12, 8][i / 6] + (i * 7 % 5) as u8 / 2);
                for at in [67.0, 99.0] {
                    a.at = at;
                    a.key(Key::Char('X'));
                }
                a.key(Key::Char('Y'));
                (0..5).for_each(|_| _ = a.key(Key::Left));
                a.key(Key::Down);
                (0..2).for_each(|_| _ = a.key(Key::Left));
            }
            14 => {
                a.key(Key::Char('W'));
                keys(&mut a, "calm, slow, 25 minutes");
                a.key(Key::Enter);
            }
            15 => {
                a.set.room_name = "Kian".into();
                a.key(Key::Char('C'));
                choose(&mut a, "Open a room on this network");
                a.key(Key::Enter);
            }
            16 => {
                a.set.tube.all = true;
                a.show_page(Page::YouTube);
                a.key(Key::Char('/'));
                keys(&mut a, "night trains");
                a.key(Key::Enter);
            }
            4 => {
                a.accounts[0] = Account::In("Premium".into());
                a.key(Key::Char('/'));
                "night".chars().for_each(|c| _ = a.key(Key::Char(c)));
                a.key(Key::Enter);
            }
            5 => a.set.volume = 160,
            6 => a.vis = 6,
            7 => a.vis = 12,
            8 => a.vis = 10,
            9 => a.vis = 14,
            10 => a.vis = 16,
            11 => a.vis = 20,
            12 => a.vis = 23,
            3 => {
                let at = a.shelves.iter().position(|s| matches!(s.id, ListId::Own(_))).unwrap();
                a.open_list(at);
            }
            _ => {}
        }
        a.hear(Event::Say(String::new(), false));
        a
    };
    let themes: Vec<usize> = (0..THEMES.len()).filter(|i| !THEMES[*i].own && THEMES[*i].name != "Cover").collect();
    let (mut groups, mut signs) = (Vec::new(), BTreeMap::new());
    for quiet in [false, true] {
        let of: Vec<usize> = themes.iter().copied().filter(|i| THEMES[*i].quiet == quiet).collect();
        let mut classes: HashMap<Vec<String>, usize> = HashMap::new();
        let mut colors: Vec<Vec<String>> = Vec::new();
        let mut screens = Vec::new();
        for which in 0..17 {
            let mut a = make(which);
            let mut frames: Vec<Value> = Vec::new();
            let count = match which { 0 => 36, 6..=12 => 30, _ => 1 };
            // Three rounds of the same music first, so the last frame runs into the first.
            for n in 0..36 * 3 + count {
                let beat = (n % 9) as f32 / 9.0;
                let want: [f32; BANDS] = std::array::from_fn(|b| {
                    let k = b as f32 / BANDS as f32;
                    let turn = std::f32::consts::TAU * (n % 36) as f32 / 36.0;
                    let kick = (1.0 - beat).powi(2) * (1.0 - k * 2.2).max(0.0);
                    (0.24 + 0.5 * kick + 0.2 * (turn * (1.0 + (b % 4) as f32) + b as f32 * 1.7).sin() * (1.0 - k * 0.5)).clamp(0.05, 0.95)
                });
                a.advance(1000.0 / 15.0, &want);
                // The same beat as the drums of a song would give it, so the visualizers are as bright as with music.
                let fell = |every: usize, late: usize| (1.0 - ((n + every - late) % every) as f32 / 4.0).max(0.0);
                let parts = crate::dsp::Parts { kick: fell(9, 0), snare: fell(18, 9), hat: fell(9, 4), voice: 0.5, level: 0.8, light: 0.0, low: 0.55, mid: 0.5, high: 0.35 };
                a.beat(parts, [n % 9 == 0, n % 18 == 9, n % 9 == 4], 1000.0 / 15.0);
                for c in std::mem::take(&mut a.cmds) {
                    if let Cmd::Search(n, _) = c {
                        let found = |s: Service, v: [(&str, &str, u32); 7]| v.iter().enumerate().map(|(i, (title, artist, secs))| Track { service: s, id: format!("{s:?}{i}").into(), title: (*title).into(), artist: (*artist).into(), secs: *secs, cover: None }).collect::<Vec<_>>();
                        a.hear(Event::Found(n, Service::Spotify, Ok(found(Service::Spotify, [("Night Bus Home", "Pocket Radio", 214), ("All Night Diner", "Lift Music Club", 189), ("Nightjar", "Mira Vale", 247), ("Late Night Static", "Static Gardens", 203), ("One Night in June", "Kite Season", 231), ("Night Swimmers", "Harbour Lights", 258), ("The Night Ferry", "The Night Ferry", 196)]))));
                        a.hear(Event::Found(n, Service::YouTube, Ok(found(Service::YouTube, [("Night Market (live on the pier)", "Anaya Rao", 312), ("Night Bus Home (remix)", "Pocket Radio", 268), ("A night at Studio Nine, full set", "Lift Music Club", 2714), ("Nightjar (rehearsal)", "Mira Vale", 284), ("Raat Ki Rail (Night Train)", "Anaya Rao", 275), ("Midnight Saffron", "Kite Season", 222), ("Night Shift", "Low Tide Trio", 240)]))));
                    }
                    if let Cmd::Describe(l, songs) = &c {
                        let of = |t: &Track| SONGS.iter().position(|s| s.0 == &*t.title).map(|i| crate::mood::Mood { bpm: 74.0 + i as f64 * 2.0, energy: if matches!(i % 5, 1 | 3) { 0.8 } else { 0.1 }, voice: if i % 4 == 3 { 0.9 } else { 0.05 }, sure: 0.9, clear: 0.9, beat_at: 0.0 });
                        a.hear(Event::Described(Box::new(crate::mood::words::answer(l, songs, of, |_| false, true, 3))));
                    }
                    if let Cmd::Together(n, crate::together::Order::Open { .. }) = &c {
                        use crate::together::News;
                        // Nobody can take this for a real code.
                        a.hear(Event::Together(*n, News::Open("THIS-CODE-ISNT-REAL".into(), Vec::new())));
                        a.hear(Event::Together(*n, News::People(vec!["Kian".into(), "Mina".into(), "Tove".into(), "Sam".into()], 0)));
                        a.hear(Event::Say(String::new(), false));
                    }
                    if let Cmd::Tube(n, ..) = &c {
                        use crate::tube::{Answer, Entry, Mark, Video};
                        let mut entries = vec![Entry::Channel { id: "c".into(), name: "Night Train Diaries".into(), about: "48K subscribers".into() }, Entry::List { id: "l".into(), name: "Whole journeys by night".into(), about: "31 videos".into() }];
                        entries.extend([("Night train over the pass, no talking", "Night Train Diaries", 11_460, "2 years ago", "1.2M views"), ("Why night trains came back", "The Slow Map", 1_122, "8 months ago", "640K views"), ("I slept in the cheapest berth", "Wren on Rails", 1_395, "3 weeks ago", "212K views"), ("Rain on a sleeping car, 8 hours", "Quiet Corner", 28_800, "1 year ago", "3.4M views"), ("The cook of the night express", "Small Jobs", 1_810, "5 months ago", "95K views"), ("A talk with a night train driver", "The Long Shift", 4_275, "4 years ago", "178K views"), ("Building a model sleeper carriage", "Bench and Glue", 2_260, "1 month ago", "54K views"), ("Night trains explained in 12 minutes", "The Slow Map", 728, "2 months ago", "301K views"), ("Last night train of the winter", "Wren on Rails", 1_940, "1 year ago", "88K views"), ("Station sounds after midnight", "Quiet Corner", 7_200, "6 months ago", "430K views")].into_iter().enumerate().map(|(i, (title, by, secs, age, views))| Entry::Video(Video { track: Track { service: Service::YouTube, id: format!("v{i}").into(), title: title.into(), artist: by.into(), secs, cover: None }, age: age.into(), views: views.into(), mark: Mark::None })));
                        a.hear(Event::Tube(*n, Ok(Answer { name: String::new(), entries, more: Some("more".into()) })));
                    }
                    if let Cmd::Lyrics(t) = c {
                        a.hear(Event::Lyrics(t, Ok(Lyrics::Timed(["Lanterns on the water", "drifting one by one", "", "Somebody is singing", "at the far side of the bay", "and the boats all turn to listen", "", "Hold the light a little higher", "we are nearly home", "", "Lanterns on the water", "carry us along", "past the sleeping harbour", "to the end of this song"].iter().enumerate().map(|(i, t)| Line { at: 40.0 + i as f32 * 6.0, text: t.to_string() }).collect()))));
                    }
                }
                a.at = 83.0;
                a.shown = 83.0;
                if n < 36 * 3 {
                    continue;
                }
                let all: Vec<Screen> = of.iter().map(|i| { a.theme = *i; draw(&a, true) }).collect();
                let (mut text, mut runs, mut pics): (String, Vec<[usize; 2]>, Vec<Value>) = Default::default();
                let hex = |c: super::theme::Color| c.map_or(String::new(), |c| format!("{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
                for i in 0..all[0].cells.len() {
                    let cell = &all[0].cells[i];
                    let key: Vec<String> = all.iter().map(|s| { let p = s.cells[i].pen; hex(p.fg) + &hex(p.bg) + if p.bold { "b" } else { "" } }).collect();
                    let class = *classes.entry(key.clone()).or_insert_with(|| { colors.push(key); colors.len() - 1 });
                    match runs.last_mut() { Some(r) if r[1] == class => r[0] += 1, _ => runs.push([1, class]) }
                    match &cell.glyph {
                        Glyph::Ch(c) => text.push(*c),
                        Glyph::Pic(p, w, rows, row) => {
                            text.push(' ');
                            let name = match p { Pic::Line(n, _, 0) => format!("Line {n}"), Pic::Line(n, _, l) => format!("Line {n} {l}"), Pic::Wedge(i, n, on, _) => format!("Wedge {i} {n} {on}"), Pic::Cover(..) => "Cover".into(), p => format!("{p:?}") };
                            if !name.contains(' ') && name != "Cover" {
                                signs.entry(name.clone()).or_insert_with(|| super::pic::sample(*p, 48).concat().iter().map(|b| format!("{b:02x}")).collect::<String>());
                            }
                            pics.push(json!([i % 160, i / 160, name, w, rows, row, class]));
                        }
                        _ => text.push(' '),
                    }
                }
                frames.push(json!({"text": text, "runs": runs.concat(), "pics": pics}));
            }
            screens.push(json!(frames));
        }
        groups.push(json!({"themes": of.iter().map(|i| {
            use super::theme::{HUES, Role};
            let roles = [Role::Bg, Role::Pane, Role::Fg, Role::Dim, Role::Line, Role::Accent].iter().chain(&HUES).map(|r| THEMES[*i].get(*r).map_or(String::new(), |c| c.map(|v| format!("{v:02x}")).concat())).collect::<Vec<_>>();
            json!([THEMES[*i].name, THEMES[*i].note, THEMES[*i].light(), *i < super::theme::OURS, roles])
        }).collect::<Vec<_>>(), "colors": colors, "screens": screens}));
    }
    std::fs::write(std::env::var("SCREENS").unwrap(), json!({"w": 160, "h": 42, "dots": make(0).dots, "groups": groups, "signs": signs}).to_string()).unwrap();
}

/// Two seconds into a made-up song: what the visualizers are given.
fn music(t: f32, loud: f32, see: impl FnOnce(&vis::Scene)) {
    let band = |t: f32| -> [f32; BANDS] {
        std::array::from_fn(|b| {
            let k = b as f32 / BANDS as f32;
            let kick = (1.0 - (t / 500.0).fract()).powi(2) * (1.0 - k * 2.2).max(0.0);
            (loud * (0.25 + 0.5 * kick + 0.22 * (t / 380.0 * (1.0 + (b % 4) as f32) + b as f32 * 1.7).sin() * (1.0 - k * 0.5))).clamp(0.0, 1.0)
        })
    };
    let past: std::collections::VecDeque<_> = (0..80).map(|i| band((t - i as f32 * 60.0).max(0.0))).collect();
    let wave = std::array::from_fn(|i| (i as f32 * 0.11 + t / 90.0).sin() * 0.8);
    let mut hits = Vec::new();
    for (drum, every, late) in [(0, 500.0, 0.0), (1, 1000.0, 500.0), (2, 250.0, 125.0)] {
        hits.extend((0..12).map(|i| (drum, (t - late).rem_euclid(every) + i as f32 * every, loud)).filter(|_| loud > 0.0));
    }
    let hit = |every: f32, late: f32| loud * (1.0 - (t - late).rem_euclid(every) / 250.0).max(0.0);
    let parts = crate::dsp::Parts { kick: hit(500.0, 0.0), snare: hit(1000.0, 500.0), hat: hit(250.0, 125.0), voice: loud * 0.5, level: loud, light: loud, low: loud * 0.6, mid: loud * 0.5, high: loud * 0.3 };
    let now = band(t);
    see(&vis::Scene { t, band: &now, peak: &now, vu: [loud * (0.5 + 0.3 * (t / 210.0).sin()), loud * 0.6], past: &past, title: "Paper Lanterns", artist: "The Night Ferry", done: 0.4, parts, hits: &hits, wave: &wave, travel: t });
}

#[test]
fn every_visualizer_fits_any_window_and_shows_the_music() {
    for (which, (name, _)) in vis::NAMES.iter().enumerate() {
        for (w, h) in [(4, 2), (5, 3), (9, 30), (38, 8), (47, 12), (160, 3), (160, 40)] {
            for loud in [0.0, 0.6, 1.0] {
                let mut s = Screen::new(w + 2, h + 2, Default::default(), false);
                music(2130.0, loud, |a| vis::draw(which, &mut s, 1, 1, w, h, &super::theme::THEMES[0], super::theme::THEMES[0].get(super::theme::Role::Bg), a));
                // It stays inside its place.
                let blank = Screen::new(w + 2, h + 2, Default::default(), false);
                for i in (0..s.cells.len()).filter(|i| [0, w + 1].contains(&(i % (w + 2))) || [0, h + 1].contains(&(i / (w + 2)))) {
                    assert!(s.cells[i] == blank.cells[i], "{name} drew outside {w}x{h}");
                }
            }
        }
        let shot = |t: f32, loud: f32| {
            let mut s = Screen::new(47, 12, Default::default(), false);
            music(t, loud, |a| vis::draw(which, &mut s, 0, 0, 47, 12, &super::theme::THEMES[0], super::theme::THEMES[0].get(super::theme::Role::Bg), a));
            s
        };
        assert!(shot(2130.0, 0.8).cells != shot(2130.0, 0.1).cells, "{name} doesn't follow how loud it is");
        assert!(shot(2130.0, 0.8).cells != shot(2330.0, 0.8).cells, "{name} stands still");
    }
}

#[test]
fn the_visualizer_changes_by_itself_when_asked() {
    let play = |turns: &str, ms: f64| {
        let mut a = app();
        a.set.visualizer_turns = turns.into();
        a.w = 160;
        a.h = 42;
        a.key(Key::Enter);
        for c in std::mem::take(&mut a.cmds) {
            if let Cmd::Start(t, _) = c {
                a.hear(Event::Started(t));
            }
        }
        let first = a.vis;
        (0..(ms / 100.0) as usize).for_each(|_| a.advance(100.0, &[0.4; BANDS]));
        (first, a.vis, a.set.visualizer.clone())
    };
    assert_eq!(play("never", 65_000.0), (0, 0, "Bars".into()));
    assert_eq!(play("song", 65_000.0), (7, 7, vis::NAMES[7].0.into()));
    assert_ne!(play("time", 65_000.0).1, 0);
    // Every one has its turn.
    let seen: std::collections::HashSet<usize> = (0..vis::NAMES.len()).map(|i| i * 7 % vis::NAMES.len()).collect();
    assert_eq!(seen.len(), vis::NAMES.len());
}

/// Every visualizer at two moments, for looking at, and how long each takes. Needs LOOK, the file to write.
#[test]
#[ignore]
fn look_at_the_visualizers() {
    use serde_json::json;
    let mut all = Vec::new();
    for (which, (name, _)) in vis::NAMES.iter().enumerate() {
        for (w, h, t) in [(47, 12, 2040.0), (47, 12, 2260.0), (120, 30, 2130.0)] {
            let mut s = Screen::new(w, h, Default::default(), false);
            let from = std::time::Instant::now();
            music(t, 0.85, |a| vis::draw(which, &mut s, 0, 0, w, h, &super::theme::THEMES[0], super::theme::THEMES[0].get(super::theme::Role::Bg), a));
            println!("{name} {w}x{h} {:?}", from.elapsed());
            all.push(json!({"name": name, "w": w, "cells": s.cells.iter().map(|c| (if let Glyph::Ch(c) = c.glyph { c } else { ' ' }, c.pen.fg)).collect::<Vec<_>>()}));
        }
    }
    std::fs::write(std::env::var("LOOK").unwrap(), json!(all).to_string()).unwrap();
}

/// Everything the left and the middle say.
fn words(a: &App) -> String {
    (0..2).flat_map(|p| a.rows(p)).map(|r| match r {
        Row::Do(_, t, _) | Row::Note(t) | Row::Warn(t) | Row::Service(_, t) | Row::Head(t, _) => t + "\n",
        Row::Account(_, a, b) => format!("{a} {b}\n"),
        _ => String::new(),
    }).collect()
}

#[test]
fn a_list_of_apple_music_opens_from_its_link_and_is_kept() {
    let mut a = app();
    let key = "apple:us/album/1440783617";
    a.paste("https://music.apple.com/us/album/nevermind/1440783617");
    assert!(a.is_link() && words(&a).contains("Open this Apple Music album"), "{}", words(&a));
    a.key(Key::Enter);
    assert!(a.cmds.contains(&Cmd::Load(ListId::Apple(key.into()))) && a.mode == Mode::List);
    let songs: Vec<Track> = (0..3).map(|i| t(Service::Apple, i)).collect();
    a.hear(Event::Loaded(ListId::Apple(key.into()), Ok(List { from: String::new(), name: "Nevermind".into(), tracks: songs })));
    assert!(a.library.playlists.contains(&(key.into(), "Nevermind".into())) && a.list.tracks.len() == 3);
    // It has a group of its own, which folds and is kept folded.
    let at = left(&a, |r| matches!(r, Row::Fold(3))).unwrap();
    assert!(matches!(a.rows(0)[at + 1], Row::Shelf(i) if a.shelves[i].name == "Nevermind"));
    a.click(Act::Focus(0), 0.0);
    a.sel[0] = at;
    a.key(Key::Left);
    assert!(a.set.closed_apple && a.set.closed == [false; 3] && !a.rows(0).iter().any(|r| matches!(r, Row::Shelf(i) if a.shelves[*i].name == "Nevermind")));
    a.key(Key::Right);
    // After a start it is there again.
    let b = App::new(Settings::default(), a.library.clone(), 1);
    assert!(left(&b, |r| matches!(r, Row::Fold(3))).is_some());
    // Its songs are heard from YouTube, and the screen says so.
    a.click(Act::Focus(1), 0.0);
    a.key(Key::Enter);
    answer(&mut a);
    assert!(a.heard_from(a.now().unwrap()).is_none(), "nothing is named before the engine knows");
    a.apple.from = Some((a.now().unwrap().id.clone(), Service::YouTube));
    a.borrow(true);
    assert!(a.now().unwrap().service == Service::Apple && a.msg.contains("Apple's own sound") && a.heard_from(a.now().unwrap()) == Some(Service::YouTube));
    // A jump goes to the same song.
    a.cmds.clear();
    a.jump(30.0);
    assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Seek(s) if *s == 30.0)), "{:?}", a.cmds);
    // After a restart it waits where it was, with its cover asked for, and plays from there.
    let text = serde_json::to_string(&a.session()).unwrap();
    let mut b = app();
    b.restore(serde_json::from_str(&text).unwrap());
    let now = b.now().unwrap().clone();
    assert!(now.service == Service::Apple && now == *a.now().unwrap() && b.at == 30.0 && b.heard_from(&now).is_none());
    assert!(b.cmds.iter().any(|c| matches!(c, Cmd::Cover(t) if *t == now)));
    b.set_playing(true);
    assert!(b.cmds.iter().any(|c| matches!(c, Cmd::Start(t, s) if *t == now && *s == 30.0)), "{:?}", b.cmds);
}

#[test]
fn two_links_of_apple_music_are_not_searched_for_ever() {
    for text in ["https://music.apple.com/us/album/x/1 https://music.apple.com/us/album/y/2", "geo.music.apple.com/us/song/x/1 please"] {
        let mut a = app();
        a.paste(text);
        let cmds = asked(&mut a, 3000.0);
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::Search(..) | Cmd::Hint(..))), "{cmds:?}");
        assert!(words(&a).contains("Paste one link at a time.") && !a.waiting(), "{}", words(&a));
    }
}

#[test]
fn a_kept_login_can_always_be_forgotten() {
    let mut a = app();
    a.apple.kept = true;
    a.show_page(Page::Settings);
    keys(&mut a, "i");
    assert!(words(&a).contains("Forget the Apple Music login") && !words(&a).contains("Sign in to Apple Music"));
    press(&mut a, Job::AppleOut);
    assert!(a.cmds.contains(&Cmd::SignOut(Service::Apple)) && !a.msg.contains("forgot"), "not before it is done");
    a.hear(Event::AppleForgot(Err("It couldn't be deleted.".into())));
    assert!(a.bad && a.msg == "It couldn't be deleted." && words(&a).contains("Forget the Apple Music login"));
    a.hear(Event::AppleForgot(Ok(())));
    assert!(a.msg.contains("forgot") && !words(&a).contains("Forget the Apple Music login"));
}

#[test]
fn a_song_of_apple_music_is_found_by_its_link() {
    for premium in [false, true] {
        let mut a = app();
        if premium {
            a.hear(Event::Account(Service::Spotify, Account::In("me".into())));
        }
        a.paste("https://music.apple.com/us/album/nevermind/1440783617?i=1440783625");
        let cmds = asked(&mut a, 400.0);
        let n = cmds.iter().find_map(|c| if let Cmd::Search(n, _) = c { Some(*n) } else { None }).unwrap();
        assert!(words(&a).contains("SONG FROM YOUR LINK") && words(&a).contains("Open the album it belongs to") && a.waiting());
        a.hear(Event::Found(n, Service::YouTube, Ok(vec![t(Service::Apple, 1)])));
        a.key(Key::Enter);
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(s, _) if s.service == Service::Apple)), "{:?}", a.cmds);
    }
}

#[test]
fn without_a_token_nothing_speaks_of_signing_in_to_apple_music() {
    let mut a = app();
    let pages = |a: &mut App| {
        let mut all = String::new();
        for p in [Page::Home, Page::Playlists, Page::Settings] {
            a.show_page(p);
            all += &words(a);
        }
        keys(a, "i");
        all + &words(a)
    };
    let all = pages(&mut a);
    assert!(all.contains("Apple Music links and library files") && all.contains("Export Library"));
    for l in all.lines().filter(|l| l.contains("Apple")) {
        assert!(!l.contains("ign in") && !l.contains("signed") && !l.contains("login") && !l.contains("untested"), "{l}");
    }
    assert!(left(&a, |r| matches!(r, Row::Fold(3))).is_none());
    // With one it is there, and called untested.
    a.apple.can = true;
    assert!(pages(&mut a).contains("Sign in to Apple Music (untested)") && left(&a, |r| matches!(r, Row::Do(Job::SignIn(3), ..))).is_some());
    press(&mut a, Job::AppleIn);
    assert!(a.cmds.contains(&Cmd::SignIn(Service::Apple, None)) && words(&a).contains("Finish in the browser"));
    a.hear(Event::Account(Service::Apple, Account::Failed("The window was closed.".into())));
    assert!(a.bad && a.msg == "Apple Music: The window was closed." && words(&a).contains("Sign in to Apple Music (untested)"));
    press(&mut a, Job::AppleIn);
    a.hear(Event::Shelves(Service::Apple, Ok(vec![(ListId::Apple("apple:me/loved".into()), "Loved songs".into())])));
    a.hear(Event::Account(Service::Apple, Account::In(String::new())));
    a.hear(Event::AppleKept(true));
    assert!(a.msg == "Signed in to Apple Music." && a.group(3).count() == 1);
    press(&mut a, Job::AppleOut);
    assert!(a.cmds.contains(&Cmd::SignOut(Service::Apple)) && a.group(3).count() == 0);
}
