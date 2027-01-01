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
/// Where tones begin, before `JUST`. Nobody hears that when the volume is low, as asked. When it is high, tones are heard at once, and there is no result.
const FLOOR_DB: f32 = -96.0;
/// How fast they rise, in dB a second.
const RISE: f32 = 15.0;
/// How long a tone stays at its loudest before it is given up, in seconds.
const STAY: f32 = 1.0;
/// Nobody can answer sooner than this after a tone begins; it is still silent then. In seconds.
const SOONEST: f32 = 0.2;
/// More presses without a tone than this, and the answers mean nothing. One in the long silence counts for three.
const EARLY: u8 = 4;
const TRAP: u8 = 3;
/// A press less than this many milliseconds after the last one is the same one: a double click, or a key that is held and repeats.
pub const AGAIN: f64 = 700.0;
/// An answer this much beside both pitches around it is asked for again, in dB, and how many of them for each ear.
const ODD: f32 = 15.0;
const ODDS: usize = 3;
/// The same tone must be heard at the same level twice, give or take this many dB.
const SAME: f32 = 10.0;
/// Answers sooner than this many seconds after the tone began mean that it was heard at once.
const AT_ONCE: f32 = 0.6;
/// Above this level, in dB and without `JUST`, even what is heard well is near the limit of the tones.
const NEAR: f32 = -60.0;
/// The most that is added at 250 and 500 Hz, where noise in the room and small speakers look like a loss.
const LOW_MOST: f32 = 3.0;
/// The first music after a test comes back from `TOP` to its own level over so many frames.
const SOFT: u32 = crate::audio::RATE * 5;
/// The device hasn't begun a tone after so many milliseconds: it is gone.
const DEAD: f64 = 3000.0;

pub const MOST: f32 = 9.0;
/// The pitches of the profile, as their places in `PITCH`.
const KEPT: [usize; 6] = [0, 1, 2, 3, 5, 7];
pub const ALL: [&str; 8] = ["250 Hz", "500 Hz", "1 kHz", "2 kHz", "3 kHz", "4 kHz", "6 kHz", "8 kHz"];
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

/// What is added, and what the page tells about it: which ear heard less, and which pitches weren't heard. The levels that were answered aren't kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Left and right, in dB.
    pub gain: [[f32; 6]; 2],
    /// One ear heard clearly less than the other.
    pub differ: bool,
    /// This ear heard next to nothing, so nothing is added for it.
    pub silent: [bool; 2],
    /// Pitches that weren't heard at all, so how much is missing there isn't known.
    pub missed: [[bool; 8]; 2],
    /// How much quieter everything becomes in exchange, in dB.
    pub lower: f32,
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
/// The second answers, where there was a second question.
pub type Second = [[Option<Option<f32>>; 8]; 2];

/// The middle one of three.
fn mid(a: f32, b: f32, c: f32) -> f32 {
    a.max(b).min(a.min(b).max(c))
}

fn missing(at: Option<f32>, i: usize) -> f32 {
    at.unwrap_or(TOP_DB) - JUST[i]
}

/// Without an answer that stands alone between two others.
fn smooth(v: &[f32; 8]) -> [f32; 8] {
    let mut s = *v;
    (1..7).for_each(|i| s[i] = mid(v[i - 1], v[i], v[i + 1]));
    s[0] = mid(v[0], s[1], 3.0 * s[1] - 2.0 * s[2]);
    s[7] = mid(v[7], s[6], 3.0 * s[6] - 2.0 * s[5]);
    s
}

/// The pitches whose answers stand alone: a slip, or a loss at just this pitch. Only asking again can tell.
fn odd(heard: &[Option<f32>; 8]) -> Vec<usize> {
    let v = std::array::from_fn(|i| missing(heard[i], i));
    let s = smooth(&v);
    (0..8).filter(|i| *i != ORDER[0] && (v[*i] - s[*i]).abs() >= ODD).take(ODDS).collect()
}

