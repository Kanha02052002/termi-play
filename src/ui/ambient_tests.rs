//! Made-up covers, and what they do to the screen.
use super::*;
use crate::store::{Library, Settings};
use crate::ui::app::{Cmd, Key, Page, SetRow};
use crate::ui::draw::draw;
use crate::ui::paint::Painter;
use crate::ui::pic::Pictures;
use crate::ui::theme::{HUES, Role};
use crate::ui::vis::BANDS;

const SIDE: usize = 64;

fn cover(dot: impl Fn(f32, f32) -> Rgb) -> Small {
    ((0..SIDE * SIDE).flat_map(|i| dot((i % SIDE) as f32 / SIDE as f32, (i / SIDE) as f32 / SIDE as f32)).collect(), SIDE)
}

fn rnd(i: f32) -> f32 {
    let v = (i * 127.1).sin() * 43758.547;
    v - v.floor()
}

fn plain(c: Rgb) -> Small {
    cover(|_, _| c)
}

fn red_and_blue() -> Small {
    cover(|x, y| if x < 0.5 { [200, 40, 30] } else { [30, 60, (120.0 + y * 90.0) as u8] })
}

/// Plain ones of every kind, pairs, stripes, noise, and nearly empty ones.
fn many() -> Vec<Small> {
    let mut o: Vec<Small> = [0u8, 1, 40, 128, 200, 254, 255].map(|v| plain([v; 3])).into();
    for r in (0..=255).step_by(51) {
        for g in (0..=255).step_by(51) {
            o.extend((0..=255).step_by(51).map(|b| plain([r as u8, g as u8, b as u8])));
        }
    }
    for n in 0..300 {
        let c = |k: usize| [0, 1, 2].map(|m| (rnd((n * 16 + k * 3 + m) as f32) * 255.0) as u8);
        o.push(match n % 4 {
            0 => cover(|x, _| c((x * 4.0) as usize)),
            1 => cover(|x, y| mix(c(0), c(1), (x + y) / 2.0)),
            2 => cover(|x, y| if x > 0.9 && y > 0.8 { c(0) } else { [8; 3] }),
            _ => cover(|x, y| c((rnd(x * 91.0 + y * 7.0) * 5.0) as usize)),
        });
    }
    o
}

fn song(i: usize, cover: bool) -> Track {
    Track { service: Service::YouTube, id: format!("s{i}").into(), title: ["Paper Lanterns", "केसरिया तेरा इश्क़ है पिया", "夜に駆ける"][i % 3].into(), artist: "The Night Ferry".into(), secs: 200, cover: cover.then(|| "x".into()) }
}

fn app(theme: &str, ambient: &str, w: usize, h: usize) -> App {
    let set = Settings { theme: theme.into(), ambient: ambient.into(), ..Settings::default() };
    let mut a = App::new(set, Library { saved: (0..30).map(|i| song(i, i != 5)).collect(), playlists: vec![] }, 7);
    a.open_list(0);
    a.resize(w, h);
    play(&mut a, 0);
    a
}

fn play(a: &mut App, i: usize) {
    a.sel[1] = i;
    a.key(Key::Enter);
    a.hear(Event::Started(song(i, i != 5)));
    a.cmds.clear();
}

/// Time with music: a kick drum twice a second, and a louder part every other eight seconds.
fn pass(a: &mut App, ms: f64) {
    let mut left = ms;
    while left > 0.0 {
        left -= 33.3;
        let hit = (1.0 - (a.t / 500.0).fract()).powi(2) as f32;
        let level = if (a.t / 8000.0) as u32 % 2 == 0 { 0.5 } else { 0.9 };
        let want: [f32; BANDS] = std::array::from_fn(|b| (level * (0.3 + 0.5 * hit * (1.0 - b as f32 / 32.0).max(0.0) + 0.2 * ((a.t / 200.0) as f32 + b as f32).sin())).clamp(0.0, 1.0));
        a.beat(Parts { kick: hit, level, low: level * (0.3 + 0.6 * hit), mid: 0.4, high: 0.3, voice: 0.3, ..Parts::default() }, [false; 3], 33.3);
        a.advance(33.3, &want);
        a.at += if a.sounding() { 0.0333 } else { 0.0 };
    }
}

