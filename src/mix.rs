//! Beat on beat: the next song comes in on a beat of the playing one, at its tempo, and the bass goes from one to the other.
//! Here it is worked out whether and how. Nothing in this file looks at a clock or waits; `audio` carries it out to the sample.
//! A wrong beat is worse than an ordinary fade, so every doubt ends in None.
use crate::audio::RATE;
use crate::mood::Place;
use std::f32::consts::{FRAC_PI_2, SQRT_2};

const R: f64 = RATE as f64;
/// Both songs have to be this sure of their beats.
const SURE: f32 = 0.7;
/// The next song is made at most so much slower or faster.
const MOST: f64 = 0.06;
/// Shorter songs are left alone.
pub const SHORTEST: u32 = 60;
/// The next song needs so many seconds to be there and to be looked at.
const SOON: f64 = 1.2;
/// The lengths of songs are whole seconds, so a song can be over this much earlier.
const ROUND: f64 = 0.5;
/// Beats after the change in which the next song goes back to its own tempo: 8 bars.
const BACK: f64 = 32.0;
/// Drifting apart less than this over the whole change isn't worth another tempo.
const SAME: f64 = 0.004;
/// Hits may be this far from where they were planned. High notes, such as a hi-hat, often come a little before the kick.
const NEAR: f64 = 0.03;
const HIGH: f64 = 0.045;
/// Both are on the beat for no longer than this: a tempo that is a little wrong draws them apart.
const BEATS: f64 = 16.0;
const LONGEST: f64 = 7.99;
/// The distances between the hits may differ by this share from the planned ones.
const STEADY: f64 = 0.0035;

/// How one song goes over into the next. Frames are counted from the first one of the next song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// The frame of the playing song at which the next one begins, from its own start on.
    pub start: u64,
    /// How long both are heard.
    pub len: u32,
    /// The speed of the next song while both are heard. The playing one keeps its own.
    pub speed: f64,
    /// Frames after that in which it goes back to 1.
    pub back: u32,
    /// The bass has changed hands here, and the frames that takes.
    pub hand: u32,
    pub wide: u32,
    /// Seconds to the first beat of each part, from the start of the song, and between two beats.
    pub beats: [(f64, f64); 2],
}

/// `now`, `a` and `long` belong to the playing song: the second that is heard, its last beats and its length. `b` are the first beats of the next one.
/// `fade` is the length of the change that was chosen, in seconds.
pub fn plan(now: f64, a: Place, long: u32, b: Place, next: u32, fade: f64) -> Option<Plan> {
    let fine = |p: &Place| p.sure >= SURE && p.bpm > 0.0 && p.bpm.is_finite() && p.beat_at.is_finite() && p.beat_at >= 0.0;
    if !fine(&a) || !fine(&b) || long.min(next) < SHORTEST || fade <= 0.0 || fade * 3.0 > long as f64 {
        return None;
    }
    let (pa, pb) = (60.0 / a.bpm, 60.0 / b.bpm);
    // As many beats, or one of them has twice as many.
    let mut speed = [1.0, 2.0, 0.5].iter().map(|k| pb * k / pa).min_by(|x, y| (x - 1.0).abs().total_cmp(&(y - 1.0).abs()))?;
    if (speed - 1.0).abs() > MOST + 1e-9 {
        return None;
    }
    // Whole bars, or a few beats when the change is short.
    let n = (fade / pa).round();
    let n = if n >= 6.0 { (n / 4.0).round() * 4.0 } else { n.max(2.0) };
    // What is left of the length that was chosen isn't made up for.
    let most = BEATS.min((LONGEST - b.beat_at % pb / speed) / pa);
    let n = if n <= most { n } else if most >= 4.0 { (most / 4.0).floor() * 4.0 } else { most.floor() };
    if (speed - 1.0).abs() * (n + 1.0) * pa < SAME {
        speed = 1.0;
    }
    // The next song begins at its very start, so that its first beat meets one of the playing song.
    let lead = (b.beat_at % pb) / speed;
    let len = lead + n * pa;
    // Both are heard together to the end of the playing song. Should anything speak against it until then, the ordinary fade takes what is left.
    let latest = long as f64 - len - ROUND;
    let k = ((latest + lead - a.beat_at) / pa).floor();
    let start = a.beat_at + k * pa - lead;
    // The beats are only known for the last 30 seconds.
    if k < 0.0 || start < now + SOON || start < long as f64 - 30.0 {
        return None;
    }
    let frames = |secs: f64| (secs * R).round() as u32;
    Some(Plan {
        start: (start * R).round() as u64,
        len: frames(len),
        speed,
        back: if speed == 1.0 { 0 } else { frames(BACK * pa.min(pb / speed)) },
        hand: frames(lead + (n / 2.0).floor() * pa),
        wide: frames((pa / 2.0).min(0.3)),
        beats: [(a.beat_at, pa), (b.beat_at % pb, pb)],
    })
}

