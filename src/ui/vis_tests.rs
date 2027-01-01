//! The visualizers with made-up music, through the same analysis and the same screen as in the program.
use super::*;
use crate::audio::RATE;
use crate::dsp::{Beats, FFT, Levels, wave};
use crate::model::{Service, Track};
use crate::store::{Library, Settings};
use crate::ui::app::{App, Cmd, Event, Key};
use crate::ui::draw::draw as picture;
use crate::ui::paint::Glyph;

const W: usize = 90;
const H: usize = 30;
const FRAME: f64 = 1000.0 / 30.0;
const ALL: usize = NAMES.len();

/// A player that hears `sound` instead of a device.
struct Play {
    app: App,
    levels: Levels,
    beats: Beats,
    at: f64,
}

/// What one visualizer shows: how much light is in every cell, 0 to 1, and what the cell is.
type Shot = Vec<(f32, char)>;

impl Play {
    fn new() -> Play {
        let t = Track { service: Service::YouTube, id: "a".into(), title: "Paper Lanterns".into(), artist: "The Night Ferry".into(), secs: 200, cover: None };
        let mut app = App::new(Settings::default(), Library { saved: vec![t], playlists: vec![] }, 7);
        app.open_list(0);
        app.resize(W, H);
        app.key(Key::Enter);
        for c in std::mem::take(&mut app.cmds) {
            if let Cmd::Start(t, _) = c {
                app.hear(Event::Started(t));
            }
        }
        assert!(app.sounding());
        app.wide = true;
        Play { app, levels: Levels::new(RATE), beats: Beats::new(), at: 0.0 }
    }
    /// One picture later. The same steps as in the main loop.
    fn step(&mut self, song: &[f32]) {
        self.at += FRAME;
        let mut want = [0.0; BANDS];
        if self.app.sounding() {
            let mid = (self.at / 1000.0 * RATE as f64) as i64;
            let sound: [f32; FFT] = std::array::from_fn(|i| usize::try_from(mid + i as i64 - FFT as i64 / 2).ok().and_then(|i| song.get(i)).copied().unwrap_or(0.0));
            self.levels.bands(&sound, &mut want);
            wave(&sound, &mut self.app.wave);
        }
        let (parts, hit) = self.beats.step(&want, FRAME as f32);
        self.beats.stretch(&mut want);
        self.app.beat(parts, hit, FRAME);
        self.app.advance(FRAME, &want);
    }
    fn run(&mut self, song: &[f32], ms: f64) {
        (0..(ms / FRAME).round() as usize).for_each(|_| self.step(song));
    }
    fn shot(&mut self, which: usize) -> Shot {
        self.app.vis = which;
        let s = picture(&self.app, false);
        // Only the visualizer, without the lines of the program above and below.
        s.cells[W * 3..W * 21].iter().map(|c| {
            let Glyph::Ch(g) = c.glyph else { return (0.0, '?') };
            let n = g as u32;
            let full = match n {
                0x20 => 0.0,
                0x2800..=0x28ff => (n - 0x2800).count_ones() as f32 / 8.0,
                0x2581..=0x2588 => (n - 0x2580) as f32 / 8.0,
                0x2591..=0x2593 => (n - 0x2590) as f32 / 4.0,
                _ => 0.3,
            };
            let light = |c: Color| c.map_or(0.0, |c| (0.3 * c[0] as f32 + 0.59 * c[1] as f32 + 0.11 * c[2] as f32) / 255.0);
            (full * (light(c.pen.fg) - light(c.pen.bg)).abs(), g)
        }).collect()
    }
    fn shots(&mut self) -> Vec<Shot> {
        (0..ALL).map(|i| self.shot(i)).collect()
    }
    /// Light and movement of every visualizer over so many ms: the mean light of a cell, and how much of it changes from picture to picture.
    fn watch(&mut self, song: &[f32], ms: f64) -> Vec<(f32, f32)> {
        let n = (ms / FRAME) as usize;
        let mut sum = vec![(0.0, 0.0); ALL];
        let mut last = self.shots();
        for _ in 0..n {
            self.step(song);
            let now = self.shots();
            for i in 0..ALL {
                sum[i].0 += now[i].iter().map(|c| c.0).sum::<f32>();
                sum[i].1 += now[i].iter().zip(&last[i]).filter(|(a, b)| a.1 != b.1).count() as f32;
            }
            last = now;
        }
        let per = n as f32 * last[0].len() as f32 / 100.0;
        sum.into_iter().map(|(a, b)| (a / per, b / per)).collect()
    }
}

/// How different two pictures are, in hundredths of what they show.
fn apart(a: &Shot, b: &Shot) -> f32 {
    let all = a.iter().zip(b).filter(|(a, b)| a.1 != ' ' || b.1 != ' ').count().max(1);
    a.iter().zip(b).filter(|(a, b)| a.1 != b.1 || (a.0 - b.0).abs() > 0.04).count() as f32 * 100.0 / all as f32
}

