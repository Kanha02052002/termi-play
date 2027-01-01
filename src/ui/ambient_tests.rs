//! Made-up covers, and what they do to the screen.
use super::*;
use crate::store::{Library, Settings};
use crate::ui::app::{Cmd, Key, Page, SetRow};
use crate::ui::draw::draw;
use crate::ui::paint::Painter;
use crate::ui::pic::Pictures;
use crate::ui::theme::{Color, HUES, Role};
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
    let mut a = App::new(set, Library { saved: (0..30).map(|i| song(i, i != 5)).collect(), playlists: vec![], ..Library::default() }, 7);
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
        for level in 0..=crate::energy::LEVELS {
            for hue in [None].into_iter().chain((0..=10).map(|i| Some(th.rainbow(i as f32 / 10.0).fg))) {
                let c = contrast(th.loud(hue, level).unwrap(), g);
                assert!(c >= 3.0, "{what}: line at level {level} on {g:?}: {c:.2}");
            }
        }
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

/// A sign without the colours it carries itself.
fn bare(g: &Glyph) -> Glyph {
    let mut g = g.clone();
    if let Glyph::Pic(Pic::Line(_, rest, _) | Pic::Wedge(_, _, _, rest), ..) = &mut g {
        *rest = [0; 3];
    }
    g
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
                            (a.ambient.breath, a.ambient.pulse, a.set.ambient) = (breath, breath / 2, how.into());
                            let new = draw(&a, pics);
                            a.set.ambient = "off".into();
                            let old = draw(&a, pics);
                            let mut changed = 0;
                            for (i, (p, q)) in old.cells.iter().zip(&new.cells).enumerate() {
                                if p.glyph == Glyph::Ch(' ') {
                                    assert!(p.glyph == q.glyph);
                                    changed += (p.pen.bg != q.pen.bg) as usize;
                                    continue;
                                }
                                assert!(bare(&p.glyph) == bare(&q.glyph) && (p.pen.bold, p.pen.reverse) == (q.pen.bold, q.pen.reverse));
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
    assert_eq!((a.ambient.breath, a.ambient.pulse, a.breathing(), a.sounding()), (0, 0, false, false));
    let rate = a.rate();
    a.set.ambient = "off".into();
    assert_eq!(rate, a.rate(), "moving {} loud {}", a.tinting(), a.loud());
    // Without the visualizer on the screen it still moves, but seldom.
    let mut a = app("Cover", "soft", 70, 24);
    pass(&mut a, 7000.0);
    assert_eq!(a.rate(), 15);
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
fn the_wide_light_follows_the_loudness_and_the_edge_the_drum() {
    let mut m = Ambient::default();
    let mut t = 0.0;
    let mut go = |m: &mut Ambient, ms: f64, level: f32, every: f64| {
        let (end, mut lit) = (t + ms, 0);
        while t < end {
            t += 33.0;
            let kick = if every > 0.0 { (-(t % every) / 170.0).exp() as f32 * 0.8 } else { 0.0 };
            m.breathe(Parts { level, kick, ..Parts::default() }, 33.0, t, false, false);
            lit += (m.pulse > 0) as u32;
        }
        (m.breath, lit)
    };
    let usual = go(&mut m, 20_000.0, 0.5, 0.0);
    assert_eq!(usual.1, 0);
    let (loud, with) = (go(&mut m, 4000.0, 1.0, 500.0), go(&mut m, 4000.0, 0.1, 500.0));
    assert!(loud.0 > usual.0 && with.0 < usual.0 && loud.1 > 10 && with.1 > 10, "{usual:?} {loud:?} {with:?}");
}

/// Music through the program's own analysis: a kick drum so many times a minute over an even sound, and every `part` ms louder or quieter.
struct Band {
    beats: crate::dsp::Beats,
    every: f64,
    part: f64,
}

impl Band {
    fn new(a: &App, tempo: f64, part: f64) -> Band {
        let mut beats = crate::dsp::Beats::new();
        beats.song(&a.now().unwrap().id, false);
        Band { beats, every: 60_000.0 / tempo, part }
    }
    fn play(&mut self, a: &mut App, ms: f64) {
        let loud = if self.part > 0.0 && (a.t / self.part) as u32 % 2 == 0 { 0.8 } else { 1.0 };
        let hit = (1.0 - (a.t % self.every) / 180.0).max(0.0) as f32;
        let want: [f32; BANDS] = std::array::from_fn(|b| loud * if (1..13).contains(&b) { 0.4 + 0.5 * hit } else { 0.5 });
        let (parts, hit) = self.beats.step(&want, ms as f32);
        a.beat(parts, hit, ms);
        a.advance(ms, &want);
        a.at += if a.sounding() { ms / 1000.0 } else { 0.0 };
    }
}

/// When the light on the screen changed in a minute of this rhythm, and the brightness seen at the edge.
fn changes(how: &str, effects: &str, tempo: f64, part: f64, ms: f64) -> Vec<f64> {
    let mut a = app("Cover", how, 84, 24);
    a.set.effects = effects.into();
    a.hear(news(&song(0, true), &red_and_blue()));
    let mut m = Band::new(&a, tempo, part);
    let end = a.t + 80_000.0;
    let (mut o, mut was) = (Vec::new(), None);
    while a.t < end {
        m.play(&mut a, ms);
        let s = draw(&a, true);
        // The outer columns, the wide light beside them, and the other side.
        let now = [0, 2, 83].map(|x| s.cells[14 * 84 + x].pen.bg);
        if was.is_some_and(|w| w != now) && a.t > end - 60_000.0 {
            o.push(a.t);
        }
        was = Some(now);
    }
    o
}

#[test]
fn every_beat_can_be_seen_and_none_flickers() {
    let mut bad = Vec::new();
    for tempo in [70.0, 120.0, 128.0, 174.0] {
        for (effects, least, most) in [("full", 60, 3), ("calm", 20, 1), ("off", 0, 0)] {
            for (part, ms) in [(0.0, 100.0 / 3.0), (8000.0, 100.0 / 3.0), (0.0, 200.0 / 3.0)] {
                let o = changes("soft", effects, tempo, part, ms);
                let fast = o.iter().map(|s| o.iter().filter(|x| (0.0..999.0).contains(&(**x - s))).count()).max().unwrap_or(0);
                println!("{tempo} a minute, {effects}, parts of {part} ms, a picture every {ms:.0} ms: {} steps a minute, at most {fast} a second", o.len());
                if o.len() < least || fast > most {
                    bad.push((tempo, effects, part, ms as u32, o.len(), fast));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// When the edge lights up and when the light changes, for a drum hit at these moments (in order), with a picture every `dt` ms.
fn pulses(hits: &[f64], dt: f64, calm: bool) -> (Vec<f64>, Vec<f64>) {
    let (mut m, mut t, mut i, mut kick) = (Ambient::default(), 0.0, 0, 0f32);
    let (mut on, mut all) = (Vec::new(), Vec::new());
    while t < hits.last().unwrap() + dt {
        t += dt;
        kick *= (-dt / 170.0).exp() as f32;
        while i < hits.len() && hits[i] <= t {
            kick = 0.8 * (-(t - hits[i]) / 170.0).exp() as f32;
            i += 1;
        }
        let was = m.pulse;
        m.breathe(Parts { kick, level: 0.8, ..Parts::default() }, dt, t, calm, false);
        if m.pulse != was {
            all.push(t);
            if was == 0 {
                on.push(t);
            }
        }
    }
    (on, all)
}

#[test]
fn the_edge_keeps_time_at_every_tempo() {
    let mut bad = Vec::new();
    for tempo in 60..=180 {
        let every = 60_000.0 / tempo as f64;
        for seed in 0..3 {
            let hits: Vec<f64> = (1..(45_000.0 / every) as usize).map(|i| i as f64 * every + seed as f64 * 7.3 + 16.0 * rnd((i + seed * 1000 + tempo * 77) as f32) as f64 - 8.0).collect();
            for dt in [1000.0 / 30.0, 1000.0 / 15.0] {
                for calm in [false, true] {
                    let (on, all) = pulses(&hits, dt, calm);
                    let gaps: Vec<f64> = on.windows(2).filter(|p| p[0] > 8000.0).map(|p| p[1] - p[0]).collect();
                    let (least, most) = gaps.iter().fold((f64::MAX, 0.0f64), |(a, b), g| (a.min(*g), b.max(*g)));
                    let late = 16.0 + 2.0 * dt + 0.1;
                    if most - least > late || most > late + if calm { 3300.0 } else { 1500.0 } {
                        bad.push((tempo, calm, dt as u32, least as u32, most as u32));
                    }
                    assert!(all.windows(4).all(|w| w[3] - w[0] >= if calm { 2999.0 } else { 999.0 }), "{tempo}: too fast");
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} uneven, such as {:?}", bad.len(), bad.iter().step_by(bad.len().div_ceil(12)).collect::<Vec<_>>());
}

#[test]
fn an_uneven_rhythm_lights_the_edge_in_time() {
    let of = |gap: &dyn Fn(usize) -> f64| (1..=90).scan(0.0, |t, i| { *t += gap(i); Some(*t) }).collect::<Vec<f64>>();
    for (name, hits) in [("random", of(&|i| 280.0 + 1100.0 * rnd(i as f32) as f64)), ("3-3-2", of(&|i| [818.0, 818.0, 545.0][i % 3])), ("gallop", of(&|i| [545.0, 273.0, 273.0][i % 3]))] {
        for dt in [1000.0 / 30.0, 1000.0 / 15.0] {
            for calm in [false, true] {
                let (on, _) = pulses(&hits, dt, calm);
                let dark = on.windows(2).map(|w| w[1] - w[0]).fold(0.0, f64::max);
                assert!(dark < if calm { 5000.0 } else { 2600.0 }, "{name}: dark for {dark}");
                assert!(on.iter().all(|o| hits.iter().any(|h| (0.0..dt + 15.0).contains(&(o - h)))), "{name}: beside the beat");
            }
        }
    }
}

/// The screen without the light and with it, at its brightest.
fn both(a: &mut App, how: &str) -> [Screen; 2] {
    let was = a.set.ambient.clone();
    let o = ["off", how].map(|k| {
        a.set.ambient = k.into();
        draw(a, true)
    });
    a.set.ambient = was;
    o
}

/// What the light does to everything that is read: signs, the rest of the progress line and of the volume, and the bar of the selected row.
fn check(a: &mut App, how: &str, what: &str) -> Vec<String> {
    brightest(a);
    let [old, new] = both(a, how);
    let th = a.colours();
    let (sel, grounds) = (th.get(Sel), [Bg, Pane].map(|r| th.get(r)));
    let (w, mut bad) = (old.w, Vec::new());
    let mut lit = false;
    for (i, (p, q)) in old.cells.iter().zip(&new.cells).enumerate() {
        let (b, d) = (p.pen.bg.unwrap(), q.pen.bg.unwrap());
        lit |= b != d;
        let mut read = |name: &str, f: Rgb, g: Rgb, least: f32| {
            let (was, is) = (contrast(f, b), contrast(g, d));
            if is < was.min(least) - 0.02 {
                bad.push(format!("{what} {how}: {name} at {},{}: {was:.2} to {is:.2}", i % w, i / w));
            }
        };
        if p.glyph != Glyph::Ch(' ') {
            read("text", p.pen.fg.unwrap(), q.pen.fg.unwrap(), 4.5);
        }
        match (&p.glyph, &q.glyph) {
            (Glyph::Pic(Pic::Line(n, f, l), ..), Glyph::Pic(Pic::Line(m, g, k), ..)) => {
                assert!((n, l) == (m, k));
                read("rest of the line", *f, *g, 4.5);
            }
            (Glyph::Pic(Pic::Wedge(a, b, c, f), ..), Glyph::Pic(Pic::Wedge(d, e, h, g), ..)) => {
                assert!((a, b, c) == (d, e, h));
                read("rest of the volume", *f, *g, 4.5);
            }
            // The settings show the word itself.
            (a, b) => assert!(a == b || what.ends_with("settings")),
        }
        if p.pen.bg == sel {
            for j in [i.wrapping_sub(w), i + w].into_iter().filter(|j| old.cells.get(*j).is_some_and(|c| grounds.contains(&c.pen.bg))) {
                let c = contrast(d, new.cells[j].pen.bg.unwrap());
                if c < 1.49 {
                    bad.push(format!("{what} {how}: bar at {},{}: {c:.2}", i % w, i / w));
                }
            }
        }
    }
    assert!(lit, "{what}: no light");
    bad
}

fn brightest(a: &mut App) {
    (a.ambient.breath, a.ambient.pulse) = (BREATHS, 2);
}

fn told(bad: Vec<String>) {
    assert!(bad.is_empty(), "{} places, such as {:#?}", bad.len(), bad.iter().step_by(bad.len().div_ceil(8)).collect::<Vec<_>>());
}

#[test]
fn the_rest_of_the_lines_can_be_seen_in_the_light() {
    let mut bad = Vec::new();
    for theme in ["Cover", "Festival", "Paper", "Nord"] {
        for (w, h) in [(80, 24), (160, 42)] {
            for c in [red_and_blue(), plain([240, 210, 40]), plain([128; 3])] {
                let mut a = app(theme, "full", w, h);
                a.hear(news(&song(0, true), &c));
                pass(&mut a, 700.0);
                a.energy = std::array::from_fn(|i| [0, 1, 9, 26][i % 4]);
                for how in ["soft", "full"] {
                    bad.extend(check(&mut a, how, &format!("{theme} {w}x{h}")).into_iter().filter(|b| b.contains("rest")));
                }
            }
        }
    }
    told(bad);
}

#[test]
fn the_selected_row_stands_out_in_the_light() {
    let mut bad = Vec::new();
    for th in THEMES.iter().filter(|t| !t.own) {
        for c in [red_and_blue(), plain([240, 210, 40]), plain([128; 3])] {
            let mut a = app(th.name, "full", 160, 42);
            a.hear(news(&song(0, true), &c));
            a.key(Key::Char('1'));
            pass(&mut a, 700.0);
            let sel = a.colours().get(Sel);
            let bar = draw(&{ a.set.ambient = "off".into(); a }, true).cells.iter().filter(|c| c.pen.bg == sel).count();
            assert!(bar >= 30, "{}: no bar", th.name);
            let mut a = app(th.name, "full", 160, 42);
            a.hear(news(&song(0, true), &c));
            a.key(Key::Char('1'));
            pass(&mut a, 700.0);
            for how in ["soft", "full"] {
                bad.extend(check(&mut a, how, th.name));
            }
        }
    }
    told(bad);
}

#[test]
fn a_row_the_selection_left_goes_over_into_the_light() {
    for theme in ["Cover", "Paper"] {
        let mut a = app(theme, "full", 160, 42);
        a.hear(news(&song(0, true), &red_and_blue()));
        a.key(Key::Char('1'));
        pass(&mut a, 2000.0);
        brightest(&mut a);
        let sel = a.sel[0];
        let bar = a.colours().get(Sel);
        a.set.ambient = "off".into();
        let y = (2..42).find(|y| draw(&a, true).cells[y * 160].pen.bg == bar).expect("the bar");
        a.set.ambient = "full".into();
        a.key(Key::Down);
        assert_ne!(a.sel[0], sel);
        let at = |a: &App| [0, 4, 9].map(|x| draw(a, true).cells[y * 160 + x].pen.bg.unwrap());
        let mut was = at(&a);
        let first = was;
        for _ in 0..40 {
            a.t += 10.0;
            let now = at(&a);
            for (p, q) in was.iter().zip(now) {
                let far = p.iter().zip(q).map(|(a, b)| a.abs_diff(b) as u32).max().unwrap();
                assert!(far <= 14, "{theme}: {p:?} to {q:?} after {} ms", a.t);
            }
            was = now;
        }
        assert!(first != was && contrast(was[0], a.colours().get(Pane).unwrap()) > 1.1, "{theme}: {first:?} to {was:?}");
    }
}

#[test]
fn every_page_is_as_readable_in_the_light() {
    let mut bad = Vec::new();
    for theme in ["Cover", "Festival", "White"] {
        for (w, h) in [(80, 24), (84, 24), (160, 42)] {
            for what in ["list", "settings", "warning", "lyrics", "full screen", "folded", "themes", "search"] {
                let mut a = app(theme, "full", w, h);
                a.hear(news(&song(0, true), &red_and_blue()));
                match what {
                    "settings" => a.show_page(Page::Settings),
                    "warning" => a.hear(Event::Say("This song can't be played.".into(), true)),
                    "lyrics" => {
                        a.hear(Event::Lyrics(song(0, true), Ok(crate::lyrics::Lyrics::Timed((0..40).map(|i| crate::lyrics::Line { at: i as f32, text: format!("Words of line {i}") }).collect()))));
                        a.key(Key::Char('L'));
                    }
                    "full screen" => a.key(Key::Char('z')),
                    "folded" => a.set.folded = [true; 2],
                    "themes" => a.key(Key::Char('t')),
                    "search" => a.key(Key::Char('/')),
                    _ => {}
                }
                pass(&mut a, 1000.0);
                for how in ["soft", "full"] {
                    bad.extend(check(&mut a, how, &format!("{theme} {w}x{h} {what}")));
                }
            }
        }
    }
    told(bad);
}

#[test]
fn no_cover_is_fetched_for_colours_nobody_sees() {
    for how in ["soft", "full"] {
        let mut a = app("Terminal", how, 120, 30);
        assert!(!a.wants_tones());
        a.key(Key::Char('t'));
        a.key(Key::Esc);
        a.next_ambient(1);
        assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Cover(_))));
        assert!(app("Nord", how, 120, 30).wants_tones());
    }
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
        assert!(soft.0 < off.0 + 20.0 && full.0 < off.0 + 20.0, "{w}x{h}: {off:?} {soft:?} {full:?}");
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
                Glyph::Pic(Pic::Line(k, rest, _), ..) => o += &format!("<rect x='{x}' y='{}' width='8.3' height='{}' fill='{}'/>", y + if *k > 0 { 6 } else { 8 }, if *k > 0 { 4 } else { 1 }, css(if *k > 0 { cell.pen.fg } else { Some(*rest) })),
                Glyph::Pic(_, pw, ..) => o += &format!("<rect x='{}' y='{}' width='{}' height='9' rx='3' fill='{}'/>", x + 2, y + 4, *pw as usize * 8 - 4, css(cell.pen.fg)),
                _ => {}
            }
        }
        std::fs::write(format!("{}/ambient-{n}-{name}.html", std::env::var("SHOTS").unwrap()), o + "</svg>").unwrap();
    }
}

/// Bytes of one change of cover, 600 ms long, for a theme and a light.
#[test]
fn a_change_of_cover_costs_little() {
    let one = |theme: &str, how: &str, (w, h): (usize, usize)| {
        let mut a = app(theme, how, w, h);
        let (mut p, mut pics) = (Painter::default(), Pictures::new((10, 20)));
        a.hear(news(&song(0, true), &red_and_blue()));
        a.hear(Event::Cover(song(0, true), pics.add(red_and_blue())));
        pass(&mut a, 3000.0);
        p.paint(&draw(&a, true), &mut pics);
        let other = cover(|x, y| mix([20, 150, 70], [240, 210, 40], (x + y) / 2.0));
        let mut all = [0, 0];
        for part in 0..2 {
            if part == 1 {
                a.hear(news(&song(0, true), &other));
                a.hear(Event::Cover(song(0, true), pics.add(other.clone())));
            }
            for _ in 0..19 {
                pass(&mut a, 33.0);
                all[part] += p.paint(&draw(&a, true), &mut pics).len();
            }
        }
        all.map(|b| b as f64 / 1000.0)
    };
    for size in [(84, 24), (160, 42)] {
        for (theme, how) in [("Festival", "off"), ("Festival", "soft"), ("Cover", "off"), ("Cover", "soft"), ("Cover", "full")] {
            let [before, change] = one(theme, how, size);
            println!("{size:?} {theme}, light {how}: {change:.0} kB in 600 ms, {before:.0} kB in the 600 ms before");
            assert!(change < 1500.0);
        }
    }
}

/// What a steady rhythm adds to the traffic, in kB/s.
#[test]
fn a_rhythm_costs_little() {
    for tempo in [70.0, 120.0, 128.0, 174.0] {
        let [off, soft, full] = ["off", "soft", "full"].map(|how| {
            let mut a = app("Cover", how, 160, 42);
            let (mut p, mut pics) = (Painter::default(), Pictures::new((10, 20)));
            a.hear(news(&song(0, true), &red_and_blue()));
            a.hear(Event::Cover(song(0, true), pics.add(red_and_blue())));
            let (mut m, mut bytes) = (Band::new(&a, tempo, 8000.0), 0);
            for i in 0..1200 {
                m.play(&mut a, 100.0 / 3.0);
                let n = p.paint(&draw(&a, true), &mut pics).len();
                bytes += if i >= 300 { n } else { 0 };
            }
            bytes as f64 / 30.0 / 1000.0
        });
        println!("{tempo} a minute at 160x42: off {off:.1} kB/s, soft +{:.1}, full +{:.1}", soft - off, full - off);
        assert!(soft - off < 20.0 && full - off < 20.0, "{tempo}: {off:.1} {soft:.1} {full:.1}");
    }
}