/// From the level at which each tone was heard, in dB under full scale. None is a tone that wasn't heard.
pub fn profile(heard: &Heard, second: &Second) -> Result<Profile, &'static str> {
    let silent = [0, 1].map(|e: usize| heard[e].iter().flatten().count() < 3);
    let missed: [[bool; 8]; 2] = [0, 1].map(|e: usize| std::array::from_fn(|i| heard[e][i].is_none() && second[e][i].flatten().is_none()));
    const LOW: &str = "Too few tones were heard for a result. The volume was too low, or the headphones weren't on. For another try turn it up a little, and back again before you play music.";
    if silent == [true; 2] {
        return Err(LOW);
    }
    let sure = (0..2).filter(|e| !silent[*e]).flat_map(|e| (0..8).filter_map(move |i| heard[e][i].map(|at| (at - FLOOR_DB - JUST[i]) / RISE)));
    // Beside all that were asked for: with a strong loss of high notes only the low ones are left to be heard at once.
    if sure.filter(|s| *s <= AT_ONCE).count() * 2 > silent.iter().filter(|s| !**s).count() * 8 {
        return Err("Most tones were heard at once, so the volume was too high for a result. Turn it down and do the test again.");
    }
    let mut level = [[0.0; 8]; 2];
    for e in (0..2).filter(|e| !silent[*e]) {
        let v: [f32; 8] = std::array::from_fn(|i| missing(heard[e][i], i));
        let s = smooth(&v);
        level[e] = std::array::from_fn(|i| second[e][i].map_or(s[i], |b| mid(v[i], missing(b, i), s[i])));
        let k = ORDER[0];
        if let Some(b) = second[e][k] {
            let b = missing(b, k);
            if (v[k] - b).abs() > SAME {
                return Err("The same tone was heard at very different levels, so the answers can't be used. Press only when you hear a tone, and do the test again.");
            }
            level[e][k] = (v[k] + b) * 0.5;
        }
    }
    // What these ears hear well is the measure for the rest.
    let mut all: Vec<f32> = (0..2).filter(|e| !silent[*e]).flat_map(|e| level[e]).collect();
    all.sort_by(f32::total_cmp);
    let good = all[all.len() / 4];
    // Several were missed. Only if the well heard ones were near the limit too is that the volume, and not the ears.
    if good > NEAR && (0..2).any(|e| !silent[e] && missed[e].iter().filter(|m| **m).count() > 2) {
        return Err(LOW);
    }
    let gain = [0, 1].map(|e: usize| {
        if silent[e] {
            return [0.0; 6];
        }
        // Half of what is missing. A few dB are only how exact the answers are.
        let g: [f32; 8] = std::array::from_fn(|i| ((level[e][i] - good - 5.0) * 0.5).clamp(0.0, MOST));
        KEPT.map(|i| (g[i.saturating_sub(1)] * 0.25 + g[i] * 0.5 + g[(i + 1).min(7)] * 0.25).round().min(if i < 2 { LOW_MOST } else { MOST }))
    });
    let apart = |a: usize, b: usize| (0..6).any(|i| (i..i + 3).all(|k| level[a][k] - level[b][k] >= 20.0));
    let differ = silent != [false; 2] || apart(0, 1) || apart(1, 0);
    Ok(Profile { gain, differ, silent, missed, lower: Curves::new(&gain, crate::audio::RATE as f32).lower() })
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
    /// One frame of the way in, which is quieter, and of the way out, which is louder and so takes a second.
    step: [f32; 2],
    frames: u8,
}