fn secs(n: f64, mut f: impl FnMut(f32, f32) -> f32) -> Vec<f32> {
    let mut seed = 7u32;
    (0..(n * RATE as f64) as usize).map(|i| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        f(i as f32 / RATE as f32, seed as f32 / u32::MAX as f32 * 2.0 - 1.0)
    }).collect()
}

fn tone(t: f32, hz: f32) -> f32 {
    ((t as f64 * hz as f64).fract() as f32 * TAU).sin()
}

fn kick(t: f32) -> f32 {
    if t < 0.0 { 0.0 } else { (TAU * (52.0 * t + 3.0 * (1.0 - (-t * 30.0).exp()))).sin() * (-t * 9.0).exp() * 0.6 }
}

/// Chords and a voice, without any drums.
fn pad(t: f32) -> f32 {
    let sing = 0.6 + 0.4 * (t * 2.3).sin();
    0.05 * (tone(t, 110.0) + tone(t, 220.0) + tone(t, 277.0) + tone(t, 440.0)) + sing * 0.05 * (tone(t, 660.0) + tone(t, 990.0) + 0.7 * tone(t, 1320.0) + 0.5 * tone(t, 1980.0) + 0.3 * tone(t, 2640.0))
}

/// A band at 120 beats a minute.
fn band(t: f32, noise: f32) -> f32 {
    let hit = |every: f32, late: f32, fast: f32| (-(t - late).rem_euclid(every) * fast).exp();
    pad(t) + kick(t % 0.5) + noise * (0.16 * hit(1.0, 0.5, 18.0) + 0.06 * hit(0.25, 0.125, 50.0))
}

/// 16 dB, as between a verse with one voice and the chorus.
const QUIET: f32 = 0.16;

#[test]
fn loud_parts_of_a_song_show_more_than_quiet_ones() {
    let song = secs(28.0, |t, n| band(t, n) * if (10.0..23.0).contains(&t) { QUIET } else { 1.0 });
    let mut p = Play::new();
    p.run(&song, 6000.0);
    let before = p.watch(&song, 3000.0);
    p.run(&song, 10_000.0);
    // Twelve seconds into the quiet part: it must not have been made large again by then.
    let quiet = p.watch(&song, 3000.0);
    p.run(&song, 1500.0);
    let after = p.watch(&song, 3000.0);
    let mut bad = Vec::new();
    println!("{:<10} {:>6} {:>6} {:>6} | {:>6} {:>6} {:>6}   light, then movement: loud, quiet, loud", "", "", "", "", "", "", "");
    for i in 0..ALL {
        let (b, q, a) = (before[i], quiet[i], after[i]);
        println!("{:<10} {:6.2} {:6.2} {:6.2} | {:6.2} {:6.2} {:6.2}", NAMES[i].0, b.0, q.0, a.0, b.1, q.1, a.1);
        if b.0 < q.0 * 1.35 || a.0 < q.0 * 1.35 || b.1 < q.1 * 1.2 || a.1 < q.1 * 1.2 {
            bad.push(NAMES[i].0);
        }
    }
    assert!(bad.is_empty(), "loud and quiet look alike: {bad:?}");
}

#[test]
fn a_beat_is_seen_at_once() {
    const AT: f32 = 5.0;
    let (with, without) = (secs(6.0, |t, _| pad(t) + kick(t - AT)), secs(6.0, |t, _| pad(t)));
    let see = |song: &[f32]| {
        let mut p = Play::new();
        // Two pictures after the moment the beat is heard.
        p.run(song, AT as f64 * 1000.0 + 2.0 * FRAME);
        p.shots()
    };
    let (a, b) = (see(&with), see(&without));
    let far: Vec<f32> = (0..ALL).map(|i| apart(&a[i], &b[i])).collect();
    (0..ALL).for_each(|i| println!("{:<10} {:5.1}% of the picture", NAMES[i].0, far[i]));
    let bad: Vec<_> = (0..ALL).filter(|&i| far[i] < 8.0).map(|i| NAMES[i].0).collect();
    assert!(bad.is_empty(), "a beat isn't seen: {bad:?}");
}

