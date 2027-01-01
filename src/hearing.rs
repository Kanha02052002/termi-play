//! The hearing profile: quiet tones that each ear answers, and a gentle equalizer for each ear made from the answers.
//! Nothing here can say how good somebody's hearing is: how loud the headphones are isn't known. It only compares pitches with each other.
use crate::dsp::Filter;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

/// The pitches that are asked for.
pub const PITCH: [f32; 8] = [250.0, 500.0, 1000.0, 2000.0, 3000.0, 4000.0, 6000.0, 8000.0];
/// The order they come in: the middle first, which everybody knows from a telephone.
const ORDER: [usize; 8] = [2, 3, 4, 5, 6, 7, 1, 0];
/// How much louder each has to be than the quietest possible sound to be just heard with closed headphones (ISO 389-8), in dB.
const JUST: [f32; 8] = [18.0, 11.0, 5.5, 4.5, 2.5, 9.5, 17.0, 17.5];
/// No tone is ever louder, whatever is set: 30 dB under full scale.
pub const TOP: f32 = 0.031_622_775;
const TOP_DB: f32 = -30.0;
/// Where tones begin, before `JUST`. Far too quiet to hear.
const FLOOR_DB: f32 = -96.0;
/// How fast they rise, in dB a second.
const RISE: f32 = 15.0;
/// How long a tone stays at its loudest before it is given up, in seconds.
const STAY: f32 = 0.5;
/// Nobody can answer sooner than this after a tone begins; it is still silent then. In seconds.
const SOONEST: f32 = 0.2;
/// More presses without a tone than this, and the answers mean nothing.
const EARLY: u8 = 4;
/// Milliseconds after a press in which another one is the same one, as with a double click.
const AGAIN: f64 = 300.0;
/// The device hasn't begun a tone after so many milliseconds: it is gone.
const DEAD: f64 = 3000.0;

pub const MOST: f32 = 9.0;
/// The pitches of the profile, as their places in `PITCH`.
const KEPT: [usize; 6] = [0, 1, 2, 3, 5, 7];
pub const NAMES: [&str; 6] = ["250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz"];
const BELLS: [f32; 8] = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

fn db(v: f32) -> f32 {
    20.0 * v.log10()
}
fn times(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

// ---- what is kept ----

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hearing {
    pub on: bool,
    pub made: Option<Profile>,
}

/// Only what is added is kept, not the answers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Left and right, in dB.
    pub gain: [[f32; 6]; 2],
    /// One ear heard clearly less than the other.
    pub differ: bool,
    /// This ear heard next to nothing, so nothing is added for it.
    pub silent: [bool; 2],
}

impl Profile {
    pub fn flat(&self) -> bool {
        self.gain.iter().flatten().all(|g| *g < 0.5)
    }
}

impl Hearing {
    /// The filters for both ears; None when nothing is to be changed.
    pub fn curves(&self, rate: u32) -> Option<Curves> {
        self.made.as_ref().filter(|p| self.on && !p.flat()).map(|p| Curves::new(&p.gain, rate as f32))
    }
}

pub type Heard = [[Option<f32>; 8]; 2];

/// The middle one of three.
fn mid(a: f32, b: f32, c: f32) -> f32 {
    a.max(b).min(a.min(b).max(c))
}

