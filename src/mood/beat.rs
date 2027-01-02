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

/// The first and the last part of a song, where one goes over into another: 30 seconds.
pub const PART: usize = (30.0 * RATE) as usize;
/// Tempos that can look like the real one, because every few beats they meet.
const MEETS: [f64; 4] = [2.0 / 3.0, 0.75, 4.0 / 3.0, 1.5];

/// What is looked at.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Of {
    Whole,
    First,
    Last,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Beat {
    pub bpm: f64,
    /// Seconds to the first beat.
    pub at: f64,
    pub sure: f32,
    pub clear: f32,
    /// The length of a beat and the place of the first, in steps.
    period: f64,
    place: f64,
    /// How many of the beats lie where they should.
    share: f64,
    /// At an end of this part they don't.
    torn: bool,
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

/// Lay so many beats after each other over all the others like them: how strong each place is. Tells the steps in a beat too.
fn lay(line: &[f32], period: f64, beats: usize) -> (Vec<f64>, usize) {
    let half = period.round().max(8.0) as usize;
    let n = half * beats;
    let (mut sum, mut count) = (vec![0f64; n], vec![0f64; n]);
    let turn = 1.0 / (period * beats as f64);
    for (i, v) in line.iter().enumerate() {
        let b = (((i as f64 * turn).fract() * n as f64) as usize).min(n - 1);
        sum[b] += *v as f64;
        count[b] += 1.0;
    }
    let raw: Vec<f64> = sum.iter().zip(&count).map(|(s, c)| s / c.max(1.0)).collect();
    ((0..n).map(|i| [(0, 3.0), (1, 2.0), (n - 1, 2.0), (2, 1.0), (n - 2, 1.0)].iter().map(|(d, w)| raw[(i + d) % n] * w).sum::<f64>() / 9.0).collect(), half)
}

/// The strongest near this place.
fn near(p: &[f64], i: usize) -> f64 {
    let n = p.len();
    (0..9).map(|d| p[(i + n + d - 4) % n]).fold(0f64, f64::max)
}

fn fold(line: &[f32], period: f64) -> Try {
    let (p, half) = lay(line, period, 2);
    let b = (0..half).max_by(|a, b| (p[*a] + p[a + half]).total_cmp(&(p[*b] + p[b + half]))).unwrap_or(0);
    let (one, two) = (near(&p, b), near(&p, b + half));
    let middle = (near(&p, b + half / 2) + near(&p, b + half + half / 2)) / 2.0;
    let strong = (one + two) / 2.0;
    Try { period, at: (b as f64 + 0.5) / half as f64 * period, fit: strong - middle - 0.5 * (one - two).abs(), strong, even: 1.0 - (one - two).abs() / (one + two).max(1e-9) }
}

/// Look at every so many beats where they lie. Moves the beats to where they fit best; returns how many of the groups are near.
fn follow(line: &[f32], t: &mut Try, beats: usize) -> f64 {
    let mut share = 0.0;
    for round in 0..3 {
        let parts = (line.len() as f64 / t.period / beats as f64) as usize;
        let reach = (t.period / 4.0) as i32;
        let (mut all, mut good) = (0.0, Vec::new());
        for w in 0..parts {
            let from = t.at + (w * beats) as f64 * t.period;
            let sum = |o: f64| (0..beats).map(|k| {
                let i = from + k as f64 * t.period + o;
                at32(line, i) + 0.6 * (at32(line, i - 1.0) + at32(line, i + 1.0))
            }).sum::<f64>();
            let best = (-reach..=reach).map(|o| (o as f64, sum(o as f64))).fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
            // A part without beats, such as a pause, says nothing.
            if best.1 < 0.4 * 2.2 * beats as f64 * t.strong {
                continue;
            }
            all += 1.0;
            if best.0.abs() <= if round == 0 { NEAR * 2.0 } else { NEAR } {
                let (a, b, c) = (sum(best.0 - 1.0), best.1, sum(best.0 + 1.0));
                let bend = a - 2.0 * b + c;
                good.push(((w as f64 + 0.5) * beats as f64, best.0 + if bend < 0.0 { ((a - c) / (2.0 * bend)).clamp(-0.5, 0.5) } else { 0.0 }));
            }
        }
        share = if all > 0.0 { good.len() as f64 / all * (all / parts as f64 * 2.0).min(1.0) * (all / parts.clamp(1, 6) as f64).min(1.0) } else { 0.0 };
        if good.len() < 3 {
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

/// Which groups of four beats lie where they should, from the first to the last. None for one without sound; where there is sound but no beat, they don't.
fn groups(line: &[f32], t: &Try) -> Vec<Option<bool>> {
    const BEATS: usize = 4;
    let parts = ((line.len() as f64 - t.at) / t.period / BEATS as f64).max(0.0) as usize;
    let reach = (t.period / 4.0) as i32;
    (0..parts).map(|w| {
        let from = t.at + (w * BEATS) as f64 * t.period;
        let sum = |o: f64| (0..BEATS).map(|k| {
            let i = from + k as f64 * t.period + o;
            at32(line, i) + 0.6 * (at32(line, i - 1.0) + at32(line, i + 1.0))
        }).sum::<f64>();
        let best = (-reach..=reach).map(|o| (o as f64, sum(o as f64))).fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        let part = &line[(from.max(0.0) as usize).min(line.len())..((from + BEATS as f64 * t.period) as usize).min(line.len())];
        if best.1 >= 0.4 * 2.2 * BEATS as f64 * t.strong {
            Some(best.0.abs() <= NEAR)
        } else {
            part.iter().any(|v| *v as f64 > 0.3 * t.strong).then_some(false)
        }
    }).collect()
}

fn coarse(line: &[f32]) -> Vec<f32> {
    line.chunks_exact(COARSE).map(|c| c.iter().sum::<f32>() / COARSE as f32).collect()
}

/// How well the sound comes back after one, two, three and four beats of this tempo.
fn comb(r: &[f64], bpm: f64) -> f64 {
    (1..=4).map(|m| at(r, RATE / COARSE as f64 * 60.0 / bpm * m as f64)).sum::<f64>() / 4.0
}

/// From 0 at `a` to 1 at `b`.
fn ramp(v: f64, a: f64, b: f64) -> f64 {
    ((v - a) / (b - a)).clamp(0.0, 1.0)
}

/// The beats in this line of new sound. `low` is the same for under 100 Hz and for 100 to 200 Hz, then for bass drums and for snares. `hint` is the length of a beat in the whole song.
fn find(line: &[f32], low: &[[f32; 4]], of: Of, hint: Option<f64>) -> Option<Beat> {
    if (line.len() as f64) < RATE * 6.0 {
        return None;
    }
    let beats = if of == Of::Whole { 8 } else { 4 };
    let line = even(line);
    let d = coarse(&line);
    let rate = RATE / COARSE as f64;
    let r = alike(&d, 620);
    let all: Vec<(f64, f64)> = (0..).map(|i| SLOWEST * 1.005f64.powi(i)).take_while(|b| *b < FASTEST).map(|b| (b, comb(&r, b))).collect();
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
        t.fit.max(0.0) * usual(bpm) * (comb(&r, bpm) / clear).clamp(0.05, 1.0).powi(2)
    };
    tries.sort_by(|a, b| score(b).total_cmp(&score(a)));
    // Of the best, the one whose beats stay in place: three against two can look as strong, but wanders.
    let (_, mut share, mut best, first) = tries.iter().take(3).map(|t| {
        let (mut moved, first) = (*t, score(t));
        let share = follow(&line, &mut moved, beats);
        (first * (0.5 + share), share, moved, first)
    }).max_by(|a, b| a.0.total_cmp(&b.0))?;
    if first <= 0.0 {
        return None;
    }
    // The tempo of the whole song comes before another one that fits as well.
    if let Some(p) = hint.and_then(|h| exact(&d, h / COARSE as f64)) {
        let mut t = fold(&line, p * COARSE as f64);
        let kept = follow(&line, &mut t, beats);
        if kept >= (share - 0.15).max(0.6) {
            (best, share) = (t, kept);
        }
    }
    let (sure, torn) = judge(&line, low, of, &r, &mut best, &mut share);
    // Half and double, and whatever else shares its beats, could be meant as well.
    let other = tries.iter().filter(|t| (t.period / best.period - 1.0).abs() > 0.1).map(score).fold(0f64, f64::max);
    let bpm = RATE * 60.0 / best.period;
    // So fast or slow, many people count half or double.
    best.even *= if (75.0..155.0).contains(&bpm) { 1.0 } else { 0.5 };
    Some(Beat {
        bpm,
        at: ((best.at + EARLY) / RATE).rem_euclid(best.period / RATE),
        sure: sure as f32,
        clear: (((1.0 - other / first) * 1.5).clamp(0.0, 1.0) * best.even) as f32,
        period: best.period,
        place: best.at.rem_euclid(best.period),
        share,
        torn,
    })
}

/// Whether the drums say that these are the beats: a bass drum on each of them, or bass drum and snare in turn. Everything else could as well be played beside the beat.
/// None when drums at the start, at the end or in much of it lie elsewhere, as at another tempo.
fn drummed(line: &[f32], low: &[[f32; 4]], t: &Try) -> Option<bool> {
    const BEATS: usize = 8;
    let first = t.at.rem_euclid(t.period);
    let n = ((low.len() as f64 - first) / t.period) as usize;
    if n < BEATS {
        return Some(false);
    }
    let most = |w: usize, a: f64, b: f64| (a.max(0.0) as usize..(b.max(0.0) as usize + 1).min(low.len())).map(|i| low[i][w]).fold(0f32, f32::max);
    // Drums are found a little later than the sound begins.
    let hit = |w: usize, k: usize| { let c = first + k as f64 * t.period; most(w, c - 5.0, c + 7.0) };
    let beside = |w: usize, k: usize| { let c = first + k as f64 * t.period; most(w, c + (0.12 * t.period).max(8.0), c + 0.88 * t.period) };
    // How strong each drum is where it is played.
    let usual = |w: usize| {
        let mut v: Vec<f32> = (0..n / 2).map(|k| (0..2).map(|i| hit(w, k * 2 + i).max(beside(w, k * 2 + i))).fold(0f32, f32::max)).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() * 3 / 4].max(1.0)
    };
    let (kick, mut snare) = (usual(2), usual(3));
    if snare < 0.03 * kick {
        snare = f32::MAX;
    }
    let beats: Vec<(bool, bool, bool, bool)> = (0..n).map(|k| {
        let (p, all) = (hit(2, k), hit(0, k));
        // What stays is a bass.
        (p > 0.45 * kick && p > 0.4 * all, hit(3, k) > 0.45 * snare, beside(2, k) > 0.6 * kick, beside(3, k) > 0.6 * snare)
    }).collect();
    let (mut each, mut turns, mut all, mut against) = (0, 0, 0, Vec::new());
    for w in beats.chunks_exact(BEATS) {
        let count = |f: &dyn Fn(usize, &(bool, bool, bool, bool)) -> bool| w.iter().enumerate().filter(|(i, b)| f(*i, b)).count();
        let stray = count(&|_, b| b.2);
        all += 1;
        let (one, two) = (count(&|_, b| b.0) >= BEATS - 1 && stray <= 3, stray <= 4 && (0..2).any(|o| count(&|i, b| i % 2 == o && b.0) >= 3 && count(&|i, b| i % 2 != o && b.1) >= 3 && count(&|i, b| i % 2 != o && b.0) <= 1));
        each += one as usize;
        turns += two as usize;
        against.push(!one && !two && count(&|_, b| b.2 || b.3) >= 3);
    }
    let wrong = against.iter().take(2).chain(against.iter().rev().take(2)).any(|a| *a) || against.iter().filter(|a| **a).count() * 4 > all;
    // Drums can be played in threes or fives over the beat, or early. Then the rest lies where nothing should be.
    let top = |p: &[f64]| p.iter().copied().fold(1e-9f64, f64::max);
    let wide = (NEAR * 1.5 / t.period).max(0.035);
    let fits = |line: &[f32], least: f64, good: &[f64]| {
        // Twelve beats after each other: what is played in threes or fives over them comes back at the same places only then.
        let (p, half) = lay(line, t.period, 12);
        let n = p.len();
        let from = (first / t.period * half as f64) as usize;
        let floor = p.iter().sum::<f64>() / n as f64;
        let high = (top(&p) - floor).max(1e-9);
        (0..n).all(|i| {
            let (v, b, a) = (p[(from + i) % n], p[(from + i + n - 1) % n], p[(from + i + 1) % n]);
            let x = (i % half) as f64 / half as f64;
            v < b || v <= a || v - floor < least * high || good.iter().any(|g| (x - g).abs() < wide)
        })
    };
    if turns * 2 >= all {
        // With both drums in turn, the rest may swing or go in triplets.
        return if wrong { None } else { Some(fits(line, 0.3, &[0.0, 0.25, 1.0 / 3.0, 0.5, 0.54, 0.58, 0.62, 2.0 / 3.0, 0.75, 1.0])) };
    }
    if (each + turns) * 2 < all {
        return Some(false);
    }
    if wrong {
        return None;
    }
    let snares: Vec<f32> = low.iter().map(|v| v[3]).collect();
    let (p, half) = lay(line, t.period, 1);
    let from = (first / t.period * half as f64) as usize;
    let spot = |p: &[f64], x: f64| near(p, (from + (x * half as f64) as usize) % half);
    let at = |x: f64| spot(&p, x);
    // Guitars and ghost notes are found as snares too, but not more often than on the beat or right between two.
    let (q, _) = lay(&snares, t.period, 1);
    let snared = || fits(&snares, 0.3, &[0.0, 0.25, 0.5, 0.75, 1.0]) && spot(&q, 0.25).max(spot(&q, 0.75)) < spot(&q, 0.0).max(spot(&q, 0.5));
    Some(fits(line, 0.15, &[0.0, 0.25, 0.5, 2.0 / 3.0, 0.75, 1.0]) && (snare == f32::MAX || snared()) && at(0.25).min(at(0.75)) < at(0.5) * 1.5 + 0.1 * at(0.0))
}

/// How certain the beats are, from everything that speaks against them, and whether an end of this part has others. Moves them to the bass when that is elsewhere.
fn judge(line: &[f32], low: &[[f32; 4]], of: Of, r: &[f64], t: &mut Try, share: &mut f64) -> (f64, bool) {
    let bass = even(&low.iter().map(|v| v[0] + v[1]).collect::<Vec<_>>());
    let (p, half) = lay(&bass, t.period, 1);
    let (deep, _) = lay(&even(&low.iter().map(|v| v[0]).collect::<Vec<_>>()), t.period, 1);
    let top = p.iter().copied().fold(1e-9f64, f64::max);
    // The strongest between these parts of a beat, counted from the beat.
    let most = |p: &[f64], i: usize, a: f64, b: f64| ((half as f64 * a) as usize..(half as f64 * b) as usize).map(|d| p[(i + d) % half]).fold(0f64, f64::max);
    let place = |t: &Try, n: usize| ((t.at.rem_euclid(t.period) / t.period * half as f64) as usize).min(half - 1) % n;
    let here = |t: &Try| {
        let i = place(t, half);
        (most(&p, i, 0.12, 0.88) / near(&p, i).max(top * 1e-3), most(&deep, i, 0.35, 0.7) / near(&deep, i).max(1e-9))
    };
    let ((mut beside, mut behind), mut sure) = (here(t), 1.0);
    if beside > 1.0 {
        // The bass says the beat is elsewhere, and the rest doesn't. It is more often the bass that is right, but nobody can be certain.
        sure = 0.5;
        let b = (0..half).max_by(|a, b| p[*a].total_cmp(&p[*b])).unwrap_or(0);
        let (all, _) = lay(line, t.period, 1);
        let strong = near(&all, b);
        if strong > 0.4 * all.iter().copied().fold(0f64, f64::max) {
            let mut moved = Try { at: (b as f64 + 0.5) / half as f64 * t.period, strong, ..*t };
            let kept = follow(line, &mut moved, 4);
            if kept >= 0.6 * *share {
                (*t, *share) = (moved, kept);
                (beside, behind) = here(t);
            }
        }
    }
    sure = f64::min(sure, ramp(*share, 0.45, 0.9)).min(1.0 - ramp(beside, 0.6, 0.9)).min(1.0 - ramp(behind, 0.2, 0.45));
    // A snare comes on every second beat. Between the beats it means that those are off by a half.
    let (two, n) = lay(line, t.period, 2);
    let top = two.iter().copied().fold(1e-9f64, f64::max);
    let turns = |i: usize| (near(&two, i) - near(&two, i + n)).abs() / top;
    let i = place(t, n);
    sure = sure.min(1.0 - ramp([n / 2 - 3, n / 2, n / 2 + 3].iter().map(|d| turns(i + d)).fold(0f64, f64::max) - turns(i), 0.12, 0.25));
    // Another tempo, two to three or three to four, that fits as well.
    let bpm = RATE * 60.0 / t.period;
    let same = comb(r, bpm);
    let rival = |r: &[f64], least: f64| MEETS.iter().map(|k| comb(r, bpm * k)).fold(0f64, f64::max) / comb(r, bpm).max(least);
    let b = alike(&coarse(&bass), 620);
    sure = sure.min(1.0 - ramp(rival(r, 1e-9), 0.85, 1.0)).min(1.0 - ramp(rival(&b, 0.05), 0.6, 0.85)).min(ramp(same, 0.1, 0.28));
    // At double the tempo the drums are on every second beat.
    let slow = |by: f64| drummed(line, low, &Try { period: t.period * 2.0, at: t.at + by * t.period, ..*t }) == Some(true);
    let drums = drummed(line, low, t);
    if drums != Some(true) && !(drums.is_some() && (slow(0.0) || slow(1.0))) {
        sure = sure.min(0.6);
    }
    if of == Of::Whole {
        return (sure, false);
    }
    let g: Vec<bool> = groups(line, t).into_iter().flatten().collect();
    let torn = drums.is_none() || !g.iter().take(2).chain(g.iter().rev().take(2)).all(|g| *g);
    (if torn { sure.min(0.5) } else { sure }, torn)
}

/// The beats of the whole song, of its first and of its last part. The places of the last one are counted from where it begins.
pub fn look(line: &[f32], low: &[[f32; 4]], last: (&[f32], &[[f32; 4]]), from: usize) -> [Option<Beat>; 3] {
    let mut whole = find(line, low, Of::Whole, None);
    let hint = whole.map(|w| w.period);
    let n = line.len().min(PART);
    let first = find(&line[..n], &low[..n], Of::First, hint);
    let last = find(last.0, last.1, Of::Last, hint);
    if let Some(w) = &mut whole {
        for (p, from, n) in [(first, 0, n), (last, from, PART)] {
            let Some(p) = p.filter(|p| p.share > 0.5) else {
                // Without a beat at an end, they aren't there from the first to the last.
                w.sure = w.sure.min(0.5);
                continue;
            };
            // In the middle of this part the beats of both must be the same, or every second one.
            let k = [0.5, 1.0, 2.0].iter().map(|k| (p.period / w.period / k - 1.0).abs()).fold(f64::MAX, f64::min);
            let middle = from as f64 + n as f64 / 2.0;
            let a = from as f64 + p.place;
            let a = a + ((middle - a) / p.period).round() * p.period;
            let q = p.period.min(w.period);
            let apart = ((w.place - a + q / 2.0).rem_euclid(q) - q / 2.0).abs();
            if k > 0.004 || apart > 7.0 || p.torn {
                w.sure = w.sure.min(0.5);
            }
        }
    }
    [whole, first, last]
}