/// The tempo of the next song, from the change until it is its own again.
pub struct Glide {
    speed: f64,
    hold: u64,
    back: u64,
    at: u64,
}

impl Glide {
    pub fn new(p: &Plan) -> Option<Glide> {
        (p.speed != 1.0).then_some(Glide { speed: p.speed, hold: p.len as u64, back: p.back as u64, at: 0 })
    }

    /// The speed for the next frames, of which so many are played. Exactly 1 at the end.
    pub fn next(&mut self, frames: usize) -> f64 {
        let k = (self.at.saturating_sub(self.hold) as f64 / self.back.max(1) as f64).min(1.0);
        self.at += frames as u64;
        if k >= 1.0 { 1.0 } else { self.speed + (1.0 - self.speed) * k }
    }
}

// ---- the bass ----

/// Divides one song into its bass and the rest, gently, around 180 Hz. Both together are the song, bit for bit.
#[derive(Clone, Copy, Default)]
pub struct Low([[f32; 2]; 2]);

impl Low {
    /// The bass of this frame.
    pub fn of(&mut self, x: [f32; 2]) -> [f32; 2] {
        // What a filter of 6 dB for each octave lets through, twice.
        const K: f32 = 0.0253;
        std::array::from_fn(|c| {
            let mut high = x[c];
            for s in &mut self.0 {
                s[c] += (high - s[c]) * K;
                high -= s[c];
            }
            x[c] - high
        })
    }
}

/// A song at this level, its bass at another one. `low` must hear every frame.
pub fn level(x: [f32; 2], all: f32, bass: f32, low: &mut Low) -> [f32; 2] {
    let b = low.of(x);
    std::array::from_fn(|c| x[c] * all + b[c] * (bass - all))
}

/// The bass goes from the old song to the new one.
pub struct Hand {
    hand: u32,
    wide: u32,
    pub new: Low,
    pub old: Low,
}

impl Hand {
    pub fn new(p: &Plan) -> Hand {
        Hand { hand: p.hand, wide: p.wide.max(1), new: Low::default(), old: Low::default() }
    }

    /// How loud the bass of the new song and of the old one is, when the rest of them is this loud. Bass and the other song's rest
    /// together are never louder than two songs in the middle of an ordinary fade.
    pub fn levels(&self, at: u32, (new, old): (f32, f32)) -> (f32, f32) {
        let k = (at + self.wide).saturating_sub(self.hand) as f32 / self.wide as f32;
        let (a, b) = if k >= 1.0 { (1.0, 0.0) } else { (k * FRAC_PI_2).sin_cos() };
        (a * (SQRT_2 - old).min(1.0), b * (SQRT_2 - new).min(1.0))
    }
}

// ---- are the hits where they should be? ----

/// Frames in one step of the line of hits: 1.5 ms.
pub const BLOCK: usize = 64;
const STEP: f64 = BLOCK as f64 / R;

/// Measures sound: how strong all of it, its high notes and its bass are in each step.
#[derive(Default)]
pub struct Hits {
    loud: Vec<[f32; 3]>,
    last: f32,
    low: [f32; 2],
}

