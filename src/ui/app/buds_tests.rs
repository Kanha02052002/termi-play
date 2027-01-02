use super::*;
use crate::buds::output::Output;
use crate::ui::draw::draw;
use crate::ui::paint::Screen;

fn app(w: usize, h: usize) -> App {
    let mut a = App::new(Settings::default(), Library::default(), 1);
    a.clock = 10_000;
    a.resize(w, h);
    a
}

fn output(kind: Kind, name: &str, battery: Option<u8>) -> Output {
    let wireless = matches!(kind, Kind::Wireless | Kind::Buds);
    Output { id: "id".into(), kind, name: name.into(), address: wireless.then_some(0xabcdef), services: vec![], product: None, battery }
}

fn heard(percent: u8, at: u64) -> Option<Heard> {
    Some(Heard { charge: Charge { percent, charging: false }, at })
}

fn noise(now: Option<usize>) -> Control {
    Control { what: What::Noise, choices: vec!["Off", "Noise cancelling", "Transparency"], now }
}

fn buds() -> View {
    View { output: Some(output(Kind::Buds, "CMF Buds", None)), line: Line::On, parts: [heard(80, 9_990), heard(75, 9_990), heard(60, 9_990), None], controls: vec![noise(Some(0))], ..View::default() }
}

fn tell(a: &mut App, v: View) {
    a.hear(Event::Buds(News::View(Box::new(v))));
}

fn page(a: &App) -> String {
    a.rows(1).iter().filter_map(|r| match r {
        Row::Note(t) | Row::Warn(t) | Row::Do(_, t, _) | Row::Head(t, _) => Some(t.as_str()),
        _ => None,
    }).collect::<Vec<_>>().join(" ")
}

fn last(s: &Screen) -> String {
    s.row(s.h - 1)
}

fn places(s: &Screen) -> Vec<(usize, usize, usize)> {
    s.hits.iter().filter(|h| h.act == Act::Key(Key::Char('U'))).map(|h| (h.x, h.y, h.w)).collect()
}

#[test]
fn the_last_line_shows_the_output_at_one_place() {
    for (w, h) in [(64, 18), (84, 24), (100, 28), (120, 30), (209, 52)] {
        for pics in [true, false] {
            let mut a = app(w, h);
            assert!(places(&draw(&a, pics)).is_empty(), "nothing is known yet");
            let mut v = buds();
            tell(&mut a, v.clone());
            let s = draw(&a, pics);
            let at = places(&s);
            assert_eq!(at.len(), 1);
            assert!(last(&s).contains("? all keys"), "{}", last(&s));
            assert_eq!(last(&s).contains("L  80 R  75 case  60"), w >= 100, "{w}: {}", last(&s));
            assert!(pics || last(&s).contains("earbuds"));
            // Other numbers, unknown ones, typing and other pages don't move it.
            v.parts = [heard(100, 9_990), None, heard(5, 1), None];
            tell(&mut a, v.clone());
            assert_eq!(places(&draw(&a, pics)), at);
            assert!(w < 100 || last(&draw(&a, pics)).contains("L 100 R   - case   5"));
            (v.parts, v.output) = ([None; 4], Some(output(Kind::Buds, "CMF Buds", Some(70))));
            tell(&mut a, v);
            assert_eq!(places(&draw(&a, pics)), at);
            assert!(w < 100 || last(&draw(&a, pics)).contains("battery  70%"));
            a.key(Key::Char('/'));
            assert_eq!(places(&draw(&a, pics)), at, "{w} while typing");
            a.key(Key::Esc);
            a.key(Key::Char('?'));
            assert_eq!(places(&draw(&a, pics)), at);
        }
    }
}

#[test]
fn every_kind_has_its_word_and_speakers_take_little_room() {
    for (kind, word) in [(Kind::Speakers, "speakers"), (Kind::Wired, "wired"), (Kind::Usb, "USB"), (Kind::Screen, "screen"), (Kind::Wireless, "wireless"), (Kind::Buds, "earbuds"), (Kind::Other, "output")] {
        let mut a = app(120, 30);
        tell(&mut a, View { output: Some(output(kind, "Name", None)), ..View::default() });
        assert!(last(&draw(&a, false)).contains(word));
        let wireless = matches!(kind, Kind::Wireless | Kind::Buds);
        assert_eq!(places(&draw(&a, true))[0].2, if wireless { 23 } else { 2 });
        assert_eq!(last(&draw(&a, true)).contains("Name"), wireless);
        a.key(Key::Char('U'));
        assert!(a.mode == Mode::Buds && page(&a).contains("Name") && a.cmds.contains(&Cmd::Buds(Order::Again)));
    }
}