/// From the level at which each tone was heard, in dB under full scale. None is a tone that wasn't heard.
pub fn profile(heard: &Heard) -> Result<Profile, &'static str> {
    let silent = [0, 1].map(|e: usize| heard[e].iter().flatten().count() < 3);
    if silent == [true; 2] {
        return Err("Hardly any tone was heard. Look whether the headphones are on and Windows isn't muted, turn the volume up a little and try again.");
    }
    let level = [0, 1].map(|e: usize| {
        let v: [f32; 8] = std::array::from_fn(|i| heard[e][i].unwrap_or(TOP_DB) - JUST[i]);
        // One odd answer between two that agree was most likely a slip.
        let mut s = v;
        (1..7).for_each(|i| s[i] = mid(v[i - 1], v[i], v[i + 1]));
        s[0] = mid(v[0], s[1], 3.0 * s[1] - 2.0 * s[2]);
        s[7] = mid(v[7], s[6], 3.0 * s[6] - 2.0 * s[5]);
        s
    });
    // What these ears hear well is the measure for the rest.
    let mut all: Vec<f32> = (0..2).filter(|e| !silent[*e]).flat_map(|e| level[e]).collect();
    all.sort_by(f32::total_cmp);
    let good = all[all.len() / 4];
    let gain = [0, 1].map(|e: usize| {
        if silent[e] {
            return [0.0; 6];
        }
        // Half of what is missing. A few dB are only how exact the answers are.
        let g: [f32; 8] = std::array::from_fn(|i| ((level[e][i] - good - 5.0) * 0.5).clamp(0.0, MOST));
        KEPT.map(|i| (g[i.saturating_sub(1)] * 0.25 + g[i] * 0.5 + g[(i + 1).min(7)] * 0.25).round())
    });
    let apart = |a: usize, b: usize| (0..6).any(|i| (i..i + 3).all(|k| level[a][k] - level[b][k] >= 20.0));
    Ok(Profile { gain, differ: silent != [false; 2] || apart(0, 1) || apart(1, 0), silent })
}

// ---- the sound of the profile ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curves {
    c: [[[f32; 5]; 8]; 2],
    /// Everything is lowered by the highest lift, so no pitch gets louder than it was.
    pre: f32,
}

/// What these filters do to one pitch, in dB.
fn response(c: &[[f32; 5]; 8], hz: f32, rate: f32) -> f32 {
    let (s, k) = (TAU * hz / rate).sin_cos();
    let (s2, k2) = (2.0 * s * k, 2.0 * k * k - 1.0);
    c.iter().map(|[b0, b1, b2, a1, a2]| {
        let over = (b0 + b1 * k + b2 * k2).hypot(b1 * s + b2 * s2);
        let under = (1.0 + a1 * k + a2 * k2).hypot(a1 * s + a2 * s2);
        db(over / under)
    }).sum()
}

fn highest(c: &[[f32; 5]; 8], rate: f32) -> f32 {
    (0..160).map(|i| response(c, 30.0 * 2f32.powf(i as f32 / 17.0), rate)).fold(0.0, f32::max)
}

impl Curves {
    fn new(gain: &[[f32; 6]; 2], rate: f32) -> Curves {
        let bells = |g: &[f32; 8]| -> [[f32; 5]; 8] { std::array::from_fn(|i| Filter::bell(BELLS[i], rate, g[i], 1.41)) };
        let c = [0, 1].map(|e: usize| {
            let g = gain[e].map(|g| g.clamp(0.0, MOST));
            // Towards the lowest and the highest notes, which weren't asked for, it fades out.
            let want: [f32; 8] = std::array::from_fn(|i| match i { 0 => g[0] * 0.5, 7 => g[5] * 0.5, _ => g[i - 1] });
            // Bells beside each other add up, so each is turned until their sum is right.
            let mut g = want;
            for _ in 0..12 {
                let c = bells(&g);
                (0..8).for_each(|i| g[i] = (g[i] + (want[i] - response(&c, BELLS[i], rate)) * 0.7).clamp(0.0, MOST));
            }
            // Nor may the sum rise above the most there is between two of them.
            for _ in 0..8 {
                let most = highest(&bells(&g), rate);
                if most <= MOST {
                    break;
                }
                g = g.map(|g| g * MOST / (most + 0.05));
            }
            bells(&g)
        });
        Curves { c, pre: times(-highest(&c[0], rate).max(highest(&c[1], rate)) - 0.1) }
    }

    /// How much quieter the rest becomes, in dB.
    pub fn lower(&self) -> f32 {
        -db(self.pre)
    }
}

/// The filters at work. They fade in and out, so switching makes no click and comparing is easy.
pub struct Ears {
    now: Option<Curves>,
    next: Option<Option<Curves>>,
    f: [[Filter; 8]; 2],
    mix: f32,
    step: f32,
}

impl Ears {
    pub fn new(rate: f32) -> Ears {
        Ears { now: None, next: None, f: Default::default(), mix: 0.0, step: 1.0 / (0.05 * rate) }
    }

    /// Begin with these, without gliding there from the plain sound, which is louder.
    pub fn start(&mut self, c: Option<Curves>) {
        self.take(c);
        self.mix = c.is_some() as u8 as f32;
    }