/// Where something begins in one of these, and how strongly.
struct Line(Vec<f32>);

impl Line {
    fn at(&self, i: i64) -> f32 {
        (i - 1..=i + 1).filter_map(|i| self.0.get(usize::try_from(i).ok()?)).copied().fold(0.0, f32::max)
    }

    /// How many steps the hits come after these beats. None when they are further away than `near` seconds, when nothing stands out, or when
    /// more than the share `loose` lies where a beat has no quarters. So many of the beats may be without a hit.
    fn beside(&self, beats: &[i64], period: f64, missing: usize, near: f64, loose: f32) -> Option<f64> {
        let (near, half) = ((near / STEP) as i64, (period / 2.0 / STEP) as i64);
        let sum = |o: i64| beats.iter().map(|b| self.at(b + o)).sum::<f32>();
        let most = |r: i64| (-r..=r).map(|o| (o, sum(o))).fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
        let (here, all) = (most(near), most(half));
        let top = self.0.iter().copied().fold(0.0, f32::max);
        // Something between the beats is stronger.
        if here.1 <= 0.0 || here.1 < all.1 * 0.85 || here.1 < beats.len() as f32 * 3.0 * self.0.iter().sum::<f32>() / self.0.len() as f32 {
            return None;
        }
        if beats.iter().filter(|b| self.at(**b + here.0) < top * 0.25).count() > missing {
            return None;
        }
        // Threes against fours meet now and then. What lies between them tells.
        let (mut fits, mut other) = (0.0, 0.0);
        for i in 1..self.0.len().saturating_sub(1) {
            let v = self.0[i];
            if v < top * 0.2 || v < self.at(i as i64) || v == self.0[i - 1] {
                continue;
            }
            let quarter = period / 4.0 / STEP;
            let off = (i as f64 - beats[0] as f64 - here.0 as f64) / quarter;
            if (off - off.round()).abs() * quarter * STEP <= 0.02 { fits += v } else { other += v }
        }
        if other > fits * loose {
            return None;
        }
        let good: Vec<i64> = (-near..=near).filter(|o| sum(*o) >= here.1 * 0.999).collect();
        Some(good.iter().sum::<i64>() as f64 / good.len() as f64)
    }
}

impl Hits {
    /// Left and right, a whole number of steps.
    pub fn add(&mut self, sound: &[f32]) {
        // 120 Hz.
        const K: f32 = 0.017;
        for b in sound.chunks_exact(BLOCK * 2) {
            let mut e = [0.0; 3];
            for f in b.as_chunks::<2>().0 {
                // What is only in the sides counts too.
                let (m, s) = ((f[0] + f[1]) / 2.0, (f[0] - f[1]) / 2.0);
                e[0] += m * m + s * s;
                e[1] += (m - self.last) * (m - self.last);
                self.last = m;
                self.low[0] += (m - self.low[0]) * K;
                self.low[1] += (self.low[0] - self.low[1]) * K;
                e[2] += self.low[1] * self.low[1];
            }
            self.loud.push(e);
        }
    }

    fn line(&self, i: usize) -> Line {
        // 9 ms, and for the bass the 17 ms of a whole swing.
        let wide = [6, 6, 12][i];
        let mut o = vec![0.0; self.loud.len()];
        let soft: Vec<f32> = self.loud.windows(wide).map(|w| (w.iter().map(|e| e[i]).sum::<f32>() / (wide * BLOCK) as f32).sqrt()).collect();
        for k in wide..soft.len() {
            o[k] = (soft[k] - soft[k - wide]).max(0.0);
        }
        Line(o)
    }

