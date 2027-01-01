//! Finds tempo and beats in the line of new sound.
use crate::audio;

/// Samples in a step of the line: 300 steps are a second.
pub const STEP: usize = 147;
pub const RATE: f64 = audio::RATE as f64 / STEP as f64;
/// The tempo is first looked for in steps three times as long.
const COARSE: usize = 3;
const SLOWEST: f64 = 52.0;
const FASTEST: f64 = 215.0;
/// Steps a beat may be away from its place: 15 ms.
const NEAR: f64 = 4.5;
/// Sound is found a little before it begins, because a part of it is enough: 7 ms with drums, 3 ms with keys.
const EARLY: f64 = 1.5;

#[derive(Clone, Copy, Debug, Default)]
pub struct Beat {
    pub bpm: f64,
    /// Seconds to the first beat.
    pub at: f64,
    pub sure: f32,
    pub clear: f32,
}

/// Loud and quiet parts alike: each place less the average around it, over the strength around it.
fn even(line: &[f32]) -> Vec<f32> {
    let n = line.len();
    let around = |v: &dyn Fn(usize) -> f64, half: usize| {
        let mut sum = vec![0.0; n + 1];
        for i in 0..n {
            sum[i + 1] = sum[i] + v(i);
        }
        (0..n).map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
            (sum[b] - sum[a]) / (b - a) as f64
        }).collect::<Vec<f64>>()
    };
    let mean = around(&|i| line[i] as f64, RATE as usize / 2);
    let over: Vec<f64> = (0..n).map(|i| (line[i] as f64 - mean[i]).max(0.0)).collect();
    let power = around(&|i| over[i] * over[i], RATE as usize * 4);
    let all = power.iter().sum::<f64>() / n.max(1) as f64;
    (0..n).map(|i| (over[i] / (power[i] + all * 0.1 + 1e-9).sqrt()) as f32).collect()
}

/// How alike the line is to itself so many steps later, from -1 to 1.
fn alike(d: &[f32], most: usize) -> Vec<f64> {
    let mean = d.iter().sum::<f32>() / d.len() as f32;
    let d: Vec<f32> = d.iter().map(|v| v - mean).collect();
    let mut r: Vec<f64> = (0..most.min(d.len() / 2)).map(|l| d.iter().zip(&d[l..]).map(|(a, b)| a * b).sum::<f32>() as f64 / (d.len() - l) as f64).collect();
    let first = r[0].max(1e-9);
    r.iter_mut().for_each(|v| *v /= first);
    r
}

/// The value between two places.
fn at(v: &[f64], i: f64) -> f64 {
    let (k, f) = (i as usize, i.fract());
    match v.get(k + 1) {
        Some(b) => v[k] * (1.0 - f) + b * f,
        None => 0.0,
    }
}

fn at32(v: &[f32], i: f64) -> f64 {
    if i < 0.0 {
        return 0.0;
    }
    let (k, f) = (i as usize, i.fract());
    v.get(k + 1).map_or(0.0, |b| v[k] as f64 * (1.0 - f) + *b as f64 * f)
}

/// Most music is between 80 and 160. Further away, the beat has to be clearer.
fn usual(bpm: f64) -> f64 {
    (-0.5 * ((bpm / 115.0).log2() / 0.8).powi(2)).exp()
}

/// The exact length of a beat, from how its place moves through the song. None when it leads nowhere near.
fn exact(d: &[f32], period: f64) -> Option<f64> {
    use std::f64::consts::TAU;
    let (wide, hop) = (600.min(d.len()), 150);
    // For each window, where in the beat its strength lies.
    let (ds, dc) = (-TAU / period).sin_cos();
    let mut part = Vec::new();
    for w in d.chunks(hop) {
        let i = part.len() * hop;
        let (mut s, mut c) = (-TAU * (i as f64 / period).fract()).sin_cos();
        let (mut re, mut im) = (0.0, 0.0);
        for v in w {
            re += *v as f64 * c;
            im += *v as f64 * s;
            (c, s) = (c * dc - s * ds, c * ds + s * dc);
        }
        part.push((re, im));
    }
    let n = wide / hop;
    let z: Vec<(f64, f64)> = part.windows(n).map(|w| w.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1))).collect();
    // How much it moves from one window to the next, then over ever longer stretches.
    let (mut by, mut span) = (0.0, 1);
    while span < z.len() {
        let (mut re, mut im) = (0.0, 0.0);
        for (a, b) in z.iter().zip(&z[span..]) {
            re += a.0 * b.0 + a.1 * b.1;
            im += a.0 * b.1 - a.1 * b.0;
        }
        let (s, c) = (-by * span as f64).sin_cos();
        by += (re * s + im * c).atan2(re * c - im * s) / span as f64;
        span *= 2;
    }
    let f = 1.0 / period + by / TAU / hop as f64;
    let p = 1.0 / f;
    (p.is_finite() && (p / period - 1.0).abs() < 0.05).then_some(p)
}