    pub fn set(&mut self, c: Option<Curves>) {
        self.next = Some(c).filter(|c| *c != self.now);
    }

    fn take(&mut self, c: Option<Curves>) {
        self.now = c;
        self.next = None;
        if let Some(c) = c {
            self.f = c.c.map(|e| e.map(Filter::of));
        }
    }

    pub fn on(&self) -> bool {
        self.now.is_some()
    }

    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.mix == 0.0 {
            if let Some(c) = self.next {
                self.take(c);
            }
        }
        let Some(c) = &self.now else { return (l, r) };
        self.mix = if self.next.is_none() { (self.mix + self.step).min(1.0) } else { (self.mix - self.step).max(0.0) };
        let one = |f: &mut [Filter; 8], x: f32| x + (f.iter_mut().fold(x * c.pre, |x, f| f.run(0, x)) - x) * self.mix;
        (one(&mut self.f[0], l), one(&mut self.f[1], r))
    }
}

// ---- the tones ----

/// Between the screen and the sound device: which tone is wanted, and how far the device is with it.
#[derive(Default)]
pub struct Desk {
    /// A test runs: no music.
    on: AtomicBool,
    /// Number, ear and pitch of the wanted tone; 0 for silence.
    want: AtomicU32,
    count: AtomicU32,
    /// The tone that was begun last, and how many frames of it were played.
    at: AtomicU64,
    lost: AtomicBool,
}

impl Desk {
    pub fn begin(&self) {
        self.want.store(0, Relaxed);
        self.lost.store(false, Relaxed);
        self.on.store(true, Relaxed);
    }
    pub fn end(&self) {
        self.want.store(0, Relaxed);
        self.on.store(false, Relaxed);
    }
    pub fn on(&self) -> bool {
        self.on.load(Relaxed)
    }
    /// The sound device is another one now, or gone. A running test ends at once.
    pub fn lose(&self) {
        if self.on() {
            self.end();
            self.lost.store(true, Relaxed);
        }
    }
    pub fn lost(&self) -> bool {
        self.lost.load(Relaxed)
    }
    fn play(&self, ear: usize, pitch: usize) -> u32 {
        let n = (self.count.fetch_add(1, Relaxed) + 1) << 8 | (ear << 4 | pitch) as u32;
        self.want.store(n, Relaxed);
        n
    }
    fn hush(&self) {
        self.want.store(0, Relaxed);
    }
    /// Seconds of this tone that were played; None before it began.
    fn played(&self, tone: u32) -> Option<f32> {
        let v = self.at.load(Relaxed);
        ((v >> 32) as u32 == tone).then(|| v as u32 as f32 / crate::audio::RATE as f32)
    }
}

/// How loud a tone is after so many seconds, in dB under full scale.
fn level(pitch: usize, secs: f32) -> f32 {
    (FLOOR_DB + JUST[pitch] + RISE * secs).min(TOP_DB)
}
/// How long a tone that nobody hears lasts.
fn length(pitch: usize) -> f32 {
    (TOP_DB - FLOOR_DB - JUST[pitch]) / RISE + STAY
}

/// The device's side. It comes after the equalizer, the surround and the volume, so none of them can make a tone louder.
/// It ends every tone by itself, should the screen stand still.
pub struct Tone {
    /// The tone that sounds, and the one begun last, which is never begun again.
    now: u32,
    last: u32,
    frames: u32,
    turn: f32,
    /// Fades the tone in and out.
    edge: f32,
    /// How loud everything else is: silent during a test.
    rest: f32,
}

impl Tone {
    /// A tone that was wanted on another device doesn't go on here.
    pub fn new(desk: &Desk) -> Tone {
        Tone { now: 0, last: desk.want.load(Relaxed), frames: 0, turn: 0.0, edge: 0.0, rest: 1.0 }
    }