    /// How many seconds the low hits come after the planned beats, `first` seconds from the start of this sound and then every `period`.
    /// All of the sound, its high notes and its bass are asked, each for itself: where one of them goes otherwise, the beat may be elsewhere.
    /// Without bass there is nothing to be certain of.
    pub fn beside(&self, first: f64, period: f64) -> Option<f64> {
        let (edge, n) = ((HIGH / STEP) as i64, self.loud.len() as i64);
        let grid = |first: f64| (-1..64).map(|k| ((first + k as f64 * period) / STEP).round() as i64).filter(|b| *b >= edge && b + edge < n - 12).collect::<Vec<i64>>();
        let beats = grid(first);
        if beats.len() < 2 {
            return None;
        }
        let lines: [Line; 3] = std::array::from_fn(|i| self.line(i));
        let top = |l: &Line| l.0.iter().copied().fold(0.0, f32::max);
        if top(&lines[0]) < 1e-3 || top(&lines[2]) < top(&lines[0]) * 0.1 {
            return None;
        }
        let few = usize::from(beats.len() > 2);
        // The kick often comes only on every second beat.
        let low = lines[2].beside(&beats, period, beats.len().div_ceil(2), NEAR, 1.0)?;
        lines[0].beside(&beats, period, few, NEAR, 1.0)?;
        if lines[1].beside(&beats, period, few, HIGH, 0.5).is_none() {
            // In dance music an open hi-hat between the beats is louder than everything high on them. Then every beat needs its kick, and
            // there may be no others.
            let between = grid(first + period / 2.0);
            let kicks = lines[2].beside(&beats, period, 0, NEAR, 0.5).is_some() && lines[0].beside(&beats, period, 0, NEAR, 1.0).is_some();
            let away = |i: usize| { let k = (i as f64 * STEP - first) / period; (k - k.round()).abs() * period > 2.0 * HIGH };
            let other = (0..lines[2].0.len()).filter(|i| away(*i)).map(|i| lines[2].0[i]).fold(0.0, f32::max);
            if !kicks || other > top(&lines[2]) * 0.3 || between.len() < 2 || lines[1].beside(&between, period, 0, HIGH, 0.5).is_none() {
                return None;
            }
        }
        // Hits that lie well now drift away later when the tempo isn't quite right.
        (stretch(&lines, period)?.abs() <= STEADY).then_some(low * STEP)
    }

    /// By what share the hits are further apart than planned.
    pub fn stretch(&self, period: f64) -> Option<f64> {
        stretch(&std::array::from_fn(|i| self.line(i)), period)
    }
}

/// Lays the lines over themselves, two beats later or one, and looks where they match best.
fn stretch(lines: &[Line; 3], period: f64) -> Option<f64> {
    // The first steps are only the filters getting used to the sound.
    const SKIP: usize = 14;
    let n = lines[0].0.len().checked_sub(SKIP)?;
    let beats = if n as f64 * STEP >= 3.0 * period { 2.0 } else { 1.0 };
    let whole = beats * period / STEP;
    let (mid, wide) = (whole.round() as usize, (whole * 0.02) as usize + 2);
    if mid + wide + 50 > n {
        return None;
    }
    let mut sums = vec![0.0f64; 2 * wide + 1];
    for l in lines {
        let l: Vec<f64> = l.0[SKIP..].windows(3).map(|w| (w[0] + 2.0 * w[1] + w[2]) as f64 / 4.0).collect();
        let all = l.iter().map(|v| v * v).sum::<f64>() + 1e-12;
        for (k, s) in sums.iter_mut().enumerate() {
            *s += l.iter().zip(&l[mid - wide + k..]).map(|(a, b)| a * b).sum::<f64>() / all;
        }
    }
    let k = (0..sums.len()).max_by(|a, b| sums[*a].total_cmp(&sums[*b]))?;
    if k == 0 || k == 2 * wide {
        return None;
    }
    // The top lies between two steps.
    let (a, b, c) = (sums[k - 1], sums[k], sums[k + 1]);
    let top = if a - 2.0 * b + c < 0.0 { (a - c) / (2.0 * (a - 2.0 * b + c)) } else { 0.0 };
    Some(((mid - wide + k) as f64 + top) / whole - 1.0)
}

/// Whether two songs, whose hits are further apart by these shares, stay together for so many seconds.
pub fn together(a: f64, b: f64, secs: f64) -> bool {
    (a - b).abs() * secs <= NEAR
}

#[cfg(test)]
pub mod tests;