fn readable(th: &Theme, what: &str) {
    let of = |r: Role| th.get(r).unwrap();
    let odd = mix(of(Pane), of(Fg), 0.05);
    for g in [of(Bg), of(Pane), odd] {
        for r in [Fg, Dim, Accent, Warn].iter().chain(&HUES) {
            let c = contrast(of(*r), g);
            assert!(c >= 4.5, "{what}: {r:?} {:?} on {g:?}: {c:.2}", of(*r));
        }
        assert!(contrast(of(Track), g) >= 3.0, "{what}: track");
    }
    assert!(contrast(of(SelFg), of(Sel)) >= 4.5, "{what}: selection");
    assert!(!th.light());
}

#[test]
fn text_is_readable_on_every_cover() {
    for (i, c) in many().iter().enumerate() {
        readable(&theme_of(&tones(c)), &format!("cover {i}"));
    }
}

#[test]
fn the_colours_are_those_of_the_cover() {
    let hue = |c: Rgb| {
        let [_, a, b] = lab(c);
        (b.atan2(a), a.hypot(b))
    };
    let near = |c: Rgb, of: Rgb| apart(hue(c).0, hue(of).0) < 0.45 && hue(c).1 > 0.05;
    for c in [[200, 40, 30], [30, 90, 200], [40, 160, 60], [150, 60, 180], [230, 190, 40]] {
        let t = tones(&plain(c));
        let th = theme_of(&t);
        assert!(near(th.get(Accent).unwrap(), c) && t.sides.iter().all(|s| near(*s, c)), "{c:?} {t:?}");
    }
    let t = tones(&red_and_blue());
    assert!(near(t.sides[0], [200, 40, 30]) && near(t.sides[1], [30, 60, 160]), "{t:?}");
    // A small lively sign on a dull cover gives the colour.
    let t = tones(&cover(|x, y| if x > 0.8 && y > 0.8 { [220, 30, 30] } else { [200, 190, 175] }));
    assert!(near(theme_of(&t).get(Accent).unwrap(), [220, 30, 30]));
    // Black, grey and white ones stay without colour, but for the warning.
    for v in [0, 90, 255] {
        let th = theme_of(&tones(&plain([v; 3])));
        for r in [Bg, Pane, Accent, H1, H4, H6] {
            assert!(hue(th.get(r).unwrap()).1 < 0.01, "{v} {r:?}");
        }
        assert!(hue(th.get(Warn).unwrap()).1 > 0.08);
    }
    assert!(tones(&(Vec::new(), 0)).hues.is_empty());
}

#[test]
fn the_theme_follows_the_cover_and_fades() {
    let mut a = app("Cover", "", 120, 30);
    let own = THEMES[*COVER].get(Bg);
    assert_eq!(a.colours().get(Bg), own);
    a.hear(news(&song(0, true), &red_and_blue()));
    assert_eq!(a.colours().get(Accent), THEMES[*COVER].get(Accent), "it doesn't jump");
    pass(&mut a, 200.0);
    let (half, end) = (a.colours(), a.ambient.to.theme.clone());
    assert!(half != end && half.get(Accent) != THEMES[*COVER].get(Accent) && a.rate() == 30);
    pass(&mut a, 450.0);
    assert!(a.colours() == end && !a.tinting());
    // The same cover again changes nothing.
    play(&mut a, 1);
    a.hear(news(&song(1, true), &red_and_blue()));
    assert!(!a.tinting());
    // Without effects it is there at once.
    a.set.effects = "off".into();
    play(&mut a, 2);
    a.hear(news(&song(2, true), &plain([20, 160, 60])));
    assert!(a.colours() == a.ambient.to.theme && a.colours() != end);
}