#[test]
fn an_old_number_says_when_it_was_heard() {
    let mut a = app(160, 42);
    let mut v = buds();
    v.parts[2] = heard(60, 10_000 - 12 * 60);
    v.worn = Some([true, false]);
    tell(&mut a, v.clone());
    a.key(Key::Char('U'));
    let p = page(&a);
    assert!(p.contains("Left     80%, in your ear") && p.contains("Right    75%, taken out") && p.contains("Case     60%, heard 12 minutes ago"), "{p}");
    assert!(a.buds_sign().unwrap().sides.unwrap()[2].unwrap().old);
    v.parts[2] = None;
    tell(&mut a, v.clone());
    assert!(page(&a).contains("only while the case is open"));
    // What Windows knows, for the others.
    (v.parts, v.controls, v.line, v.output) = ([None; 4], vec![], Line::None, Some(output(Kind::Wireless, "Other", Some(70))));
    tell(&mut a, v);
    let p = page(&a);
    assert!(p.contains("Battery  70%, as Windows knows it") && p.contains("sends nothing to it") && !p.contains("Connect to the headphones"), "{p}");
}

fn row(a: &App, j: BudsJob) -> usize {
    a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Buds(k), ..) if *k == j)).unwrap_or_else(|| panic!("no row for {j:?}: {}", page(a)))
}

#[test]
fn switches_work_by_key_and_by_mouse() {
    let mut a = app(120, 42);
    tell(&mut a, buds());
    a.key(Key::Char('U'));
    a.advance(600.0, &[0.0; BANDS]);
    a.cmds.clear();
    a.sel[1] = row(&a, BudsJob::Set(What::Noise, 1));
    a.key(Key::Enter);
    assert_eq!(a.cmds, [Cmd::Buds(Order::Set(What::Noise, 1))]);
    assert!(page(&a).contains("Noise cancelling...") && !page(&a).contains("on now"));
    a.key(Key::Enter);
    assert_eq!(a.cmds.len(), 1, "a key that is held down sends once");
    let mut v = buds();
    v.controls = vec![noise(Some(1))];
    tell(&mut a, v.clone());
    assert!(page(&a).contains("Noise cancelling   on now"));
    // With the mouse.
    a.advance(600.0, &[0.0; BANDS]);
    a.cmds.clear();
    let i = row(&a, BudsJob::Set(What::Noise, 2));
    let s = draw(&a, true);
    let hit = s.hits.iter().find(|h| matches!(h.act, Act::Start(1, n) | Act::Pick(1, n) if n == i)).expect("can be clicked").act;
    a.click(hit, 0.1);
    a.click(hit, 0.1);
    assert_eq!(a.cmds, [Cmd::Buds(Order::Set(What::Noise, 2))]);
    a.hear(Event::Buds(News::Unheeded(What::Noise)));
    assert!(a.msg.contains("only switch while you wear them") && page(&a).contains("Noise cancelling   on now"));
    // Two choices are one row, and a long scale has steps.
    v.controls = vec![Control { what: What::LowDelay, choices: vec!["Off", "On"], now: Some(0) }, Control { what: What::Ambient, choices: vec!["x"; 21], now: Some(20) }, Control { what: What::InEar, choices: vec!["Off", "On"], now: None }];
    tell(&mut a, v);
    assert!(page(&a).contains("Low delay, for videos and games: off") && page(&a).contains("Pause when you take one out:"));
    a.cmds.clear();
    a.buds_job(BudsJob::Step(What::Ambient, true));
    assert!(a.cmds.is_empty(), "it is at the end");
    a.buds_job(BudsJob::Step(What::Ambient, false));
    a.buds_job(BudsJob::Step(What::Ambient, false));
    a.buds_job(BudsJob::Set(What::LowDelay, 1));
    assert_eq!(a.cmds, [Cmd::Buds(Order::Set(What::Ambient, 19)), Cmd::Buds(Order::Set(What::Ambient, 18)), Cmd::Buds(Order::Set(What::LowDelay, 1))]);
}

