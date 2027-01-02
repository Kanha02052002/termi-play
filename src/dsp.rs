//! What happens to the sound between the decoder and the speakers:
//! karaoke, preamp, equalizer, width and balance, volume, limiter. Also the levels the visualizers draw.
use crate::karaoke::Karaoke;
use crate::limiter::Limiter;
use crate::spatial::{Kind, Spatial, Surround};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

pub const HZ: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
pub const MAX_VOLUME: u16 = 200;

pub const PRESETS: [(&str, [f32; 10]); 8] = [
    ("Flat", [0.0; 10]),
    ("Bass boost", [7.0, 6.0, 5.0, 3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 5.0, 6.0, 7.0]),
    ("Vocal", [-3.0, -2.0, -1.0, 1.0, 4.0, 5.0, 4.0, 2.0, 0.0, -1.0]),
    ("Electronic", [6.0, 5.0, 2.0, 0.0, -2.0, 1.0, 0.0, 2.0, 5.0, 6.0]),
    ("Rock", [5.0, 4.0, 2.0, -1.0, -2.0, -1.0, 2.0, 4.0, 5.0, 5.0]),
    ("Acoustic", [3.0, 3.0, 2.0, 1.0, 2.0, 1.0, 2.0, 3.0, 3.0, 2.0]),
    ("Late night", [-6.0, -4.0, -2.0, 0.0, 2.0, 3.0, 3.0, 2.0, 0.0, -2.0]),
];

/// How much of the sound around its centre each band changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum BandWidth {
    Narrow,
    #[default]
    Normal,
    Wide,
}