#[test]
fn late_missing_and_old_covers() {
    let mut a = app("Cover", "", 120, 30);
    a.hear(news(&song(0, true), &plain([200, 40, 30])));
    pass(&mut a, 700.0);
    let red = a.colours();
    // The cover of the next song is late: the colours wait for it, then do without, then take it.
    play(&mut a, 1);
    pass(&mut a, 2000.0);
    assert!(a.colours() == red);
    pass(&mut a, 1300.0);
    assert!(a.colours() == THEMES[*COVER]);
    a.hear(news(&song(0, true), &plain([20, 160, 60])));
    assert!(!a.tinting(), "the cover of another song");
    a.hear(news(&song(1, true), &plain([30, 90, 200])));
    pass(&mut a, 700.0);
    let blue = a.colours();
    assert!(blue != THEMES[*COVER] && blue != red);
    // A song without one doesn't wait.
    play(&mut a, 5);
    pass(&mut a, 700.0);
    assert!(a.colours() == THEMES[*COVER]);
    // Quick switching starts from what is seen.
    for i in [6, 7, 8, 9] {
        play(&mut a, i);
        let was = a.colours();
        a.hear(news(&song(i, true), &plain([(i * 25) as u8, 200 - (i * 20) as u8, 90])));
        assert!(a.colours() == was);
        pass(&mut a, 120.0);
    }
    pass(&mut a, 700.0);
    assert!(a.colours() == a.ambient.to.theme);
}

