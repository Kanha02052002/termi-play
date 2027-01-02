//! Listens to sound in small steps and keeps only how much new sound began in each, and a few sums.
use super::beat::{self, STEP};
use super::{MOST, Mood, Place};
use crate::audio::RATE;
use std::f32::consts::PI;

const BANDS: usize = 8;
const MIDDLE: [f32; BANDS] = [60.0, 150.0, 320.0, 640.0, 1300.0, 2600.0, 5200.0, 10500.0];
/// How finely loudness is kept.
const LOUD: f32 = 30_000.0;
/// Steps that are kept of the line, apart from the end of the song.
const KEPT: usize = (MOST * beat::RATE) as usize;
/// Steps that are compared with as many before them: 27 ms.
const WIDE: usize = 8;
/// Steps after which a bass drum is mostly gone, and a bass isn't: 80 ms.
const SOON: usize = 24;
/// How finely the line of new sound is kept.
const FINE: f32 = 2500.0;

/// Eight filters side by side, each letting about an octave through.
struct Bank {
    gain: [f32; BANDS],
    a: [[f32; BANDS]; 2],
    s: [[f32; BANDS]; 2],
}

impl Bank {
    fn new() -> Bank {
        let mut b = Bank { gain: [0.0; BANDS], a: [[0.0; BANDS]; 2], s: [[0.0; BANDS]; 2] };
        for (i, hz) in MIDDLE.iter().enumerate() {
            let (sin, cos) = (2.0 * PI * hz / RATE as f32).sin_cos();
            let al = sin / (2.0 * 1.41);
            b.gain[i] = al / (1.0 + al);
            (b.a[0][i], b.a[1][i]) = (-2.0 * cos / (1.0 + al), (1.0 - al) / (1.0 + al));
        }
        b
    }

    fn run(&mut self, x: f32, sum: &mut [f32; BANDS]) {
        for i in 0..BANDS {
            let g = self.gain[i] * x;
            let y = g + self.s[0][i];
            self.s[0][i] = self.s[1][i] - self.a[0][i] * y;
            self.s[1][i] = -g - self.a[1][i] * y;
            sum[i] += y * y;
        }
    }
}

pub struct Ear {
    bank: Bank,
    sum: [f32; BANDS],
    n: usize,
    /// Strength of each band in the last steps.
    past: [[f32; BANDS]; WIDE * 2],
    /// The same over the last seconds.
    slow: [f32; BANDS],
    steps: usize,
    /// How much new sound began at each step.
    line: Vec<u16>,
    /// How much louder it became under 100 Hz, and from 100 to 200 Hz: bass drum and bass say where the beat is.
    /// Then how much of the first was gone again soon after, as with a bass drum, and how much began in the middle and high up at once, as with a snare.
    low: Vec<[u16; 4]>,
    /// How loud it was under 100 Hz at the last steps.
    deep: [f32; SOON],
    /// Steps left out of the lines behind the first MOST of a long song.
    gone: usize,
    /// Loudness, and brightness: what is above 2 kHz, over the steps that aren't silent.
    power: f64,
    high: f64,
    loud: u32,
    voice: Voice,
}

/// What was measured, before it becomes a mood.
#[derive(Clone, Copy, Debug)]
pub struct Measured {
    /// Loudness in dB below full.
    pub db: f32,
    /// New sound in a second.
    pub drive: f32,
    /// Share of the strength above 2 kHz, in dB.
    pub bright: f32,
    /// Share of the time in which tones glide, as voices do.
    pub glide: f32,
}

impl Ear {
    pub fn new() -> Ear {
        Ear { bank: Bank::new(), sum: [0.0; BANDS], n: 0, past: [[0.0; BANDS]; WIDE * 2], slow: [0.0; BANDS], steps: 0, line: Vec::new(), low: Vec::new(), deep: [0.0; SOON], gone: 0, power: 0.0, high: 0.0, loud: 0, voice: Voice::new() }
    }

    pub fn secs(&self) -> f64 {
        (self.steps * STEP + self.n) as f64 / RATE as f64
    }

    /// Take in left and right samples.
    pub fn add(&mut self, sound: &[f32]) {
        for f in sound.chunks_exact(2) {
            // Damaged sound must not stay in the filters.
            let x = ((f[0] + f[1]) * 0.5).clamp(-4.0, 4.0);
            let x = if x.is_nan() { 0.0 } else { x };
            self.bank.run(x, &mut self.sum);
            if self.line.len() < KEPT {
                self.voice.add(x);
            }
            self.n += 1;
            if self.n == STEP {
                self.step();
            }
        }
    }