impl BandWidth {
    fn q(self) -> f32 {
        match self {
            BandWidth::Narrow => 2.2,
            BandWidth::Normal => 1.41,
            BandWidth::Wide => 0.8,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    pub on: bool,
    pub preset: String,
    pub gain: [f32; 10],
    pub mine: Option<[f32; 10]>,
    /// Level before the bands, in dB.
    pub preamp: f32,
    /// Lower the preamp by the highest boost, so boosts don't distort.
    pub headroom: bool,
    pub bandwidth: BandWidth,
    /// 0 mono, 100 as recorded, 200 widest.
    pub width: u16,
    /// -100 left only, 0 centre, 100 right only.
    pub balance: i16,
    pub limiter: bool,
}

impl Default for Equalizer {
    fn default() -> Self {
        Equalizer { on: false, preset: "Flat".into(), gain: [0.0; 10], mine: None, preamp: 0.0, headroom: true, bandwidth: BandWidth::Normal, width: 100, balance: 0, limiter: true }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Filter {
    c: [f32; 5],
    s: [[f32; 2]; 2],
}

impl Filter {
    pub(crate) fn of(c: [f32; 5]) -> Filter {
        Filter { c, s: [[0.0; 2]; 2] }
    }
    /// Forget the sound so far; or only what is too small to hear, which is slow to calculate with.
    pub(crate) fn rest(&mut self, all: bool) {
        self.s.iter_mut().flatten().filter(|s| all || s.abs() < 1e-15).for_each(|s| *s = 0.0);
    }

    /// A bell-shaped boost or cut (from the well-known Audio EQ Cookbook).
    pub(crate) fn bell(hz: f32, rate: f32, db: f32, q: f32) -> [f32; 5] {
        let a = 10f32.powf(db / 40.0);
        let w = 2.0 * PI * (hz / rate).min(0.49);
        let (sin, cos) = w.sin_cos();
        let al = sin / (2.0 * q);
        let a0 = 1.0 + al / a;
        [(1.0 + al * a) / a0, -2.0 * cos / a0, (1.0 - al * a) / a0, -2.0 * cos / a0, (1.0 - al / a) / a0]
    }
    pub(crate) fn run(&mut self, ch: usize, x: f32) -> f32 {
        let [b0, b1, b2, a1, a2] = self.c;
        let s = &mut self.s[ch];
        let y = b0 * x + s[0];
        s[0] = b1 * x - a1 * y + s[1];
        s[1] = b2 * x - a2 * y;
        y
    }
}

/// Straight up to 0.6, then an ever flatter curve towards 1.
fn bend(x: f32) -> f32 {
    const STRAIGHT: f32 = 0.6;
    let a = x.abs();
    if a <= STRAIGHT { x } else { (STRAIGHT + (1.0 - STRAIGHT) * ((a - STRAIGHT) / (1.0 - STRAIGHT)).tanh()).copysign(x) }
}

pub struct Dsp {
    rate: f32,
    filters: [Filter; 10],
    used: [bool; 10],
    pre: f32,
    eq: Equalizer,
    volume: f32,
    goal: f32,
    limiter: Limiter,
    spatial: Spatial,
    pub karaoke: Karaoke,
    /// Surround is on, so peaks can rise above the input's.
    around: bool,
    /// The hearing profile.
    pub ears: crate::hearing::Ears,
}

impl Dsp {
    pub fn new(rate: u32) -> Dsp {
        Dsp { rate: rate as f32, filters: [Filter::default(); 10], used: [false; 10], pre: 1.0, eq: Equalizer::default(), volume: 1.0, goal: 1.0, limiter: Limiter::new(rate as f32), spatial: Spatial::new(rate), karaoke: Karaoke::new(rate as f32), around: false, ears: crate::hearing::Ears::new(rate as f32) }
    }

    pub fn set_equalizer(&mut self, eq: &Equalizer) {
        for (i, hz) in HZ.iter().enumerate() {
            self.used[i] = eq.on && eq.gain[i].abs() > 0.05;
            self.filters[i].c = Filter::bell(*hz, self.rate, eq.gain[i].clamp(-12.0, 12.0), eq.bandwidth.q());
        }
        let boost = eq.gain.iter().fold(0f32, |m, g| m.max(*g));
        let db = if eq.on { eq.preamp - if eq.headroom { boost * 0.5 } else { 0.0 } } else { 0.0 };
        self.pre = 10f32.powf(db / 20.0);
        self.eq = eq.clone();
    }

    /// Begin at this volume, without gliding there from full.
    pub fn start_at(&mut self, percent: u16) {
        self.set_volume(percent);
        self.volume = self.goal;
    }

    pub fn set_surround(&mut self, s: &Surround) {
        self.around = s.kind != Kind::Off;
        self.spatial.set(s);
    }

    pub fn set_karaoke(&mut self, k: crate::karaoke::Settings) {
        self.karaoke.set(k);
    }

    /// Seconds the surround movement has run.
    pub fn clock(&self) -> f32 {
        self.spatial.clock()
    }

    /// 100 is the sound as recorded. The same curve as VLC: the number is cubed, so 200 is 8 times the signal (+18 dB).
    pub fn set_volume(&mut self, percent: u16) {
        let goal = (percent.min(MAX_VOLUME) as f32 / 100.0).powi(3);
        if (goal > 1.0) != (self.goal > 1.0) {
            // Letting go sooner is louder.
            self.limiter.lets_go_in(if goal > 1.0 { 0.08 } else { 0.2 }, self.rate);
        }
        self.goal = goal;
    }

    /// Frames between in and out.
    pub fn delay(&self) -> usize {
        self.karaoke.delay() + self.limiter.delay()
    }

    /// How far the limiter holds the sound down now.
    #[cfg(test)]
    pub fn held(&self) -> f32 {
        1.0 - self.limiter.gain()
    }

    /// Frames between what `heard` sees and out.
    pub fn rest(&self) -> usize {
        self.limiter.delay()
    }

    /// Interleaved left and right samples. `heard` sees the sound after karaoke and the equalizer, and before the volume.
    pub fn process(&mut self, buf: &mut [f32], mut heard: impl FnMut(f32)) {
        let on = self.eq.on;
        let side = self.eq.width.min(200) as f32 / 100.0;
        let bal = self.eq.balance.clamp(-100, 100) as f32 / 100.0;
        let (gl, gr) = (1.0 - bal.max(0.0), 1.0 + bal.min(0.0));
        let glide = 1.0 - (-1.0 / (0.015 * self.rate)).exp();
        for f in buf.chunks_exact_mut(2) {
            let (mut l, mut r) = self.karaoke.run(f[0], f[1]);
            if on {
                l *= self.pre;
                r *= self.pre;
                for (i, b) in self.filters.iter_mut().enumerate() {
                    if self.used[i] {
                        l = b.run(0, l);
                        r = b.run(1, r);
                    }
                }
                if self.eq.width != 100 {
                    let (m, s) = ((l + r) * 0.5, (l - r) * 0.5 * side);
                    (l, r) = (m + s, m - s);
                }
                l *= gl;
                r *= gr;
            }
            heard((l + r) * 0.5);
            (l, r) = self.spatial.process(l, r);
            (l, r) = self.ears.run(l, r);
            self.volume += (self.goal - self.volume) * glide;
            if (self.goal - self.volume).abs() < 1e-4 {
                self.volume = self.goal;
            }
            l *= self.volume;
            r *= self.volume;
            // Louder than recorded, peaks may rise a little over the top and are bent there; cutting or bending all of it, as VLC does, breaks the sound up.
            // Sound that isn't boosted in any way passes unchanged.
            let loud = self.volume > 1.0;
            let more = (self.volume.cbrt() - 1.0).clamp(0.0, 1.0);
            let top = if !self.eq.limiter { None } else if loud { Some(1.0 + more * 0.6) } else if on || self.around || self.ears.on() || self.karaoke.works() { Some(0.98) } else { None };
            (l, r) = self.limiter.run(l, r, top);
            if self.eq.limiter && loud {
                // Not all at once just above 100.
                let k = (more * 10.0).min(1.0);
                l += (bend(l) - l) * k;
                r += (bend(r) - r) * k;
            }
            f[0] = l.clamp(-1.0, 1.0);
            f[1] = r.clamp(-1.0, 1.0);
        }
    }
}

/// Sound levels from low to high notes, for the visualizers.
pub struct Levels {
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    edges: [usize; 65],
}

pub const FFT: usize = 2048;

impl Levels {
    pub fn new(rate: u32) -> Levels {
        let window = (0..FFT).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / FFT as f32).cos()).collect();
        let bin = rate as f32 / FFT as f32;
        let mut edges = [0usize; 65];
        for (i, e) in edges.iter_mut().enumerate() {
            let hz = 40.0 * (14000f32 / 40.0).powf(i as f32 / 64.0);
            *e = ((hz / bin) as usize).clamp(1, FFT / 2 - 1);
        }
        Levels { window, re: vec![0.0; FFT], im: vec![0.0; FFT], edges }
    }

    /// 64 levels from 0 to 1. `sound` is the newest FFT samples.
    pub fn bands(&mut self, sound: &[f32], out: &mut [f32; 64]) {
        for i in 0..FFT {
            let j = (i as u32).reverse_bits() >> (32 - FFT.trailing_zeros());
            self.re[j as usize] = sound.get(i).copied().unwrap_or(0.0) * self.window[i];
            self.im[j as usize] = 0.0;
        }
        let mut n = 2;
        while n <= FFT {
            let (ws, wc) = (-2.0 * PI / n as f32).sin_cos();
            for s in (0..FFT).step_by(n) {
                let (mut c, mut d) = (1.0f32, 0.0f32);
                for k in s..s + n / 2 {
                    let m = k + n / 2;
                    let (tr, ti) = (self.re[m] * c - self.im[m] * d, self.re[m] * d + self.im[m] * c);
                    (self.re[m], self.im[m]) = (self.re[k] - tr, self.im[k] - ti);
                    self.re[k] += tr;
                    self.im[k] += ti;
                    (c, d) = (c * wc - d * ws, c * ws + d * wc);
                }
            }
            n *= 2;
        }
        for (b, v) in out.iter_mut().enumerate() {
            let (lo, hi) = (self.edges[b], self.edges[b + 1].max(self.edges[b] + 1));
            let p = (lo..hi).map(|i| self.re[i] * self.re[i] + self.im[i] * self.im[i]).fold(0f32, f32::max);
            let db = 10.0 * (p / (FFT * FFT) as f32 * 16.0 + 1e-12).log10() + b as f32 * 0.25;
            *v = ((db + 62.0) / 56.0).clamp(0.0, 1.0);
        }
    }
}

/// The parts of the music as the visualizers see them, each from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Parts {
    /// These three jump up on a hit and fade.
    pub kick: f32,
    pub snare: f32,
    pub hat: f32,
    /// Voices and lead instruments, as loud as they are now.
    pub voice: f32,
    /// How loud this moment is beside the loud parts of this song. Rises fast, falls slower.
    pub level: f32,
    /// How bright the whole picture is, 0 to 1. Very slow, see `Glow`.
    pub light: f32,
    /// Bass, the middle and treble, as loud as they are now.
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

impl Parts {
    /// Where the needles of two meters belong. Bass moves the left one more, treble the right one.
    pub fn needles(&self) -> [f32; 2] {
        [0.0, 1.0].map(|f| self.mid * 0.6 + self.low * (0.55 - f * 0.4) + self.high * (0.15 + f * 0.6))
    }

    /// How fast pictures move: nearly still in silence, faster when it is loud, with a push from the kick drum.
    pub fn speed(&self) -> f32 {
        0.03 + 0.85 * self.level + 0.35 * self.voice + 1.5 * self.kick * self.kick
    }
}

/// Finds drum hits: a sudden rise in the notes where that drum sounds, well above what is usual in this song.
pub struct Beats {
    last: [f32; 64],
    usual: [f32; 3],
    since: [f32; 3],
    env: [f32; 3],
    voice: f32,
    voice_top: f32,
    top: f32,
    /// How loud the loud parts of this song are, in dB over the quietest sound there is. Everything is shown beside this.
    full: f32,
    /// Milliseconds of this song that were heard.
    age: f32,
    song: Option<std::sync::Arc<str>>,
    /// Another song was heard together with this one.
    mixed: bool,
    level: f32,
    /// Bass, middle, treble.
    thirds: [f32; 3],
    /// Milliseconds since drums were last looked for.
    wait: f32,
}

/// The brightness of the whole picture. It follows the parts of a song, not its chords, or the picture would shimmer.
#[derive(Default)]
pub struct Glow {
    level: f32,
    shown: f32,
}

impl Glow {
    /// `ms` later, with the level of now. In rest it goes down with the rest of the picture.
    pub fn step(&mut self, level: f32, ms: f32, rest: bool) -> f32 {
        let slow = if rest { 300.0 } else if level > self.level { 1000.0 } else { 2000.0 };
        self.level += (level - self.level) * (1.0 - (-ms / slow).exp());
        // In steps: otherwise every cell would change in every picture. Only clearly past the edge of one is the next one taken.
        let to = 0.4 + 0.6 * self.level.sqrt().min(1.0);
        if (to - self.shown).abs() > 0.08 {
            self.shown = (to * 10.0).round() / 10.0;
        }
        self.shown
    }
}

/// The loudest band of a song that isn't known yet, and its loud parts in dB.
const FIRST: (f32, f32) = (0.6, 34.0);

/// Bands of the kick drum, the snare and the hi-hats; shortest time between two hits; how fast a hit fades, in ms.
const DRUMS: [(std::ops::Range<usize>, f32, f32); 3] = [(1..13, 190.0, 170.0), (34..50, 170.0, 140.0), (54..64, 90.0, 80.0)];

impl Beats {
    pub fn new() -> Beats {
        Beats { last: [0.0; 64], usual: [0.03; 3], since: [1e4; 3], env: [0.0; 3], voice: 0.0, voice_top: 0.3, top: FIRST.0, full: FIRST.1, age: 0.0, song: None, mixed: false, level: 0.0, thirds: [0.0; 3], wait: 0.0 }
    }

    /// Which song this is, and whether another one is still heard: it loads, or one fades into the other. Another song has its own loud and quiet parts.
    /// While both are heard the new one would learn the loudness of the old one, so it waits.
    pub fn song(&mut self, id: &std::sync::Arc<str>, both: bool) {
        let other = self.song.as_ref() != Some(id);
        if both {
            self.mixed |= other;
        } else if other || self.mixed {
            self.song = Some(id.clone());
            self.mixed = false;
            (self.top, self.full, self.age, self.voice_top) = (FIRST.0, FIRST.1, 0.0, 0.3);
        }
    }

    /// `ms` after the last call, with the levels of now. Says which drums were hit just now: kick, snare, hi-hat.
    pub fn step(&mut self, band: &[f32; 64], ms: f32) -> (Parts, [bool; 3]) {
        let mut hit = [false; 3];
        let ms = ms.clamp(1.0, 200.0);
        self.measure(band, ms);
        self.wait += ms;
        for (e, d) in self.env.iter_mut().zip(DRUMS) {
            *e *= (-ms / d.2).exp();
        }
        // A key or the mouse can ask twice within one picture. Half a rise would not look like a hit.
        if self.wait >= 12.0 {
            hit = self.drums(band);
        }
        let now = band[24..46].iter().sum::<f32>() / 22.0;
        self.voice_top = (self.voice_top * (-ms / 20_000.0).exp()).max(now).max(0.2);
        let goal = ((now / self.voice_top - 0.35) / 0.65).clamp(0.0, 1.0);
        self.voice += (goal - self.voice) * (1.0 - (-ms / if goal > self.voice { 45.0 } else { 150.0 }).exp());
        // A hit in a quiet part is a small one.
        let (k, [low, mid, high]) = (self.gain(), self.thirds);
        (Parts { kick: self.env[0] * k, snare: self.env[1] * k, hat: self.env[2] * k, voice: self.voice * k, level: self.level, light: 0.0, low, mid, high }, hit)
    }

    fn gain(&self) -> f32 {
        0.25 + 0.75 * self.level
    }

    /// How loud it is now, beside the loud parts of the song.
    fn measure(&mut self, band: &[f32; 64], ms: f32) {
        let loud = 10.0 * (band.iter().map(|v| 10f32.powf(v * 5.6)).sum::<f32>() / 64.0).log10();
        let most = band.iter().fold(0.0, |m: f32, v| m.max(*v));
        if loud > 3.0 {
            self.age += ms;
            // Very slow, or a quiet part would soon look like a loud one. Only a song that has just begun is still looked for.
            let fall = (0.12 + 1.5 * (-self.age / 4000.0).exp()) * ms / 1000.0;
            self.full = if loud > self.full { self.full + (loud - self.full) * (1.0 - (-ms / 600.0).exp()) } else { (self.full - fall).max(16.0) };
            self.top = (self.top - fall / 56.0).max(most).max(0.45);
        }
        // Half as large for every 8 dB less.
        let goal = ((loud - self.full) / 8.0).exp2().min(1.0) * (loud / 8.0).clamp(0.0, 1.0);
        let near = |a: &mut f32, b: f32, up: f32, down: f32| *a += (b - *a) * (1.0 - (-ms / if b > *a { up } else { down }).exp());
        near(&mut self.level, goal, 30.0, 350.0);
        let mut b = *band;
        self.stretch(&mut b);
        for (t, r) in self.thirds.iter_mut().zip([1..16, 20..46, 46..64]) {
            let n = r.len() as f32;
            near(t, (b[r].iter().map(|v| v * v).sum::<f32>() / n).sqrt(), 20.0, 160.0);
        }
    }

    fn drums(&mut self, band: &[f32; 64]) -> [bool; 3] {
        let mut hit = [false; 3];
        let ms = std::mem::take(&mut self.wait);
        let rises = [0, 1, 2].map(|i: usize| {
            let bands = DRUMS[i].0.clone();
            let n = bands.len() as f32;
            bands.map(|b| (band[b] - self.last[b]).max(0.0)).sum::<f32>() / n
        });
        for (i, (_, gap, _)) in DRUMS.iter().enumerate() {
            let rise = rises[i];
            // A hi-hat reaches down into the snare's notes, but is much stronger in its own.
            let own = i != 1 || rise > rises[2] * 0.7;
            self.since[i] += ms;
            if own && rise > self.usual[i] * 1.7 + 0.025 && self.since[i] >= *gap {
                hit[i] = true;
                self.since[i] = 0.0;
                self.env[i] = (0.45 + rise * 3.0).min(1.0);
            }
            self.usual[i] += (rise - self.usual[i]) * (1.0 - (-ms / 900.0).exp());
        }
        self.last = *band;
        hit
    }

    /// Use the full height for quiet and loud songs alike, but not for the quiet parts of a song, and show more difference between loud and soft notes.
    pub fn stretch(&self, band: &mut [f32; 64]) {
        let k = self.gain();
        band.iter_mut().for_each(|v| *v = (*v / self.top * 0.97).clamp(0.0, 1.0).powf(1.35) * k);
    }
}

/// Points in the line the scope draws.
pub const WAVE: usize = 128;

/// The shape of the sound, from a moment where it crosses zero upwards so that it stands still.
pub fn wave(sound: &[f32; FFT], out: &mut [f32; WAVE]) {
    const PER: usize = 6;
    let room = FFT - WAVE * PER;
    let soft = |i: usize| sound[i..(i + 16).min(FFT)].iter().sum::<f32>();
    let from = (1..room).rev().find(|&i| soft(i - 1) < 0.0 && soft(i) >= 0.0).unwrap_or(room);
    let peak = sound.iter().fold(0.12f32, |m, v| m.max(v.abs()));
    for (i, o) in out.iter_mut().enumerate() {
        let v = sound[from + i * PER..from + (i + 1) * PER].iter().sum::<f32>() / PER as f32 / peak;
        *o += (v - *o) * 0.65;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 44100;

    fn tone(hz: f32, level: f32) -> Vec<f32> {
        (0..RATE).flat_map(|i| [(2.0 * PI * hz * i as f32 / RATE as f32).sin() * level; 2]).collect()
    }
    fn rms(b: &[f32]) -> f32 {
        let b = &b[b.len() / 2..];
        (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt()
    }
    fn change(eq: &Equalizer, volume: u16, hz: f32, level: f32) -> f32 {
        let mut d = Dsp::new(RATE);
        d.set_equalizer(eq);
        d.set_volume(volume);
        let a = tone(hz, level);
        let mut b = a.clone();
        d.process(&mut b, |_| {});
        20.0 * (rms(&b) / rms(&a)).log10()
    }

    #[test]
    fn flat_at_full_volume_changes_nothing() {
        let mut d = Dsp::new(RATE);
        let a = tone(440.0, 1.0);
        let mut b = a.clone();
        d.process(&mut b, |_| {});
        // A few milliseconds late, and otherwise bit for bit the same.
        let late = d.limiter.delay() * 2;
        assert_eq!(a[..a.len() - late], b[late..]);
    }

    #[test]
    fn one_band_changes_its_own_notes() {
        let mut eq = Equalizer { on: true, headroom: false, limiter: false, ..Default::default() };
        eq.gain[5] = 12.0;
        let (at, far) = (change(&eq, 100, 1000.0, 0.05), change(&eq, 100, 62.0, 0.05));
        assert!((11.0..13.0).contains(&at), "{at}");
        assert!(far.abs() < 1.0, "{far}");
        eq.gain[5] = -12.0;
        assert!((-13.0..-11.0).contains(&change(&eq, 100, 1000.0, 0.05)));
    }

    #[test]
    fn every_preset_is_stable_at_common_rates() {
        for rate in [44100, 48000, 96000] {
            for (_, gain) in PRESETS {
                let mut d = Dsp::new(rate);
                d.set_equalizer(&Equalizer { on: true, gain, bandwidth: BandWidth::Narrow, ..Default::default() });
                let mut b = tone(90.0, 0.9);
                d.process(&mut b, |_| {});
                assert!(b.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
            }
        }
    }

    #[test]
    fn volume_follows_vlc() {
        let eq = Equalizer::default();
        assert!((change(&eq, 200, 440.0, 0.05) - 18.06).abs() < 0.05);
        assert!((change(&eq, 125, 440.0, 0.2) - 5.81).abs() < 0.05);
        assert!((change(&eq, 50, 440.0, 0.2) + 18.06).abs() < 0.05);
        assert!(change(&eq, 0, 440.0, 0.2) < -80.0);
    }

    #[test]
    fn a_loud_song_gets_much_louder_at_200() {
        // Like music: its peaks reach full scale while most of it is far below.
        let mut seed = 9u32;
        let mut noise = || (0..12).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); seed as f32 / u32::MAX as f32 }).sum::<f32>() - 6.0;
        let a: Vec<f32> = (0..RATE * 2).map(|_| (noise() * 0.2).clamp(-1.0, 1.0)).collect();
        let (mut ours, mut d) = (a.clone(), Dsp::new(RATE));
        d.set_volume(200);
        d.process(&mut ours, |_| {});
        let vlc: Vec<f32> = a.iter().map(|x| (x * 8.0).clamp(-1.0, 1.0)).collect();
        let db = |b: &[f32]| 20.0 * (rms(b) / rms(&a)).log10();
        println!("louder by {:.1} dB, VLC by {:.1} dB", db(&ours), db(&vlc));
        assert!(db(&ours) > 6.0, "clearly louder, though VLC's way is louder still and breaks up");
        assert!(ours.iter().all(|x| x.abs() <= 1.0));
    }

    #[test]
    fn drums_are_told_apart_and_keep_the_beat() {
        // Two beats a second: kick, snare, kick, snare; hi-hats between them; a steady voice.
        let (mut seed, mut before) = (5u32, [0.0f32; 2]);
        let sound: Vec<f32> = (0..RATE * 8).map(|i| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let (s, noise) = (i as f32 / RATE as f32, seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
            // A hi-hat has no low notes: taking differences removes them.
            let hiss = (noise - 2.0 * before[0] + before[1]) * 0.3;
            before = [noise, before[0]];
            let hit = |every: f32, late: f32, fade: f32| { let p = (s - late).rem_euclid(every); if s < late { 0.0 } else { (-p / fade).exp() } };
            let w = |hz: f32| (2.0 * PI * hz * s).sin();
            w(60.0) * hit(1.0, 0.0, 0.09) * 0.7 + (w(1400.0) + w(2100.0) + w(3000.0)) * hit(1.0, 0.5, 0.06) * 0.15 + hiss * hit(0.5, 0.25, 0.03) * 0.3 + w(500.0) * 0.05
        }).collect();
        let (mut l, mut b, mut band) = (Levels::new(RATE), Beats::new(), [0.0; 64]);
        let mut hits = [Vec::new(), Vec::new(), Vec::new()];
        let step = RATE as usize / 30;
        for k in (FFT..sound.len()).step_by(step) {
            l.bands(&sound[k - FFT..k], &mut band);
            for (i, h) in b.step(&band, 33.3).1.into_iter().enumerate() {
                if h { hits[i].push(k as f32 / RATE as f32) }
            }
        }
        println!("{hits:.2?}");
        let near = |h: &[f32], at: f32| h.iter().any(|t| (0.0..0.12).contains(&(t - at)));
        for s in 2..7 {
            assert!(near(&hits[0], s as f32), "kick at {s}");
            assert!(near(&hits[1], s as f32 + 0.5), "snare at {s}.5");
            assert!(near(&hits[2], s as f32 + 0.25) && near(&hits[2], s as f32 + 0.75), "hi-hat around {s}");
        }
        assert!(hits[0].len() <= 9 && hits[1].len() <= 9 && hits[2].len() <= 26, "nothing where there is nothing: {hits:?}");
    }

    /// How much of a steady note has turned into other notes, in percent.
    fn dirt(b: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0f64, 0f64);
        let l: Vec<f64> = b.iter().step_by(2).map(|x| *x as f64).collect();
        for (i, x) in l.iter().enumerate() {
            let (s, c) = (2.0 * std::f64::consts::PI * hz as f64 * i as f64 / RATE as f64).sin_cos();
            (re, im) = (re + x * c, im + x * s);
        }
        let n = l.len() as f64;
        let note = 2.0 * (re * re + im * im) / (n * n);
        let all = l.iter().map(|x| x * x).sum::<f64>() / n;
        (100.0 * ((all - note).max(0.0) / all).sqrt()) as f32
    }

    fn bass_boost() -> Equalizer {
        let (name, gain) = PRESETS.iter().find(|p| p.0 == "Bass boost").unwrap();
        Equalizer { on: true, preset: (*name).into(), gain: *gain, ..Default::default() }
    }

    #[test]
    fn boosted_bass_stays_clean() {
        for hz in [40.0, 60.0, 110.0] {
            for volume in [70, 85, 100] {
                let mut d = Dsp::new(RATE);
                d.set_equalizer(&bass_boost());
                d.start_at(volume);
                let mut b = tone(hz, 0.9);
                d.process(&mut b, |_| {});
                let v = dirt(&b[RATE as usize / 2 * 2..][..RATE as usize / 2 * 2], hz);
                println!("{hz} Hz at {volume}%: {v:.2}% dirt");
                assert!(v < 1.0, "{hz} Hz at {volume}%: {v}%");
            }
        }
    }

    /// Real songs with the settings of a listener who heard it break up: cargo test -- --ignored --nocapture live_songs
    #[test]
    #[ignore]
    fn live_songs() {
        use crate::spatial::Surround;
        for f in std::fs::read_dir(std::env::var("SONGS").unwrap()).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "m4a")) {
            let mut s = crate::stream::Song::open_file(&f.path()).unwrap();
            let mut all = Vec::new();
            while all.len() < RATE as usize * 2 * 60 && s.next().unwrap() {
                all.extend_from_slice(&s.out);
            }
            for (what, eq, around) in [("plain", false, false), ("bass", true, false), ("16D", false, true), ("both", true, true)] {
                for volume in [85, 100, 150, 200] {
                    let mut d = Dsp::new(RATE);
                    if eq { d.set_equalizer(&bass_boost()) }
                    if around { d.set_surround(&Surround { kind: Kind::SixteenD, amount: 100, echo: 55, ..Default::default() }) }
                    d.start_at(volume);
                    let (mut out, mut flat, mut longest) = (all.clone(), 0, 0f64);
                    for b in out.chunks_mut(882) {
                        let t = std::time::Instant::now();
                        d.process(b, |_| {});
                        longest = longest.max(t.elapsed().as_secs_f64() * 1000.0);
                    }
                    // Two or more samples in a row at the same height near the top: a wave with its head cut off.
                    for c in 0..2 {
                        let v: Vec<f32> = out.iter().skip(c).step_by(2).copied().collect();
                        flat += v.windows(3).filter(|w| w[0].abs() > 0.9 && (w[0] - w[1]).abs() < 2e-4 && (w[1] - w[2]).abs() < 2e-4).count();
                    }
                    // What is left when each 5 ms is compared with the plain sound at its best fitting level (only without equalizer and surround).
                    let late = d.limiter.delay() * 2;
                    let (mut bad, mut sum) = (0f64, 0f64);
                    if !eq && !around {
                        for (x, y) in all.chunks_exact(442).zip(out[late..].chunks_exact(442)) {
                            let (xy, xx): (f64, f64) = x.iter().zip(y).fold((0.0, 0.0), |s, (x, y)| (s.0 + (x * y) as f64, s.1 + (x * x) as f64));
                            let k = xy / xx.max(1e-9);
                            bad += x.iter().zip(y).map(|(x, y)| (*y as f64 - k * *x as f64).powi(2)).sum::<f64>();
                            sum += y.iter().map(|y| (*y as f64).powi(2)).sum::<f64>();
                        }
                    }
                    println!("{what:5} {volume}%: {flat:6} cut tops, {:5.2}% dirt, louder by {:5.1} dB, slowest block {longest:.2} ms", 100.0 * (bad / sum.max(1e-9)).sqrt(), 20.0 * (rms(&out) / rms(&all)).log10());
                }
            }
        }
    }

    #[test]
    fn limiter_keeps_peaks_in_range() {
        let mut d = Dsp::new(RATE);
        d.set_equalizer(&Equalizer { on: true, preamp: 6.0, ..Default::default() });
        let mut b = tone(200.0, 1.0);
        d.process(&mut b, |_| {});
        let peak = b.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak <= 1.0 && peak > 0.9, "{peak}");
        let flat = b.iter().skip(2000).filter(|x| x.abs() > 0.9999).count();
        assert_eq!(flat, 0, "peaks are turned down, not cut off");
    }

    #[test]
    fn balance_and_mono() {
        let run = |eq: Equalizer| {
            let mut d = Dsp::new(RATE);
            d.set_equalizer(&eq);
            let mut b: Vec<f32> = (0..2000).flat_map(|i| [(i as f32 * 0.1).sin() * 0.5, 0.0]).collect();
            d.process(&mut b, |_| {});
            b
        };
        let right = run(Equalizer { on: true, balance: 100, ..Default::default() });
        assert!(right.chunks(2).all(|f| f[0] == 0.0));
        let mono = run(Equalizer { on: true, width: 0, ..Default::default() });
        assert!(mono.chunks(2).all(|f| f[0] == f[1]));
    }

    /// A kick and a chord, so many dB down.
    fn beat_at(t: f32, db: f32) -> f32 {
        let k = t % 0.5;
        10f32.powf(db / 20.0) * (0.5 * (2.0 * PI * 55.0 * k).sin() * (-k * 9.0).exp() + 0.1 * (2.0 * PI * 440.0 * t).sin() + 0.06 * (2.0 * PI * 1500.0 * t).sin())
    }

    /// Hears `secs` of it in steps of `ms`. The mean level of the last two seconds, and all kicks.
    fn hear(b: &mut Beats, from: f32, secs: f32, ms: &[f32], db: f32) -> (f32, usize) {
        let (mut l, mut band, mut t, mut sum, mut n, mut kicks) = (Levels::new(RATE), [0.0; 64], from, 0.0, 0.0, 0);
        for ms in ms.iter().cycle() {
            t += ms / 1000.0;
            if t > from + secs {
                break;
            }
            let s: Vec<f32> = (0..FFT).map(|i| beat_at(t + i as f32 / RATE as f32, db)).collect();
            l.bands(&s, &mut band);
            let (p, hit) = b.step(&band, *ms);
            kicks += hit[0] as usize;
            if t > from + secs - 2.0 {
                (sum, n) = (sum + p.level, n + 1.0);
            }
        }
        (sum / n, kicks)
    }

    #[test]
    fn the_level_is_beside_the_loud_parts_of_the_same_song() {
        let mut b = Beats::new();
        b.song(&"one".into(), false);
        let loud = hear(&mut b, 0.0, 8.0, &[33.3], 0.0).0;
        let quiet = hear(&mut b, 8.0, 30.0, &[33.3], -15.0).0;
        let again = hear(&mut b, 38.0, 4.0, &[33.3], 0.0).0;
        assert!(loud > 0.6 && quiet < loud * 0.6 && quiet > 0.05 && again > 0.6, "{loud} {quiet} {again}");
        // A song that is quiet from start to end is not a quiet part.
        b.song(&"two".into(), false);
        let soft = hear(&mut b, 0.0, 12.0, &[33.3], -15.0).0;
        assert!(soft > 0.5, "{soft}");
    }

    #[test]
    fn a_soft_song_after_a_fade_is_not_a_quiet_part() {
        let ids: [std::sync::Arc<str>; 3] = ["one".into(), "two".into(), "three".into()];
        // The last one: chosen again during the fade, stopped by a jump, and back to the first song.
        for (then, to) in [(1, 6.0), (2, 6.0), (1, 0.5), (0, 6.0)] {
            let mut b = Beats::new();
            b.song(&ids[0], false);
            hear(&mut b, 0.0, 10.0, &[33.3], 0.0);
            // The new song is the one that plays from the first moment of the fade.
            b.song(&ids[1], true);
            hear(&mut b, 10.0, to, &[33.3], 0.0);
            b.song(&ids[then], true);
            hear(&mut b, 16.0, 1.0, &[33.3], -8.0);
            b.song(&ids[then], false);
            let soft = hear(&mut b, 17.0, 8.0, &[33.3], -18.0).0;
            assert!(soft > 0.5, "song {then} after {to} s: {soft}");
            // And it is not forgotten again and again.
            let full = b.full;
            b.song(&ids[then], false);
            assert_eq!(full, b.full);
        }
        // A song that fades into itself is still the same song.
        let mut b = Beats::new();
        b.song(&ids[0], false);
        hear(&mut b, 0.0, 10.0, &[33.3], 0.0);
        b.song(&ids[0], true);
        b.song(&ids[0], false);
        assert!(hear(&mut b, 10.0, 6.0, &[33.3], -18.0).0 < 0.4);
    }

    #[test]
    fn pictures_in_between_hide_no_beat() {
        let count = |ms: &[f32]| hear(&mut Beats::new(), 0.0, 8.0, ms, 0.0).1;
        // The mouse can ask for a picture every few milliseconds.
        let (even, busy) = (count(&[33.3]), count(&[4.0, 13.0, 2.0, 7.0, 7.3]));
        assert!((15..=17).contains(&even) && (15..=17).contains(&busy), "{even} {busy}");
    }

    #[test]
    fn levels_show_where_a_note_is() {
        let mut l = Levels::new(RATE);
        let mut out = [0.0; 64];
        let peak_at = |l: &mut Levels, out: &mut [f32; 64], hz: f32| {
            let s: Vec<f32> = tone(hz, 0.5).iter().step_by(2).take(FFT).copied().collect();
            l.bands(&s, out);
            (0..64).max_by(|&a, &b| out[a].total_cmp(&out[b])).unwrap()
        };
        let (a, b, c) = (peak_at(&mut l, &mut out, 100.0), peak_at(&mut l, &mut out, 1000.0), peak_at(&mut l, &mut out, 8000.0));
        assert!(a < b && b < c, "{a} {b} {c}");
        l.bands(&[0.0; FFT], &mut out);
        assert!(out.iter().all(|&v| v < 0.01));
    }
}
