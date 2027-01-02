use super::*;
use crate::audio::RATE;
use crate::lyrics::Line;
use crate::stream::Song;
use std::f32::consts::TAU;
use std::path::Path;
use std::time::{Duration, Instant};

const R: f64 = RATE as f64;

fn song(id: &str, secs: u32) -> Track {
    Track { service: Service::YouTube, id: id.into(), title: "".into(), artist: "".into(), secs, cover: None }
}

// ---- made-up music ----

/// Sound on one channel, to put instruments into.
struct Band(Vec<f32>, u32);

impl Band {
    fn new(secs: f64) -> Band {
        Band(vec![0.0; (secs * R) as usize], 7)
    }
    fn noise(&mut self) -> f32 {
        self.1 = self.1.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.1 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
    fn put(&mut self, at: f64, secs: f32, mut f: impl FnMut(&mut Band, f32) -> f32) {
        let from = (at * R).round() as usize;
        for i in 0..(secs * RATE as f32) as usize {
            let v = f(self, i as f32 / RATE as f32);
            if let Some(o) = self.0.get_mut(from + i) {
                *o += v;
            }
        }
    }
    fn kick(&mut self, at: f64, loud: f32) {
        self.put(at, 0.25, |_, t| (TAU * (50.0 * t + 3.0 * (1.0 - (-t * 35.0).exp()))).sin() * (-t * 16.0).exp() * loud);
    }
    fn snare(&mut self, at: f64, loud: f32) {
        self.put(at, 0.18, |b, t| (b.noise() * 0.6 + (TAU * 190.0 * t).sin() * 0.4) * (-t * 24.0).exp() * loud);
    }
    fn hat(&mut self, at: f64, loud: f32) {
        let mut last = 0.0;
        self.put(at, 0.05, |b, t| { let n = b.noise(); let v = n - last; last = n; v * 0.5 * (-t * 90.0).exp() * loud });
    }
    /// A struck string: a few overtones that die away.
    fn key(&mut self, at: f64, hz: f32, loud: f32) {
        self.put(at, 1.2, |_, t| (1..6).map(|h| (TAU * hz * h as f32 * t).sin() / (h * h) as f32 * (-t * 2.0 * h as f32).exp()).sum::<f32>() * (t * 400.0).min(1.0) * loud);
    }
    /// A voice: many overtones that waver together, a note of about half a second each.
    fn sing(&mut self, from: f64, to: f64, loud: f32) {
        let mut turn = 0f32;
        self.put(from, (to - from) as f32, |_, t| {
            let note = [220.0, 247.0, 262.0, 294.0, 247.0][(t * 1.7) as usize % 5];
            turn = (turn + note * (1.0 + 0.035 * (TAU * 5.5 * t).sin()) / RATE as f32).fract();
            (1..14).map(|h| (TAU * turn * h as f32).sin() / h as f32).sum::<f32>() * loud * (0.7 + 0.3 * (TAU * 1.7 * t).sin())
        });
    }
    fn stereo(&self) -> Vec<f32> {
        self.0.iter().flat_map(|v| [v.clamp(-1.0, 1.0); 2]).collect()
    }
    fn mood(&self) -> Mood {
        self.ear().mood().0
    }
    fn ear(&self) -> Ear {
        let mut e = Ear::new();
        self.0.chunks(1024).for_each(|c| e.add(&c.iter().flat_map(|v| [v.clamp(-1.0, 1.0); 2]).collect::<Vec<_>>()));
        e
    }
    fn bell(&mut self, at: f64, loud: f32) {
        let mut last = 0.0;
        self.put(at, 0.3, |b, t| { let n = b.noise(); let v = n - last; last = n; v * 0.5 * (-t * 14.0).exp() * loud });
    }
    fn open_hat(&mut self, at: f64, loud: f32) {
        let mut last = 0.0;
        self.put(at, 0.2, |b, t| { let n = b.noise(); let v = n - last; last = n; v * 0.5 * (-t * 20.0).exp() * loud });
    }
    /// A string of this length.
    fn note(&mut self, at: f64, hz: f32, loud: f32, secs: f32) {
        self.put(at, secs, |_, t| (1..6).map(|h| (TAU * hz * h as f32 * t).sin() / (h * h) as f32 * (-t * 2.0 * h as f32).exp()).sum::<f32>() * (t * 400.0).min(1.0) * loud);
    }
}

/// Kick and snare in turn, hi-hats twice as often. `late` is where in the beat the second hi-hat comes: 0.5 is straight, 0.667 swings.
fn drums(beats: impl Iterator<Item = f64>, secs: f64, late: f64) -> Band {
    let mut b = Band::new(secs);
    let all: Vec<f64> = beats.take_while(|t| *t < secs).collect();
    for (i, w) in all.windows(2).enumerate() {
        if i % 2 == 0 { b.kick(w[0], 0.7) } else { b.snare(w[0], 0.5) }
        b.hat(w[0], 0.25);
        b.hat(w[0] + (w[1] - w[0]) * late, 0.2);
    }
    b
}

fn steady(bpm: f64, first: f64) -> impl Iterator<Item = f64> {
    (0..).map(move |i| first + i as f64 * 60.0 / bpm)
}

/// How far the beat nearest to this place is from it, in milliseconds.
fn off(m: &Mood, at: f64) -> f64 {
    let p = 60.0 / m.bpm;
    let n = ((at - m.beat_at) / p).round();
    (m.beat_at + n * p - at) * 1000.0
}

/// 1 when this is the tempo, 2 or 0.5 for its double or half, 0 when it is neither.
fn times(m: &Mood, bpm: f64) -> f64 {
    [1.0, 2.0, 0.5].into_iter().find(|k| (m.bpm / k - bpm).abs() <= 0.1).unwrap_or(0.0)
}

fn every<T: Send>(v: &[f64], f: impl Fn(f64) -> T + Sync) -> Vec<(f64, T)> {
    std::thread::scope(|s| v.chunks(4).flat_map(|c| c.iter().map(|x| s.spawn(|| (*x, f(*x)))).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>()).collect())
}

#[test]
fn steady_drums_from_60_to_180() {
    let all = every(&[60.0, 67.0, 75.0, 82.0, 90.0, 93.7, 100.0, 108.0, 116.0, 120.0, 124.0, 128.0, 133.3, 140.0, 150.0, 160.0, 172.0, 180.0], |bpm| drums(steady(bpm, 0.137), 62.0, 0.5).mood());
    all.iter().for_each(|(bpm, m)| println!("{bpm}: {m:.3?} times {}, off {:.1} ms", times(m, *bpm), off(m, 0.137)));
    let mut other = Vec::new();
    for (bpm, m) in &all {
        let k = times(m, *bpm);
        assert!(k > 0.0, "{bpm}: {m:?}");
        let last = 0.137 + (60.0 * bpm / 60.0).floor() * 60.0 / bpm;
        // At half the tempo only every second beat is there.
        for at in if k == 0.5 { vec![] } else { vec![0.137, last] } {
            assert!(off(m, at).abs() < 10.0, "{bpm}: {} ms off at {at}", off(m, at));
        }
        assert!(m.sure >= 0.7, "{bpm}: {m:?}");
        if k != 1.0 {
            other.push(*bpm);
            assert!(m.clear < 0.5, "{bpm} counted {k} times, and sure of it: {m:?}");
        }
    }
    // Half or double isn't the right answer. It may only happen at the ends, and is said above to be uncertain.
    assert!(other.iter().all(|b| !(75.0..=160.0).contains(b)), "half or double at {other:?}");
}

#[test]
fn swing_keeps_its_tempo() {
    for (bpm, m) in every(&[84.0, 96.0, 112.0, 126.0, 144.0], |bpm| drums(steady(bpm, 0.3), 60.0, 2.0 / 3.0).mood()) {
        println!("{bpm}: {m:.3?}");
        assert!(times(&m, bpm) == 1.0 && m.sure >= 0.7 && off(&m, 0.3).abs() < 10.0, "{bpm}: {m:?} {}", off(&m, 0.3));
    }
}

fn piano(bpm: f64, secs: f64) -> Band {
    let mut b = Band::new(secs);
    for (i, t) in steady(bpm, 0.21).take_while(|t| *t < secs).enumerate() {
        let root = [131.0, 110.0, 147.0, 98.0][i / 4 % 4];
        if i % 2 == 0 {
            [1.0, 1.25, 1.5].iter().for_each(|k| b.key(t, root * k, 0.12));
        }
        b.key(t, root * [2.0, 2.5, 3.0, 2.25][i % 4], 0.14);
        if i % 4 == 2 {
            b.key(t + 30.0 / bpm, root * 2.667, 0.08);
        }
    }
    b
}

#[test]
fn a_song_without_drums_has_a_tempo_too() {
    for (bpm, m) in every(&[72.0, 88.0, 104.0, 118.0], |bpm| piano(bpm, 70.0).mood()) {
        let k = times(&m, bpm);
        println!("{bpm}: {m:.3?} times {k}");
        assert!(k == 1.0 || (k > 0.0 && m.clear < 0.5), "{bpm}: {m:?}");
        assert!(off(&m, 0.21).abs() < 10.0 || k == 0.5, "{bpm}: {m:?} {}", off(&m, 0.21));
    }
}

#[test]
fn a_tempo_that_changes_is_not_certain() {
    // From one tempo to another in the middle, ever faster, and by hand: each beat a little early or late.
    let (mut t, mut early) = (0.0, 1u32);
    let all = [
        drums(steady(100.0, 0.0).take_while(|t| *t < 40.0).chain(steady(131.0, 40.0)), 80.0, 0.5),
        drums((0..).map(|_| { let was = t; t += 60.0 / (96.0 + was * 0.4); was }), 80.0, 0.5),
        drums(steady(110.0, 0.0).scan(0.0, |d, t| { early = early.wrapping_mul(1664525).wrapping_add(1013904223); *d += ((early >> 16) as f64 / 65536.0 - 0.5) * 0.05; Some(t + *d + 0.1) }), 80.0, 0.5),
    ];
    for b in all {
        let m = b.mood();
        println!("{m:.3?}");
        assert!(m.sure < 0.5, "{m:?}");
    }
}

/// The rhythms of the review: music with the beat elsewhere than one expects. The beats that people count, and the sound.
type Hit = fn(&mut Band, usize, f64, f64);

fn grid(bpm: f64, hit: Hit) -> (Band, Vec<f64>) {
    let (mut b, all) = (Band::new(110.0), steady(bpm, 0.137).take_while(|t| *t < 110.0).collect::<Vec<_>>());
    all.iter().enumerate().for_each(|(i, t)| hit(&mut b, i, *t, 60.0 / bpm));
    (b, all)
}

fn walk(secs: f64, bpm: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut t = 0.1;
    std::iter::from_fn(|| { let was = t; t += 60.0 / bpm(t); (was < secs).then_some(was) }).collect()
}

fn along(all: Vec<f64>, secs: f64) -> (Band, Vec<f64>) {
    (drums(all.iter().copied(), secs, 0.5), all.into_iter().take_while(|t| *t < secs).collect())
}

fn rhythm(name: &str) -> (Band, Vec<f64>) {
    let run = |from: f64, n: usize, bpm: f64| steady(bpm, from).take(n);
    let waltz: Hit = |b, i, t, _| { if i % 3 == 0 { b.kick(t, 0.7) } else { b.snare(t, 0.3) } b.hat(t, 0.22); b.note(t, [131.0, 165.0, 196.0][i % 3], 0.12, 1.0); };
    let six: Hit = |b, i, t, p| { if i % 2 == 0 { b.kick(t, 0.7) } else { b.snare(t, 0.5) } (0..3).for_each(|k| b.hat(t + k as f64 * p / 3.0, 0.22)); };
    let jazz: Hit = |b, i, t, p| {
        b.bell(t, 0.15);
        if i % 2 == 1 { b.bell(t + p * 2.0 / 3.0, 0.12); b.hat(t, 0.12); }
        b.note(t, [65.0, 73.0, 82.0, 87.0, 98.0, 87.0, 82.0, 73.0][i % 8], 0.2, 0.5);
    };
    let double: Hit = |b, i, t, p| { (0..4).for_each(|k| b.kick(t + k as f64 * p / 4.0, 0.5)); if i % 2 == 1 { b.snare(t, 0.5); } b.hat(t, 0.22); };
    let half: Hit = |b, i, t, p| {
        if i % 4 == 0 { b.kick(t, 0.7); }
        if i % 4 == 2 { b.snare(t, 0.5); }
        if i % 8 == 5 { b.kick(t + p / 2.0, 0.7); }
        (0..2).for_each(|k| b.hat(t + k as f64 * p / 2.0, 0.22));
    };
    let dnb: Hit = |b, i, t, p| {
        if i % 4 == 0 { b.kick(t, 0.7); }
        if i % 4 == 2 { b.kick(t + p / 2.0, 0.7); }
        if i % 2 == 1 { b.snare(t, 0.5); }
        (0..2).for_each(|k| b.hat(t + k as f64 * p / 2.0, 0.22));
    };
    let offbeat: Hit = |b, i, t, p| { b.kick(t, 0.25); b.open_hat(t + p / 2.0, 0.5); b.note(t + p / 2.0, 110.0, 0.25, 0.3); if i % 2 == 1 { b.snare(t, 0.15); } };
    let reggae: Hit = |b, i, t, p| {
        if i % 4 == 2 { b.kick(t, 0.5); b.snare(t, 0.25); }
        [262.0, 330.0, 392.0].iter().for_each(|h| b.note(t + p / 2.0, *h, 0.15, 0.2));
        b.hat(t, 0.08);
        b.hat(t + p / 2.0, 0.08);
    };
    let dem: Hit = |b, i, t, p| { b.kick(t, 0.7); b.snare(t + p * if i % 2 == 0 { 0.75 } else { 0.5 }, 0.5); (0..4).for_each(|k| b.hat(t + k as f64 * p / 4.0, 0.1)); };
    let dotted: Hit = |b, i, t, p| {
        if i % 4 == 0 { b.kick(t, 0.4); }
        if i % 3 == 0 { (0..4).for_each(|k| b.note(t + k as f64 * p * 0.75, [220.0, 262.0, 330.0, 392.0][k], 0.3, 0.4)); }
    };
    let samba: Hit = |b, i, t, p| {
        b.kick(t, if i % 2 == 0 { 0.3 } else { 0.6 });
        (0..4).for_each(|k| b.hat(t + k as f64 * p / 4.0, [0.25, 0.12, 0.12, 0.25][k]));
        [&[0, 3][..], &[2], &[1, 3], &[2]][i % 4].iter().for_each(|k| b.snare(t + *k as f64 * p / 4.0, 0.35));
    };
    let five: Hit = |b, i, t, p| { if i % 5 == 0 || i % 5 == 3 { b.kick(t, 0.7) } else { b.snare(t, 0.3) } b.hat(t, 0.22); b.hat(t + p / 2.0, 0.1); };
    let seven: Hit = |b, i, t, _| { match i % 7 { 0 => b.kick(t, 0.7), 2 | 4 => b.snare(t, 0.4), _ => b.hat(t, 0.22) } b.hat(t, 0.22); };
    let wave = |by: f64, secs: f64| move |t: f64| 120.0 * (1.0 + by * (std::f64::consts::TAU * t / secs).sin());
    match name {
        "waltz150" => grid(150.0, waltz),
        "waltz96" => grid(96.0, waltz),
        "six8_60" => grid(60.0, six),
        "six8_80" => grid(80.0, six),
        "jazz136" => grid(136.0, jazz),
        "jazz220" => grid(220.0, jazz),
        "doublebass180" => grid(180.0, double),
        "doublebass120" => grid(120.0, double),
        "halftime140" => grid(140.0, half),
        "halftime90" => grid(90.0, half),
        "dnb174" => grid(174.0, dnb),
        "offbeathouse124" => grid(124.0, offbeat),
        "reggae76" => grid(76.0, reggae),
        "reggae140" => grid(140.0, reggae),
        "reggaeton95" => grid(95.0, dem),
        "dotted130" => grid(130.0, dotted),
        "samba104" => grid(104.0, samba),
        "five168" => grid(168.0, five),
        "seven_eighths210" => grid(210.0, seven),
        "steady120" => along(walk(110.0, |_| 120.0), 110.0),
        "drift+0.2" => along(walk(180.0, |t| 120.0 + 0.2 * t / 180.0), 180.0),
        "drift+0.5" => along(walk(180.0, |t| 120.0 + 0.5 * t / 180.0), 180.0),
        "drift+1" => along(walk(180.0, |t| 120.0 + t / 180.0), 180.0),
        "drift+2" => along(walk(180.0, |t| 120.0 + 2.0 * t / 180.0), 180.0),
        "live_wander" => along(walk(180.0, wave(0.006, 50.0)), 180.0),
        "live_wander_small" => along(walk(180.0, wave(0.003, 40.0)), 180.0),
        "other_intro" => along(run(0.1, 56, 112.0).chain(run(30.1, 299, 120.0)).collect(), 180.0),
        "shift_outro" => along(run(0.1, 290, 120.0).chain(run(145.35, 70, 120.0)).collect(), 180.0),
        "slower_end" => along(run(0.1, 310, 120.0).chain(run(155.1, 46, 110.0)).collect(), 180.0),
        "ritard" => along(run(0.1, 330, 120.0).chain((0..20).scan(165.1, |t, k| { *t += 0.5 + 0.02 * k as f64; Some(*t) })).collect(), 180.0),
        "free_intro" => {
            let (mut b, all) = along(run(35.2, 240, 126.0).collect(), 150.0);
            let mut t = 0.5;
            while t < 35.0 {
                let x = (b.noise().abs(), b.noise().abs());
                b.note(t, [131.0, 165.0, 196.0, 220.0][(x.0 * 4.0) as usize % 4], 0.25, 1.0);
                t += 0.5 + 0.8 * x.1 as f64;
            }
            (b, all)
        }
        _ => panic!("{name}"),
    }
}

/// How far these beats are from the real ones between two places, in milliseconds. Half, double and a quarter of the tempo are right as far as they lie on beats; any other tempo never is.
fn astray(p: &Place, real: &[f64], from: f64, to: f64) -> f64 {
    let real: Vec<f64> = real.iter().copied().filter(|t| (from..to).contains(t)).collect();
    // Where nobody can count there is no right answer.
    if p.bpm <= 0.0 || real.len() < 8 || real[0] > from + 3.0 {
        return f64::MAX;
    }
    let step = 60.0 / p.bpm;
    let own = (real[real.len() - 1] - real[0]) / (real.len() - 1) as f64;
    let Some(k) = [0.25, 0.5, 1.0, 2.0].into_iter().find(|k| (own / step / k - 1.0).abs() < 0.02) else { return f64::MAX };
    if k >= 1.0 {
        real.iter().map(|t| { let n = (t - p.beat_at) / step; (n - n.round()).abs() * step }).fold(0.0, f64::max) * 1000.0
    } else {
        let n = ((real[0] - p.beat_at) / step).ceil() as i64;
        (n..).map(|n| p.beat_at + n as f64 * step).take_while(|t| *t <= real[real.len() - 1]).map(|t| real.iter().map(|r| (r - t).abs()).fold(1.0, f64::min)).fold(0.0, f64::max) * 1000.0
    }
}

const RHYTHMS: [&str; 31] = ["waltz150", "waltz96", "six8_60", "six8_80", "jazz136", "jazz220", "doublebass180", "doublebass120", "halftime140", "halftime90", "dnb174", "offbeathouse124", "reggae76", "reggae140", "reggaeton95", "dotted130", "samba104", "five168", "seven_eighths210", "steady120", "drift+0.2", "drift+0.5", "drift+1", "drift+2", "live_wander", "live_wander_small", "other_intro", "shift_outro", "slower_end", "ritard", "free_intro"];

/// More rhythms of the review: music that leaves the beat out, or strikes before it.
fn sly(name: &str) -> (Band, Vec<f64>) {
    let g = |bpm: f64, secs: f64, hit: &dyn Fn(&mut Band, usize, f64, f64)| {
        let (mut b, all) = (Band::new(secs), steady(bpm, 0.137).take_while(|t| *t < secs).collect::<Vec<_>>());
        all.iter().enumerate().for_each(|(i, t)| hit(&mut b, i, *t, 60.0 / bpm));
        (b, all)
    };
    let bass = |b: &mut Band, t: f64, l: f32| b.note(t, 55.0, l, 0.18);
    match name {
        "shuffle_blues70" => g(70.0, 110.0, &|b, i, t, p| { if i % 2 == 0 { b.kick(t, 0.6) } else { b.snare(t, 0.5) } (0..3).for_each(|k| if k != 1 { b.hat(t + k as f64 * p / 3.0, 0.25) }); bass(b, t, 0.3); bass(b, t + p * 2.0 / 3.0, 0.25); }),
        "no_hats_syncopated100" => g(100.0, 110.0, &|b, i, t, p| match i % 4 { 0 => b.kick(t, 0.7), 1 => { b.snare(t, 0.6); b.kick(t + p / 2.0, 0.7); } 2 => b.kick(t + p / 2.0, 0.7), _ => b.snare(t, 0.6) }),
        "disco118" => g(118.0, 110.0, &|b, i, t, p| { b.kick(t, 0.7); b.open_hat(t + p / 2.0, 0.5); bass(b, t + p / 2.0, 0.4); bass(b, t, 0.2); if i % 2 == 1 { b.snare(t, 0.4); } }),
        "psy142" => g(142.0, 110.0, &|b, _, t, p| { b.kick(t, 0.5); (1..4).for_each(|k| b.note(t + k as f64 * p / 4.0, 55.0, 0.5, 0.09)); b.hat(t + p / 2.0, 0.3); }),
        "offbeat_bass128" => g(128.0, 110.0, &|b, i, t, p| { b.kick(t, 0.3); b.note(t + p / 2.0, 55.0, 0.7, 0.2); b.open_hat(t + p / 2.0, 0.3); if i % 2 == 1 { b.snare(t, 0.2); } }),
        "offbeat_bass_only128" => g(128.0, 110.0, &|b, i, t, p| { b.note(t + p / 2.0, 55.0, 0.7, 0.2); b.open_hat(t + p / 2.0, 0.3); if i % 2 == 1 { b.snare(t, 0.2); } }),
        "ska160" => g(160.0, 110.0, &|b, i, t, p| { if i % 2 == 0 { b.kick(t, 0.4) } else { b.snare(t, 0.4) } [262.0, 330.0, 392.0].iter().for_each(|h| b.note(t + p / 2.0, *h, 0.2, 0.12)); bass(b, t, 0.2); }),
        "tresillo128" => g(128.0, 110.0, &|b, i, t, p| { if i % 4 == 0 { [0, 3, 6, 9, 12, 14].iter().for_each(|k| b.kick(t + *k as f64 * p / 4.0, 0.6)); } if i % 2 == 1 { b.snare(t, 0.3); } }),
        "tresillo_nosnare128" => g(128.0, 110.0, &|b, i, t, p| if i % 4 == 0 { [0, 3, 6, 9, 12, 14].iter().for_each(|k| { b.kick(t + *k as f64 * p / 4.0, 0.6); b.note(t + *k as f64 * p / 4.0, 220.0, 0.2, 0.2); }); }),
        "afro12_8_110" => g(110.0, 110.0, &|b, i, t, p| { if i % 4 == 0 { [0, 2, 4, 5, 7, 9, 11].iter().for_each(|k| b.bell(t + *k as f64 * p / 3.0, 0.3)); } if i % 2 == 0 { b.kick(t, 0.4); } b.hat(t + p / 3.0, 0.1); b.hat(t + p * 2.0 / 3.0, 0.1); }),
        "afro_bell_only110" => g(110.0, 110.0, &|b, i, t, p| if i % 4 == 0 { [0, 2, 4, 5, 7, 9, 11].iter().for_each(|k| b.bell(t + *k as f64 * p / 3.0, 0.3)); }),
        "clave100" => g(100.0, 110.0, &|b, i, t, p| { if i % 8 == 0 { [0.0, 1.5, 3.0, 5.0, 6.0].iter().for_each(|k| b.bell(t + k * p, 0.4)); } b.note(t + p / 2.0, 98.0, 0.3, 0.2); if i % 2 == 1 { b.note(t + p * 0.75, 98.0, 0.3, 0.2); } }),
        "laid_back90" => g(90.0, 110.0, &|b, i, t, p| { if i % 2 == 0 { b.kick(t, 0.6) } else { b.snare(t + 0.035, 0.6) } bass(b, t + 0.045, 0.4); b.hat(t, 0.2); b.hat(t + p * 0.58, 0.2); }),
        "kick_in_threes120" => g(120.0, 110.0, &|b, i, t, p| { if i % 3 == 0 { b.kick(t, 0.6); b.kick(t + p * 1.5, 0.6); } if i % 2 == 1 { b.snare(t, 0.25); } b.hat(t, 0.15); }),
        "trap_triplets140" => g(140.0, 110.0, &|b, i, t, p| { (0..3).for_each(|k| b.hat(t + k as f64 * p / 3.0, 0.25)); if i % 8 == 0 { b.kick(t, 0.7); b.kick(t + p * 2.5, 0.7); b.kick(t + p * 5.5, 0.7); } if i % 4 == 2 { b.snare(t, 0.5); } }),
        "arp_in_threes125" => g(125.0, 110.0, &|b, i, t, p| (0..4).for_each(|k| { let n = i * 4 + k; b.note(t + k as f64 * p / 4.0, [440.0, 262.0, 330.0][n % 3], if n % 3 == 0 { 0.35 } else { 0.12 }, 0.15); })),
        "pushed_chords110" => g(110.0, 110.0, &|b, i, t, p| { b.hat(t, 0.12); if i % 2 == 1 { b.snare(t, 0.15); } if i % 2 == 0 { [131.0, 165.0, 196.0].iter().for_each(|h| b.note(t - p / 2.0, *h, 0.25, 0.8)); b.note(t - p / 2.0, 65.0, 0.4, 0.5); } }),
        "pushed_16th105" => g(105.0, 110.0, &|b, i, t, p| { if i % 2 == 0 { b.kick(t - p / 4.0, 0.6); b.note(t - p / 4.0, 65.0, 0.4, 0.5) } else { b.snare(t, 0.3) } b.hat(t, 0.15); b.hat(t + p / 2.0, 0.15); }),
        "busy_funk100" => g(100.0, 110.0, &|b, i, t, p| { let n = i % 4; (0..4).for_each(|k| b.hat(t + k as f64 * p / 4.0, [0.2, 0.1, 0.25, 0.1][k])); [&[0, 2][..], &[3], &[1, 2], &[3]][n].iter().for_each(|k| { b.kick(t + *k as f64 * p / 4.0, 0.5); bass(b, t + *k as f64 * p / 4.0, 0.3) }); if n % 2 == 1 { b.snare(t, 0.5); } if n == 2 { b.snare(t + p * 0.25, 0.15); } }),
        "step_in_first_part" => along(walk(110.0, |t| if t < 12.0 { 120.0 } else { 123.0 }), 110.0),
        "last_6s_shifted" => along(steady(120.0, 0.1).take(208).chain(steady(120.0, 104.35).take(20)).collect(), 110.0),
        "last_12s_shifted" => along(steady(120.0, 0.1).take(196).chain(steady(120.0, 98.35).take(30)).collect(), 110.0),
        "first_6s_shifted" => along(steady(120.0, 0.1).take(12).chain(steady(120.0, 6.35).take(210)).collect(), 110.0),
        "first_10s_other_tempo" => along(steady(96.0, 0.1).take(16).chain(steady(120.0, 10.1).take(210)).collect(), 110.0),
        "quarter_gap" => along(steady(128.0, 0.1).take(200).chain(steady(128.0, 0.1 + 200.0 * 0.46875 + 0.117).take(40)).collect(), 110.0),
        _ => panic!(),
    }
}

const SLY: [&str; 25] = ["shuffle_blues70", "no_hats_syncopated100", "disco118", "psy142", "offbeat_bass128", "offbeat_bass_only128", "ska160", "tresillo128", "tresillo_nosnare128", "afro12_8_110", "afro_bell_only110", "clave100", "laid_back90", "kick_in_threes120", "trap_triplets140", "arp_in_threes125", "pushed_chords110", "pushed_16th105", "busy_funk100", "step_in_first_part", "last_6s_shifted", "last_12s_shifted", "first_6s_shifted", "first_10s_other_tempo", "quarter_gap"];

/// Where beats that are certain are wrong, and where certain ones are right.
fn certain(names: &[&str], make: fn(&str) -> (Band, Vec<f64>)) -> (Vec<String>, Vec<String>) {
    let n: Vec<f64> = (0..names.len()).map(|i| i as f64).collect();
    let (mut wrong, mut good) = (Vec::new(), Vec::new());
    for (i, (secs, real, (m, first, last))) in every(&n, |i| { let (b, real) = make(names[i as usize]); (b.0.len() as f64 / R, real, b.ear().mood()) }) {
        let (name, whole) = (names[i as usize], Place { bpm: m.bpm, beat_at: m.beat_at, sure: m.sure });
        for (part, p, from, to) in [("whole", whole, 0.0, secs), ("start", first, 0.0, 30.0), ("end", last, secs - 30.0, secs)] {
            let off = astray(&p, &real, from, to);
            println!("{name} {part}: {:.2} bpm, sure {:.2}, {}", p.bpm, p.sure, if off > 1e6 { "another tempo".into() } else { format!("{off:.0} ms off at most") });
            if p.sure >= 0.7 {
                if off > 30.0 { wrong.push(format!("{name} {part} {p:?} {off:.0}")) } else { good.push(format!("{name} {part}")) }
            }
        }
    }
    (wrong, good)
}

/// What a mix relies on: how wrong a tempo is that counts as certain, and how far that draws the beats apart in 8 seconds near the change.
#[test]
fn a_certain_tempo_is_right_to_a_fraction() {
    let all: Vec<(&str, fn(&str) -> (Band, Vec<f64>))> = RHYTHMS.iter().map(|n| (*n, rhythm as fn(&str) -> _)).chain(SLY.iter().map(|n| (*n, sly as fn(&str) -> _))).chain(FRESH.iter().filter(|n| **n != "kick_offbeat120").map(|n| (*n, fresh as fn(&str) -> _))).collect();
    let n: Vec<f64> = (0..all.len()).map(|i| i as f64).collect();
    let mut found = Vec::new();
    for (i, (secs, real, (_, first, last))) in every(&n, |i| { let (name, make) = all[i as usize]; let (b, real) = make(name); (b.0.len() as f64 / R, real, b.ear().mood()) }) {
        // The next song is heard from its start on, and the change is over when the playing one ends.
        for (part, p, from, to, near) in [("start", first, 0.0, 30.0, (0.0, 10.0)), ("end", last, secs - 30.0, secs, (secs - 14.0, secs))] {
            let beats: Vec<f64> = real.iter().copied().filter(|t| (from..to).contains(t)).collect();
            if p.sure < 0.7 || beats.len() < 8 {
                continue;
            }
            let (own, step) = ((beats[beats.len() - 1] - beats[0]) / (beats.len() - 1) as f64, 60.0 / p.bpm);
            let k = [0.25, 0.5, 1.0, 2.0].into_iter().min_by(|a, b| (own / step / a - 1.0).abs().total_cmp(&(own / step / b - 1.0).abs())).unwrap();
            let wrong = (own / step / k - 1.0).abs() * 100.0;
            // Beats of the real song, each beside its place in the other tempo.
            let off: Vec<(f64, f64)> = real.iter().copied().filter(|t| (near.0..near.1).contains(t)).enumerate().filter(|(i, _)| k >= 1.0 || i % (1.0 / k) as usize == 0).map(|(_, t)| { let n = (t - p.beat_at) / (step * k.min(1.0)); (t, (n - n.round()) * step * k.min(1.0) * 1000.0) }).collect();
            let apart = off.iter().flat_map(|a| off.iter().filter(move |b| (0.0..=8.0).contains(&(b.0 - a.0))).map(move |b| (b.1 - a.1).abs())).fold(0.0, f64::max);
            found.push((wrong, apart, format!("{} {part}", all[i as usize].0)));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("{} certain tempos; the most wrong ones:", found.len());
    found.iter().take(8).for_each(|f| println!("{:.3} %, {:.1} ms in 8 s: {}", f.0, f.1, f.2));
    let far = found.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    println!("furthest apart: {:.1} ms in 8 s, {:.3} %: {}", far.1, far.0, far.2);
    assert!(found.len() > 20 && found[0].0 < 0.35 && far.1 < 30.0);
}

#[test]
fn beats_that_are_left_out_or_come_early_are_not_certain() {
    let (wrong, good) = certain(&SLY, sly);
    println!("certain and right: {good:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Ten more, made up after the rule was finished. Of these, "kick_dotted128" was wrong and certain at first. Of the five at the end, made up after that, three were too. All four were mended.
fn fresh(name: &str) -> (Band, Vec<f64>) {
    match name {
        "bossa130" => grid(130.0, |b, i, t, p| { if i % 2 == 0 { b.kick(t, 0.4); b.kick(t + p * 1.5, 0.4); } if i % 8 == 0 { [0.0, 1.5, 3.0, 5.0, 6.5].iter().for_each(|k| b.snare(t + k * p, 0.2)); } (0..2).for_each(|k| b.hat(t + k as f64 * p / 2.0, 0.15)); }),
        "snare_on_four112" => grid(112.0, |b, i, t, p| { b.snare(t, 0.4); if i % 4 == 0 { [0.0, 1.5, 2.5].iter().for_each(|k| b.kick(t + k * p, 0.6)); } b.note(t, [65.0, 82.0, 98.0, 82.0][i % 4], 0.2, 0.3); }),
        "train100" => grid(100.0, |b, i, t, p| { if i % 2 == 0 { b.kick(t, 0.5); } (0..4).for_each(|k| b.snare(t + k as f64 * p / 4.0, [0.1, 0.1, 0.35, 0.1][k])); }),
        "polka115" => grid(115.0, |b, i, t, p| { b.kick(t, 0.5); [262.0, 330.0, 392.0].iter().for_each(|h| b.note(t + p / 2.0, *h, 0.2, 0.15)); b.note(t, [65.0, 98.0][i % 2], 0.3, 0.3); }),
        "early_clap126" => grid(126.0, |b, i, t, p| { b.kick(t, 0.6); if i % 2 == 1 { b.snare(t - 0.04, 0.5); } b.open_hat(t + p / 2.0, 0.3); }),
        "kick_offbeat120" => grid(120.0, |b, _, t, p| { b.kick(t + p / 2.0, 0.6); b.hat(t, 0.2); b.bell(t, 0.1); }),
        "kick_dotted128" => grid(128.0, |b, i, t, p| { if i % 3 == 0 { (0..4).for_each(|k| b.kick(t + k as f64 * p * 0.75, 0.6)); } (0..2).for_each(|k| b.hat(t + k as f64 * p / 2.0, 0.2)); }),
        "drums_in_threes120" => grid(120.0, |b, i, t, p| { if i % 3 == 0 { b.kick(t, 0.6); b.snare(t + p * 1.5, 0.5); } b.hat(t, 0.2); b.note(t, 196.0, 0.15, 0.3); }),
        "short_bass_offbeat124" => grid(124.0, |b, i, t, p| { b.note(t + p / 2.0, 55.0, 0.6, 0.09); b.hat(t + p / 2.0, 0.2); if i % 4 == 0 { b.note(t, 262.0, 0.15, 1.5); } }),
        "half_a_beat_later_after_15s" => along(steady(118.0, 0.1).take(30).chain(steady(118.0, 0.1 + 30.5 * 60.0 / 118.0).take(200)).collect(), 110.0),
        "kick_in_fives125" => grid(125.0, |b, i, t, p| { if i % 5 == 0 { (0..4).for_each(|k| b.kick(t + k as f64 * p * 1.25, 0.6)); } b.hat(t, 0.2); }),
        "kick_dotted_snare90" => grid(90.0, |b, i, t, p| { if i % 3 == 0 { (0..4).for_each(|k| b.kick(t + k as f64 * p * 0.75, 0.5)); } if i % 2 == 1 { b.snare(t, 0.3); } }),
        "kick_offbeat_snare110" => grid(110.0, |b, i, t, p| { if i % 2 == 0 { b.kick(t + p / 2.0, 0.6) } else { b.snare(t, 0.4) } b.hat(t, 0.15); }),
        "drums_in_fives130" => grid(130.0, |b, i, t, p| { if i % 5 == 0 { [0.0, 2.5].iter().for_each(|k| { b.kick(t + k * p, 0.6); b.snare(t + (k + 1.25) * p, 0.5); }); } b.hat(t, 0.2); }),
        "waltz_two_against_three150" => grid(150.0, |b, i, t, p| { if i % 3 == 0 { b.kick(t, 0.6); b.kick(t + p * 1.5, 0.5); b.note(t, 65.0, 0.2, 0.6); } else { b.note(t, 262.0, 0.2, 0.2); } b.hat(t, 0.1); }),
        _ => panic!("{name}"),
    }
}

const FRESH: [&str; 15] = ["bossa130", "snare_on_four112", "train100", "polka115", "early_clap126", "kick_offbeat120", "kick_dotted128", "drums_in_threes120", "short_bass_offbeat124", "half_a_beat_later_after_15s", "kick_in_fives125", "kick_dotted_snare90", "kick_offbeat_snare110", "drums_in_fives130", "waltz_two_against_three150"];

#[test]
fn rhythms_that_were_made_up_after_the_rule() {
    let (mut wrong, good) = certain(&FRESH, fresh);
    // A bass drum on every offbeat and nothing else but hi-hats: everybody takes the bass drum for the beat.
    wrong.retain(|w| !w.starts_with("kick_offbeat120"));
    println!("certain and right: {good:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn wrong_beats_are_never_certain() {
    let (wrong, good) = certain(&RHYTHMS, rhythm);
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Declining everything would be right as well, but of no use.
    for g in ["steady120 whole", "steady120 start", "steady120 end", "six8_80 start", "halftime140 end", "other_intro end", "shift_outro start", "shift_outro end", "slower_end start", "free_intro end", "drift+0.5 start", "drift+0.5 end"] {
        assert!(good.iter().any(|x| x == g), "{g} is right, and should be certain: {good:?}");
    }
}

#[test]
fn a_file_of_another_version_is_read_or_set_aside() {
    let dir = std::env::temp_dir().join(format!("tp-mood-version-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("moods.json");
    let name = f.to_str().unwrap();
    let row = |n: usize, more: &str| format!(r#"{{"songs":[["00000000000000aa",[12000000,1000,50,50,90,90,200,3,0{}{more}]]]}}"#, ",1".repeat(n - 9));
    for (what, text, whole) in [("older", row(9, ""), true), ("newer", row(18, ""), true), ("with more than numbers", row(17, r#",-1,2.5,"x",99999999999"#), true), ("of another kind", r#"{"songs":{"a":1}}"#.into(), false), ("cut in half", r#"{"songs":[["0000"#.into(), false)] {
        let clean = || std::fs::read_dir(&dir).unwrap().for_each(|e| std::fs::remove_file(e.unwrap().path()).unwrap());
        let aside = || std::fs::read_to_string(f.with_extension("damaged")).ok();
        // At the start, and when another window wrote it while this one runs.
        std::fs::write(&f, &text).unwrap();
        let m = Moods::default();
        m.load_from(name);
        let n = m.lock().book.songs.get(&0xaa).map(|k| (k.mood.bpm, k.heard));
        assert_eq!((n, aside()), if whole { (Some((120.0, 200)), None) } else { (None, Some(text.clone())) }, "{what}");
        clean();
        std::fs::write(&f, &text).unwrap();
        let m = Moods::default();
        m.lock().put(7, Known { heard: 30, start: true, ..Known::default() });
        m.save_to(name);
        let now: Book = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        assert!(now.songs.contains_key(&7) && now.songs.contains_key(&0xaa) == whole && aside() == (!whole).then(|| text.clone()), "{what}");
        clean();
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A file that ended the program is left out by everything that reads in the background, until another one is in its place.
#[test]
fn a_file_that_ended_the_program_is_not_read_again() {
    let dir = std::env::temp_dir().join(format!("tp-mood-fell-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (p, t) = (wav("fell", &drums(steady(120.0, 0.2), 35.0, 0.5).stereo()), song("a", 35));
    let stamp = Song::stamp_of(std::fs::metadata(&p));
    std::fs::write(dir.join("reading-1-0.note"), format!("{:016x}{stamp:016x}p", key(&t))).unwrap();
    let (m, r, marks) = (Moods::default(), reader(), mark::Marks::default());
    marks.open(&dir);
    r.heed(&marks);
    assert!(marks.refuses(&t, &p) && !marks.refuses(&song("b", 35), &p));
    m.read_next(Some(true), false);
    let next = || { let mut n = m.next(&t, &p).unwrap(); n.mains = || true; n };
    let todo = || { let mut l = m.todo([(t.clone(), p.clone())].into_iter()); l.mains = || true; l };
    r.read(&t, p.clone(), m.want(&t, 0), None);
    r.soon(next());
    r.idle(todo());
    assert!(wait(|| m.1.now() == (State::Done, 0, 1, 1)), "{:?}", m.1.now());
    std::thread::sleep(Duration::from_millis(300));
    assert!(m.of(&t).is_none() && r.steps(Some(&t)) == [0; crate::energy::STEPS]);
    // Another file with the same name.
    wav("fell", &drums(steady(120.0, 0.2), 36.0, 0.5).stereo());
    r.idle(todo());
    assert!(wait(|| m.of(&t).is_some()) && !marks.refuses(&t, &p));
    assert!(wait(|| std::fs::read_to_string(dir.join("unreadable.json")).is_ok_and(|s| s == "[]")));
    marks.close();
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_dir_all(dir);
}

/// Otherwise it is the first at every start, and every early end counts against it.
#[test]
fn a_file_whose_reading_was_interrupted_comes_last() {
    let dir = std::env::temp_dir().join(format!("tp-mood-late-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = wav("late", &drums(steady(120.0, 0.2), 35.0, 0.5).stereo());
    let (a, b) = (song("a", 35), song("b", 35));
    std::fs::write(dir.join("reading-1-0.note"), format!("{:016x}{:016x}", key(&a), Song::stamp_of(std::fs::metadata(&p)))).unwrap();
    let (m, r, marks) = (Moods::default(), reader(), mark::Marks::default());
    marks.open(&dir);
    r.heed(&marks);
    let todo = |room| { let mut l = m.todo([(a.clone(), p.clone()), (b.clone(), p.clone())].into_iter()); (l.mains, l.room) = (|| true, room); l };
    // There is room for one more.
    r.idle(todo(1));
    assert!(wait(|| m.1.now().0 == State::Full));
    assert!(m.of(&b).is_some() && m.of(&a).is_none());
    r.idle(todo(5));
    assert!(wait(|| m.of(&a).is_some()));
    marks.close();
    let _ = std::fs::remove_file(p);
    let _ = std::fs::remove_dir_all(dir);
}

/// The song that plays next is read only where that is allowed.
#[test]
fn the_next_song_is_read_only_when_that_is_wanted() {
    for (listen, mixing, may) in [(None, false, false), (Some(false), false, false), (Some(true), false, true), (None, true, true), (Some(false), true, false), (Some(true), true, true)] {
        assert_eq!(may_read_next(listen, mixing), may, "{listen:?} {mixing}");
    }
    let p = wav("next", &drums(steady(120.0, 0.2), 35.0, 0.5).stereo());
    let (m, r, t) = (Moods::default(), reader(), song("a", 35));
    // Nobody asked for it yet.
    assert!(m.next(&t, &p).is_none());
    m.read_next(Some(false), true);
    assert!(m.next(&t, &p).is_none());
    m.read_next(Some(true), false);
    let next = |mains: fn() -> bool| { let mut n = m.next(&t, &p).unwrap(); n.mains = mains; n };
    // On the battery, and when it was switched off before the reader came to it.
    r.soon(next(|| false));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(m.of(&t).is_none());
    r.soon(next(|| true));
    m.read_next(Some(false), false);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(m.of(&t).is_none());
    m.read_next(None, true);
    r.soon(next(|| true));
    assert!(wait(|| m.of(&t).is_some()));
    let _ = std::fs::remove_file(p);
}

#[test]
fn silence_noise_and_odd_sound_have_no_beat() {
    assert_eq!(Band::new(40.0).mood(), Mood::default());
    assert_eq!(Band::new(0.0).mood(), Mood::default());
    let mut hiss = Band::new(60.0);
    (0..hiss.0.len()).for_each(|i| hiss.0[i] = hiss.noise() * 0.1);
    let mut tone = Band::new(60.0);
    tone.0.iter_mut().enumerate().for_each(|(i, v)| *v = (TAU * 220.0 * i as f32 / RATE as f32).sin() * 0.3);
    for b in [hiss, tone] {
        let m = b.mood();
        println!("{m:.3?}");
        assert!(m.sure < 0.3 && m.voice < 0.3, "{m:?}");
    }
    let mut e = Ear::new();
    e.add(&[f32::NAN; 4096]);
    e.add(&[f32::INFINITY; 4096]);
    e.add(&drums(steady(120.0, 0.0), 40.0, 0.5).stereo());
    let m = e.mood().0;
    assert!((m.bpm - 120.0).abs() < 0.1 && m.energy.is_finite(), "{m:?}");
}

#[test]
fn singing_and_liveliness_are_told_apart() {
    let (mut sung, mut keys) = (piano(90.0, 40.0), piano(90.0, 40.0));
    sung.sing(4.0, 36.0, 0.06);
    (0..keys.0.len()).for_each(|i| keys.0[i] *= 0.5);
    let (sung, keys, beat) = (sung.mood(), keys.mood(), drums(steady(128.0, 0.0), 40.0, 0.5).mood());
    println!("{sung:.3?}\n{keys:.3?}\n{beat:.3?}");
    assert!(sung.voice > 0.5 && keys.voice < 0.3 && beat.voice < 0.3);
    assert!(beat.energy > keys.energy + 0.2);
}

// ---- keeping ----

fn feed(m: &Moods, turn: u64, sound: &[f32]) {
    sound.chunks(2048).for_each(|c| m.add(turn, c));
}

#[test]
fn a_song_is_known_while_it_plays_and_after_a_jump() {
    let (m, t, beat) = (Moods::default(), song("a", 100), drums(steady(120.0, 0.1), 100.0, 0.5).stereo());
    let secs = |a: f64, b: f64| &beat[(a * R) as usize * 2..(b * R) as usize * 2];
    m.begin(1, &t, 0.0, 0);
    feed(&m, 1, secs(0.0, 29.0));
    assert!(m.of(&t).is_none());
    feed(&m, 1, secs(29.0, 31.0));
    let first = m.of(&t).unwrap();
    assert!((first.bpm - 120.0).abs() < 0.1 && off(&first, 0.1).abs() < 10.0, "{first:?}");
    // From another place on: less exact, so what was heard from the start stays.
    m.jump(2, 65.0);
    feed(&m, 2, secs(65.0, 100.0));
    m.end(2);
    assert_eq!(m.of(&t), Some(first));
    let u = song("u", 100);
    m.begin(3, &u, 65.0, 0);
    feed(&m, 3, secs(65.0, 100.0));
    m.end(3);
    let late = m.of(&u).unwrap();
    assert!((late.bpm - 120.0).abs() < 0.1 && late.sure <= 0.5 && off(&late, 65.1).abs() < 10.0, "{late:?}");
    let (first, last) = m.places(&u).unwrap();
    assert!(first.is_none() && last.is_some_and(|l| l.sure <= 0.5), "{last:?}");
    // Heard whole: more certain, and not listened to again.
    m.begin(4, &u, 0.0, 0);
    feed(&m, 4, &beat);
    m.end(4);
    assert!(m.of(&u).unwrap().sure > 0.7);
    let (first, last) = m.places(&u).unwrap();
    let (first, last) = (first.unwrap(), last.unwrap());
    assert!(first.sure > 0.7 && last.sure > 0.7 && (first.beat_at - 0.1).abs() < 0.01, "{first:?} {last:?}");
    let n = (last.beat_at - 0.1) / 0.5;
    assert!((70.0..70.6).contains(&last.beat_at) && (n - n.round()).abs() < 0.02, "{last:?}");
    m.begin(5, &u, 0.0, 0);
    assert!(m.lock().taps.iter().all(|t| t.0 != 5));
    // A Spotify song that came from YouTube: its beats may lie elsewhere in the real one.
    let w = song("w", 100);
    m.begin(8, &w, 0.0, 1);
    feed(&m, 8, secs(0.0, 31.0));
    assert!(m.of(&w).unwrap().sure <= 0.5);
    // Sound of a turn nobody knows, a short piece, a live stream without a length.
    feed(&m, 99, secs(0.0, 1.0));
    let v = song("v", 0);
    m.begin(6, &v, 50.0, 0);
    feed(&m, 6, secs(0.0, 5.0));
    m.end(6);
    assert!(m.of(&v).is_none());
    m.begin(7, &v, 0.0, 0);
    feed(&m, 7, secs(0.0, 32.0));
    assert!(m.of(&v).is_some() && m.count() == 4);
}

#[test]
fn the_song_that_fades_out_is_still_listened_to() {
    let (m, a, b) = (Moods::default(), song("a", 40), song("b", 40));
    let beat = drums(steady(120.0, 0.1), 31.0, 0.5).stereo();
    m.begin(1, &a, 0.0, 0);
    feed(&m, 1, &beat[..beat.len() / 2]);
    m.begin(2, &b, 0.0, 0);
    feed(&m, 1, &beat[beat.len() / 2..]);
    assert!(m.of(&a).is_some() && m.of(&b).is_none());
    m.begin(3, &b, 0.0, 0);
    assert_eq!(m.lock().taps.iter().map(|t| t.0).collect::<Vec<_>>(), [2, 3]);
}

#[test]
fn a_song_joined_in_the_middle_is_the_one_that_jumps() {
    // In a room another song comes at any place, and jumps right after that.
    let (m, a, b) = (Moods::default(), song("a", 100), song("b", 100));
    let beat = drums(steady(120.0, 0.1), 40.0, 0.5).stereo();
    m.begin(1, &a, 0.0, 0);
    m.begin(2, &b, 60.0, 0);
    m.jump(3, 62.0);
    feed(&m, 3, &beat);
    m.end(3);
    assert!(m.of(&a).is_none() && m.of(&b).is_some_and(|k| k.sure <= 0.5 && (k.bpm - 120.0).abs() < 0.1));
}

#[test]
fn lyrics_tell_about_singing() {
    let (m, t) = (Moods::default(), song("a", 200));
    m.sung(&t, &Lyrics::Plain(vec!["la".into(); 40]));
    assert!(m.of(&t).is_none() && m.count() == 0, "nothing was heard yet");
    m.lock().put(key(&t), Known { mood: Mood { voice: 0.1, energy: 0.5, ..Mood::default() }, heard: 100, start: true, ..Known::default() });
    assert!((m.of(&t).unwrap().voice - 0.8).abs() < 0.02);
    m.sung(&t, &Lyrics::None);
    assert!(m.of(&t).unwrap().voice > 0.7);
    m.sung(&t, &Lyrics::Instrumental);
    assert_eq!(m.of(&t).unwrap().voice, 0.0);
    m.sung(&t, &Lyrics::Timed(vec![Line { at: 1.0, text: " ".into() }, Line { at: 2.0, text: "la".into() }]));
    assert!(m.of(&t).unwrap().voice > 0.1);
}

#[test]
fn the_file_is_small_and_forgets_the_oldest() {
    let mut b = Book::default();
    let one = |i: u64| Known { mood: Mood { bpm: 60.0 + i as f64 / 77.0, energy: 0.25, voice: 0.5, beat_at: 0.1234, sure: 0.9, clear: 0.33 }, heard: 200 + (i % 100) as u32, start: i % 2 == 0, words: (i % 102) as u32, turn: 0, first: Place { bpm: 120.5, beat_at: 0.25, sure: 0.805 }, last: Place { bpm: 121.0, beat_at: 1234.5, sure: 0.3 }, other: i.wrapping_mul(0x9e37_79b9_7f4a_7c15), whole: i % 3 == 0 };
    (0..SONGS as u64 + 5).for_each(|i| b.put(i, one(i)));
    assert!(b.songs.len() == SONGS && !b.songs.contains_key(&4) && b.songs.contains_key(&5));
    let j = serde_json::to_vec(&b).unwrap();
    let k = serde_json::from_slice::<Book>(&j).unwrap().songs[&9];
    assert!(k.first == Place { bpm: 120.5, beat_at: 0.25, sure: 0.8 } && k.last.beat_at == 1234.5 && k.last.sure <= 0.3);
    println!("{} songs take {} KB", SONGS, j.len() / 1024);
    assert!(j.len() < 1_200_000);
    let back: Book = serde_json::from_slice(&j).unwrap();
    for (k, s) in &b.songs {
        let o = back.songs[k];
        assert!((s.mood.bpm - o.mood.bpm).abs() < 1e-5 && (s.mood.beat_at - o.mood.beat_at).abs() < 1e-4 && (s.heard, s.start, s.words, s.other, s.whole) == (o.heard, o.start, o.words, o.other, o.whole));
    }
    // The order stays: the next one still pushes out the oldest.
    let mut back = back;
    back.put(77_777, one(1));
    assert!(!back.songs.contains_key(&5) && back.songs.contains_key(&6));
    let odd: Book = serde_json::from_str(r#"{"songs":[["zz",[1,2,3,4,5,6,7,8,9,1,1,1,1,1,1,1,1]],["0a",[4294967295,4294967295,999,999,999,999,1,7,999,4294967295,1,999,1,1,1,1,1]]]}"#).unwrap();
    assert!(odd.songs.len() == 1 && odd.songs[&10].mood.energy == 1.0);
    assert!(serde_json::from_str::<Book>("{}").unwrap().songs.is_empty());
}

#[test]
fn two_windows_keep_each_others_songs() {
    let one = |heard| Known { heard, start: true, ..Known::default() };
    let (mut mine, mut file) = (Book::default(), Book::default());
    (1..4).for_each(|k| mine.put(k, one(50)));
    file.put(8, one(9));
    file.put(2, one(200));
    file.put(3, one(20));
    let b = joined(mine.clone(), &[2, 3].into(), Some(file));
    let mut all: Vec<(u64, u32)> = b.songs.iter().map(|s| (*s.0, s.1.heard)).collect();
    all.sort();
    assert_eq!(all, [(2, 200), (3, 50), (8, 9)]);
    assert_eq!(joined(mine, &[2].into(), None).songs.len(), 3);
}

fn wav(name: &str, sound: &[f32]) -> PathBuf {
    let n = sound.len() as u32;
    let mut b = b"RIFF".to_vec();
    b.extend((36 + n).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * 2).to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend(n.to_le_bytes());
    b.extend(sound.chunks(2).flat_map(|f| ((f[0] * 32767.0) as i16).to_le_bytes()));
    let p = std::env::temp_dir().join(format!("tp-mood-{name}-{}.wav", std::process::id()));
    std::fs::write(&p, b).unwrap();
    p
}

/// A reader of its own, as the program has one.
fn reader() -> crate::energy::Energy {
    crate::energy::Energy::default()
}

// Files are read with the lowest priority, so on a busy PC it can take minutes.
fn wait(f: impl Fn() -> bool) -> bool {
    (0..9000).any(|_| { std::thread::sleep(Duration::from_millis(20)); f() })
}

#[test]
fn files_are_read_ahead_one_after_the_other() {
    let p = wav("ahead", &drums(steady(125.0, 0.2), 35.0, 0.5).stereo());
    let brief = wav("brief", &drums(steady(125.0, 0.2), 12.0, 0.5).stereo());
    let (m, r, a, b, gone, short) = (Moods::default(), reader(), song("a", 35), song("b", 0), song("gone", 35), song("short", 12));
    let list = || [(a.clone(), p.clone()), (gone.clone(), p.with_extension("gone")), (b.clone(), p.clone()), (short.clone(), brief.clone())].into_iter();
    let mut todo = m.todo(list());
    todo.mains = || true;
    assert_eq!(m.1.now(), (State::Busy, 0, 4, 0));
    m.read_next(Some(true), false);
    let mut c = m.next(&song("c", 35), &p).unwrap();
    c.mains = || true;
    r.soon(c);
    r.idle(todo);
    assert!(wait(|| m.1.now().0 == State::Done), "{:?}", m.1.now());
    assert_eq!(m.1.now(), (State::Done, 3, 4, 1));
    for t in [&a, &b, &song("c", 35)] {
        let k = m.of(t).unwrap();
        assert!((k.bpm - 125.0).abs() < 0.1 && off(&k, 0.2).abs() < 10.0 && k.sure > 0.7, "{k:?}");
        assert!(m.places(t).unwrap().1.is_some_and(|l| l.sure > 0.7));
    }
    // A short file is known too, and isn't read each time.
    assert!(m.of(&short).is_some() && m.of(&gone).is_none() && m.count() == 4);
    assert_eq!(m.todo(list()).items.len(), 1);
    // How loud the songs are at each place isn't kept of those that don't play.
    assert!(r.steps(Some(&a)) == [0; crate::energy::STEPS]);
    let _ = (std::fs::remove_file(p), std::fs::remove_file(brief));
}

#[test]
fn reading_ahead_waits_for_the_mains_and_for_the_other_window() {
    let p = wav("waits", &drums(steady(125.0, 0.2), 31.0, 0.5).stereo());
    let (m, r, a) = (Moods::default(), reader(), song("a", 31));
    let todo = |mains: fn() -> bool, turn: Option<PathBuf>, room: usize| { let mut t = m.todo([(a.clone(), p.clone())].into_iter()); (t.mains, t.turn, t.room) = (mains, turn, room); r.idle(t) };
    todo(|| false, None, 9);
    assert!(wait(|| m.1.now().0 == State::Battery) && m.count() == 0);
    let lock = p.with_extension("lock");
    let other = std::fs::File::create(&lock).unwrap();
    other.lock().unwrap();
    todo(|| true, Some(lock.clone()), 9);
    assert!(wait(|| m.1.now().0 == State::Other) && m.count() == 0);
    todo(|| true, None, 0);
    assert!(wait(|| m.1.now().0 == State::Full) && m.count() == 0);
    // Switched off, nothing is read.
    r.idle(m.nothing());
    assert_eq!(m.1.now().0, State::Off);
    drop(other);
    todo(|| true, Some(lock.clone()), 9);
    assert!(wait(|| m.count() == 1));
    let _ = (std::fs::remove_file(p), std::fs::remove_file(lock));
}

#[test]
fn a_file_that_was_replaced_is_listened_to_again() {
    let p = wav("replaced", &drums(steady(125.0, 0.2), 35.0, 0.5).stereo());
    let m = Moods::default();
    let t = Track { service: Service::Local, ..song(&p.to_string_lossy(), 35) };
    let go = || {
        let r = reader();
        let mut l = m.todo([(t.clone(), p.clone())].into_iter());
        l.mains = || true;
        assert_eq!(l.items.len(), 1, "the file is looked at each time");
        r.idle(l);
        assert!(wait(|| m.1.now().0 == State::Done));
        m.of(&t).unwrap().bpm
    };
    assert!((go() - 125.0).abs() < 0.1);
    wav("replaced", &drums(steady(100.0, 0.2), 36.0, 0.5).stereo());
    assert!((go() - 100.0).abs() < 0.1);
    // The same while it plays: another stamp is another song.
    m.begin(1, &t, 0.0, 77);
    feed(&m, 1, &drums(steady(140.0, 0.2), 35.0, 0.5).stereo());
    m.end(1);
    assert!((m.of(&t).unwrap().bpm - 140.0).abs() < 0.1);
    m.begin(2, &t, 0.0, 77);
    assert!(m.lock().taps.iter().all(|t| t.0 != 2), "known");
    m.begin(3, &t, 0.0, 78);
    assert!(m.lock().taps.iter().any(|t| t.0 == 3));
    let _ = std::fs::remove_file(p);
}

#[test]
fn what_is_known_is_written_and_read_again() {
    let dir = std::env::temp_dir().join(format!("tp-mood-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("moods.json");
    let name = file.to_str().unwrap();
    let (one, two, t, u) = (Moods::default(), Moods::default(), song("a", 100), song("b", 100));
    let beat = drums(steady(120.0, 0.1), 100.0, 0.5).stereo();
    // Nothing new, nothing written.
    one.save_to(name);
    assert!(!file.exists());
    for (m, t) in [(&one, &t), (&two, &u)] {
        m.load_from(name);
        m.begin(1, t, 0.0, 5);
        feed(m, 1, &beat);
        m.end(1);
    }
    // While another window writes, it waits, and then leaves it for the next time.
    let other = std::fs::File::create(file.with_extension("lock")).unwrap();
    other.lock().unwrap();
    one.save_to(name);
    assert!(!file.exists() && one.lock().fresh.len() == 1);
    drop(other);
    std::thread::scope(|s| { s.spawn(|| one.save_to(name)); s.spawn(|| two.save_to(name)); });
    assert!(one.lock().fresh.is_empty() && two.lock().fresh.is_empty());
    let back = Moods::default();
    back.load_from(name);
    for (m, t) in [(&one, &t), (&two, &u)] {
        let (a, b) = (m.of(t).unwrap(), back.of(t).unwrap());
        assert!((a.bpm - b.bpm).abs() < 1e-4 && (a.beat_at - b.beat_at).abs() < 1e-3 && b.sure <= a.sure && b.sure > a.sure - 0.02, "{a:?} {b:?}");
        let (a, b) = (m.places(t).unwrap(), back.places(t).unwrap());
        for (a, b) in [(a.0, b.0), (a.1, b.1)] {
            let (a, b) = (a.unwrap(), b.unwrap());
            assert!((a.bpm - b.bpm).abs() < 1e-2 && (a.beat_at - b.beat_at).abs() < 1e-3 && b.sure <= a.sure && b.sure > 0.7, "{a:?} {b:?}");
        }
        assert_eq!(back.lock().known(key(t)), Some(5));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// What it costs, and what it says about real songs. Nothing is heard and nothing is kept.
/// cargo test live_judged_songs -- --ignored --nocapture. MOOD_FILES names files, divided by ;. MOOD_SONGS=1 streams some known songs from YouTube (needs the network and yt-dlp; set TERMI_PLAY_HOME to an empty folder).
#[test]
#[ignore]
fn live_judged_songs() {
    let show = |name: &str, mut s: Song| {
        let (at, mut e, mut used) = (Instant::now(), Ear::new(), Duration::ZERO);
        while s.next().is_ok_and(|n| n) {
            let t = Instant::now();
            e.add(&s.out);
            used += t.elapsed();
        }
        let t = Instant::now();
        let m = e.mood();
        println!("{name}: {m:.2?}\n    {:?}, {:.0} s of sound, listening {used:?}, looking {:?}, all {:?}", e.measured(), e.secs(), t.elapsed(), at.elapsed());
    };
    for f in std::env::var("MOOD_FILES").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        show("file", Song::open_file(Path::new(f)).unwrap());
    }
    if std::env::var_os("MOOD_SONGS").is_none() {
        return;
    }
    // What people say the tempo is.
    for (words, bpm) in [("Nirvana Come As You Are", "120, sung"), ("Daft Punk Get Lucky official audio", "116, sung"), ("The Weeknd Blinding Lights official audio", "171, sung"), ("Michael Jackson Billie Jean audio", "117, sung"), ("Adele Someone Like You audio", "67, sung, calm"), ("Darude Sandstorm", "136, not sung, wild"), ("Debussy Clair de Lune piano", "free, not sung, calm"), ("Ludovico Einaudi Nuvole Bianche", "free, not sung, calm"), ("Kesariya Arijit Singh audio", "94, sung"), ("Dua Lipa Levitating audio", "103, sung"), ("Metallica Enter Sandman", "123, sung, wild"), ("Norah Jones Don't Know Why", "88, sung, calm"), ("Brian Eno 1/1 Music for Airports", "none, not sung, calm"), ("Kraftwerk Autobahn instrumental", "?"), ("Booker T Green Onions", "138, not sung"), ("Chopin Nocturne op 9 no 2", "free, not sung, calm"),
        // These weren't used to set anything.
        ("Queen Another One Bites the Dust audio", "110, sung"), ("Avicii Levels official audio", "126, a little sung, wild"), ("Yiruma River Flows in You", "free, not sung, calm"), ("Bach Cello Suite No 1 Prelude", "free, not sung, calm"), ("Billie Eilish ocean eyes audio", "145 or 73, sung, calm"), ("Tum Hi Ho audio", "94, sung, calm"), ("Hans Zimmer Time Inception", "60, not sung"), ("Miles Davis So What", "136, not sung"), ("Rammstein Du hast audio", "125, sung, wild"), ("Coldplay Clocks audio", "131, sung"), ("Martin Garrix Animals original mix", "128, not sung, wild"), ("Simon and Garfunkel The Sound of Silence audio", "106, sung, calm")] {
        let go = || -> Result<Song, String> {
            let found = crate::youtube::search(words)?;
            let t = found.iter().find(|t| t.secs > 60 && t.secs < 600).ok_or("nothing")?;
            let stop = Arc::default();
            Song::open(&t.id, crate::youtube::lookup(&t.id, &stop)?, stop)
        };
        match go() {
            Ok(s) => show(&format!("{words} ({bpm})"), s),
            Err(e) => println!("{words}: {e}"),
        }
    }
}

/// The song that plays next is read for its loudness also when its tempo is known, but the others aren't read again for that.
#[test]
fn the_next_song_is_read_for_its_loudness_too() {
    let p = wav("loud", &drums(steady(120.0, 0.2), 35.0, 0.5).stereo());
    let (m, r, t, even) = (Moods::default(), reader(), song("a", 35), crate::even::Even::default());
    r.level(&even);
    m.read_next(Some(true), false);
    let next = || { let mut n = m.next(&t, &p).unwrap(); n.mains = || true; n };
    r.soon(next());
    assert!(wait(|| m.of(&t).is_some()));
    even.switch(true);
    assert!(even.want(&t, 0).is_some(), "it was off");
    // What this reader has read once it doesn't read again, so this is another one.
    let r = reader();
    r.level(&even);
    let mut idle = m.todo(std::iter::empty());
    (idle.items, idle.mains) = (VecDeque::from([m.item(&t, p.clone())]), || true);
    r.idle(idle);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(even.want(&t, 0).is_some());
    r.soon(next());
    assert!(wait(|| even.want(&t, 0).is_none()));
    let _ = std::fs::remove_file(p);
}