    fn step(&mut self) {
        let e = self.sum.map(|v| v / STEP as f32);
        (self.sum, self.n) = ([0.0; BANDS], 0);
        // Numbers close to zero are slow to work with.
        self.bank.s.iter_mut().flatten().filter(|v| v.abs() < 1e-15).for_each(|v| *v = 0.0);
        self.past[self.steps % (WIDE * 2)] = e;
        self.steps += 1;
        let all: f32 = e.iter().sum();
        if all > 1e-5 && self.line.len() < KEPT {
            self.power += all as f64;
            self.high += e[5..].iter().sum::<f32>() as f64;
            self.loud += 1;
        }
        let (mut new, mut low, mut grown) = (0.0, [0; 4], [[0f32; 2]; BANDS]);
        for b in 0..BANDS {
            let (mut before, mut after) = (0.0, 0.0);
            for k in 0..WIDE {
                after += self.past[(self.steps + WIDE * 2 - 1 - k) % (WIDE * 2)][b];
                before += self.past[(self.steps + WIDE - 1 - k) % (WIDE * 2)][b];
            }
            self.slow[b] += (after / WIDE as f32 - self.slow[b]) * (1.0 / 900.0f32).max(1.0 / self.steps as f32);
            let least = self.slow[b] * 0.03 * WIDE as f32 + 1e-7;
            new += ((after + least) / (before + least)).ln().clamp(0.0, 3.0);
            grown[b] = [before / WIDE as f32, after / WIDE as f32];
        }
        // Loudness itself, not how many times louder: a soft bass note isn't a bass drum.
        let louder = |b: std::ops::Range<usize>| {
            let sum = |k: usize| grown[b.clone()].iter().map(|g| g[k]).sum::<f32>().sqrt();
            ((sum(1) - sum(0)).max(0.0) * LOUD) as u16
        };
        (low[0], low[1], low[3]) = (louder(0..1), louder(1..2), louder(3..5).min(louder(5..7)));
        let now = grown[0][1].sqrt();
        let was = std::mem::replace(&mut self.deep[self.steps % SOON], now);
        // What is found now began WIDE steps ago.
        if self.steps >= WIDE {
            self.line.push((new * FINE) as u16);
            self.low.push(low);
            if let Some(l) = self.low.len().checked_sub(1 + SOON).and_then(|i| self.low.get_mut(i)) {
                l[2] = l[0].min(((was - now).max(0.0) * LOUD) as u16);
            }
            // Of a long song only the end is still needed.
            if self.line.len() > KEPT + beat::PART * 4 {
                let to = self.line.len() - beat::PART * 2;
                self.line.drain(KEPT..to);
                self.low.drain(KEPT..to);
                self.gone += to - KEPT;
            }
        }
    }

    pub fn measured(&self) -> Measured {
        let n = self.loud.max(1) as f64;
        let drive = self.line.iter().take(KEPT).map(|v| *v as f64).sum::<f64>() / FINE as f64 / n * beat::RATE;
        Measured {
            db: 10.0 * (self.power / n).max(1e-9).log10() as f32,
            drive: drive as f32,
            bright: 10.0 * (self.high / self.power.max(1e-12)).max(1e-6).log10() as f32,
            glide: self.voice.share(),
        }
    }

    /// What the song is like, and the beats at its start and at its end.
    pub fn mood(&self) -> (Mood, Place, Place) {
        if self.loud < 100 {
            return Default::default();
        }
        let m = self.measured();
        let line: Vec<f32> = self.line.iter().map(|v| *v as f32 / FINE).collect();
        let low: Vec<[f32; 4]> = self.low.iter().map(|v| v.map(|v| v as f32)).collect();
        let (n, from) = (line.len().min(KEPT), line.len().saturating_sub(beat::PART));
        let [whole, first, last] = beat::look(&line[..n], &low[..n], (&line[from..], &low[from..]), from + self.gone);
        let b = whole.unwrap_or_default();
        let place = |b: Option<beat::Beat>, from: usize| b.map_or(Place::default(), |b| Place { bpm: b.bpm, beat_at: b.at + from as f64 / beat::RATE, sure: b.sure });
        (Mood { bpm: b.bpm, beat_at: b.at, sure: b.sure, clear: b.clear, energy: energy(&m), voice: voice(&m) }, place(first, 0), place(last, from + self.gone))
    }
}

/// From a to b, as 0 to 1.
fn part(v: f32, a: f32, b: f32) -> f32 {
    ((v - a) / (b - a)).clamp(0.0, 1.0)
}

/// Set so that piano alone is under 0.35, ballads are near 0.6 and dance music is above 0.8.
fn energy(m: &Measured) -> f32 {
    part(m.db, -30.0, -9.0) * 0.45 + part(m.drive, 220.0, 600.0) * 0.35 + part(m.bright, -20.0, -7.0) * 0.2
}

/// In the songs it was tried with, the sung ones were at 0.025 and more, the others mostly under 0.01.
fn voice(m: &Measured) -> f32 {
    part(m.glide.max(1e-4).ln(), 0.006f32.ln(), 0.07f32.ln())
}

// ---- voices ----