impl Ears {
    pub fn new(rate: f32) -> Ears {
        Ears { now: None, next: None, f: Default::default(), mix: 0.0, step: [1.0 / (0.05 * rate), 1.0 / rate], frames: 0 }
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

    /// How much everything is lowered, as a factor.
    pub fn level(&self) -> f32 {
        self.now.map_or(1.0, |c| c.pre)
    }

    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.mix == 0.0 {
            if let Some(c) = self.next {
                self.take(c);
            }
        }
        let Some(c) = &self.now else { return (l, r) };
        self.mix = if self.next.is_none() { (self.mix + self.step[0]).min(1.0) } else { (self.mix - self.step[1]).max(0.0) };
        let one = |f: &mut [Filter; 8], x: f32| x + (f.iter_mut().fold(x * c.pre, |x, f| f.run(0, x)) - x) * self.mix;
        let (a, b) = (one(&mut self.f[0], l), one(&mut self.f[1], r));
        self.frames = self.frames.wrapping_add(1);
        let bad = !a.is_finite() || !b.is_finite();
        if bad || self.frames == 0 {
            self.f.iter_mut().flatten().for_each(|f| f.rest(bad));
        }
        // One broken value would otherwise stay in the filters for ever.
        if bad { (0.0, 0.0) } else { (a, b) }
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
    /// Frames until music has its own level again after a test.
    soft: AtomicU32,
    /// Microseconds from the device to the ear; wireless headphones take long.
    late: AtomicU32,
}

impl Desk {
    pub fn begin(&self) {
        self.soft.store(SOFT, Relaxed);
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
    pub fn late(&self, us: u32) {
        self.late.store(us, Relaxed);
    }
    fn late_secs(&self) -> f32 {
        self.late.load(Relaxed) as f32 / 1e6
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
        Tone { now: 0, last: desk.want.load(Relaxed), frames: 0, turn: 0.0, edge: 0.0, rest: if desk.soft.load(Relaxed) == 0 { 1.0 } else { 0.0 } }
    }

    /// `full` is how loud the loudest music would be now, so that quiet music at a low volume is still told from silence.
    pub fn mix(&mut self, desk: &Desk, full: f32, out: &mut [f32]) {
        let (on, want) = (desk.on(), desk.want.load(Relaxed));
        let soft = desk.soft.load(Relaxed);
        if !on && self.now == 0 && self.rest == 1.0 && soft == 0 {
            return;
        }
        // Whoever turned Windows up for the tones gets the music back slowly, whenever and however it is started. Silence doesn't count.
        let music = !on && full > 0.0 && out.iter().any(|x| x.abs() > 1e-4 * full);
        let mut left = soft;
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
            let goal = if on || self.now != 0 || (left == SOFT && !music) { 0.0 } else { times(TOP_DB * left as f32 / SOFT as f32) };
            self.rest += (goal - self.rest).clamp(-1.0 / (0.015 * rate), 1.0 / (0.015 * rate));
            left -= (music && left > 0) as u32;
            f.iter_mut().for_each(|x| *x *= self.rest);
            if self.now != 0 && self.edge > 0.0 {
                f[ear] += (times(level(pitch, secs)) * self.edge * (self.turn * TAU).sin()).clamp(-TOP, TOP);
                self.turn = (self.turn + PITCH[pitch] / rate).fract();
                self.frames += 1;
            }
        }
        // Unless another test has begun meanwhile.
        let _ = desk.soft.compare_exchange(soft, left, Relaxed, Relaxed);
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
    /// Milliseconds until the next tone. They differ, so that nobody can guess. True for the long one of each ear, which finds blind pressing.
    Silence(f64, bool),
    /// The tone, how many milliseconds ago it was asked for, and how many it has been over.
    Tone(u32, f64, f64),
}

pub struct Test {
    ear: usize,
    /// The pitches for this ear: all in `ORDER`, then those that are asked for again. And the place in them.
    todo: Vec<usize>,
    i: usize,
    /// The long silence comes before this one.
    trap: usize,
    phase: Phase,
    heard: Heard,
    second: Second,
    early: u8,
    /// Milliseconds since the last press.
    pressed: f64,
    seed: u64,
}

impl Test {
    pub fn new(seed: u64) -> Test {
        let mut t = Test { ear: 0, todo: ORDER.into(), i: 0, trap: 0, phase: Phase::Silence(2500.0, false), heard: Default::default(), second: Default::default(), early: 0, pressed: 0.0, seed };
        t.trap = 2 + t.dice() as usize % 6;
        t
    }

    /// Ear, which of its tones this is, from 1, and how many there are. Some are asked for twice.
    pub fn place(&self) -> (usize, usize, usize) {
        (self.ear, self.i + 1, self.todo.len().max(ORDER.len() + 1))
    }