/// One possible tempo, and how well it fits.
#[derive(Clone, Copy, Debug)]
struct Try {
    period: f64,
    at: f64,
    fit: f64,
    /// Strength on the beats.
    strong: f64,
    /// 1 when every second beat is as strong as the others, less when it may be no beat at all.
    even: f64,
}

/// Lay all beats of the song over each other and look where the strength is.
fn fold(line: &[f32], period: f64) -> Try {
    let half = period.round().max(8.0) as usize;
    let n = half * 2;
    let (mut sum, mut count) = (vec![0f64; n], vec![0f64; n]);
    let turn = 1.0 / (period * 2.0);
    for (i, v) in line.iter().enumerate() {
        let b = (((i as f64 * turn).fract() * n as f64) as usize).min(n - 1);
        sum[b] += *v as f64;
        count[b] += 1.0;
    }
    let raw: Vec<f64> = sum.iter().zip(&count).map(|(s, c)| s / c.max(1.0)).collect();
    let p: Vec<f64> = (0..n).map(|i| [(0, 3.0), (1, 2.0), (n - 1, 2.0), (2, 1.0), (n - 2, 1.0)].iter().map(|(d, w)| raw[(i + d) % n] * w).sum::<f64>() / 9.0).collect();
    let b = (0..half).max_by(|a, b| (p[*a] + p[a + half]).total_cmp(&(p[*b] + p[b + half]))).unwrap_or(0);
    let near = |i: usize| (0..9).map(|d| p[(i + n + d - 4) % n]).fold(0f64, f64::max);
    let (one, two) = (near(b), near(b + half));
    let middle = (near(b + half / 2) + near(b + half + half / 2)) / 2.0;
    let strong = (one + two) / 2.0;
    Try { period, at: (b as f64 + 0.5) / n as f64 * period * 2.0, fit: strong - middle - 0.5 * (one - two).abs(), strong, even: 1.0 - (one - two).abs() / (one + two).max(1e-9) }
}

/// Look at every eight beats where they lie. Moves the beats to where they fit best; returns how many of the parts are near.
fn follow(line: &[f32], t: &mut Try) -> f64 {
    const BEATS: usize = 8;
    let mut share = 0.0;
    for round in 0..3 {
        let parts = (line.len() as f64 / t.period / BEATS as f64) as usize;
        let reach = (t.period / 4.0) as i32;
        let (mut all, mut good) = (0.0, Vec::new());
        for w in 0..parts {
            let from = t.at + (w * BEATS) as f64 * t.period;
            let sum = |o: f64| (0..BEATS).map(|k| {
                let i = from + k as f64 * t.period + o;
                at32(line, i) + 0.6 * (at32(line, i - 1.0) + at32(line, i + 1.0))
            }).sum::<f64>();
            let best = (-reach..=reach).map(|o| (o as f64, sum(o as f64))).fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
            // A part without beats, such as a pause, says nothing.
            if best.1 < 0.4 * 2.2 * BEATS as f64 * t.strong {
                continue;
            }
            all += 1.0;
            if best.0.abs() <= if round == 0 { NEAR * 2.0 } else { NEAR } {
                let (a, b, c) = (sum(best.0 - 1.0), best.1, sum(best.0 + 1.0));
                let bend = a - 2.0 * b + c;
                good.push(((w as f64 + 0.5) * BEATS as f64, best.0 + if bend < 0.0 { ((a - c) / (2.0 * bend)).clamp(-0.5, 0.5) } else { 0.0 }));
            }
        }
        share = if all > 0.0 { good.len() as f64 / all * (all / parts as f64 * 2.0).min(1.0) * (all / 6.0).min(1.0) } else { 0.0 };
        if good.len() < 4 {
            return share;
        }
        let n = good.len() as f64;
        let (mx, my) = (good.iter().map(|g| g.0).sum::<f64>() / n, good.iter().map(|g| g.1).sum::<f64>() / n);
        let (xy, xx) = good.iter().fold((0.0, 0.0), |s, g| (s.0 + (g.0 - mx) * (g.1 - my), s.1 + (g.0 - mx).powi(2)));
        let slope = if xx > 0.0 { xy / xx } else { 0.0 };
        t.at += my - slope * mx;
        t.period += slope;
    }
    share
}

