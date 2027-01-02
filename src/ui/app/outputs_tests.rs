use super::*;
use crate::buds::link::{Heard, News, No, View};
use crate::buds::output::Output;
use crate::buds::{Charge, Control};
use crate::ui::draw::draw;

fn track() -> Track {
    Track { service: Service::YouTube, id: "a".into(), title: "A song".into(), artist: "x".into(), secs: 300, cover: None }
}

/// A song plays.
fn app() -> App {
    let mut a = App::new(Settings::default(), Library::default(), 1);
    a.clock = 10_000;
    a.resize(120, 42);
    let p = a.queue.pick_single(&track());
    a.play(p);
    a.hear(Event::Started(track()));
    assert!(a.sounding());
    a.cmds.clear();
    a.msg.clear();
    a
}

fn view() -> View {
    let heard = |percent| Some(Heard { charge: Charge { percent, charging: false }, at: 10_000 });
    let o = Output { id: "id".into(), kind: Kind::Buds, name: "Buds".into(), address: Some(7), services: vec![], product: None, battery: None };
    View { output: Some(o), line: Line::On, parts: [heard(80), heard(75), None, None], worn: Some([true, true]), controls: vec![noise(Some(0))], ..View::default() }
}

fn noise(now: Option<usize>) -> Control {
    Control { what: What::Noise, choices: vec!["Off", "Noise cancelling", "Transparency"], now }
}

fn tell(a: &mut App, v: &View) {
    a.hear(Event::Buds(News::View(Box::new(v.clone()))));
}

fn wear(a: &mut App, worn: [bool; 2], after: f64) {
    a.t += after;
    tell(a, &View { worn: Some(worn), ..view() });
}

#[test]
fn an_earphone_taken_out_pauses_and_goes_on() {
    let mut a = app();
    wear(&mut a, [true, true], 0.0);
    wear(&mut a, [true, false], 5000.0);
    assert!(!a.sounding() && a.cmds.contains(&Cmd::Pause(true)) && a.msg.contains("took an earphone out"), "{}", a.msg);
    // The earphones' own key for the same thing isn't taken for a wish.
    assert!(a.ears_echo());
    a.cmds.clear();
    wear(&mut a, [true, true], 5000.0);
    assert!(a.sounding() && a.cmds.contains(&Cmd::Pause(false)));
    // Anything that is pressed leaves the rest to the user.
    type Do = fn(&mut App);
    let all: [(&str, Do); 5] = [("a key", |a| a.key(Key::Down)), ("a click", |a| a.click(crate::ui::app::Act::Key(Key::Char('U')), 0.0)), ("a media key", |a| a.set_playing(false)), ("a jump", |a| a.jump(5.0)), ("the other output", |a| a.output_moved(Halt::No, None))];
    for (name, press) in all {
        wear(&mut a, [true, true], 5000.0);
        wear(&mut a, [false, true], 5000.0);
        assert!(!a.sounding(), "{name}");
        press(&mut a);
        wear(&mut a, [true, true], 5000.0);
        assert!(!a.sounding(), "{name}");
        a.set_playing(true);
    }
    // Switched off.
    a.set_change(SetRow::EarOut, 1);
    assert!(!a.set.habits.ears && a.cmds.contains(&Cmd::Habits) && a.cmds.contains(&Cmd::Save));
    wear(&mut a, [true, true], 5000.0);
    wear(&mut a, [false, false], 5000.0);
    assert!(a.sounding());
}

#[test]
fn a_song_that_is_still_getting_ready_waits_too() {
    let mut a = app();
    wear(&mut a, [true, true], 0.0);
    let t = Track { id: "b".into(), ..track() };
    let p = a.queue.pick_single(&t);
    a.play(p);
    wear(&mut a, [false, false], 5000.0);
    assert!(!a.sounding() && !a.means_to_play());
    wear(&mut a, [true, true], 5000.0);
    a.hear(Event::Started(t));
    assert!(a.sounding());
}

#[test]
fn headphones_that_are_gone_pause_and_space_goes_on() {
    let mut a = app();
    a.output_moved(Halt::Gone, None);
    assert!(!a.sounding() && a.cmds == [Cmd::Pause(true)] && a.msg.contains("headphones are gone"), "{}", a.msg);
    // Nothing is said when nothing played.
    a.msg.clear();
    a.cmds.clear();
    a.output_moved(Halt::Gone, None);
    assert!(a.msg.is_empty() && a.cmds.is_empty());
    a.key(Key::Char(' '));
    assert!(a.sounding());
    a.output_moved(Halt::No, None);
    assert!(a.sounding());
    a.output_moved(Halt::Unsure, None);
    assert!(!a.sounding() && a.msg.starts_with("Paused: Windows doesn't answer"));
    // Without the switch it goes on by itself once Windows answers.
    a.key(Key::Char(' '));
    a.set.habits.gone = false;
    a.cmds.clear();
    a.output_moved(Halt::Unsure, None);
    assert!(a.sounding() && a.cmds.is_empty() && a.msg.starts_with("Windows doesn't answer"), "{}", a.msg);
}