    pub fn mix(&mut self, desk: &Desk, out: &mut [f32]) {
        let (on, want) = (desk.on(), desk.want.load(Relaxed));
        if !on && self.now == 0 && self.rest == 1.0 {
            return;
        }
        let rate = crate::audio::RATE as f32;
        for f in out.chunks_exact_mut(2) {
            let (ear, pitch) = ((self.now >> 4 & 1) as usize, (self.now & 7) as usize);
            let secs = self.frames as f32 / rate;
            let go = on && self.now != 0 && want == self.now && secs < length(pitch);
            self.edge = if go { (self.edge + 1.0 / (0.05 * rate)).min(1.0) } else { (self.edge - 1.0 / (0.01 * rate)).max(0.0) };
            if !go && self.edge == 0.0 {
                self.now = 0;
                if on && want != 0 && want != self.last && self.rest == 0.0 {
                    (self.now, self.last, self.frames, self.turn) = (want, want, 0, 0.0);
                }
            }
            if on {
                self.rest = (self.rest - 1.0 / (0.015 * rate)).max(0.0);
            } else if self.now == 0 {
                self.rest = (self.rest + 1.0 / (0.015 * rate)).min(1.0);
            }
            f.iter_mut().for_each(|x| *x *= self.rest);
            if self.now != 0 && self.edge > 0.0 {
                f[ear] += (times(level(pitch, secs)) * self.edge * (self.turn * TAU).sin()).clamp(-TOP, TOP);
                self.turn = (self.turn + PITCH[pitch] / rate).fract();
                self.frames += 1;
            }
        }
        desk.at.store((self.last as u64) << 32 | self.frames as u64, Relaxed);
    }
}

// ---- the questions ----

#[derive(Debug, PartialEq)]
pub enum Step {
    Go,
    Over(Result<Profile, &'static str>),
    /// The device doesn't answer.
    Lost,
}

enum Phase {
    /// Milliseconds until the next tone. They differ, so that nobody can guess.
    Silence(f64),
    /// The tone, and how many milliseconds ago it was asked for.
    Tone(u32, f64),
}

pub struct Test {
    ear: usize,
    /// Place in `ORDER`.
    i: usize,
    phase: Phase,
    heard: Heard,
    early: u8,
    /// Milliseconds since the last press.
    pressed: f64,
    seed: u64,
}

impl Test {
    pub fn new(seed: u64) -> Test {
        Test { ear: 0, i: 0, phase: Phase::Silence(2500.0), heard: Default::default(), early: 0, pressed: AGAIN, seed }
    }

    /// Ear, and which of its tones this is, from 1.
    pub fn place(&self) -> (usize, usize) {
        (self.ear, self.i + 1)
    }

    fn silence(&mut self) -> Phase {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        Phase::Silence(800.0 + (self.seed >> 33) as f64 % 1400.0)
    }

    /// Time passes.
    pub fn tick(&mut self, ms: f64, desk: &Desk) -> Step {
        self.pressed += ms;
        match &mut self.phase {
            Phase::Silence(left) => {
                *left -= ms;
                if *left <= 0.0 {
                    self.phase = Phase::Tone(desk.play(self.ear, ORDER[self.i]), 0.0);
                }
            }
            Phase::Tone(tone, since) => {
                *since += ms;
                match desk.played(*tone) {
                    Some(s) if s >= length(ORDER[self.i]) => return self.answer(None, desk),
                    // A device that stops in the middle of a tone is gone too.
                    Some(_) if *since > 2.0 * DEAD + 1000.0 => return Step::Lost,
                    None if *since > DEAD => return Step::Lost,
                    _ => {}
                }
            }
        }
        Step::Go
    }

    /// "I hear it."
    pub fn press(&mut self, desk: &Desk) -> Step {
        if std::mem::take(&mut self.pressed) < AGAIN {
            return Step::Go;
        }
        if let Phase::Tone(tone, _) = self.phase {
            if let Some(s) = desk.played(tone).filter(|s| *s >= SOONEST) {
                return self.answer(Some(level(ORDER[self.i], s)), desk);
            }
        }
        desk.hush();
        self.early += 1;
        if self.early > EARLY {
            return Step::Over(Err("There were many presses while no tone was playing, so the answers can't be used. Press only when you hear one."));
        }
        self.phase = self.silence();
        Step::Go
    }