#[test]
fn every_way_of_lighting_keeps_text_and_places() {
    let covers = [red_and_blue(), plain([255; 3]), plain([0; 3]), plain([255, 240, 0]), plain([0, 0, 255])];
    for theme in ["Cover", "Festival", "High contrast", "Paper", "White", "Nord", "Omiga Workbench"] {
        for (w, h) in [(64, 18), (84, 24), (100, 28), (160, 42), (209, 52)] {
            for pics in [true, false] {
                for (n, c) in covers.iter().enumerate() {
                    let mut a = app(theme, "full", w, h);
                    a.hear(news(&song(0, true), c));
                    pass(&mut a, 700.0);
                    for breath in [0, BREATHS] {
                        for how in ["soft", "full"] {
                            (a.ambient.breath, a.set.ambient) = (breath, how.into());
                            let new = draw(&a, pics);
                            a.set.ambient = "off".into();
                            let old = draw(&a, pics);
                            let mut changed = 0;
                            for (i, (p, q)) in old.cells.iter().zip(&new.cells).enumerate() {
                                assert!(p.glyph == q.glyph && (p.pen.bold, p.pen.reverse) == (q.pen.bold, q.pen.reverse));
                                let (Some(f), Some(b), Some(g), Some(d)) = (p.pen.fg, p.pen.bg, q.pen.fg, q.pen.bg) else { panic!() };
                                changed += (b != d) as usize;
                                let (was, is) = (contrast(f, b), contrast(g, d));
                                assert!(is >= was.min(4.5) - 0.02, "{theme} {w}x{h} cover {n} {how} {breath} cell {},{}: {was:.2} to {is:.2}", i % w, i / w);
                            }
                            assert!(changed > w, "{theme} {w}x{h} {how}: {changed}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_light_comes_with_the_theme_and_rests_when_it_should() {
    assert!(app("Cover", "", 120, 30).glowing() && !app("Festival", "", 120, 30).glowing() && !app("Cover", "off", 120, 30).glowing());
    assert!(app("Festival", "soft", 120, 30).glowing() && !app("Terminal", "full", 120, 30).glowing() && !app("Cover", "full", 50, 10).glowing());
    let mut a = app("Cover", "full", 120, 30);
    a.set.effects = "off".into();
    assert!(!a.glowing());
    // It goes down at a pause and then nothing has to be drawn.
    a.set.effects = "full".into();
    pass(&mut a, 3000.0);
    assert!(a.ambient.breath > 0 && a.breathing());
    a.key(Key::Char(' '));
    pass(&mut a, 6000.0);
    assert_eq!((a.ambient.breath, a.breathing(), a.sounding()), (0, false, false));
    let rate = a.rate();
    a.set.ambient = "off".into();
    assert_eq!(rate, a.rate(), "moving {} loud {}", a.tinting(), a.loud());
    // Without the visualizer on the screen it still moves, but seldom.
    let mut a = app("Cover", "soft", 70, 24);
    pass(&mut a, 7000.0);
    assert_eq!(a.rate(), 10);
    // Settings from before have none, and the row goes round.
    assert_eq!(serde_json::from_str::<Settings>("{\"theme\":\"Mist\"}").unwrap().ambient, "");
    let mut a = app("Festival", "", 160, 42);
    a.show_page(Page::Settings);
    a.sel[1] = a.rows(1).iter().position(|r| matches!(r, crate::ui::app::Row::Set(SetRow::Ambient))).unwrap();
    for (key, to) in [(Key::Right, "soft"), (Key::Enter, "full"), (Key::Right, "off"), (Key::Left, "full")] {
        a.key(key);
        assert_eq!((a.set.ambient.as_str(), a.ambient_set()), (to, to));
    }
    assert!(a.cmds.contains(&Cmd::Save) && a.cmds.iter().any(|c| matches!(c, Cmd::Cover(_))));
}

#[test]
fn it_never_flickers() {
    for (effects, most) in [("full", 3), ("calm", 1)] {
        let mut a = app("Cover", "full", 160, 42);
        a.set.effects = effects.into();
        let (mut steps, mut was, mut seen) = (Vec::new(), 0u8, std::collections::HashSet::new());
        for _ in 0..1800 {
            pass(&mut a, 33.0);
            if a.ambient.breath != was {
                assert_eq!(a.ambient.breath.abs_diff(was), 1);
                steps.push(a.t);
                was = a.ambient.breath;
            }
            seen.insert(was);
        }
        assert!(seen.len() >= 3, "{effects}: it breathes: {seen:?}");
        for s in &steps {
            assert!(steps.iter().filter(|x| (0.0..1000.0).contains(&(**x - s))).count() <= most, "{effects}");
        }
        println!("{effects}: {} steps in a minute", steps.len());
    }
}

#[test]
fn it_follows_the_bass_and_the_loudness() {
    let end = |level: f32, low: f32| {
        let mut m = Ambient::default();
        let mut t = 0.0;
        let mut go = |ms: f64, level: f32, low: f32| {
            let end = t + ms;
            while t < end {
                t += 33.0;
                m.breathe(Parts { level, low, ..Parts::default() }, 33.0, t, false, false);
            }
            m.breath
        };
        go(20_000.0, 0.6, 0.4);
        go(2500.0, level, low)
    };
    let usual = end(0.6, 0.4);
    assert!(end(0.6, 0.8) > usual && end(0.6, 0.05) < usual, "bass");
    assert!(end(1.0, 0.4) > usual && end(0.1, 0.4) < usual, "loudness");
}

/// Bytes a second that go to the terminal, and milliseconds to draw a picture.
fn sent(w: usize, h: usize, ambient: &str, fold: bool) -> (f64, f64) {
    let mut a = app("Cover", ambient, w, h);
    a.set.folded[1] = fold;
    let (mut p, mut pics) = (Painter::default(), Pictures::new((10, 20)));
    a.hear(news(&song(0, true), &red_and_blue()));
    let id = pics.add(red_and_blue());
    a.hear(Event::Cover(song(0, true), id));
    pass(&mut a, 3000.0);
    p.paint(&draw(&a, true), &mut pics);
    let (mut bytes, mut took) = (0, 0.0);
    for i in 0..900 {
        pass(&mut a, 33.0);
        if a.rate() < 30 && i % (30 / a.rate().max(1)) != 0 {
            continue;
        }
        let t = std::time::Instant::now();
        let s = draw(&a, true);
        took += t.elapsed().as_secs_f64() * 1000.0;
        bytes += p.paint(&s, &mut pics).len();
    }
    (bytes as f64 / 30.0 / 1000.0, took / 900.0)
}

#[test]
fn the_terminal_gets_little_more() {
    for (w, h) in [(84, 24), (120, 30), (160, 42), (209, 52)] {
        let [off, soft, full] = ["off", "soft", "full"].map(|k| sent(w, h, k, false));
        println!("{w}x{h}: off {:.1} kB/s {:.2} ms, soft {:.1} kB/s {:.2} ms, full {:.1} kB/s {:.2} ms", off.0, off.1, soft.0, soft.1, full.0, full.1);
        let bare = ["off", "soft", "full"].map(|k| sent(w, h, k, true).0);
        println!("   without the visualizer: {bare:.1?} kB/s");
        assert!(soft.0 < off.0 * 1.35 + 5.0 && full.0 < off.0 * 2.0 + 10.0, "{w}x{h}: {off:?} {soft:?} {full:?}");
    }
}

/// Pages to look at: cargo test ambient::tests::shots -- --ignored, with SHOTS as the folder.
#[test]
#[ignore]
fn shots() {
    let flower = cover(|x, y| {
        let (a, r) = ((y - 0.5).atan2(x - 0.5), (x - 0.5).hypot(y - 0.5));
        if r < 0.3 + 0.1 * (a * 6.0).sin() { mix([250, 190, 60], [220, 50, 90], r * 2.5) } else { mix([20, 50, 60], [30, 120, 110], y) }
    });
    let grey = cover(|x, y| [(40.0 + 170.0 * ((x * 9.0).sin() * (y * 7.0).cos()).abs()) as u8; 3]);
    let all = [("flower", "Cover", "soft", Some(flower.clone())), ("flower-full", "Cover", "full", Some(flower.clone())), ("redblue-full", "Cover", "full", Some(red_and_blue())), ("grey", "Cover", "soft", Some(grey.clone())), ("grey-full", "Cover", "full", Some(grey)), ("black-full", "Cover", "full", Some(plain([0; 3]))), ("white", "Cover", "soft", Some(plain([255; 3]))), ("none", "Cover", "soft", None), ("festival-full", "Festival", "full", Some(flower.clone())), ("paper-full", "Paper", "full", Some(flower.clone())), ("yellow", "Cover", "soft", Some(plain([240, 210, 40])))];
    let mut sizes = vec![(160, 42); all.len()];
    sizes.extend([(84, 24), (209, 52)]);
    for (n, (w, h)) in sizes.into_iter().enumerate() {
        let (name, theme, how, c) = all.get(n).cloned().unwrap_or(("flower-size", "Cover", "full", Some(flower.clone())));
        let mut a = app(theme, how, w, h);
        play(&mut a, if c.is_some() { 1 } else { 5 });
        if let Some(c) = &c {
            a.hear(news(&song(1, true), c));
            a.cover = (1, 0, -9999.0);
        }
        pass(&mut a, 5000.0);
        a.ambient.breath = 3;
        let s = draw(&a, true);
        let css = |c: Color| c.map_or("#000".into(), |c| format!("rgb({},{},{})", c[0], c[1], c[2]));
        let mut o = format!("<meta charset=utf-8><body style='margin:0;background:#000'><svg xmlns='http://www.w3.org/2000/svg' width='{}' height='{}' font-family='Consolas' font-size='14'>", w * 8, h * 17);
        for (i, cell) in s.cells.iter().enumerate() {
            o += &format!("<rect x='{}' y='{}' width='8.4' height='17.4' fill='{}'/>", i % w * 8, i / w * 17, css(cell.pen.bg));
        }
        for (i, cell) in s.cells.iter().enumerate() {
            let (x, y) = (i % w * 8, i / w * 17);
            match &cell.glyph {
                Glyph::Ch(c) if *c != ' ' => o += &format!("<text x='{x}' y='{}' fill='{}' font-weight='{}'>{}</text>", y + 13, css(cell.pen.fg), if cell.pen.bold { 700 } else { 400 }, c.to_string().replace('&', "&amp;").replace('<', "&lt;")),
                Glyph::Joined(t) => o += &format!("<text x='{x}' y='{}' fill='{}'>{t}</text>", y + 13, css(cell.pen.fg)),
                Glyph::Pic(Pic::Cover(..), pw, rows, r) => {
                    let (dots, side) = c.as_ref().unwrap();
                    for q in 0..16 {
                        for v in 0..4 {
                            let j = ((*r as usize * 4 + v) * side / (*rows as usize * 4)) * side + q * side / 16;
                            o += &format!("<rect x='{}' y='{}' width='{}.3' height='4.6' fill='rgb({},{},{})'/>", x + q * *pw as usize / 2, y as f32 + v as f32 * 4.25, *pw as usize / 2, dots[j * 3], dots[j * 3 + 1], dots[j * 3 + 2]);
                        }
                    }
                }
                Glyph::Pic(Pic::Line(k, rest), ..) => o += &format!("<rect x='{x}' y='{}' width='8.3' height='{}' fill='{}'/>", y + if *k > 0 { 6 } else { 8 }, if *k > 0 { 4 } else { 1 }, css(if *k > 0 { cell.pen.fg } else { Some(*rest) })),
                Glyph::Pic(_, pw, ..) => o += &format!("<rect x='{}' y='{}' width='{}' height='9' rx='3' fill='{}'/>", x + 2, y + 4, *pw as usize * 8 - 4, css(cell.pen.fg)),
                _ => {}
            }
        }
        std::fs::write(format!("{}/ambient-{n}-{name}.html", std::env::var("SHOTS").unwrap()), o + "</svg>").unwrap();
    }
}