#[test]
fn each_output_brings_its_volume_back() {
    let mut a = app();
    a.set.volume = 150;
    a.output_moved(Halt::No, Some("one".into()));
    assert!(a.cmds.is_empty() && a.set.habits.last.is_none(), "off by itself");
    a.set_change(SetRow::Apart, 1);
    a.output_moved(Halt::No, Some("one".into()));
    assert_eq!(a.set.volume, 150);
    a.cmds.clear();
    a.output_moved(Halt::No, Some("two".into()));
    assert!(a.set.volume == 100 && a.cmds == [Cmd::Volume(100), Cmd::Equalizer, Cmd::Surround, Cmd::Save], "{:?}", a.cmds);
    a.volume(30);
    a.set.equalizer.on = !a.set.equalizer.on;
    let eq = a.set.equalizer.clone();
    a.output_moved(Halt::No, Some("one".into()));
    assert!(a.set.volume == 150 && a.set.equalizer != eq);
    // It stays muted when it was.
    a.muted = true;
    a.cmds.clear();
    a.output_moved(Halt::No, Some("two".into()));
    assert!(a.set.volume == 30 && a.set.equalizer == eq && a.cmds.contains(&Cmd::Volume(0)));
}

fn page(a: &App) -> String {
    a.rows(1).iter().filter_map(|r| match r {
        Row::Note(t) | Row::Warn(t) | Row::Do(_, t, _) | Row::Head(t, _) => Some(t.as_str()),
        _ => None,
    }).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_page_says_how_long_the_battery_lasts() {
    let mut a = app();
    tell(&mut a, &view());
    a.key(Key::Char('U'));
    let rows = a.rows(1).len();
    assert!(page(&a).contains("Lasts   not known yet"), "{}", page(&a));
    let at = |p: u8, t: u64| Some(Heard { charge: Charge { percent: p, charging: false }, at: t });
    let mut v = view();
    for m in 0..=20 {
        a.clock = 10_000 + m * 120;
        (v.parts[0], v.parts[1]) = (at(80 - m as u8 / 4, a.clock), at(75 - m as u8 / 2, a.clock));
        tell(&mut a, &v);
    }
    // The right one: 65 left, 1 in 4 minutes.
    assert!(page(&a).contains("Lasts   about 4 h"), "{}", page(&a));
    assert_eq!(a.rows(1).len(), rows, "nothing moves");
    v.parts[1] = Some(Heard { charge: Charge { percent: 65, charging: true }, at: a.clock });
    tell(&mut a, &v);
    assert!(page(&a).contains("Lasts   charging"));
    a.hear(Event::Buds(News::Moved { was: None, now: None }));
    tell(&mut a, &view());
    assert!(page(&a).contains("Lasts   not known yet"));
    // The number that Windows knows.
    v = View { output: view().output.map(|o| Output { battery: Some(90), ..o }), ..View::default() };
    for m in 0..=40 {
        a.clock += 60;
        v.output.as_mut().unwrap().battery = Some(90 - m / 20 * 10);
        tell(&mut a, &v);
        a.advance(30.0, &[0.0; BANDS]);
    }
    assert!(page(&a).contains("Lasts   about 2 h"), "{}", page(&a));
}

#[test]
fn two_numbers_for_one_battery_are_not_mixed() {
    let mut a = app();
    // The headphones say 73, and Windows 70 whenever their own connection is gone.
    let (mut own, mut windows) = (view(), view());
    (own.parts, windows.parts) = ([None; 4], [None; 4]);
    windows.output.as_mut().unwrap().battery = Some(70);
    own.output = windows.output.clone();
    for m in 0..=40 {
        a.clock += 60;
        let exact = 76 - (m / 13) as u8;
        own.parts[3] = Some(Heard { charge: Charge { percent: exact, charging: false }, at: a.clock });
        tell(&mut a, if m == 39 { &windows } else { &own });
        a.advance(30.0, &[0.0; BANDS]);
    }
    let left = a.lasts_row(Some(70)).unwrap();
    assert!(left.contains("about 16 h"), "73 left, 1 in 13 minutes: {left}");
    tell(&mut a, &windows);
    a.advance(30.0, &[0.0; BANDS]);
    assert!(a.lasts_row(Some(70)).unwrap().contains("not known yet"));
}

#[test]
fn one_key_goes_to_the_next_noise_control() {
    let mut a = app();
    let mut v = view();
    tell(&mut a, &v);
    a.cmds.clear();
    a.key(Key::Char('F'));
    assert_eq!(a.cmds, [Cmd::Buds(Order::Set(What::Noise, 1))]);
    assert_eq!(a.msg, "Switching the noise control...");
    // News from before the switch says nothing.
    tell(&mut a, &v);
    assert_eq!(a.msg, "Switching the noise control...");
    v.controls = vec![noise(Some(1))];
    tell(&mut a, &v);
    assert_eq!(a.msg, "Noise control: noise cancelling.");
    a.key(Key::Char('F'));
    a.cmds.clear();
    a.hear(Event::Buds(News::Unheeded(What::Noise)));
    assert!(a.msg.starts_with("Not changed."));
    a.key(Key::Char('F'));
    assert_eq!(a.cmds, [Cmd::Buds(Order::Set(What::Noise, 0))], "past the one that couldn't be had");
    // AirPods through PodPC never tell.
    (v.line, v.controls) = (Line::Listening, vec![noise(None)]);
    a.hear(Event::Buds(News::Moved { was: None, now: None }));
    tell(&mut a, &v);
    a.cmds.clear();
    for _ in 0..3 {
        a.key(Key::Char('F'));
        a.hear(Event::Buds(News::Handed));
        tell(&mut a, &v);
    }
    assert_eq!(a.cmds, [1, 2, 0].map(|n| Cmd::Buds(Order::Set(What::Noise, n))));
}

#[test]
fn the_key_says_why_it_can_do_nothing() {
    let mut a = app();
    let mut try_it = |v: &View, says: &str| {
        tell(&mut a, v);
        a.cmds.clear();
        a.key(Key::Char('F'));
        assert!(a.cmds.is_empty() && a.msg.contains(says) && a.msg.chars().count() < 70, "{says}: {}", a.msg);
    };
    try_it(&View::default(), "No headphones");
    let mut v = view();
    v.output.as_mut().unwrap().address = None;
    try_it(&v, "Only Bluetooth");
    for (line, says) in [(Line::Off, "alone"), (Line::None, "doesn't know"), (Line::Connecting, "Still connecting"), (Line::Waiting(No::Refused), "no connection"), (Line::Listening, "AirPods"), (Line::On, "haven't told")] {
        try_it(&View { line, controls: vec![], ..view() }, says);
    }
    try_it(&View { controls: vec![Control { what: What::Noise, choices: vec!["Off"], now: Some(0) }], ..view() }, "only one");
}

#[test]
fn paired_ones_are_connected_from_the_page() {
    let mut a = app();
    tell(&mut a, &view());
    a.key(Key::Char('U'));
    a.cmds.clear();
    a.advance(600.0, &[0.0; BANDS]);
    assert!(a.cmds.contains(&Cmd::Near(near::Order::Look)));
    let above = page(&a);
    let n = |address, name: &str, connected| Near { address, name: name.into(), kind: Kind::Buds, connected };
    a.hear(Event::Near(near::News::All(vec![n(7, "Buds", true), n(8, "Others", false)])));
    assert!(page(&a).starts_with(&above), "it comes below everything else");
    assert!(page(&a).contains("Buds: connected\nOthers: not connected"), "{}", page(&a));
    a.advance(600.0, &[0.0; BANDS]);
    a.cmds.clear();
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Buds(BudsJob::Near(8)), ..))).unwrap();
    a.key(Key::Enter);
    assert!(a.cmds == [Cmd::Near(near::Order::Turn(8, true))] && page(&a).contains("Others: connecting..."));
    a.key(Key::Enter);
    assert_eq!(a.cmds.len(), 1, "one at a time");
    a.hear(Event::Near(near::News::Done(8, true, Err(Why::Nothing))));
    assert!(a.msg.contains("didn't connect") && page(&a).contains("Others: not connected"));
    // Windows hangs: it is told, and the late answer is no news.
    a.key(Key::Enter);
    a.advance(HANGS + 1.0, &[0.0; BANDS]);
    assert!(a.msg.contains("Windows didn't answer"), "{}", a.msg);
    a.msg.clear();
    a.hear(Event::Near(near::News::Done(8, true, Ok(()))));
    assert!(a.msg.is_empty());
    // The page fits at every size.
    for w in [64, 84, 120] {
        a.resize(w, 30);
        assert!(!draw(&a, true).hits.is_empty() && !draw(&a, false).hits.is_empty());
    }
}

/// Prints the page and the settings at 84 columns. cargo test print_outputs -- --ignored --nocapture
#[test]
#[ignore]
fn print_outputs() {
    let mut a = app();
    a.resize(84, 44);
    tell(&mut a, &view());
    a.key(Key::Char('U'));
    let n = |address, name: &str, connected| Near { address, name: name.into(), kind: Kind::Buds, connected };
    a.hear(Event::Near(near::News::All(vec![n(7, "Buds", true), n(8, "Others", false)])));
    a.advance(600.0, &[0.0; BANDS]);
    let print = |a: &App| {
        let s = draw(a, false);
        (0..s.h).for_each(|y| println!("{}", s.row(y)));
    };
    print(&a);
    a.key(Key::Esc);
    a.show_page(Page::Settings);
    a.advance(600.0, &[0.0; BANDS]);
    print(&a);
}