    fn dice(&mut self) -> u64 {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.seed >> 33
    }

    fn silence(&mut self) -> Phase {
        let more = self.dice() as f64;
        // Longer than the slowest rhythm that somebody would press in.
        if self.i == self.trap { Phase::Silence(5600.0 + more % 900.0, true) } else { Phase::Silence(800.0 + more % 1400.0, false) }
    }

    /// Time passes.
    pub fn tick(&mut self, ms: f64, desk: &Desk) -> Step {
        self.pressed += ms;
        match &mut self.phase {
            Phase::Silence(left, _) => {
                *left -= ms;
                if *left <= 0.0 {
                    self.phase = Phase::Tone(desk.play(self.ear, self.todo[self.i]), 0.0, 0.0);
                }
            }
            Phase::Tone(tone, since, over) => {
                *since += ms;
                match desk.played(*tone) {
                    // Its end is heard a little later.
                    Some(s) if s >= length(self.todo[self.i]) => {
                        *over += ms;
                        if *over > desk.late_secs() as f64 * 1000.0 {
                            return self.answer(None, desk);
                        }
                    }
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
        if let Phase::Tone(tone, _, over) = self.phase {
            if let Some(s) = desk.played(tone).map(|s| s + over as f32 / 1000.0 - desk.late_secs()).filter(|s| *s >= SOONEST) {
                return self.answer(Some(level(self.todo[self.i], s)), desk);
            }
        }
        desk.hush();
        self.early += if matches!(self.phase, Phase::Silence(_, true)) { TRAP } else { 1 };
        if self.trap == self.i {
            self.trap = usize::MAX;
        }
        if self.early > EARLY {
            return Step::Over(Err("There were many presses while no tone was playing, so the answers can't be used. Press only when you hear one."));
        }
        self.phase = self.silence();
        Step::Go
    }

    fn answer(&mut self, at: Option<f32>, desk: &Desk) -> Step {
        desk.hush();
        let (e, k) = (self.ear, self.todo[self.i]);
        let far = |a: Option<f32>, b: Option<f32>| (a.unwrap_or(TOP_DB) - b.unwrap_or(TOP_DB)).abs();
        if self.i < ORDER.len() {
            self.heard[e][k] = at;
        } else if let Some(b) = self.second[e][k] {
            // The third answer: it counts with the one that it is nearer to.
            let a = self.heard[e][k];
            if far(a, at) < far(b, at) { self.second[e][k] = Some(at) } else { self.heard[e][k] = at }
        } else {
            self.second[e][k] = Some(at);
            // Somebody was slow once. A third time tells which answer was right.
            if k == ORDER[0] && far(self.heard[e][k], at) > SAME {
                self.todo.push(k);
            }
        }
        self.i += 1;
        let heard = self.heard[e].iter().flatten().count();
        // The first one again, to see whether the answers can be trusted, and those that stand alone.
        if self.i == ORDER.len() && heard > 2 {
            self.todo.push(ORDER[0]);
            self.todo.extend(odd(&self.heard[e]));
        }
        self.phase = self.silence();
        // An ear that hears nothing of the middle isn't kept waiting.
        if self.i == self.todo.len() || (self.i >= 4 && heard == 0) {
            if e == 1 {
                self.i = self.todo.len() - 1;
                return Step::Over(profile(&self.heard, &self.second));
            }
            (self.ear, self.i, self.todo) = (1, 0, ORDER.into());
            self.trap = 2 + self.dice() as usize % 6;
            self.phase = Phase::Silence(2500.0, false);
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
        for phones in [-82.0, -60.0] {
            let p = profile(&answers([[0.0, 3.0, -3.0, 2.0, 0.0, 4.0, -2.0, 3.0]; 2], phones), &Second::default()).unwrap();
            assert!(p.flat() && !p.differ, "{p:?}");
            assert_eq!(Hearing { on: true, made: Some(p) }.curves(RATE), None);
        }
        // High notes are missing, as with most older people.
        let loss = [[0.0, 0.0, 0.0, 5.0, 15.0, 25.0, 30.0, 35.0], [0.0, 0.0, 0.0, 0.0, 5.0, 10.0, 15.0, 20.0]];
        let p = profile(&answers(loss, -80.0), &Second::default()).unwrap();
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
        let p = profile(&answers([[0.0, 0.0, 0.0, 20.0, 40.0, 45.0, 80.0, 90.0]; 2], -85.0), &Second::default()).unwrap();
        assert!(p.gain.iter().flatten().all(|g| *g <= MOST));
    }

    #[test]
    fn what_was_not_heard_is_told() {
        let mut h = answers([[0.0; 8]; 2], -75.0);
        (h[0][7], h[1][6]) = (None, None);
        let mut b = Second::default();
        (b[0][7], b[1][6]) = (Some(None), Some(Some(-58.0)));
        let p = profile(&h, &b).unwrap();
        assert!(p.missed[0] == [false, false, false, false, false, false, false, true] && p.missed[1] == [false; 8], "{p:?}");
        assert!(p.gain[0][5] > 3.0 && p.gain[1] == [0.0; 6], "asked again, one was a slip: {p:?}");
        // Heard at the limit is heard.
        (h[0][7], h[1][6]) = (Some(TOP_DB), Some(-58.0));
        assert_eq!(profile(&h, &Second::default()).unwrap().missed, [[false; 8]; 2]);
        // The same tone at two levels.
        b[1][2] = Some(Some(h[1][2].unwrap() + 12.0));
        assert!(profile(&h, &b).is_err());
    }

    #[test]
    fn lifts_in_the_bass_are_small_and_a_broken_value_goes_away() {
        let p = profile(&answers([[30.0, 25.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0]; 2], -75.0), &Second::default()).unwrap();
        assert!(p.gain.iter().all(|g| g[0] == LOW_MOST && g[1] == LOW_MOST) && p.lower > 2.9, "{p:?}");
        let mut e = Ears::new(RATE as f32);
        e.start(Some(Curves::new(&p.gain, RATE as f32)));
        let (a, b) = e.run(f32::NAN, 0.5);
        assert!(a.is_finite() && b.is_finite());
        assert!((0..5000).all(|_| e.run(0.1, 0.1).0.is_finite()) && e.run(0.1, 0.1).0 > 0.01);
        // After the music, the filters come to rest completely.
        (0..RATE).for_each(|_| _ = e.run(0.0, 0.0));
        assert_eq!(e.run(0.0, 0.0), (0.0, 0.0));
    }

    #[test]
    fn late_headphones_cost_no_answer() {
        let (mut t, desk) = (Test::new(2), Desk::default());
        desk.begin();
        desk.late(300_000);
        while desk.want.load(Relaxed) == 0 {
            t.tick(10.0, &desk);
        }
        let want = desk.want.load(Relaxed) as u64;
        desk.at.store(want << 32 | (length(2) * RATE as f32 + 9.0) as u64, Relaxed);
        t.pressed = AGAIN;
        assert_eq!((t.tick(200.0, &desk), t.i), (Step::Go, 0), "its end is still on the way");
        t.press(&desk);
        assert_eq!((t.i, t.heard[0][2]), (1, Some(TOP_DB)));
    }

    #[test]
    fn music_has_its_own_level_again_after_five_seconds() {
        let mut d = Device::new();
        d.out.set_volume(100);
        d.out.desk().begin();
        d.run(0.2);
        d.out.desk().end();
        // A pause, and another device in the middle, change nothing.
        d.run(3.0);
        let turn = d.out.start(0.0);
        let (mut was, from) = (0.0, d.all.len());
        for k in 0..60 {
            assert!(d.out.feed().push(turn, &vec![0.5; RATE as usize / 10 * 2]));
            let at = d.all.len();
            d.run(0.1);
            if k == 20 {
                d.tone = Tone::new(&d.out.desk());
            }
            let p = d.peak(at)[0];
            assert!(p >= was && p <= 0.5 * times(TOP_DB + (k + 1) as f32 * 0.6).min(1.0) * 1.02, "{k}: {p} after {was}");
            was = if k == 20 { 0.0 } else { p };
        }
        assert!(d.peak(from)[0] == 0.5 && d.out.desk().soft.load(Relaxed) == 0);
    }

    #[test]
    fn one_odd_answer_changes_nothing() {
        for (ear, i) in (0..2).flat_map(|e| (0..8).map(move |i| (e, i))) {
            for odd in [Some(-35.0), None, Some(-95.0)] {
                let mut h = answers([[0.0; 8]; 2], -75.0);
                h[ear][i] = odd;
                let p = profile(&h, &Second::default()).unwrap();
                assert!(p.flat() && !p.differ, "{ear} {i} {odd:?}: {p:?}");
            }
        }
    }

    #[test]
    fn an_ear_that_differs_is_told_and_a_silent_one_gets_nothing() {
        let p = profile(&answers([[0.0; 8], [30.0; 8]], -80.0), &Second::default()).unwrap();
        assert!(p.differ && p.silent == [false; 2] && p.gain[0] == [0.0; 6] && p.gain[1][2..].iter().all(|g| *g == MOST) && p.gain[1][..2] == [LOW_MOST; 2], "{p:?}");
        let mut h = answers([[0.0; 8]; 2], -75.0);
        h[1] = [None; 8];
        let p = profile(&h, &Second::default()).unwrap();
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
        assert!((45.0..90.0).contains(&secs), "{secs} s");
        assert!(!p.differ && p.silent == [false; 2]);
        let (r, _) = ask(6, |_, p| p[0] > 3e-4 || p[1] > 1e-2);
        let p = r.unwrap();
        assert!(p.differ && p.gain[1].iter().sum::<f32>() > p.gain[0].iter().sum::<f32>() + 20.0, "{p:?}");
    }

    #[test]
    fn who_always_or_never_presses_gets_no_profile() {
        let (r, secs) = ask(1, |_, _| false);
        assert!(r.is_err() && secs < 80.0, "never: {r:?} after {secs} s");
        for every in [10.0, 100.0, 500.0, 1000.0, 1500.0] {
            for seed in 0..8 {
                let (r, secs) = ask(seed, |ms, _| ms % every == 0.0);
                assert!(r.is_err(), "every {every} ms, seed {seed}: {r:?} after {secs} s");
            }
        }
    }

    /// A whole test without making the sound. `press` is told the time, and ear, pitch and seconds of the tone that sounds.
    fn quick(seed: u64, mut press: impl FnMut(f64, Option<(usize, usize, f32)>) -> bool) -> (Result<Profile, &'static str>, f64) {
        let (mut t, desk) = (Test::new(seed), Desk::default());
        desk.begin();
        let (mut now, mut frames, mut ms) = (0, 0u32, 0.0);
        loop {
            let want = desk.want.load(Relaxed);
            if want != now {
                (now, frames) = (want, 0);
            }
            let tone = (now != 0).then(|| ((now >> 4 & 1) as usize, (now & 7) as usize, frames as f32 / RATE as f32)).filter(|t| t.2 < length(t.1));
            if now != 0 {
                frames += if tone.is_some() { 441 } else { 0 };
                desk.at.store((now as u64) << 32 | frames as u64, Relaxed);
            }
            ms += 10.0;
            let mut s = t.tick(10.0, &desk);
            if s == Step::Go && press(ms, tone) {
                s = t.press(&desk);
            }
            match s {
                Step::Go => assert!(ms < 300_000.0, "it never ends"),
                Step::Over(r) => return (r, ms / 1000.0),
                Step::Lost => panic!("the device was there"),
            }
        }
    }

    /// Somebody with this loss at each pitch, who answers this many seconds after beginning to hear a tone.
    fn listen(seed: u64, loss: [[f32; 8]; 2], phones: f32, react: f32) -> (Result<Profile, &'static str>, f64) {
        let mut due = None;
        quick(seed, move |ms, tone| {
            if let Some((e, p, s)) = tone {
                if due.is_none() && s < 1.0 + length(p) && phones + JUST[p] + loss[e][p] <= level(p, s) {
                    due = Some(ms + react as f64 * 1000.0);
                }
            }
            if due.is_some_and(|d| ms >= d) {
                due = None;
                return true;
            }
            false
        })
    }

    #[test]
    fn a_volume_that_says_nothing_gives_no_result() {
        for seed in 0..10 {
            for phones in [-38.0, -42.0, -115.0, -105.0] {
                let r = listen(seed, [[0.0; 8]; 2], phones, 0.35).0;
                assert!(r.is_err(), "phones {phones}: {r:?}");
            }
            let r = listen(seed, [[0.0; 8]; 2], -75.0, 0.35).0.unwrap();
            assert!(r.flat() && !r.differ, "{r:?}");
        }
    }

    #[test]
    fn a_strong_loss_of_high_notes_is_not_sent_in_circles() {
        let steep = [0.0, 0.0, 0.0, 10.0, 35.0, 55.0, 60.0, 65.0];
        for seed in 0..10 {
            // Full scale is this loud, in dB SPL.
            for loud in [85.0, 95.0, 105.0] {
                let p = listen(seed, [steep; 2], -loud, 0.35).0.unwrap_or_else(|e| panic!("both ears at {loud}: {e}"));
                for e in 0..2 {
                    assert!(p.missed[e][6] && p.missed[e][7] && !p.missed[e][..5].contains(&true), "what wasn't heard is named: {p:?}");
                    assert!(p.gain[e][4] >= 6.0 && p.gain[e][5] >= 6.0 && p.gain[e][..2] == [0.0; 2], "{loud}: {p:?}");
                }
                // One ear: the good one may say that it is too loud, and turning it down then helps.
                match listen(seed, [[0.0; 8], steep], -loud, 0.35).0 {
                    Ok(p) => assert!(p.gain[0] == [0.0; 6] && p.gain[1][5] >= 6.0 && p.differ && p.missed[1][7], "{loud}: {p:?}"),
                    Err(e) => assert!(loud > 90.0 && e.contains("too high"), "one ear at {loud}: {e}"),
                }
            }
        }
    }

    #[test]
    fn one_slow_answer_to_the_first_tone_is_forgiven() {
        // The first tone is answered a second late, or the one that checks it. A third question settles it.
        for slow in [0, 8] {
            let (mut n, mut due, mut now) = (0, None, false);
            let (r, _) = quick(3, |ms, tone| {
                if tone.is_some() != now {
                    now = tone.is_some();
                    if now { due = Some(ms + if n == slow { 2400.0 } else { 1400.0 }) }
                }
                if due.is_some_and(|d| ms >= d) {
                    due = None;
                    n += 1;
                    return true;
                }
                false
            });
            assert!(r.is_ok(), "{slow}: {r:?}");
        }
        // But not three different ones.
        let (mut h, t) = (answers([[0.0; 8]; 2], -75.0), Second::default());
        h[0][2] = Some(-40.0);
        let mut t = t;
        t[0][2] = Some(Some(-60.0));
        assert!(profile(&h, &t).is_err());
    }

    #[test]
    fn quiet_music_comes_back_after_a_test_too() {
        let gain = [[0.0, 0.0, 3.0, 9.0, 9.0, 9.0]; 2];
        for volume in [1, 4, 10, 100] {
            for with in [None, Some(Curves::new(&gain, RATE as f32))] {
                // Once without a test before, for comparison.
                let level = [false, true].map(|test| {
                    let mut d = Device::new();
                    d.out.set_volume(volume);
                    d.dsp.start_at(volume);
                    d.dsp.ears.start(with);
                    if test {
                        d.out.desk().begin();
                        d.run(0.1);
                        d.out.desk().end();
                    }
                    let turn = d.out.start(0.0);
                    let all: Vec<f32> = (0..RATE as usize / 10).flat_map(|i| [(TAU * 200.0 * i as f32 / RATE as f32).sin() * 0.01; 2]).collect();
                    let mut first = 0.0;
                    for k in 0..56 {
                        assert!(d.out.feed().push(turn, &all));
                        d.run(0.1);
                        if k == 0 { first = d.peak(0)[0] }
                    }
                    (first, d.peak(d.all.len() - 8820)[0])
                });
                let (a, b) = (level[0], level[1]);
                assert!(b.1 > a.1 * 0.99 && b.1 <= a.1 * 1.01, "{volume}%: {} instead of {}", b.1, a.1);
                assert!(b.0 < a.0 * 0.036, "{volume}%: softly at first: {} of {}", b.0, a.0);
            }
        }
        // Muted music doesn't use the time up, nor does a pause.
        let mut d = Device::new();
        d.out.set_volume(0);
        d.dsp.start_at(0);
        d.out.desk().begin();
        d.out.desk().end();
        let turn = d.out.start(0.0);
        for _ in 0..70 {
            assert!(d.out.feed().push(turn, &vec![0.9; RATE as usize / 10 * 2]));
            d.run(0.1);
        }
        d.out.set_volume(100);
        let from = d.all.len();
        assert!(d.out.feed().push(turn, &vec![0.9; RATE as usize / 5 * 2]));
        d.run(0.1);
        assert!(d.peak(from)[0] > 0.0 && d.peak(from)[0] < 0.036, "{}", d.peak(from)[0]);
    }

    #[test]
    fn a_loss_at_a_single_pitch_is_found() {
        for (i, k) in [(5, 4), (7, 5)] {
            let mut loss = [[0.0; 8]; 2];
            loss[1][i] = 35.0;
            let p = listen(3, loss, -80.0, 0.35).0.unwrap();
            assert!(p.gain[1][k] >= 3.0 && p.gain[0] == [0.0; 6], "{}: {p:?}", NAMES[k]);
        }
    }

    #[test]
    fn blind_pressing_in_any_rhythm_gives_no_profile() {
        let (mut n, mut got) = (0, Vec::new());
        for every in (3..=50).map(|t| t as f64 * 100.0) {
            for seed in 0..40u64 {
                let (mut x, mut next) = (seed.wrapping_mul(7919) + 1, 500.0);
                let r = quick(seed, |ms, _| {
                    let hit = ms >= next;
                    if hit {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        next += every * (0.85 + 0.3 * (x >> 40) as f64 / (1u64 << 24) as f64);
                    }
                    hit
                }).0;
                n += 1;
                if r.is_ok() { got.push(every) }
            }
        }
        println!("{} of {n} got a profile", got.len());
        assert!(got.is_empty(), "{got:?}");
    }

    #[test]
    fn a_held_key_is_one_press() {
        // The person holds the key for 2 seconds at every tone: the first event, then after 500 ms one every 33 ms.
        let mut from = None;
        let r = quick(4, |ms, tone| {
            if from.is_none_or(|f| ms > f + 2000.0) {
                from = None;
                if tone.is_some_and(|t| t.2 > 1.5) { from = Some(ms) }
            }
            from.is_some_and(|f| ms == f || (ms - f >= 500.0 && (ms - f) as u64 % 30 == 0))
        }).0;
        assert!(r.is_ok(), "{r:?}");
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
        let p = Profile { gain: [[0.0, 1.0, 2.0, 3.0, 4.0, 9.0]; 2], differ: true, silent: [false; 2], ..Default::default() };
        let s = Settings { hearing: Hearing { on: true, made: Some(p) }, ..Default::default() };
        assert_eq!(serde_json::from_slice::<Settings>(&serde_json::to_vec(&s).unwrap()).unwrap(), s);
        // A file changed by hand can't make it louder.
        let wild: Hearing = serde_json::from_str(r#"{"on":true,"made":{"gain":[[90,90,90,90,90,90],[-90,0,0,0,0,0]]}}"#).unwrap();
        let c = wild.curves(RATE).unwrap();
        assert!(c.lower() < MOST + 0.3 && highest(&c.c[0], RATE as f32) <= MOST + 0.01);
    }
}