    fn answer(&mut self, at: Option<f32>, desk: &Desk) -> Step {
        desk.hush();
        self.heard[self.ear][ORDER[self.i]] = at;
        self.i += 1;
        // An ear that hears nothing of the middle isn't kept waiting.
        let nothing = self.i >= 4 && self.heard[self.ear].iter().all(Option::is_none);
        self.phase = self.silence();
        if self.i == ORDER.len() || nothing {
            (self.ear, self.i) = (self.ear + 1, 0);
            if self.ear == 2 {
                (self.ear, self.i) = (1, ORDER.len() - 1);
                return Step::Over(profile(&self.heard));
            }
            self.phase = Phase::Silence(2500.0);
        }
        Step::Go
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Output, RATE};
    use crate::dsp::{Dsp, Equalizer};
    use crate::spatial::{Kind, Surround};
    use crate::store::Settings;

    const PIECE: usize = 441;

    /// The device of a test: what would be heard goes into a list.
    struct Device {
        out: Output,
        dsp: Dsp,
        tone: Tone,
        all: Vec<f32>,
    }

    impl Device {
        fn new() -> Device {
            let out = Output::new();
            let tone = Tone::new(&out.desk());
            Device { out, dsp: Dsp::new(RATE), tone, all: Vec::new() }
        }
        /// Ten milliseconds more.
        fn step(&mut self) {
            let mut b = [0.0; PIECE * 2];
            self.out.pull(&mut self.dsp, &mut self.tone, &mut b);
            self.all.extend(b);
        }
        fn run(&mut self, secs: f32) {
            (0..(secs * 100.0) as usize).for_each(|_| self.step());
        }
        fn peak(&self, from: usize) -> [f32; 2] {
            [0, 1].map(|c| self.all[from..].iter().skip(c).step_by(2).fold(0.0, |m: f32, x| m.max(x.abs())))
        }
    }

    /// Everything that makes music louder, all at once.
    fn loudest(d: &mut Device) {
        let eq = Equalizer { on: true, gain: [12.0; 10], preamp: 12.0, headroom: false, limiter: false, width: 200, ..Default::default() };
        d.dsp.set_equalizer(&eq);
        d.dsp.set_surround(&Surround { kind: Kind::Cathedral, amount: 100, echo: 100, ..Default::default() });
        d.out.set_volume(200);
        d.out.set_hearing(Some(Curves::new(&[[9.0; 6]; 2], RATE as f32)));
    }

    #[test]
    fn no_setting_makes_a_tone_louder_than_its_limit() {
        for limiter in [false, true] {
            let mut d = Device::new();
            loudest(&mut d);
            d.dsp.set_equalizer(&Equalizer { on: true, gain: [12.0; 10], preamp: 12.0, headroom: false, limiter, ..Default::default() });
            // Music is playing, and nobody pauses it.
            let turn = d.out.start(0.0);
            assert!(d.out.feed().push(turn, &vec![0.9; RATE as usize * 2]));
            d.run(0.1);
            assert!(d.peak(0)[0] > 0.5, "the music is loud");
            d.out.desk().begin();
            d.run(0.05);
            let quiet = d.all.len();
            let at = d.out.position();
            for pitch in 0..8 {
                for ear in 0..2 {
                    d.out.desk().play(ear, pitch);
                    d.run(6.0);
                }
            }
            let p = d.peak(quiet);
            assert!(p[0] <= TOP && p[1] <= TOP && p[0] > TOP * 0.99, "{p:?}");
            assert_eq!(d.out.position(), at, "the music waits");
            d.out.desk().end();
            d.run(0.1);
            assert!(d.out.position() > at, "and goes on");
        }
    }

    #[test]
    fn tones_begin_silent_rise_slowly_stop_at_once_and_never_click() {
        for (pitch, hz) in PITCH.iter().enumerate() {
            let mut d = Device::new();
            d.out.desk().begin();
            d.run(0.1);
            assert_eq!(d.peak(0), [0.0; 2], "silence until somebody asks");
            let from = d.all.len();
            d.out.desk().play(0, pitch);
            d.run(3.0);
            let loud = |d: &Device, a: f32| { let a = from + (a * RATE as f32) as usize * 2; d.all[a..a + 8820].iter().fold(0.0, |m: f32, x| m.max(x.abs())) };
            assert!(loud(&d, 0.0) < 3e-4, "{hz}: {}", loud(&d, 0.0));
            for k in 1..29 {
                let (a, b) = (loud(&d, k as f32 * 0.1 - 0.1), loud(&d, k as f32 * 0.1));
                assert!(b / a < 1.5, "{hz} Hz rises from {a} to {b}");
            }
            d.out.desk().hush();
            let cut = d.all.len();
            d.run(0.1);
            assert!(d.all[cut + (0.011 * RATE as f32) as usize * 2..].iter().all(|x| *x == 0.0), "{hz}: silent after 11 ms");
            // A smooth wave never changes its slope faster than the wave itself at its loudest; a click does.
            let most = d.all.iter().fold(0.0, |m: f32, x| m.max(x.abs()));
            let bend = (TAU * hz / RATE as f32).powi(2).max(0.02) * most * 1.3;
            let l: Vec<f32> = d.all.iter().step_by(2).copied().collect();
            let worst = l.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
            assert!(worst <= bend, "{hz}: {worst} over {bend}");
        }
    }