pub fn find(line: &[f32]) -> Option<Beat> {
    if (line.len() as f64) < RATE * 6.0 {
        return None;
    }
    let line = even(line);
    let d: Vec<f32> = line.chunks_exact(COARSE).map(|c| c.iter().sum::<f32>() / COARSE as f32).collect();
    let rate = RATE / COARSE as f64;
    let r = alike(&d, 620);
    let comb = |bpm: f64| (1..=4).map(|m| at(&r, rate * 60.0 / bpm * m as f64)).sum::<f64>() / 4.0;
    let all: Vec<(f64, f64)> = (0..).map(|i| SLOWEST * 1.005f64.powi(i)).take_while(|b| *b < FASTEST).map(|b| (b, comb(b))).collect();
    // Without anything that comes back there is no beat.
    let clear = all.iter().map(|a| a.1).fold(0f64, f64::max);
    if clear < 0.06 {
        return None;
    }
    let mut tops: Vec<(f64, f64)> = all.windows(3).filter(|w| w[1].1 >= w[0].1 && w[1].1 > w[2].1).map(|w| (w[1].0, w[1].1 * usual(w[1].0))).collect();
    tops.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut tries: Vec<Try> = Vec::new();
    for (bpm, _) in tops.iter().take(4) {
        for k in [1.0, 2.0, 0.5, 1.5, 2.0 / 3.0, 3.0, 1.0 / 3.0, 0.75, 4.0 / 3.0] {
            let b = bpm * k;
            if !(SLOWEST..FASTEST).contains(&b) {
                continue;
            }
            let Some(p) = exact(&d, rate * 60.0 / b) else { continue };
            let p = p * COARSE as f64;
            if tries.iter().all(|t| (t.period / p - 1.0).abs() > 0.004) {
                tries.push(fold(&line, p));
            }
        }
    }
    // The sound has to come back after one beat, two, three and four. Three against two does so only now and then.
    let score = |t: &Try| {
        let bpm = RATE * 60.0 / t.period;
        t.fit.max(0.0) * usual(bpm) * (comb(bpm) / clear).clamp(0.05, 1.0).powi(2)
    };
    tries.sort_by(|a, b| score(b).total_cmp(&score(a)));
    // Of the best, the one whose beats stay in place: three against two can look as strong, but wanders.
    let (_, share, mut best, first) = tries.iter().take(3).map(|t| {
        let (mut moved, first) = (*t, score(t));
        let share = follow(&line, &mut moved);
        (first * (0.5 + share), share, moved, first)
    }).max_by(|a, b| a.0.total_cmp(&b.0))?;
    if first <= 0.0 {
        return None;
    }
    // Half and double, and whatever else shares its beats, could be meant as well.
    let other = tries.iter().filter(|t| (t.period / best.period - 1.0).abs() > 0.1).map(score).fold(0f64, f64::max);
    let bpm = RATE * 60.0 / best.period;
    // So fast or slow, many people count half or double.
    best.even *= if (75.0..155.0).contains(&bpm) { 1.0 } else { 0.5 };
    Some(Beat {
        bpm,
        at: ((best.at + EARLY) / RATE).rem_euclid(best.period / RATE),
        sure: ((share - 0.4) / 0.5).clamp(0.0, 1.0) as f32,
        clear: (((1.0 - other / first) * 1.5).clamp(0.0, 1.0) * best.even) as f32,
    })
}
