//! What happens to the sound between the decoder and the speakers:
//! preamp, equalizer, width and balance, volume, limiter. Also the levels the visualizers draw.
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
struct Filter {
    c: [f32; 5],
    s: [[f32; 2]; 2],
}

impl Filter {
    /// A bell-shaped boost or cut (from the well-known Audio EQ Cookbook).
    fn bell(hz: f32, rate: f32, db: f32, q: f32) -> [f32; 5] {
        let a = 10f32.powf(db / 40.0);
        let w = 2.0 * PI * (hz / rate).min(0.49);
        let (sin, cos) = w.sin_cos();
        let al = sin / (2.0 * q);
        let a0 = 1.0 + al / a;
        [(1.0 + al * a) / a0, -2.0 * cos / a0, (1.0 - al * a) / a0, -2.0 * cos / a0, (1.0 - al / a) / a0]
    }
    fn run(&mut self, ch: usize, x: f32) -> f32 {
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
    /// Gain the limiter is holding, 1 when idle.
    hold: f32,
    spatial: Spatial,
    /// Surround is on, so peaks can rise above the input's.
    around: bool,
}

impl Dsp {
    pub fn new(rate: u32) -> Dsp {
        Dsp { rate: rate as f32, filters: [Filter::default(); 10], used: [false; 10], pre: 1.0, eq: Equalizer::default(), volume: 1.0, goal: 1.0, hold: 1.0, spatial: Spatial::new(rate), around: false }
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

    /// Seconds the surround movement has run.
    pub fn clock(&self) -> f32 {
        self.spatial.clock()
    }

    /// 100 is the sound as recorded. The same curve as VLC: the number is cubed, so 200 is 8 times the signal (+18 dB).
    pub fn set_volume(&mut self, percent: u16) {
        self.goal = (percent.min(MAX_VOLUME) as f32 / 100.0).powi(3);
    }

    /// Interleaved left and right samples. `heard` sees the sound after the equalizer and before the volume.
    pub fn process(&mut self, buf: &mut [f32], mut heard: impl FnMut(f32)) {
        let on = self.eq.on;
        let side = self.eq.width.min(200) as f32 / 100.0;
        let bal = self.eq.balance.clamp(-100, 100) as f32 / 100.0;
        let (gl, gr) = (1.0 - bal.max(0.0), 1.0 + bal.min(0.0));
        let glide = 1.0 - (-1.0 / (0.015 * self.rate)).exp();
        let release = 1.0 - (-1.0 / (0.15 * self.rate)).exp();
        for f in buf.chunks_exact_mut(2) {
            let (mut l, mut r) = (f[0], f[1]);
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
            self.volume += (self.goal - self.volume) * glide;
            if (self.goal - self.volume).abs() < 1e-4 {
                self.volume = self.goal;
            }
            l *= self.volume;
            r *= self.volume;
            if self.eq.limiter && self.volume > 1.0 {
                // Turning peaks down would undo the boost, so they are bent instead: nearly as loud as VLC, which cuts them off flat.
                (l, r) = (bend(l), bend(r));
                self.hold = 1.0;
            } else if self.eq.limiter && (on || self.around) {
                // Peaks over full scale are turned down at once and let go slowly. Sound that is not boosted passes unchanged.
                let peak = l.abs().max(r.abs());
                self.hold = if peak * self.hold > 0.98 { 0.98 / peak } else { self.hold + (1.0 - self.hold) * release };
                l *= self.hold;
                r *= self.hold;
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
}

/// Bands of the kick drum, the snare and the hi-hats; shortest time between two hits; how fast a hit fades, in ms.
const DRUMS: [(std::ops::Range<usize>, f32, f32); 3] = [(1..13, 190.0, 170.0), (34..50, 170.0, 140.0), (54..64, 90.0, 80.0)];

impl Beats {
    pub fn new() -> Beats {
        Beats { last: [0.0; 64], usual: [0.03; 3], since: [1e4; 3], env: [0.0; 3], voice: 0.0, voice_top: 0.3, top: 0.6 }
    }

    /// `ms` after the last call, with the levels of now. Says which drums were hit just now: kick, snare, hi-hat.
    pub fn step(&mut self, band: &[f32; 64], ms: f32) -> (Parts, [bool; 3]) {
        let mut hit = [false; 3];
        let ms = ms.clamp(1.0, 200.0);
        let rises = [0, 1, 2].map(|i: usize| {
            let bands = DRUMS[i].0.clone();
            let n = bands.len() as f32;
            bands.map(|b| (band[b] - self.last[b]).max(0.0)).sum::<f32>() / n
        });
        for (i, (_, gap, fade)) in DRUMS.iter().enumerate() {
            let rise = rises[i];
            // A hi-hat reaches down into the snare's notes, but is much stronger in its own.
            let own = i != 1 || rise > rises[2] * 0.7;
            self.since[i] += ms;
            self.env[i] *= (-ms / fade).exp();
            if own && rise > self.usual[i] * 1.7 + 0.025 && self.since[i] >= *gap {
                hit[i] = true;
                self.since[i] = 0.0;
                self.env[i] = (0.45 + rise * 3.0).min(1.0);
            }
            self.usual[i] += (rise - self.usual[i]) * (1.0 - (-ms / 900.0).exp());
        }
        let now = band[24..46].iter().sum::<f32>() / 22.0;
        self.voice_top = (self.voice_top * (-ms / 20_000.0).exp()).max(now).max(0.2);
        let goal = ((now / self.voice_top - 0.35) / 0.65).clamp(0.0, 1.0);
        self.voice += (goal - self.voice) * (1.0 - (-ms / if goal > self.voice { 45.0 } else { 150.0 }).exp());
        self.top = (self.top * (-ms / 15_000.0).exp()).max(band.iter().fold(0.0, |m: f32, v| m.max(*v))).max(0.45);
        self.last = *band;
        (Parts { kick: self.env[0], snare: self.env[1], hat: self.env[2], voice: self.voice }, hit)
    }

    /// Use the full height for quiet and loud songs alike, and show more difference between loud and soft notes.
    pub fn stretch(&self, band: &mut [f32; 64]) {
        band.iter_mut().for_each(|v| *v = (*v / self.top * 0.97).clamp(0.0, 1.0).powf(1.35));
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
        assert_eq!(a, b);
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
        assert!(db(&ours) > 9.0 && db(&vlc) - db(&ours) < 1.5);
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