/// Every fourth sample is enough for voices.
const LESS: usize = 4;
const FFT: usize = 1024;
/// Points in an octave, and the place of the lowest: a point is a fifth of a semitone.
const OCTAVE: f32 = 60.0;
const LOWEST: f32 = 600.0;
/// Three parts of the sound are looked at, each so many points wide.
const PART: usize = 44;
/// The furthest glide between two looks, 46 ms apart.
const FAR: usize = 5;
const POINTS: usize = PART * 3 + FAR * 2;

/// Finds tones that glide. Singers slide from note to note and waver; keys and strings mostly stay where they are.
struct Voice {
    low: [[f32; 2]; 2],
    c: [[f32; 5]; 2],
    skip: usize,
    wait: Vec<f32>,
    window: Vec<f32>,
    turn: Vec<(f32, f32)>,
    last: [f32; POINTS],
    had: bool,
    seen: u32,
    glides: u32,
}

impl Voice {
    fn new() -> Voice {
        let c = [0.54, 1.31].map(|q: f32| {
            let (sin, cos) = (2.0 * PI * 3800.0 / RATE as f32).sin_cos();
            let al = sin / (2.0 * q);
            let b = (1.0 - cos) / 2.0;
            [b, 2.0 * b, b, -2.0 * cos, 1.0 - al].map(|v| v / (1.0 + al))
        });
        Voice {
            low: [[0.0; 2]; 2],
            c,
            skip: 0,
            wait: Vec::with_capacity(FFT),
            window: (0..FFT).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / FFT as f32).cos()).collect(),
            turn: (0..FFT / 2).map(|i| (-2.0 * PI * i as f32 / FFT as f32).sin_cos()).collect(),
            last: [0.0; POINTS],
            had: false,
            seen: 0,
            glides: 0,
        }
    }

    fn add(&mut self, x: f32) {
        let mut v = x;
        for (s, c) in self.low.iter_mut().zip(&self.c) {
            let y = c[0] * v + s[0];
            s[0] = c[1] * v - c[3] * y + s[1];
            s[1] = c[2] * v - c[4] * y;
            v = y;
        }
        self.skip += 1;
        if self.skip < LESS {
            return;
        }
        self.skip = 0;
        self.wait.push(v);
        if self.wait.len() == FFT {
            self.look();
            self.wait.drain(..FFT / 2);
            self.low.iter_mut().flatten().filter(|v| v.abs() < 1e-15).for_each(|v| *v = 0.0);
        }
    }

    fn look(&mut self) {
        let (mut re, mut im) = ([0f32; FFT], [0f32; FFT]);
        for i in 0..FFT {
            re[(i as u32).reverse_bits() as usize >> (32 - FFT.trailing_zeros())] = self.wait[i] * self.window[i];
        }
        let mut n = 2;
        while n <= FFT {
            for s in (0..FFT).step_by(n) {
                for k in 0..n / 2 {
                    let (sin, cos) = self.turn[k * (FFT / n)];
                    let (a, b) = (s + k, s + k + n / 2);
                    let (r, i) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                    (re[b], im[b]) = (re[a] - r, im[a] - i);
                    re[a] += r;
                    im[a] += i;
                }
            }
            n *= 2;
        }
        let power: Vec<f32> = (0..FFT / 2).map(|i| re[i] * re[i] + im[i] * im[i]).collect();
        let most = power.iter().fold(0f32, |m, v| m.max(*v));
        let had = std::mem::replace(&mut self.had, most > 0.05);
        let bin = RATE as f32 / LESS as f32 / FFT as f32;
        let mut now = [0f32; POINTS];
        for (i, v) in now.iter_mut().enumerate() {
            let at = LOWEST * 2f32.powf(i as f32 / OCTAVE) / bin;
            let (k, f) = (at as usize, at.fract());
            let of = |k: usize| (power[k] + most * 1e-4).ln();
            *v = of(k) * (1.0 - f) + of(k + 1) * f;
        }
        if had && self.had {
            self.seen += 1;
            self.glides += (0..3).any(|p| glides(&self.last, &now, FAR + p * PART)) as u32;
        }
        self.last = now;
    }

    fn share(&self) -> f32 {
        self.glides as f32 / self.seen.max(1) as f32
    }
}

/// The tones of this part are the same as before, but higher or lower.
fn glides(last: &[f32; POINTS], now: &[f32; POINTS], from: usize) -> bool {
    let alike = |by: isize| {
        let (a, b) = (&now[from..from + PART], &last[from.wrapping_add_signed(by)..][..PART]);
        let n = PART as f32;
        let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for (x, y) in a.iter().zip(b) {
            let (x, y) = (x - ma, y - mb);
            (ab, aa, bb) = (ab + x * y, aa + x * x, bb + y * y);
        }
        // Without clear tones there is nothing to follow.
        if aa < n || bb < n { 0.0 } else { ab / (aa * bb).sqrt() }
    };
    let still = alike(0);
    let best = (1..=FAR as isize).flat_map(|d| [d, -d]).map(alike).fold(0f32, f32::max);
    best > 0.8 && best > still + 0.08
}