    #[test]
    fn left_stays_left() {
        for ear in 0..2 {
            let mut d = Device::new();
            d.out.desk().begin();
            d.out.desk().play(ear, 2);
            d.run(4.0);
            let p = d.peak(0);
            assert!(p[ear] > 0.01 && p[1 - ear] == 0.0, "{p:?}");
            // And in the profile.
            let mut gain = [[0.0; 6]; 2];
            gain[ear] = [0.0, 0.0, 0.0, 0.0, 6.0, 8.0];
            let (c, mut e) = (Curves::new(&gain, RATE as f32), Ears::new(RATE as f32));
            e.start(Some(c));
            let (mut a, mut b) = ([0f32; 2], 0f32);
            for i in 0..RATE {
                let x = (TAU * 8000.0 * i as f32 / RATE as f32).sin() * 0.1;
                let y = e.run(x, x);
                if i > RATE / 2 {
                    (a, b) = ([a[0].max(y.0.abs()), a[1].max(y.1.abs())], b.max(x.abs()));
                }
            }
            assert!((db(a[ear] / a[1 - ear]) - 8.0).abs() < 1.0 && a[ear] <= b, "{a:?}");
        }
    }

    #[test]
    fn a_tone_ends_by_itself_and_does_not_move_to_another_device() {
        let mut d = Device::new();
        d.out.desk().begin();
        d.out.desk().play(1, 3);
        d.run(length(3) + 0.1);
        let from = d.all.len();
        d.run(3.0);
        assert_eq!(d.peak(from), [0.0; 2], "nobody has to stop it");
        d.out.desk().play(1, 3);
        d.run(1.0);
        d.tone = Tone::new(&d.out.desk());
        let from = d.all.len();
        d.run(6.0);
        assert_eq!(d.peak(from), [0.0; 2]);
        // A device that is lost says so, but only to a test.
        d.out.desk().lose();
        assert!(d.out.desk().lost() && !d.out.desk().on());
        d.out.desk().begin();
        d.out.desk().end();
        d.out.desk().lose();
        assert!(!d.out.desk().lost());
    }

    #[test]
    fn without_a_profile_or_a_test_the_sound_is_untouched() {
        let mut d = Device::new();
        d.out.set_volume(100);
        let turn = d.out.start(0.0);
        let a: Vec<f32> = (0..RATE as usize).map(|i| (i as f32 * 0.05).sin() * 0.8).collect();
        assert!(d.out.feed().push(turn, &a));
        d.dsp.start_at(100);
        d.run(0.4);
        let late = d.dsp.delay() * 2;
        assert_eq!(d.all[late..30_000], a[..30_000 - late]);
    }