#[test]
fn the_page_says_what_is_not_possible_and_why() {
    let mut a = app(160, 42);
    a.key(Key::Char('U'));
    assert_eq!(page(&a), "Looking...", "Windows hasn't answered yet");
    tell(&mut a, View::default());
    assert!(page(&a).contains("no speakers or headphones"));
    let mut v = buds();
    for (line, says) in [(Line::Waiting(No::Refused), "on your phone"), (Line::Waiting(No::Silent), "didn't answer"), (Line::Waiting(No::Lost), "connection ended"), (Line::Waiting(No::Unknown), "don't offer"), (Line::Connecting, "Connecting..."), (Line::Off, "leaves them alone"), (Line::Listening, "PodPC")] {
        (v.line, v.controls) = (line, vec![]);
        tell(&mut a, v.clone());
        assert!(page(&a).contains(says), "{line:?}: {}", page(&a));
        sound_screen(&a);
    }
    // With PodPC the switch is there, and the long text isn't.
    v.controls = vec![noise(None)];
    tell(&mut a, v.clone());
    assert!(page(&a).contains("through PodPC on this PC") && page(&a).contains("Transparency") && !page(&a).contains("doesn't install"));
    a.cmds.clear();
    a.buds_job(BudsJob::Talk);
    assert!(!a.set.earphones && a.cmds == [Cmd::Buds(Order::Talk(false)), Cmd::Save]);
    assert!(serde_json::from_str::<Settings>(r#"{"volume":50}"#).unwrap().earphones, "older settings have it on");
}

#[test]
fn only_airpods_with_a_stem_are_pressed_there() {
    let mut a = app(160, 42);
    a.key(Key::Char('U'));
    let mut v = View { line: Line::Listening, ..buds() };
    v.controls.clear();
    for (model, number, stem) in [(Some("AirPods Pro 2"), 0, true), (Some("AirPods Max 2"), 0, false), (Some("Beats Flex"), 0, false), (None, 0x2014, true), (None, 0x200a, false), (None, 1, false)] {
        v.model = model.map(String::from);
        v.output.as_mut().unwrap().product = Some((1, 0x4c, number));
        tell(&mut a, v.clone());
        assert!(page(&a).contains("only reads their battery"));
        assert_eq!(page(&a).contains("the stem"), stem, "{model:?} {number:x}");
    }
}

#[test]
fn a_switch_without_an_answer_is_given_up() {
    let mut a = app(120, 42);
    let tick = |a: &mut App, secs: u64| {
        a.clock += secs;
        a.advance(30.0, &[0.0; BANDS]);
    };
    tell(&mut a, buds());
    a.key(Key::Char('U'));
    a.buds_job(BudsJob::Set(What::Noise, 1));
    let waiting = View { wish: Some((What::Noise, 1)), ..buds() };
    tell(&mut a, waiting.clone());
    tick(&mut a, 15);
    assert!(a.buds.view.wish.is_some() && a.msg.is_empty());
    tick(&mut a, 1);
    assert!(a.buds.view.wish.is_none() && a.msg.contains("stopped waiting: Noise control"), "{}", a.msg);
    // The link still waits: that doesn't bring it back. A new wish is a new one.
    tell(&mut a, waiting.clone());
    assert!(a.buds.view.wish.is_none());
    a.buds_job(BudsJob::Set(What::Noise, 1));
    tell(&mut a, waiting);
    assert!(a.buds.view.wish.is_some());
}

#[test]
fn the_page_warns_before_and_asks_for_a_level() {
    let mut a = app(160, 42);
    let mut v = buds();
    let scale = |now| Control { what: What::Ambient, choices: vec!["x"; 20], now };
    v.controls = vec![Control { what: What::Noise, choices: vec!["Off", "Noise cancelling", "Ambient"], now: Some(0) }, scale(None), Control { what: What::TwoDevices, choices: vec!["Off", "On"], now: Some(0) }];
    tell(&mut a, v.clone());
    a.key(Key::Char('U'));
    let p = page(&a);
    assert!(p.contains("stop the music for a few seconds") && p.contains("LDAC off") && p.contains("also switch to ambient") && !p.contains("not charging"), "{p}");
    assert!(p.find("stop the music") < p.find("Connected to two devices"), "before it can be switched");
    a.buds_job(BudsJob::Set(What::Noise, 2));
    a.hear(Event::Buds(News::Unsent(What::Noise)));
    assert!(a.msg.contains("Choose a level under \"Sounds around you\" first") && a.buds.view.wish.is_none(), "{}", a.msg);
    // And then one can be chosen, though nobody knows where it stands.
    a.cmds.clear();
    a.buds_job(BudsJob::Step(What::Ambient, false));
    assert!(a.cmds.is_empty());
    a.buds_job(BudsJob::Step(What::Ambient, true));
    assert_eq!(a.cmds, [Cmd::Buds(Order::Set(What::Ambient, 0))]);
    v.controls[1] = scale(Some(0));
    tell(&mut a, v);
    a.hear(Event::Buds(News::Unsent(What::Noise)));
    assert!(a.msg.starts_with("Not changed."), "{}", a.msg);
    a.hear(Event::Buds(News::Handed));
    assert!(a.msg.starts_with("Sent to PodPC."), "{}", a.msg);
}

/// Prints the page at 84 columns. cargo test print_the_page -- --ignored --nocapture
#[test]
#[ignore]
fn print_the_page() {
    let mut a = app(84, 40);
    let mut v = buds();
    v.controls.push(Control { what: What::LowDelay, choices: vec!["Off", "On"], now: Some(0) });
    v.controls.push(Control { what: What::TwoDevices, choices: vec!["Off", "On"], now: Some(1) });
    tell(&mut a, v);
    a.key(Key::Char('U'));
    a.advance(600.0, &[0.0; BANDS]);
    let s = draw(&a, false);
    (0..s.h).for_each(|y| println!("{}", s.row(y)));
}

fn sound_screen(a: &App) {
    for pics in [true, false] {
        assert!(!draw(a, pics).hits.is_empty());
    }
}

#[test]
fn a_low_battery_is_told_once_and_covers_nothing() {
    let mut a = app(120, 30);
    let tick = |a: &mut App| a.advance(30.0, &[0.0; BANDS]);
    let mut v = buds();
    v.parts[0] = heard(14, 9_990);
    v.parts[2] = heard(3, 9_990);
    a.say("Something else.");
    tell(&mut a, v.clone());
    tick(&mut a);
    assert_eq!(a.msg, "Something else.");
    a.msg.clear();
    tick(&mut a);
    assert_eq!(a.msg, "The battery of the left earphone is low: 14%.");
    a.msg.clear();
    v.parts[0] = heard(13, 9_995);
    tell(&mut a, v.clone());
    tick(&mut a);
    assert!(a.msg.is_empty(), "only once, and not for the case: {}", a.msg);
    // Charged and low again.
    v.parts[0] = heard(90, 9_996);
    tell(&mut a, v.clone());
    tick(&mut a);
    v.parts[0] = heard(10, 9_997);
    tell(&mut a, v.clone());
    tick(&mut a);
    assert!(a.msg.contains("10%"));
    // An old number warns of nothing, nor does one that is charging.
    a.msg.clear();
    a.buds.warned = [false; 4];
    v.parts[0] = heard(10, 1);
    v.parts[1] = Some(Heard { charge: Charge { percent: 5, charging: true }, at: 9_997 });
    tell(&mut a, v);
    tick(&mut a);
    assert!(a.msg.is_empty());
    // Headphones of which only Windows knows something.
    tell(&mut a, View { output: Some(output(Kind::Wireless, "Other", Some(10))), ..View::default() });
    tick(&mut a);
    assert!(a.msg.contains("your headphones is low: 10%"));
}

#[test]
fn the_link_knows_whether_the_page_is_open() {
    let mut a = app(120, 30);
    let mut tick = |k: Option<Key>| {
        k.into_iter().for_each(|k| a.key(k));
        a.cmds.clear();
        a.advance(30.0, &[0.0; BANDS]);
        a.cmds.iter().filter(|c| matches!(c, Cmd::Buds(_))).cloned().collect::<Vec<_>>()
    };
    assert_eq!(tick(None), []);
    assert_eq!(tick(Some(Key::Char('U'))), [Cmd::Buds(Order::Page(true))]);
    assert_eq!(tick(None), []);
    assert_eq!(tick(Some(Key::Esc)), [Cmd::Buds(Order::Page(false))]);
}

#[test]
fn news_of_the_headphones_leave_the_selection_alone() {
    let mut a = app(120, 42);
    tell(&mut a, buds());
    a.key(Key::Char('U'));
    a.sel[1] = row(&a, BudsJob::Talk);
    let mut v = buds();
    v.controls.push(Control { what: What::LowDelay, choices: vec!["Off", "On"], now: Some(0) });
    v.parts[2] = None;
    tell(&mut a, v);
    assert_eq!(a.sel[1], row(&a, BudsJob::Talk));
}

/// Writes the icons of the outputs as a picture to the file named in ICONS, to look at. cargo test look_at_the_outputs -- --ignored
#[test]
#[ignore]
fn look_at_the_outputs() {
    use crate::ui::pic::{Icon, Pic, sample};
    let all = [Icon::Volume, Icon::Speakers, Icon::Wired, Icon::Usb, Icon::Screen, Icon::Wireless, Icon::Buds, Icon::Output];
    let (big, small) = (120, 20);
    let (w, h) = (big * all.len(), big + big);
    let mut dots = vec![20u8; w * h * 3];
    for (i, icon) in all.into_iter().enumerate() {
        let (b, s) = (sample(Pic::Icon(icon), big), sample(Pic::Icon(icon), small));
        for y in 0..big {
            for x in 0..big {
                for (from, top) in [(b[y * big + x][3], 0), (s[y / 6 * small + x / 6][3], big)] {
                    let at = ((y + top) * w + i * big + x) * 3;
                    dots[at..at + 3].fill(from.max(20));
                }
            }
        }
    }
    let f = std::fs::File::create(std::env::var("ICONS").expect("ICONS names the file")).unwrap();
    let mut e = png::Encoder::new(f, w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().unwrap().write_image_data(&dots).unwrap();
}