#[test]
fn low_and_high_notes_look_different() {
    let see = |low: f32, high: f32| {
        let song = secs(5.0, |t, n| {
            let swell = 0.6 + 0.4 * (t * 9.0).sin();
            // Noise without its low part is all hiss.
            low * swell * 0.3 * (tone(t, 60.0) + tone(t, 95.0)) + high * swell * 0.1 * (tone(t, 6100.0) + tone(t, 8300.0) + tone(t, 11000.0) + 0.0 * n)
        });
        let mut p = Play::new();
        p.run(&song, 4000.0);
        p.shots()
    };
    let (none, low, high) = (see(0.0, 0.0), see(1.0, 0.0), see(0.0, 1.0));
    let mut bad = Vec::new();
    for i in 0..ALL {
        let d = [apart(&low[i], &high[i]), apart(&low[i], &none[i]), apart(&high[i], &none[i])];
        println!("{:<10} low/high {:5.1}%  low/silence {:5.1}%  high/silence {:5.1}%", NAMES[i].0, d[0], d[1], d[2]);
        if d.iter().any(|d| *d < 10.0) {
            bad.push(NAMES[i].0);
        }
    }
    assert!(bad.is_empty(), "low and high notes look alike, or one of them like silence: {bad:?}");
}

#[test]
fn silence_and_pause_come_to_rest() {
    let song = secs(9.0, |t, n| if t < 6.0 { band(t, n) } else { 0.0 });
    let mut bad = Vec::new();
    for pause in [false, true] {
        let mut p = Play::new();
        p.run(&song, 4000.0);
        let loud = p.watch(&song, 1900.0);
        if pause {
            p.app.key(Key::Char(' '));
            assert!(!p.app.sounding());
            p.run(&song, 1500.0);
        } else {
            // The pictures of the last seconds still have to run out.
            p.run(&song, 7000.0);
        }
        let rest = p.watch(&song, 1000.0);
        for i in 0..ALL {
            println!("{:<10} light {:5.2} to {:5.2}   movement {:5.2} to {:5.2}   pause {pause}", NAMES[i].0, loud[i].0, rest[i].0, loud[i].1, rest[i].1);
            if rest[i].0 > loud[i].0 * 0.75 || rest[i].1 > if pause { 0.0 } else { loud[i].1 * 0.15 } {
                bad.push((NAMES[i].0, pause));
            }
        }
        assert!(!pause || p.app.rate() < 30, "still drawing at full speed");
    }
    assert!(bad.is_empty(), "no rest: {bad:?}");
}

/// Large areas may not flash more than three times a second, however fast the drums are.
#[test]
fn nothing_flashes_hard() {
    let song = secs(8.0, |t, n| pad(t) * 0.5 + kick(t % 0.2) + n * 0.25 * (-(t % 0.1) * 40.0).exp());
    for calm in [false, true] {
        let mut p = Play::new();
        p.app.set.effects = if calm { "calm" } else { "full" }.into();
        p.run(&song, 4000.0);
        let mut last = p.shots();
        let mut count = vec![0; ALL];
        for _ in 0..90 {
            p.step(&song);
            let now = p.shots();
            for i in 0..ALL {
                // A flash: a quarter of the picture gets clearly brighter in one step, and all of it together too.
                let up = now[i].iter().zip(&last[i]).filter(|(a, b)| a.0 > b.0 + 0.1).count();
                let all = |s: &Shot| s.iter().map(|c| c.0).sum::<f32>() / s.len() as f32;
                count[i] += (up * 4 > now[i].len() && all(&now[i]) > all(&last[i]) + 0.05) as usize;
            }
            last = now;
        }
        let bad: Vec<_> = (0..ALL).filter(|&i| count[i] > 9).map(|i| (NAMES[i].0, count[i])).collect();
        assert!(bad.is_empty(), "flashes in three seconds: {bad:?}");
    }
}

/// How long each takes: cargo test --release -- --ignored --nocapture time_to_draw
#[test]
#[ignore]
fn time_to_draw() {
    let song = secs(4.0, band);
    let mut p = Play::new();
    p.run(&song, 3500.0);
    for (w, h) in [(W, H), (200, 50)] {
        p.app.resize(w, h);
        for i in 0..ALL {
            p.app.vis = i;
            let mut all: Vec<f64> = (0..41).map(|_| {
                let from = std::time::Instant::now();
                std::hint::black_box(picture(&p.app, false));
                from.elapsed().as_secs_f64() * 1000.0
            }).collect();
            all.sort_by(f64::total_cmp);
            println!("{w}x{h} {:<10} {:.3} ms", NAMES[i].0, all[20]);
        }
    }
    // What the terminal gets in a second.
    p.app.resize(W, H);
    for i in 0..ALL {
        let mut p = Play::new();
        p.app.vis = i;
        p.run(&song, 1000.0);
        let (mut painter, mut pics) = (crate::ui::paint::Painter::default(), crate::ui::pic::Pictures::new((10, 20)));
        painter.paint(&picture(&p.app, false), &mut pics);
        let n: usize = (0..60).map(|_| { p.step(&song); painter.paint(&picture(&p.app, false), &mut pics).len() }).sum();
        println!("{:<10} {} KB/s", NAMES[i].0, n / 2048);
    }
}