    #[test]
    fn the_profile_is_gentle_and_makes_nothing_louder() {
        let rate = RATE as f32;
        let all = [[[0.0, 0.0, 0.0, 2.0, 5.0, 9.0], [0.0; 6]], [[9.0; 6]; 2], [[0.0, 9.0, 0.0, 9.0, 0.0, 9.0], [9.0, 0.0, 0.0, 0.0, 0.0, 0.0]], [[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [6.0, 5.0, 4.0, 3.0, 2.0, 1.0]]];
        for (n, gain) in all.iter().enumerate() {
            let c = Curves::new(gain, rate);
            for e in 0..2 {
                for i in 0..400 {
                    let hz = 20.0 * 1000f32.powf(i as f32 / 400.0);
                    let v = response(&c.c[e], hz, rate);
                    assert!((-0.1..MOST + 0.1).contains(&v), "{n}: {v} dB at {hz} Hz");
                    assert!(v - c.lower() <= 0.0, "{n}: {hz} Hz is louder than before");
                }
                if n != 2 {
                    for (i, g) in gain[e].iter().enumerate() {
                        let v = response(&c.c[e], PITCH[KEPT[i]], rate);
                        assert!((v - g).abs() < 1.5, "{n}: {v} dB instead of {g} at {}", NAMES[i]);
                    }
                }
            }
        }
    }

    #[test]
    fn switching_makes_no_click_and_is_never_louder() {
        let mut e = Ears::new(RATE as f32);
        let c = Curves::new(&[[0.0, 0.0, 0.0, 3.0, 9.0, 9.0]; 2], RATE as f32);
        let mut all = Vec::new();
        for i in 0..RATE * 2 {
            if i % 11_025 == 5000 {
                e.set(if i / 11_025 % 2 == 0 { Some(c) } else { None });
            }
            all.push(e.run((TAU * 300.0 * i as f32 / RATE as f32).sin() * 0.5, 0.0).0);
        }
        let bend = (TAU * 300.0 / RATE as f32).powi(2) * 0.5;
        assert!(all.iter().all(|x| x.abs() <= 0.501));
        assert!(all.windows(3).all(|w| (w[2] - 2.0 * w[1] + w[0]).abs() < bend * 1.5), "a click");
    }

    /// Somebody who hears each pitch from this much above normal, with headphones of this loudness.
    fn answers(loss: [[f32; 8]; 2], phones: f32) -> Heard {
        [0, 1].map(|e: usize| std::array::from_fn(|i| Some(phones + JUST[i] + loss[e][i]).filter(|v| *v <= TOP_DB)))
    }

    #[test]
    fn answers_become_an_equalizer() {
        // Good ears need nothing, however loud the headphones are.
        for phones in [-85.0, -60.0] {
            let p = profile(&answers([[0.0, 3.0, -3.0, 2.0, 0.0, 4.0, -2.0, 3.0]; 2], phones)).unwrap();
            assert!(p.flat() && !p.differ, "{p:?}");
            assert_eq!(Hearing { on: true, made: Some(p) }.curves(RATE), None);
        }
        // High notes are missing, as with most older people.
        let loss = [[0.0, 0.0, 0.0, 5.0, 15.0, 25.0, 30.0, 35.0], [0.0, 0.0, 0.0, 0.0, 5.0, 10.0, 15.0, 20.0]];
        let p = profile(&answers(loss, -80.0)).unwrap();
        println!("{p:?}");
        for e in 0..2 {
            assert!(p.gain[e].windows(2).all(|w| w[0] <= w[1]), "{:?}", p.gain[e]);
            for (i, k) in KEPT.iter().enumerate() {
                assert!(p.gain[e][i] <= (loss[e][*k] * 0.5 + 1.0).min(MOST), "no more than half: {} for {}", p.gain[e][i], loss[e][*k]);
            }
        }
        assert!(p.gain[0][5] >= 8.0 && p.gain[1][5] >= 5.0 && p.gain[0][..3] == [0.0; 3], "{p:?}");
        assert!(!p.differ);
        // Off is off, and deleted is nothing.
        assert!(Hearing { on: true, made: Some(p.clone()) }.curves(RATE).is_some() && Hearing { on: false, made: Some(p) }.curves(RATE).is_none());
        // However much is missing.
        let p = profile(&answers([[0.0, 0.0, 0.0, 40.0, 60.0, 80.0, 90.0, 90.0]; 2], -85.0)).unwrap();
        assert!(p.gain.iter().flatten().all(|g| *g <= MOST));
    }

    #[test]
    fn one_odd_answer_changes_nothing() {
        for (ear, i) in (0..2).flat_map(|e| (0..8).map(move |i| (e, i))) {
            for odd in [Some(-35.0), None, Some(-95.0)] {
                let mut h = answers([[0.0; 8]; 2], -75.0);
                h[ear][i] = odd;
                let p = profile(&h).unwrap();
                assert!(p.flat() && !p.differ, "{ear} {i} {odd:?}: {p:?}");
            }
        }
    }

    #[test]
    fn an_ear_that_differs_is_told_and_a_silent_one_gets_nothing() {
        let p = profile(&answers([[0.0; 8], [30.0; 8]], -75.0)).unwrap();
        assert!(p.differ && p.silent == [false; 2] && p.gain[0] == [0.0; 6] && p.gain[1].iter().all(|g| *g == MOST), "{p:?}");
        let mut h = answers([[0.0; 8]; 2], -75.0);
        h[1] = [None; 8];
        let p = profile(&h).unwrap();
        assert!(p.differ && p.silent == [false, true] && p.flat(), "{p:?}");
    }

    /// Runs a whole test with somebody who is told each 10 ms how loud the tone is, and decides whether to press.
    fn ask(seed: u64, mut press: impl FnMut(f64, [f32; 2]) -> bool) -> (Result<Profile, &'static str>, f64) {
        let mut d = Device::new();
        let desk = d.out.desk();
        desk.begin();
        let (mut t, mut ms) = (Test::new(seed), 0.0);
        loop {
            d.all.clear();
            d.step();
            ms += 10.0;
            let mut s = t.tick(10.0, &desk);
            if s == Step::Go && press(ms, d.peak(0)) {
                s = t.press(&desk);
            }
            match s {
                Step::Go => assert!(ms < 200_000.0, "it never ends"),
                Step::Over(r) => return (r, ms / 1000.0),
                Step::Lost => panic!("the device was there"),
            }
        }
    }

    #[test]
    fn a_whole_test_takes_about_a_minute() {
        // The right ear needs high notes 30 dB louder. The pitch isn't told here, so both hear everything alike except loudness.
        let (r, secs) = ask(5, |_, p| p[0] > 4e-4 || p[1] > 4e-4);
        println!("{secs:.0} s: {r:?}");
        let p = r.unwrap();
        assert!((40.0..75.0).contains(&secs), "{secs} s");
        assert!(!p.differ && p.silent == [false; 2]);
        let (r, _) = ask(6, |_, p| p[0] > 3e-4 || p[1] > 1e-2);
        let p = r.unwrap();
        assert!(p.differ && p.gain[1].iter().sum::<f32>() > p.gain[0].iter().sum::<f32>() + 20.0, "{p:?}");
    }

    #[test]
    fn who_always_or_never_presses_gets_no_profile() {
        let (r, secs) = ask(1, |_, _| false);
        assert!(r.is_err() && secs < 60.0, "never: {r:?} after {secs} s");
        for every in [10.0, 100.0, 500.0, 1000.0, 1500.0] {
            for seed in 0..8 {
                let (r, secs) = ask(seed, |ms, _| ms % every == 0.0);
                assert!(r.is_err(), "every {every} ms, seed {seed}: {r:?} after {secs} s");
            }
        }
    }

    #[test]
    fn a_device_that_does_not_answer_ends_the_test() {
        let (mut t, desk) = (Test::new(1), Desk::default());
        desk.begin();
        let mut ms = 0.0;
        while t.tick(50.0, &desk) != Step::Lost {
            ms += 50.0;
            assert!(ms < 10_000.0);
        }
    }

    #[test]
    fn settings_from_before_still_load_and_others_come_back() {
        let old: Settings = serde_json::from_str(r#"{"theme":"Mist","equalizer":{"on":true}}"#).unwrap();
        assert_eq!((old.theme.as_str(), old.equalizer.on, old.hearing), ("Mist", true, Hearing::default()));
        let p = Profile { gain: [[0.0, 1.0, 2.0, 3.0, 4.0, 9.0]; 2], differ: true, silent: [false; 2] };
        let s = Settings { hearing: Hearing { on: true, made: Some(p) }, ..Default::default() };
        assert_eq!(serde_json::from_slice::<Settings>(&serde_json::to_vec(&s).unwrap()).unwrap(), s);
        // A file changed by hand can't make it louder.
        let wild: Hearing = serde_json::from_str(r#"{"on":true,"made":{"gain":[[90,90,90,90,90,90],[-90,0,0,0,0,0]]}}"#).unwrap();
        let c = wild.curves(RATE).unwrap();
        assert!(c.lower() < MOST + 0.3 && highest(&c.c[0], RATE as f32) <= MOST + 0.01);
    }
}
