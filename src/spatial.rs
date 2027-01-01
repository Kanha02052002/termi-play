//! Surround sound: the voice, the left, the right and the bass of a song are taken apart and placed around the listener.
//! Runs once per frame in the audio callback, so nothing here allocates, locks or panics after `new`.
use serde::{Deserialize, Deserializer, Serialize, de::IgnoredAny};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::atomic::{AtomicU8, Ordering::*};
use std::sync::{Arc, Mutex};
use std::thread::{Builder, Thread};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Off,
    Natural,
    Wide,
    ThreeD,
    EightD,
    SixteenD,
    SmallRoom,
    Club,
    Cinema,
    ConcertHall,
    Cathedral,
    OpenAir,
    FrontRow,
    Room,
}

/// Every kind with its name and what it does.
pub const KINDS: [(Kind, &str, &str); 14] = [
    (Kind::Off, "Off", "The song as it was recorded"),
    (Kind::Natural, "Natural", "Easier on the ears with headphones, like speakers"),
    (Kind::Wide, "Wide", "Instruments further apart, voice stays in the middle"),
    (Kind::ThreeD, "3D", "Voice ahead, music around you, a little echo"),
    (Kind::EightD, "8D", "Voice and all in the middle circle your head"),
    (Kind::SixteenD, "16D", "Voice circles, left and right sway in turn"),
    (Kind::SmallRoom, "Small room", "Close walls, warm and near"),
    (Kind::Club, "Club", "Bass all around, music from the front"),
    (Kind::Cinema, "Cinema", "Voice from the screen, the rest around you"),
    (Kind::ConcertHall, "Concert hall", "The band ahead, the hall behind you"),
    (Kind::Cathedral, "Cathedral", "Long, high echo"),
    (Kind::OpenAir, "Open air", "Wide and distant, hardly any echo"),
    (Kind::FrontRow, "Front row", "Right before the stage, voice close"),
    (Kind::Room, "My room", "Place voice, left, right and bass where you like"),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Motion {
    Still,
    /// Around the listener, always as far away as it was placed.
    Circle,
    /// Left and right about its place.
    Swing,
}

/// A place in the room. The listener is at 0, 0; x goes right, y forward, each from -1 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    #[serde(default, deserialize_with = "place")]
    pub x: f32,
    #[serde(default, deserialize_with = "place")]
    pub y: f32,
    #[serde(default = "still", deserialize_with = "motion")]
    pub motion: Motion,
}

/// A value from the settings file, which people edit by hand. One wrong value must not cost them all their settings.
#[derive(Deserialize)]
#[serde(untagged)]
enum Loose<T> {
    Good(T),
    Bad(IgnoredAny),
}

/// The value, or `or` where something else was written.
fn loose<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D, or: T) -> Result<T, D::Error> {
    Ok(match Loose::deserialize(d)? {
        Loose::Good(v) => v,
        Loose::Bad(_) => or,
    })
}

fn place<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(loose(d, 0f64)?.clamp(-1.0, 1.0) as f32)
}
fn still() -> Motion {
    Motion::Still
}
fn motion<'de, D: Deserializer<'de>>(d: D) -> Result<Motion, D::Error> {
    loose(d, Motion::Still)
}
fn kind<'de, D: Deserializer<'de>>(d: D) -> Result<Kind, D::Error> {
    loose(d, Kind::Off)
}
fn speakers<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    loose(d, false)
}
fn percent<'de, D: Deserializer<'de>>(d: D, or: u8) -> Result<u8, D::Error> {
    Ok(loose(d, or as f64)?.round().clamp(0.0, 100.0) as u8)
}
fn amount<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    percent(d, Surround::default().amount)
}
fn turn<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    Ok(loose(d, Surround::default().turn as f64)?.clamp(3.0, 30.0) as f32)
}
fn echo<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    percent(d, Surround::default().echo)
}
fn distance<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    percent(d, Surround::default().distance)
}
fn bass<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    percent(d, Surround::default().bass)
}
fn tone<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    percent(d, Surround::default().tone)
}
fn spots<'de, D: Deserializer<'de>>(d: D) -> Result<[Spot; 4], D::Error> {
    let mut all = Surround::default().spots;
    for (to, from) in all.iter_mut().zip(loose(d, Vec::<Loose<Spot>>::new())?) {
        if let Loose::Good(s) = from {
            *to = s;
        }
    }
    Ok(all)
}

pub const SPOTS: [&str; 4] = ["Voice", "Left", "Right", "Bass"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Surround {
    #[serde(deserialize_with = "kind")]
    pub kind: Kind,
    /// Played on speakers, where each ear hears both sides anyway: only levels are changed. The halls keep a part of their echo, or nothing would be left of them.
    #[serde(deserialize_with = "speakers")]
    pub speakers: bool,
    /// How much of the effect is mixed in, 0 to 100.
    #[serde(deserialize_with = "amount")]
    pub amount: u8,
    /// Seconds per circle, 3 to 30.
    #[serde(deserialize_with = "turn")]
    pub turn: f32,
    /// 0 to 100.
    #[serde(deserialize_with = "echo")]
    pub echo: u8,
    /// How far away the music is, 0 to 100: further away it has more echo and softer high notes, and Wide and Natural get narrower.
    #[serde(deserialize_with = "distance")]
    pub distance: u8,
    /// How much of the low notes stays in the middle, 0 to 100. The rest goes where the other sounds go.
    #[serde(deserialize_with = "bass")]
    pub bass: u8,
    /// Sound of the echo, from 0 dark to 100 bright.
    #[serde(deserialize_with = "tone")]
    pub tone: u8,
    #[serde(deserialize_with = "spots")]
    pub spots: [Spot; 4],
}

impl Default for Surround {
    fn default() -> Self {
        let still = |x, y| Spot { x, y, motion: Motion::Still };
        Surround { kind: Kind::Off, speakers: false, amount: 70, turn: 10.0, echo: 25, distance: 50, bass: 100, tone: 50, spots: [still(0.0, 0.6), still(-0.6, 0.35), still(0.6, 0.35), still(0.0, -0.4)] }
    }
}

/// How far from the head the modes put their sources.
const FAR: f32 = 0.6;
/// How far left and right sway to the front and the back in 8D and 16D: 50 degrees.
const SWAY: f32 = 0.873;
/// In 16D they do so around this angle from straight ahead: 70 degrees.
const TURNS: f32 = 1.222;
/// How far Swing goes to each side.
const SWING: f32 = 0.35;

/// What makes one of the halls: where the music stands, and the echo of the place.
struct Scene {
    /// Degrees from straight ahead to the left and to the right.
    side: f32,
    /// Levels of the voice, of left and right, and of the bass.
    voice: f32,
    sides: f32,
    bass: f32,
    /// How much the high notes are softened, as air does. Below 0 they get clearer.
    air: f32,
    /// Level of the echo at the usual setting.
    echo: f32,
    /// How much of the voice and of the bass goes into the echo.
    voice_echo: f32,
    bass_echo: f32,
    /// Level of the first echoes from the walls against the rest, and when they begin, in ms.
    early: f32,
    first: f32,
    /// When the rest begins, and the shortest and longest way between the walls, in ms.
    wait: f32,
    walls: (f32, f32),
    /// Seconds until the echo is gone (60 dB down).
    rings: f32,
    /// Where its high notes begin to get lost.
    hz: f32,
}

/// In the order of `Kind`.
static HALLS: [(Kind, Scene); 7] = [
    (Kind::SmallRoom, Scene { side: 55.0, voice: 1.0, sides: 1.0, bass: 1.1, air: 0.08, echo: 0.42, voice_echo: 1.0, bass_echo: 0.3, early: 0.8, first: 2.3, wait: 4.0, walls: (6.1, 17.3), rings: 0.28, hz: 3200.0 }),
    (Kind::Club, Scene { side: 50.0, voice: 0.95, sides: 0.9, bass: 1.3, air: 0.0, echo: 0.35, voice_echo: 0.7, bass_echo: 1.0, early: 0.4, first: 7.1, wait: 11.0, walls: (14.3, 37.9), rings: 0.6, hz: 4500.0 }),
    (Kind::Cinema, Scene { side: 110.0, voice: 1.2, sides: 0.95, bass: 1.15, air: 0.0, echo: 0.48, voice_echo: 0.25, bass_echo: 0.3, early: 0.5, first: 11.3, wait: 16.0, walls: (15.7, 43.1), rings: 0.5, hz: 4000.0 }),
    (Kind::ConcertHall, Scene { side: 50.0, voice: 1.0, sides: 1.0, bass: 1.0, air: 0.12, echo: 0.5, voice_echo: 1.0, bass_echo: 0.5, early: 0.45, first: 17.9, wait: 31.0, walls: (36.7, 83.3), rings: 2.0, hz: 5500.0 }),
    (Kind::Cathedral, Scene { side: 65.0, voice: 0.95, sides: 1.0, bass: 0.9, air: 0.0, echo: 0.7, voice_echo: 1.0, bass_echo: 0.0, early: 0.25, first: 23.9, wait: 43.0, walls: (53.9, 113.0), rings: 4.5, hz: 10000.0 }),
    (Kind::OpenAir, Scene { side: 85.0, voice: 0.85, sides: 1.1, bass: 0.85, air: 0.3, echo: 0.1, voice_echo: 1.0, bass_echo: 0.0, early: 1.0, first: 47.0, wait: 97.0, walls: (61.0, 127.0), rings: 0.6, hz: 2500.0 }),
    (Kind::FrontRow, Scene { side: 65.0, voice: 1.4, sides: 0.9, bass: 1.05, air: -0.2, echo: 0.15, voice_echo: 0.4, bass_echo: 0.2, early: 0.6, first: 5.9, wait: 23.0, walls: (21.1, 51.7), rings: 0.9, hz: 6000.0 }),
];

fn scene(kind: Kind) -> Option<&'static Scene> {
    // By its number, because this is asked for every frame.
    HALLS.get((kind as usize).wrapping_sub(Kind::SmallRoom as usize)).map(|h| &h.1)
}

/// From -1, as near as it gets, to 1, far away. 0 is usual.
fn far(s: &Surround) -> f32 {
    s.distance.min(100) as f32 / 50.0 - 1.0
}

/// A number that may come from a damaged settings file.
fn sane(v: f32, low: f32, high: f32, or: f32) -> f32 {
    if v.is_finite() { v.clamp(low, high) } else { or }
}

fn turn_of(s: &Surround) -> f32 {
    sane(s.turn, 3.0, 30.0, 10.0)
}

/// Where the four spots are for these settings at this clock, for drawing the map. The same function the sound uses.
/// Always within -1 to 1: a circle that starts in a corner runs along the edge of the room instead of leaving it.
pub fn places(s: &Surround, clock: f32) -> [(f32, f32); 4] {
    let turn = turn_of(s);
    let (sin, cos) = (sane(clock, 0.0, f32::MAX, 0.0) % turn / turn * TAU).sin_cos();
    // Clockwise seen from above: ahead, right, behind, left.
    let circle = |x: f32, y: f32| {
        let k = 1.0 / x.hypot(y).max(1.0);
        ((x * cos + y * sin) * k, (y * cos - x * sin) * k)
    };
    // Left and right of straight ahead, by the sine and cosine of the angle.
    let away = if s.kind == Kind::Off { FAR } else { FAR * (1.0 + 0.5 * far(s)) };
    let pair = |x: f32, y: f32| [(0.0, away), (-x * away, y * away), (x * away, y * away), (0.0, 0.0)];
    match s.kind {
        Kind::Off | Kind::Natural => pair(0.5, 0.866),
        Kind::Wide => pair(1.0, 0.0),
        Kind::ThreeD => pair(0.866, 0.5),
        // Only the voice goes all the way round. If left and right changed places, some mix of the two would have to vanish on the way, whatever the
        // levels: a wide sound, or an instrument on one side. So each sways between front and back on its own side.
        Kind::EightD | Kind::SixteenD => {
            let sway = |side: f32, angle: f32| { let (s, c) = angle.sin_cos(); (side * s * away, c * away) };
            // Speakers can't tell front from back. So in 16D the two also come nearer to the middle, one after the other.
            let (left, right) = if s.kind == Kind::EightD { (FRAC_PI_2 - cos * SWAY, FRAC_PI_2 - cos * SWAY) } else { (TURNS - cos * SWAY, TURNS + cos * SWAY) };
            [circle(0.0, away), sway(-1.0, left), sway(1.0, right), (0.0, 0.0)]
        }
        Kind::Room => s.spots.map(|p| {
            let (x, y) = (sane(p.x, -1.0, 1.0, 0.0), sane(p.y, -1.0, 1.0, 0.0));
            match p.motion {
                Motion::Still => (x, y),
                Motion::Circle => circle(x, y),
                Motion::Swing => ((x + sin * SWING).clamp(-1.0, 1.0), y),
            }
        }),
        _ => {
            // Closer together on speakers, what is opposite left and right would vanish: the two sides would meet in the middle.
            let side = scene(s.kind).map_or(60.0, |h| if s.speakers { h.side.max(60.0) } else { h.side });
            let (x, y) = side.to_radians().sin_cos();
            pair(x, y)
        }
    }
}

/// Radius of the head in metres and the speed of sound.
const HEAD: f32 = 0.0875;
const SOUND: f32 = 343.0;
/// Left and right ear: where they point, 100 degrees from straight ahead.
const EARS: [(f32, f32); 2] = [(-0.984_807_8, -0.173_648_2), (0.984_807_8, -0.173_648_2)];
/// Frames between two looks at where the sources are; in between everything moves in a straight line.
const BLOCK: usize = 32;
/// Frames the sources can be delayed: enough for the far ear at 384 kHz.
const LINE: usize = 512;
const SMOOTH: f32 = 0.03;
/// Seconds over which left and right are compared, twice in a row. Shorter, and two notes close together would make the picture tremble.
const COMPARE: f32 = 0.05;

/// What changes while sources move: for each ear and source the delay in frames and the two factors of the head's shadow; for each source how dull it is.
#[derive(Clone, Copy, Default)]
struct Path {
    delay: [[f32; 4]; 2],
    b0: [[f32; 4]; 2],
    b1: [[f32; 4]; 2],
    dull: [f32; 4],
}

impl Path {
    /// `f` of every number here and the matching one of `o`.
    fn with(&mut self, o: &Path, f: impl Fn(f32, f32) -> f32) {
        let each = |a: &mut [f32; 4], b: &[f32; 4]| (0..4).for_each(|i| a[i] = f(a[i], b[i]));
        for e in 0..2 {
            each(&mut self.delay[e], &o.delay[e]);
            each(&mut self.b0[e], &o.b0[e]);
            each(&mut self.b1[e], &o.b1[e]);
        }
        each(&mut self.dull, &o.dull);
    }
}

/// Splits at 150 Hz into two parts which together are as loud as before (Linkwitz-Riley, 24 dB per octave).
#[derive(Clone, Copy, Default)]
struct Split {
    s: [[f32; 2]; 3],
}

impl Split {
    /// Low and high part of one 12 dB stage. `c` comes from `Spatial::new`.
    fn stage(s: &mut [f32; 2], c: &[f32; 3], x: f32) -> (f32, f32) {
        let v3 = x - s[1];
        let v1 = c[0] * s[0] + c[1] * v3;
        let v2 = s[1] + c[1] * s[0] + c[2] * v3;
        *s = [2.0 * v1 - s[0], 2.0 * v2 - s[1]];
        (v2, x - std::f32::consts::SQRT_2 * v1 - v2)
    }
    fn run(&mut self, c: &[f32; 3], x: f32) -> (f32, f32) {
        let (low, high) = Split::stage(&mut self.s[0], c, x);
        (Split::stage(&mut self.s[1], c, low).0, Split::stage(&mut self.s[2], c, high).1)
    }
}

/// One of the four delays the echo goes round in.
struct Loop {
    buf: Vec<f32>,
    at: usize,
    keep: f32,
    soft: f32,
}

/// Softens what the left ear hears of the right side and the other way round, as with speakers (bs2b's formulas at 700 Hz and 4.5 dB).
#[derive(Clone, Copy, Default)]
struct Cross {
    low: [f32; 2],
    high: [f32; 2],
    last: [f32; 2],
    /// Factors: low a0 and b1, high a0, a1 and b1, and the overall level.
    c: [f32; 6],
}

impl Cross {
    fn new(rate: f32) -> Cross {
        let (level, hz) = (4.5f32, 700.0f32);
        let (low_db, high_db) = (level * -5.0 / 6.0 - 3.0, level / 6.0 - 3.0);
        let (low, high) = (10f32.powf(low_db / 20.0), 1.0 - 10f32.powf(high_db / 20.0));
        let high_hz = hz * 2f32.powf((low_db - 20.0 * high.log10()) / 12.0);
        let (x, y) = ((-TAU * hz / rate).exp(), (-TAU * high_hz / rate).exp());
        Cross { c: [low * (1.0 - x), x, 1.0 - high * (1.0 - y), -y, y, 1.0 / (1.0 - high + low)], ..Default::default() }
    }
    fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let c = &self.c;
        for i in 0..2 {
            self.low[i] = c[0] * x[i] + c[1] * self.low[i];
            self.high[i] = c[2] * x[i] + c[3] * self.last[i] + c[4] * self.high[i];
        }
        self.last = x;
        [(self.high[0] + self.low[1]) * c[5], (self.high[1] + self.low[0]) * c[5]]
    }
}

/// A delay in the memory of a hall: where it begins, how long it is, and where the next frame goes.
#[derive(Clone, Copy, Default)]
struct Delay {
    from: usize,
    len: usize,
    at: usize,
}

impl Delay {
    /// What went in `lag` frames ago, from 1 to `len`.
    fn back(&self, mem: &[f32], lag: usize) -> f32 {
        mem[self.from + if self.at >= lag { self.at - lag } else { self.at + self.len - lag }]
    }
    fn push(&mut self, mem: &mut [f32], x: f32) {
        mem[self.from + self.at] = x;
        self.at = if self.at + 1 < self.len { self.at + 1 } else { 0 };
    }
}

/// How much of the sound goes round in the delays that blur it.
const BLUR: f32 = 0.6;
/// What stays on its side of a hall each time it meets a wall, and what goes over to the other. Their squares make 1, so nothing is lost or added.
const CROSS: (f32, f32) = (0.95, 0.312_249_9);

/// The echo of a hall: first a few single echoes from the walls, then a dense one that dies away.
/// What comes from the left begins on the left, and both sides ring differently, so that they never cancel in front of speakers.
#[derive(Default)]
struct Hall {
    /// Lent by the `Keeper`, empty while no hall is on.
    mem: Vec<f32>,
    /// Left and right before they reach the walls.
    wait: [Delay; 2],
    /// For each ear three echoes from its own side and one from the other.
    taps: [[usize; 4]; 2],
    /// When the dense echo begins.
    dense: usize,
    /// Two for each side, one after the other.
    blur: [[Delay; 2]; 2],
    /// The ways between the walls. Even ones belong to the left ear, odd ones to the right.
    ways: [Delay; 8],
    keep: [f32; 8],
    soft: [f32; 8],
    early: f32,
    late: f32,
}

impl Hall {
    /// Sets the delays up for a hall. Returns how many numbers they need.
    fn lay(&mut self, h: &Scene, rate: f32) -> usize {
        // Shorter above 192 kHz to save memory.
        let frames = |ms: f32| ((ms * 0.001 * rate.min(192_000.0)) as usize).max(1);
        let mut from = 0;
        let mut delay = |ms: f32| {
            let d = Delay { from, len: frames(ms), at: 0 };
            from += d.len;
            d
        };
        self.wait = [(); 2].map(|_| delay(h.wait.max(h.first * 2.6)));
        self.blur = [[delay(4.7), delay(11.9)], [delay(5.3), delay(11.1)]];
        // At other times on the left than on the right: the same pattern twice would colour a voice in the middle.
        self.taps = [[1.0, 1.63, 2.31, 2.03], [1.13, 1.49, 2.57, 1.87]].map(|ear| ear.map(|k| frames(h.first * k)));
        self.dense = frames(h.wait);
        let (short, long) = h.walls;
        // Steps that are not quite even, so that the echo does not ring like a pipe.
        let steps = [0.0, 0.11, 0.31, 0.42, 0.58, 0.73, 0.89, 1.0f32];
        self.ways = steps.map(|k| delay(short * (long / short).powf(k)));
        self.keep = self.ways.map(|d| 10f32.powf(-3.0 * d.len as f32 / rate / h.rings));
        self.soft = [0.0; 8];
        self.early = h.early;
        // A long echo piles up. This makes each as loud as what goes in.
        self.late = 0.5 * (1.0 - self.keep.iter().map(|k| k * k).sum::<f32>() / 8.0).sqrt();
        from
    }

    /// One frame of echo. `soft_k` says how fast it loses its high notes.
    fn run(&mut self, x: [f32; 2], soft_k: f32) -> [f32; 2] {
        let mem = &mut self.mem[..];
        if mem.is_empty() {
            return [0.0; 2];
        }
        let mut out = [0.0; 2];
        let mut feed = [0.0; 2];
        for e in 0..2 {
            let (own, other, t) = (&self.wait[e], &self.wait[1 - e], &self.taps[e]);
            out[e] = (own.back(mem, t[0]) * 0.7 + own.back(mem, t[1]) * 0.5 + own.back(mem, t[2]) * 0.4 + other.back(mem, t[3]) * 0.35) * self.early;
            feed[e] = own.back(mem, self.dense);
        }
        for e in 0..2 {
            // The tiny constant keeps the delays out of numbers so small that the processor gets slow.
            self.wait[e].push(mem, x[e] + 1e-18);
            for d in &mut self.blur[e] {
                let old = d.back(mem, d.len);
                let y = old - BLUR * feed[e];
                d.push(mem, feed[e] + BLUR * y);
                feed[e] = y;
            }
        }
        let mut d = [0.0; 8];
        for i in 0..8 {
            self.soft[i] += (self.ways[i].back(mem, self.ways[i].len) - self.soft[i]) * soft_k;
            d[i] = self.soft[i] * self.keep[i];
        }
        out[0] += (d[0] - d[2] + d[4] - d[6]) * self.late;
        out[1] += (d[1] - d[3] + d[5] - d[7]) * self.late;
        // Every way leads into all others of its side equally, and a little into the other side, so that a guitar on the left rings mostly there.
        for i in (0..8).step_by(2) {
            (d[i], d[i + 1]) = (d[i] * CROSS.0 + d[i + 1] * CROSS.1, d[i + 1] * CROSS.0 - d[i] * CROSS.1);
        }
        for half in [2, 4] {
            for i in (0..8).filter(|i| i & half == 0) {
                (d[i], d[i + half]) = (d[i] + d[i + half], d[i] - d[i + half]);
            }
        }
        for i in 0..8 {
            self.ways[i].push(mem, d[i] * 0.5 + feed[i % 2] + 1e-18);
        }
        out
    }
}

/// Nothing is under way, memory is wanted, memory is there, memory can be freed, and the end.
const IDLE: u8 = 0;
const MAKE: u8 = 1;
const READY: u8 = 2;
const FREE: u8 = 3;
const QUIT: u8 = 4;

/// Gets the memory for a hall and frees it, on a thread of its own, because the audio callback must not do either.
/// The state says whose turn it is, so the lock is always free when the callback tries it.
struct Keeper {
    desk: Arc<(AtomicU8, Mutex<Vec<f32>>)>,
    /// None if it could not be started. Then the halls leave the sound as it is.
    thread: Option<Thread>,
}

impl Keeper {
    fn new(size: usize) -> Keeper {
        let desk = Arc::new((AtomicU8::new(IDLE), Mutex::new(Vec::new())));
        let d = desk.clone();
        let work = move || loop {
            let (now, next) = match d.0.load(Acquire) {
                // Not zeros: those would only become real memory when the callback writes to them.
                MAKE => (MAKE, (vec![1e-18; size], READY)),
                FREE => (FREE, (Vec::new(), IDLE)),
                QUIT => return,
                _ => {
                    std::thread::park();
                    continue;
                }
            };
            if let Ok(mut m) = d.1.lock() {
                *m = next.0;
            }
            // Not when it has to quit in the meantime.
            let _ = d.0.compare_exchange(now, next.1, AcqRel, Relaxed);
        };
        let thread = Builder::new().name("surround".into()).stack_size(64 * 1024).spawn(work).ok().map(|t| t.thread().clone());
        Keeper { desk, thread }
    }

    fn tell(&self, state: u8) {
        self.desk.0.store(state, Release);
        if let Some(t) = &self.thread {
            t.unpark();
        }
    }

    /// Gets or gives back the memory, as `need` says. True once it is as it should be; until then, ask again.
    fn serve(&self, mem: &mut Vec<f32>, need: bool) -> bool {
        // Tests run much faster than the sound would play.
        #[cfg(test)]
        while matches!(self.desk.0.load(Acquire), MAKE | FREE) {
            std::thread::yield_now();
        }
        let have = !mem.is_empty();
        match self.desk.0.load(Acquire) {
            IDLE if need && !have => self.tell(MAKE),
            READY if need => {
                if let Ok(mut m) = self.desk.1.try_lock() {
                    std::mem::swap(&mut *m, mem);
                    self.desk.0.store(IDLE, Release);
                }
            }
            READY => self.tell(FREE),
            IDLE if !need && have => {
                if let Ok(mut m) = self.desk.1.try_lock() {
                    std::mem::swap(&mut *m, mem);
                    drop(m);
                    self.tell(FREE);
                }
            }
            _ => {}
        }
        need != mem.is_empty()
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.tell(QUIT);
    }
}

pub struct Spatial {
    rate: f32,
    want: Surround,
    /// What is heard now. Its kind and `speakers` follow `want` only when the effect is faded out.
    kind: Kind,
    speakers: bool,
    clock: f64,
    /// 0 the untouched input, 1 through here.
    fade: f32,
    /// How much of the effect of this kind, for changing from one kind to the next.
    deep: f32,
    /// Something is left in the buffers.
    used: bool,
    frame: usize,
    spots: [(f32, f32); 4],
    path: Path,
    step: Path,
    goal: Path,
    /// Amount, echo, loudness correction, air, free bass and distance, moving like `path`.
    mix: [f32; 6],
    mix_step: [f32; 6],
    amount: f32,
    echo: f32,
    level: f32,
    /// Loudness going in just now.
    now: f32,
    /// How many blocks in a row the song has been much quieter than before, without being silent.
    low: f32,
    /// How much the high notes are softened.
    air: f32,
    /// How much of the low notes goes with the other sounds.
    free: f32,
    /// -1 near to 1 far away.
    far: f32,
    /// Blocks since this kind began, up to a limit: the correction settles fast at first.
    age: f32,
    /// How much of the sound goes into the echo, rising after it was emptied: a sudden start would come out of each delay as a click.
    feed: f32,
    /// Loudness going in and coming out, over about a second.
    loud: [f32; 2],
    sum: [f32; 2],
    split: [Split; 2],
    split_c: [f32; 3],
    /// Loudness of middle and side above the bass, averaged, and what was added up since the last look.
    power: [f32; 2],
    power_sum: [f32; 2],
    /// How much of what left and right have in common goes to the voice: 1 all, 0 nothing in common, -1 all, but one is the other upside down.
    alike: f32,
    alike_step: f32,
    line: Box<[[f32; 6]; LINE]>,
    /// Left and right as they came, and their difference above and below the crossover.
    dry: Box<[[f32; 4]; LINE]>,
    at: usize,
    /// Frames the dry sound waits, so that it does not comb with a source straight ahead.
    late: usize,
    dull: [f32; 5],
    dull_k: f32,
    /// What is left of each ear's sound below the high notes, for `air`.
    veil: [f32; 2],
    past: [[f32; 4]; 2],
    ear: [f32; 2],
    /// The head's shadow: 2c/a, twice the rate, and the factor of its feedback.
    beta: f32,
    twice: f32,
    a1: f32,
    cross: Cross,
    /// How much bs2b takes from the difference between left and right in the lowest notes.
    joined: f32,
    loops: [Loop; 4],
    soft_k: f32,
    hall: Hall,
    keeper: Keeper,
}

impl Spatial {
    pub fn new(rate: u32) -> Spatial {
        let rate = (rate as f32).clamp(8000.0, 384_000.0);
        let g = (std::f32::consts::PI * 150.0 / rate).tan();
        let c = 1.0 / (1.0 + g * (g + std::f32::consts::SQRT_2));
        let (beta, twice) = (2.0 * SOUND / HEAD, 2.0 * rate);
        // Lengths without a common factor, so that the echo does not ring like a pipe. Shorter above 192 kHz to save memory.
        let echo = |ms: f32| {
            let n = (ms * 0.001 * rate.min(192_000.0)) as usize;
            Loop { buf: vec![0.0; n], at: 0, keep: 10f32.powf(-3.0 * n as f32 / rate / 0.55), soft: 0.0 }
        };
        let mut hall = Hall::default();
        let size = HALLS.iter().map(|h| hall.lay(&h.1, rate)).max().unwrap_or(0);
        let cross = Cross::new(rate);
        // At 0 Hz: what each ear keeps of its own side, less what it gets from the other.
        let (own, other) = ((cross.c[2] + cross.c[3]) / (1.0 - cross.c[4]), cross.c[0] / (1.0 - cross.c[1]));
        Spatial {
            rate,
            want: Surround::default(),
            kind: Kind::Off,
            speakers: false,
            clock: 0.0,
            fade: 0.0,
            deep: 1.0,
            used: false,
            frame: 0,
            spots: [(0.0, 0.0); 4],
            path: Path::default(),
            step: Path::default(),
            goal: Path::default(),
            mix: [0.0; 6],
            mix_step: [0.0; 6],
            amount: 0.0,
            echo: 0.0,
            level: 1.0,
            now: 0.0,
            low: 0.0,
            air: 0.0,
            free: 0.0,
            far: 0.0,
            age: 0.0,
            feed: 0.0,
            loud: [0.0; 2],
            sum: [0.0; 2],
            split: [Split::default(); 2],
            split_c: [c, g * c, g * g * c],
            power: [0.0; 2],
            power_sum: [0.0; 2],
            alike: 0.0,
            alike_step: 0.0,
            line: Box::new([[0.0; 6]; LINE]),
            dry: Box::new([[0.0; 4]; LINE]),
            at: 0,
            late: (HEAD / SOUND * ear_delay(EARS[0].1) * rate).round() as usize + 1,
            dull: [0.0; 5],
            dull_k: 1.0 - (-TAU * 4000.0 / rate).exp(),
            veil: [0.0; 2],
            past: [[0.0; 4]; 2],
            ear: [0.0; 2],
            beta,
            twice,
            a1: (beta - twice) / (beta + twice),
            joined: 1.0 - (own - other) * cross.c[5],
            cross,
            loops: [echo(12.7), echo(19.3), echo(28.9), echo(37.1)],
            soft_k: 1.0 - (-TAU * (5000.0 / rate).min(0.45)).exp(),
            hall,
            keeper: Keeper::new(size),
        }
    }

    /// Called from the audio callback: no allocation, no locking.
    pub fn set(&mut self, s: &Surround) {
        // The circle goes on from where it is, only faster or slower.
        self.clock *= turn_of(s) as f64 / turn_of(&self.want) as f64;
        self.want = s.clone();
    }

    /// Seconds its movement has run, for `places`. A new `turn` changes it so that nothing jumps.
    pub fn clock(&self) -> f32 {
        self.clock as f32
    }

    /// Memory of its own.
    #[cfg(test)]
    fn bytes(&self) -> usize {
        size_of::<Spatial>() + size_of_val(&*self.line) + size_of_val(&*self.dry) + self.loops.iter().map(|l| l.buf.capacity() * 4).sum::<usize>() + self.hall.mem.capacity() * 4
    }

    /// Takes over the kind that is wanted. Nothing of the old one may be heard now.
    fn change(&mut self) {
        if self.kind != self.want.kind {
            self.clock = 0.0;
        }
        (self.kind, self.speakers) = (self.want.kind, self.want.speakers);
        [self.amount, .., self.far] = self.levels();
        self.spots = self.places();
        self.goal = self.look();
        self.path = self.goal;
        self.step = Path::default();
        self.cross = Cross { c: self.cross.c, ..Default::default() };
        // What the last kind did to the loudness says nothing about this one.
        self.loud[1] = self.loud[0];
        (self.age, self.feed) = (0.0, 0.0);
        // The echo stood still while a kind without echo was heard; what is left in it is from another part of the song.
        self.loops.iter_mut().for_each(|l| {
            l.buf.fill(0.0);
            l.soft = 0.0;
        });
        if let Some(h) = scene(self.kind) {
            self.hall.lay(h, self.rate);
            self.hall.mem.fill(1e-18);
        }
        self.soft_k = self.softness();
    }

    /// Forgets the rest of the sound of before, after `change`.
    fn clear(&mut self) {
        self.line.fill([0.0; 6]);
        self.dry.fill([0.0; 4]);
        self.split = [Split::default(); 2];
        (self.dull, self.veil, self.past, self.ear) = ([0.0; 5], [0.0; 2], [[0.0; 4]; 2], [0.0; 2]);
        [_, self.echo, self.air, self.free, self.far] = self.levels();
        self.level = 1.0;
        self.mix = [self.amount, self.echo, self.level, self.air, self.free, self.far];
        self.mix_step = [0.0; 6];
        // As if quiet sound had been as loud before as after, so the first notes do not swing the correction.
        (self.loud, self.sum) = ([1e-3; 2], [0.0; 2]);
        (self.power, self.power_sum, self.alike, self.alike_step) = ([0.0; 2], [0.0; 2], 0.0, 0.0);
        self.frame = 0;
    }

    fn places(&self) -> [(f32, f32); 4] {
        places(&Surround { kind: self.kind, ..self.want.clone() }, self.clock as f32)
    }

    /// Where amount, echo, air, free bass and distance should go.
    fn levels(&self) -> [f32; 5] {
        let s = &self.want;
        let (amount, echo, far) = (s.amount.min(100) as f32 / 100.0, s.echo.min(100) as f32, far(s));
        // Further away, the echo is stronger against what comes straight to the ears.
        let more = (if scene(self.kind).is_some() { 0.9 } else { 1.2 } * far).exp2();
        let echo = match scene(self.kind) {
            // The usual 25 is 1, the most a little over 2: the long ones would drown the song otherwise.
            Some(h) => h.echo * (5.5 * echo / (100.0 + 1.5 * echo)) * more * if self.speakers { 0.7 } else { 1.0 },
            None if self.speakers || matches!(self.kind, Kind::Natural | Kind::Wide) => 0.0,
            None => echo * 0.005 * more,
        };
        let air = scene(self.kind).map_or(0.0, |h| h.air) + 0.3 * far;
        // These two get the amount at the end.
        let air = if matches!(self.kind, Kind::Natural | Kind::Wide) { air } else { air * amount };
        [amount, echo, air, 1.0 - s.bass.min(100) as f32 / 100.0, far]
    }

    /// How fast the echo loses its high notes, for its tone.
    fn softness(&self) -> f32 {
        let hz = scene(self.kind).map_or(5000.0, |h| h.hz) * (self.want.tone.min(100) as f32 / 25.0 - 2.0).exp2();
        1.0 - (-TAU * (hz / self.rate).min(0.45)).exp()
    }

    /// Delay, shadow and level of each source at each ear, from where it is.
    /// The amount is mixed in here and not at the end: dry sound next to the same sound a little later would lose some notes.
    fn look(&self) -> Path {
        let mut p = Path::default();
        let (wet, late) = (self.amount, (self.late - 1) as f32);
        let mut gain = scene(self.kind).map_or([1.0; 4], |h| [h.voice, h.sides, h.sides, h.bass]);
        // Further away, the voice draws back among the others. This is what can be heard of the distance on speakers.
        gain[0] *= 1.0 - 0.2 * self.far;
        for (i, &(x, y)) in self.spots.iter().enumerate() {
            let far = x.hypot(y);
            // Close to the head the direction fades away: on it, both ears hear the same.
            let (x, y) = (x / far.max(0.2), y / far.max(0.2));
            let level = if self.kind == Kind::Room { 1.0 / (0.6 + 0.8 * far) } else { 1.0 };
            // The shadow model makes sounds at the side brighter and so louder than those ahead; on a circle that would swell twice per turn.
            let even = if self.speakers { 1.0 } else { EARS.iter().map(|ear| { let a = 1.05 + 0.95 * (x * ear.0 + y * ear.1); 0.25 + 0.25 * a * a }).sum::<f32>().sqrt() };
            let level = level / even * gain[i];
            for (e, ear) in EARS.iter().enumerate() {
                let (delay, alpha, level) = if self.speakers {
                    // Equal power from left to right, 1 in the middle.
                    let side = (1.0 + x * ear.0.signum()).clamp(0.0, 2.0);
                    (late, 1.0, level * side.sqrt())
                } else {
                    let cos = (x * ear.0 + y * ear.1).clamp(-1.0, 1.0);
                    // The head hardly shades low notes, so the nearer ear gets a little more of everything.
                    (HEAD / SOUND * ear_delay(cos) * self.rate, 1.05 + 0.95 * cos, level * (1.0 + 0.22 * x * ear.0.signum()))
                };
                // One frame more, because the curve between samples needs the next one.
                p.delay[e][i] = (late + (delay - late) * wet + 1.0).min((LINE - 4) as f32);
                // Dry, left and right are heard on their own side only.
                let dry = if i == 2 - e { 0.0 } else { 1.0 - wet };
                p.b0[e][i] = (self.beta + self.twice * alpha) / (self.beta + self.twice) * level * wet + dry;
                p.b1[e][i] = (self.beta - self.twice * alpha) / (self.beta + self.twice) * level * wet + self.a1 * dry;
            }
            // The head model is the same ahead and behind; the outer ear makes sounds from behind duller.
            p.dull[i] = if self.speakers { 0.0 } else { (-y).clamp(0.0, 1.0) * 0.5 * wet };
        }
        p
    }

    /// Every BLOCK frames: where things go until the next time.
    fn plan(&mut self) {
        let n = BLOCK as f32;
        let k = 1.0 - (-n / (SMOOTH * self.rate)).exp();
        let to = self.places();
        for (s, to) in self.spots.iter_mut().zip(to) {
            s.0 += (to.0 - s.0) * k;
            s.1 += (to.1 - s.1) * k;
        }
        let [amount, echo, air, free, far] = self.levels();
        self.amount += (amount - self.amount) * k;
        for (v, to) in [(&mut self.air, air), (&mut self.free, free), (&mut self.far, far)] {
            *v = if (to - *v).abs() < 1e-4 { to } else { *v + (to - *v) * k };
        }
        self.path = self.goal;
        self.goal = self.look();
        self.step = self.goal;
        self.step.with(&self.path, |to, from| (to - from) / n);

        self.echo += (echo - self.echo) * k;
        self.soft_k += (self.softness() - self.soft_k) * k;
        // f32 seconds get coarse after hours; a hundred turns are where no turn is.
        let all = turn_of(&self.want) as f64 * 100.0;
        if self.clock >= all {
            self.clock %= all;
        }
        self.age += 1.0;
        let k = 1.0 - (-n / (COMPARE * self.rate)).exp();
        for (p, s) in self.power.iter_mut().zip(&mut self.power_sum) {
            *p += (*s / n - *p) * k;
            *s = 0.0;
        }
        // 2LR / (LL + RR), written with middle and side. In silence it stays what it was.
        let [mid, side] = self.power;
        let heard = mid + side > 1e-12;
        let alike = (mid - side) / (mid + side).max(1e-12);
        // A voice among wide instruments is only partly alike; what of it stays left and right would reach the ears from three places and lose some notes.
        // So the voice gets more.
        let alike = alike * (2.0 - alike.abs());
        self.alike_step = if heard { (alike - self.alike) * k.max(1.0 / self.age) / n } else { 0.0 };
        let slow = (1.0 - (-n / (0.8 * self.rate)).exp()).max(1.0 / (self.age + 0.03 * self.rate / n));
        // Between two songs or words only the hall is heard. That says nothing about how loud it makes the song.
        // A song that stays that quiet for longer than the hall rings is simply a quiet song.
        let hall = scene(self.kind);
        self.now += (self.sum[0] / n - self.now) * k;
        let drop = self.now < self.loud[0] * 0.05;
        self.low = if drop && self.now > 1e-7 { self.low + 1.0 } else { 0.0 };
        let stand = drop && hall.as_ref().is_some_and(|h| self.low * n < h.rings * self.rate);
        if stand {
            self.age -= 1.0;
        }
        let slow = if stand { 0.0 } else { slow };
        let hall = hall.is_some();
        for (l, s) in self.loud.iter_mut().zip(&mut self.sum) {
            *l += (*s / n - *l) * slow;
            *s = 0.0;
        }
        let k = 1.0 - (-n / (SMOOTH * self.rate)).exp();
        let level = ((self.loud[0] + 1e-7) / (self.loud[1] + 1e-7)).sqrt().clamp(if hall { 0.15 } else { 0.5 }, 1.6);
        self.level += (level - self.level) * k;
        for (i, to) in [self.amount, self.echo, self.level, self.air, self.free, self.far].into_iter().enumerate() {
            self.mix_step[i] = (to - self.mix[i]) / n;
        }
    }

    /// One frame. Off and settled, it returns its input bit for bit.
    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let on = self.want.kind != Kind::Off && self.want.amount > 0;
        let same = !on || (self.kind == self.want.kind && self.speakers == self.want.speakers);
        let pace = 1.0 / (SMOOTH * self.rate);
        let (now, next) = (self.fade > 0.0 && scene(self.kind).is_some(), on && scene(self.want.kind).is_some());
        let ready = self.keeper.serve(&mut self.hall.mem, now || next);
        if self.fade <= 0.0 {
            // A hall waits for its memory, a few milliseconds.
            if !on || !ready {
                if !on && self.kind != self.want.kind {
                    (self.kind, self.clock) = (self.want.kind, 0.0);
                }
                if !on && self.kind != Kind::Off {
                    self.clock += 1.0 / self.rate as f64;
                }
                self.used = true;
                return (l, r);
            }
            if self.used || !same {
                self.change();
                self.clear();
                (self.used, self.deep) = (false, 1.0);
            }
        } else if !same && ready && self.deep <= 0.0 {
            self.change();
        }
        self.fade = if on { (self.fade + pace).min(1.0) } else { (self.fade - pace).max(0.0) };
        self.deep = if same { (self.deep + pace).min(1.0) } else { (self.deep - pace).max(0.0) };
        self.clock += 1.0 / self.rate as f64;
        if self.frame == 0 {
            self.plan();
        }
        self.frame = (self.frame + 1) % BLOCK;
        self.path.with(&self.step, |v, s| v + s);
        for (v, s) in self.mix.iter_mut().zip(&self.mix_step) {
            *v += s;
        }

        // A broken sample must not stay in the filters. The tiny constant keeps them out of numbers so small that the processor gets slow.
        let sound = |x: f32| if x.abs() < 64.0 { x } else { 0.0 };
        let (il, ir) = (sound(l), sound(r));
        let (low, mid) = self.split[0].run(&self.split_c, (il + ir) * 0.5 + 1e-18);
        let (low_side, side) = self.split[1].run(&self.split_c, (il - ir) * 0.5 + 1e-18);
        let at = self.at;
        self.at = (at + 1) % LINE;
        self.dry[at] = [low + mid + low_side + side, low + mid - low_side - side, side, low_side];
        let [dl, dr, apart, low_apart] = self.dry[at.wrapping_sub(self.late) % LINE];
        let dry = [dl, dr];

        let [amount, _, level, air, free, far] = self.mix;
        let mut wet = match (self.kind, self.speakers) {
            (Kind::Off, _) => dry,
            (Kind::Natural, false) => self.cross.run(dry),
            // Only the difference between left and right changes, so in mono nothing gets lost. Bass stays as it is, if it is to stay in the middle.
            (Kind::Natural, true) => self.widen(dry, at, side, -0.25 - 0.25 * far),
            (Kind::Wide, _) => self.widen(dry, at, side, 1.2 - 0.6 * far),
            _ => self.around(at, [low, mid], [low_side, side]),
        };

        // Nearer, Natural lets left and right be further apart again. Where low notes need not stay in the middle, they get a difference as well.
        let more = match (self.kind, self.speakers) {
            (Kind::Natural, false) => low_apart * free * self.joined - apart * 0.35 * far,
            (Kind::Natural, true) => low_apart * free * 0.5,
            (Kind::Wide, _) => low_apart * free * (1.2 - 0.6 * far),
            _ => 0.0,
        };
        wet = [wet[0] + more, wet[1] - more];
        if air != 0.0 {
            for (w, v) in wet.iter_mut().zip(&mut self.veil) {
                *v += (*w - *v) * self.dull_k;
                *w += (*v - *w) * air;
            }
        }

        // `around` has the amount in its paths already.
        let amount = if matches!(self.kind, Kind::Natural | Kind::Wide) { amount } else { 1.0 } * smooth(self.deep);
        let out = [dry[0] + (wet[0] - dry[0]) * amount, dry[1] + (wet[1] - dry[1]) * amount];
        self.sum[0] += il * il + ir * ir;
        self.sum[1] += out[0] * out[0] + out[1] * out[1];
        let fade = smooth(self.fade);
        (il + (out[0] * level - il) * fade, ir + (out[1] * level - ir) * fade)
    }

    /// More (or less) of the difference between left and right.
    fn widen(&mut self, dry: [f32; 2], at: usize, side: f32, more: f32) -> [f32; 2] {
        self.line[at] = [side; 6];
        let e = self.line[at.wrapping_sub(self.late) % LINE][0] * more;
        [dry[0] + e, dry[1] - e]
    }

    /// The four sources, each from its own place, and the echo. Gets the middle and the side, each below and above the crossover.
    fn around(&mut self, at: usize, [low, mid]: [f32; 2], [low_side, side]: [f32; 2]) -> [f32; 2] {
        self.power_sum[0] += mid * mid;
        self.power_sum[1] += side * side;
        self.alike += self.alike_step;
        let [amount, echo, _, _, free, _] = self.mix;
        let echo = echo * amount;
        // Low notes that need not stay in the middle go with all others.
        let (mid, side) = (mid + low * free, side + low_side * free);
        let (low, low_side) = (low * (1.0 - free), low_side * (1.0 - free));
        // What both channels have in common is the voice. Where one is the other upside down, that is one source as well, and each ear keeps the sign
        // it has in the recording: as two sources they would cancel wherever they meet. What is left belongs to the left and the right alone.
        // Not in the halls: from ahead and from the side at once it would reach the same ear twice and lose notes. Their two sides stand still, and far
        // enough apart that they don't cancel.
        let hall = scene(self.kind);
        let (both, flipped) = (mid * self.alike.max(0.0), if hall.is_some() { 0.0 } else { side * (-self.alike).max(0.0) });
        let voice = [both + flipped, both - flipped];
        let rest = [mid + side - voice[0], mid - side - voice[1]];
        let mut src = [voice[0], voice[1], rest[0], rest[1], low];
        for (i, s) in src.iter_mut().enumerate() {
            self.dull[i] += (*s - self.dull[i]) * self.dull_k;
            *s += (self.dull[i] - *s) * self.path.dull[i.saturating_sub(1)];
        }
        let [a, b, c, d, f] = src;
        self.line[at] = [a, b, c, d, f, low_side];
        let mut out = [0.0; 2];
        for e in 0..2 {
            let mut sum = 0.0;
            for i in 0..4 {
                let d = self.path.delay[e][i];
                let whole = d as usize;
                let x = self.between(at.wrapping_sub(whole), if i == 0 { e } else { i + 1 }, d - whole as f32);
                sum += self.path.b0[e][i] * x + self.path.b1[e][i] * self.past[e][i];
                self.past[e][i] = x;
            }
            // All sources share the feedback of the shadow filter, so one per ear is enough.
            self.ear[e] = sum - self.a1 * self.ear[e];
            out[e] = self.ear[e];
        }

        // Placed bass is the same in both ears; what differs between them stays as far as the song is left as it was.
        let apart = self.line[at.wrapping_sub(self.late) % LINE][5] * (1.0 - amount);
        self.feed = (self.feed + 0.5 / (SMOOTH * self.rate)).min(1.0);
        let feed = smooth(self.feed);
        if let Some(h) = hall {
            let bass = [low + low_side, low - low_side];
            let x = [0, 1].map(|e| (rest[e] + voice[e] * h.voice_echo + bass[e] * h.bass_echo) * feed);
            let back = self.hall.run(x, self.soft_k);
            return [out[0] + apart + back[0] * echo, out[1] - apart + back[1] * echo];
        }

        let mut d = [0.0; 4];
        for (d, l) in d.iter_mut().zip(&mut self.loops) {
            l.soft += (l.buf[l.at] - l.soft) * self.soft_k;
            *d = l.soft * l.keep;
        }
        let (a, b, c, e) = (d[0] + d[1], d[0] - d[1], d[2] + d[3], d[2] - d[3]);
        let back = [(a + c) * 0.5, (b + e) * 0.5, (a - c) * 0.5, (b - e) * 0.5];
        for (i, l) in self.loops.iter_mut().enumerate() {
            l.buf[l.at] = back[i] + (mid + if i % 2 == 0 { side } else { -side }) * feed + 1e-18;
            l.at = if l.at + 1 < l.buf.len() { l.at + 1 } else { 0 };
        }
        [out[0] + apart + (d[0] + d[2]) * echo, out[1] - apart + (d[1] + d[3]) * echo]
    }

    /// The sound in column `i` a part `t` of a frame before frame `at`: a curve through four samples, which stays clear in the high notes.
    fn between(&self, at: usize, i: usize, t: f32) -> f32 {
        let v = |back: usize| self.line[at.wrapping_sub(back) % LINE][i];
        let (a, b, c, d) = (v(usize::MAX), v(0), v(1), v(2));
        let k = (c - a) * 0.5;
        let m = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let n = (d - a) * 0.5 + (b - c) * 1.5;
        ((n * t + m) * t + k) * t + b
    }
}

/// How much later sound reaches an ear, in head radiuses, from the cosine of the angle between ear and source (Woodworth).
fn ear_delay(cos: f32) -> f32 {
    if cos > 0.0 { 1.0 - cos } else { 1.0 + cos.acos() - FRAC_PI_2 }
}

/// From 0 to 1 without a corner at either end.
fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;
    const RATE: u32 = 48000;
    const ALL: [Kind; 13] = [Kind::Natural, Kind::Wide, Kind::ThreeD, Kind::EightD, Kind::SixteenD, Kind::Room, Kind::SmallRoom, Kind::Club, Kind::Cinema, Kind::ConcertHall, Kind::Cathedral, Kind::OpenAir, Kind::FrontRow];

    fn of(kind: Kind) -> Surround {
        Surround { kind, ..Default::default() }
    }
    fn spot(x: f32, y: f32) -> Spot {
        Spot { x, y, motion: Motion::Still }
    }
    /// Only the head model: no dry sound, no echo.
    fn pure(kind: Kind) -> Surround {
        Surround { amount: 100, echo: 0, ..of(kind) }
    }
    fn random(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
    /// Noise with more low than high notes, and `apart` of it different left and right (0 mono, 1 nothing in common).
    fn music(seconds: f32, apart: f32) -> Vec<(f32, f32)> {
        let (mut seed, mut low) = (7u32, [0f32; 3]);
        (0..(seconds * RATE as f32) as usize).map(|_| {
            for v in &mut low {
                *v += (random(&mut seed) - *v) * 0.15;
            }
            let c = (1.0 - apart * apart).sqrt();
            ((low[0] * c + low[1] * apart) * 0.7, (low[0] * c + low[2] * apart) * 0.7)
        }).collect()
    }
    fn sine(hz: f32, seconds: f32) -> Vec<(f32, f32)> {
        (0..(seconds * RATE as f32) as usize).map(|i| { let v = (TAU * (hz as f64 * i as f64 / RATE as f64).fract() as f32).sin() * 0.5; (v, v) }).collect()
    }
    fn run(s: &Surround, a: &[(f32, f32)]) -> Vec<(f32, f32)> {
        let mut d = Spatial::new(RATE);
        d.set(s);
        a.iter().map(|&(l, r)| d.process(l, r)).collect()
    }
    fn power(a: &[(f32, f32)], f: impl Fn(&(f32, f32)) -> f32) -> f32 {
        a.iter().map(|x| f(x) * f(x)).sum::<f32>() / a.len() as f32
    }
    fn db(a: f32, b: f32) -> f32 {
        10.0 * (a / b).log10()
    }
    /// The biggest jump between neighbouring samples.
    fn step(a: &[(f32, f32)]) -> f32 {
        a.windows(2).map(|w| (w[1].0 - w[0].0).abs().max((w[1].1 - w[0].1).abs())).fold(0.0, f32::max)
    }

    #[test]
    fn off_is_bit_exact() {
        let a = music(0.5, 0.5);
        let same = |x: &[(f32, f32)], y: &[(f32, f32)]| x.iter().zip(y).all(|(a, b)| a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits());
        assert!(same(&run(&of(Kind::Off), &a), &a));
        assert!(same(&run(&Surround { amount: 0, ..of(Kind::EightD) }, &a), &a));
        for kind in ALL {
            let mut d = Spatial::new(RATE);
            d.set(&of(kind));
            a.iter().for_each(|&(l, r)| { d.process(l, r); });
            d.set(&of(Kind::Off));
            let b: Vec<_> = a.iter().map(|&(l, r)| d.process(l, r)).collect();
            assert!(!same(&b[..100], &a[..100]), "{kind:?} fades out");
            assert!(same(&b[2400..], &a[2400..]), "{kind:?} is gone within 50 ms");
        }
    }

    #[test]
    fn names_and_defaults() {
        assert!(KINDS.iter().all(|k| k.2.len() <= 60));
        assert_eq!(KINDS.map(|k| k.1), ["Off", "Natural", "Wide", "3D", "8D", "16D", "Small room", "Club", "Cinema", "Concert hall", "Cathedral", "Open air", "Front row", "My room"]);
        assert!(HALLS.iter().all(|h| std::ptr::eq(scene(h.0).unwrap(), &h.1)), "same order as Kind");
        let s = Surround::default();
        assert_eq!((s.kind, s.speakers, s.amount, s.turn, s.echo), (Kind::Off, false, 70, 10.0, 25));
        assert_eq!((s.distance, s.bass, s.tone), (50, 100, 50));
    }

    #[test]
    fn right_is_louder_and_earlier_at_the_right_ear() {
        let mut s = pure(Kind::Room);
        s.spots[0] = spot(0.7, 0.0);
        let a: Vec<_> = music(2.0, 0.0);
        let b = run(&s, &a);
        let b = &b[RATE as usize..];
        let louder = db(power(b, |x| x.1), power(b, |x| x.0));
        assert!(louder > 6.0, "{louder} dB");
        // How many samples later the left ear hears what the right ear heard.
        let like = |lag: usize| (100..20000).map(|i| b[i].0 * b[i - lag].1).sum::<f32>();
        let lag = (0..60).max_by(|&x, &y| like(x).total_cmp(&like(y))).unwrap();
        println!("right ear {louder:.1} dB louder, left ear {lag} samples later");
        assert!((18..=45).contains(&lag), "{lag}");
        let c = run(&Surround { speakers: true, ..s.clone() }, &a);
        assert!(db(power(&c[RATE as usize..], |x| x.1), power(&c[RATE as usize..], |x| x.0)) > 6.0, "on speakers");
        s.spots[0] = spot(-0.7, 0.0);
        let c = run(&s, &a);
        assert!(db(power(&c[RATE as usize..], |x| x.0), power(&c[RATE as usize..], |x| x.1)) > 3.0);
    }

    #[test]
    fn circles_come_back_after_one_turn() {
        let near = |a: [(f32, f32); 4], b: [(f32, f32); 4]| a.iter().zip(&b).all(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) < 1e-3);
        let mut room = of(Kind::Room);
        room.spots.iter_mut().for_each(|p| p.motion = Motion::Circle);
        room.spots[3].motion = Motion::Swing;
        for s in [of(Kind::EightD), of(Kind::SixteenD), room] {
            let s = Surround { turn: 6.0, ..s };
            let from = places(&s, 0.0);
            assert!(near(from, places(&s, 6.0)) && !near(from, places(&s, 3.0)) && !near(from, places(&s, 1.5)), "{:?}", s.kind);
            for c in 0..100 {
                let now = places(&s, c as f32 * 0.1);
                assert!(now.iter().all(|p| p.0.abs() <= 1.001 && p.1.abs() <= 1.001));
                for i in 0..3 {
                    assert!((now[i].0.hypot(now[i].1) - from[i].0.hypot(from[i].1)).abs() < 1e-3, "keeps its distance");
                }
            }
        }
        // 8D: ahead, right, behind, left.
        let at = |c| places(&of(Kind::EightD), c)[0];
        assert!(at(0.0).1 > 0.5 && at(2.5).0 > 0.5 && at(5.0).1 < -0.5 && at(7.5).0 < -0.5);
        // Left and right stay on their sides, in 8D together and in 16D against each other.
        for (kind, same) in [(Kind::EightD, true), (Kind::SixteenD, false)] {
            for c in 0..100 {
                let p = places(&of(kind), c as f32 * 0.1);
                assert!(p[1].0 < -0.2 && p[2].0 > 0.2, "{p:?}");
                assert!(!same || (p[1].1 - p[2].1).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn clock_runs_only_in_process_and_a_new_turn_does_not_jump() {
        let mut d = Spatial::new(RATE);
        let mut s = of(Kind::EightD);
        d.set(&s);
        assert_eq!(d.clock(), 0.0);
        (0..RATE).for_each(|_| { d.process(0.1, 0.1); });
        assert!((d.clock() - 1.0).abs() < 1e-3, "{}", d.clock());
        let was = places(&s, d.clock())[0];
        s.turn = 20.0;
        d.set(&s);
        let now = places(&s, d.clock())[0];
        assert!((was.0 - now.0).hypot(was.1 - now.1) < 1e-3, "{was:?} {now:?}");
    }

    #[test]
    fn eight_d_circles_but_its_bass_stays_centred() {
        let s = Surround { turn: 4.0, ..pure(Kind::EightD) };
        for speakers in [false, true] {
            let s = Surround { speakers, ..s.clone() };
            let tilt = |hz: f32| {
                let b = run(&s, &sine(hz, 4.5));
                // From half a second on: the loudness has settled.
                b[RATE as usize / 2..].chunks(RATE as usize / 10).map(|c| db(power(c, |x| x.1), power(c, |x| x.0))).fold((0f32, 0f32), |m, v| (m.0.min(v), m.1.max(v)))
            };
            let (bass, high) = (tilt(50.0), tilt(3000.0));
            println!("speakers {speakers}: bass {bass:.1?} dB, 3 kHz {high:.1?} dB");
            assert!(bass.0 > -1.0 && bass.1 < 1.0);
            assert!(high.0 < -6.0 && high.1 > 6.0);
        }
    }

    #[test]
    fn wide_is_wider_and_safe_in_mono() {
        for speakers in [false, true] {
            let a = music(3.0, 0.5);
            let b = run(&Surround { speakers, ..pure(Kind::Wide) }, &a);
            let (a, b) = (&a[RATE as usize..], &b[RATE as usize..]);
            let (mid, side) = (db(power(b, |x| x.0 + x.1), power(a, |x| x.0 + x.1)), db(power(b, |x| x.0 - x.1), power(a, |x| x.0 - x.1)));
            println!("mono {mid:.1} dB, side {side:.1} dB");
            assert!(mid > -3.0 && side > mid + 3.0);
        }
    }

    #[test]
    fn as_loud_as_before() {
        for apart in [0.0, 0.4, 1.0] {
            let a = music(3.5, apart);
            // The halls with one kind of sound only, to save time.
            for kind in ALL.into_iter().filter(|k| apart == 0.4 || scene(*k).is_none()) {
                for speakers in [false, true] {
                    for (amount, echo) in [(70, 25), (100, 0)] {
                        let b = run(&Surround { speakers, amount, echo, turn: 3.0, ..of(kind) }, &a);
                        let both = |x: &[(f32, f32)]| power(x, |x| x.0) + power(x, |x| x.1);
                        // The whole song, and each half second of it.
                        let all = db(both(&b), both(&a));
                        let worst = a.chunks(24000).zip(b.chunks(24000)).map(|(a, b)| db(both(b), both(a))).fold(0f32, |m, v| if v.abs() > m.abs() { v } else { m });
                        println!("apart {apart} {kind:?} speakers {speakers} amount {amount} echo {echo}: {all:.2} dB, at worst {worst:.2} dB");
                        assert!(all.abs() < 1.0 && worst.abs() < 2.0, "{kind:?} {all} {worst}");
                    }
                }
            }
        }
    }

    #[test]
    fn odd_settings_stay_finite() {
        let a = music(0.08, 0.5);
        let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, 0.0, 1e-40];
        for speakers in [false, true] {
            for kind in ALL {
                for v in odd {
                    for motion in [Motion::Still, Motion::Circle, Motion::Swing] {
                        let s = Surround { kind, speakers, amount: 255, turn: v, echo: 255, distance: 255, bass: 255, tone: 255, spots: [Spot { x: v, y: 0.0, motion }, Spot { x: 0.0, y: v, motion }, Spot { x: v, y: v, motion }, Spot { x: 0.0, y: 0.0, motion }] };
                        for (l, r) in run(&s, &a) {
                            assert!(l.is_finite() && r.is_finite() && l.abs() < 10.0 && r.abs() < 10.0, "{s:?}");
                        }
                        for c in [0.0, v, 1e9] {
                            assert!(places(&s, c).iter().all(|p| p.0.abs() <= 1.001 && p.1.abs() <= 1.001), "{s:?}");
                        }
                    }
                }
            }
        }
        for rate in [0, 1, 8000, 44100, 96000, 192000, 384000, u32::MAX] {
            let mut d = Spatial::new(rate);
            d.set(&of(Kind::EightD));
            assert!((0..5000).all(|i| { let o = d.process((i as f32 * 0.1).sin(), 0.2); o.0.is_finite() && o.1.is_finite() }), "{rate}");
            assert!(d.bytes() <= 150 * 1024, "{} bytes at {rate}", d.bytes());
        }
    }

    #[test]
    fn broken_samples_do_not_stay() {
        for kind in ALL {
            let mut d = Spatial::new(RATE);
            d.set(&of(kind));
            (0..3000).for_each(|_| { d.process(0.1, 0.2); });
            for v in [f32::NAN, f32::INFINITY, 1e30] {
                d.process(v, 0.1);
            }
            assert!((0..3000).all(|_| { let o = d.process(0.1, 0.2); o.0.is_finite() && o.1.is_finite() }));
            // And it sounds as if silence had been there instead.
            let mut clean = Spatial::new(RATE);
            clean.set(&of(kind));
            (0..6003).for_each(|i| { if (3000..3003).contains(&i) { clean.process(0.0, 0.1) } else { clean.process(0.1, 0.2) }; });
            let (x, y) = (d.process(0.1, 0.2), clean.process(0.1, 0.2));
            assert!((x.0 - y.0).abs() < 1e-2 && (x.1 - y.1).abs() < 1e-2, "{kind:?} {x:?} {y:?}");
        }
    }

    #[test]
    fn on_the_head_both_ears_hear_the_same() {
        let mut s = pure(Kind::Room);
        s.spots = [spot(0.0, 0.0); 4];
        let b = run(&s, &music(1.0, 0.0));
        assert!(b.iter().all(|x| (x.0 - x.1).abs() < 1e-4));
        assert!(power(&b[24000..], |x| x.0) > 1e-3);
    }

    #[test]
    fn switching_and_dragging_do_not_click() {
        for hz in [60.0, 150.0, 1000.0] {
            // Different left and right, so that every source sounds.
            let a: Vec<_> = sine(hz, 0.5).iter().zip(sine(hz * 1.3, 0.5)).map(|(a, b)| (a.0, b.0)).collect();
            let own = step(&a);
            let mut worst = (0f32, String::new());
            let mut note = |s: f32, what: String| if s > worst.0 { worst = (s, what) };
            for from in KINDS.map(|k| k.0) {
                for to in KINDS.map(|k| k.0) {
                    // Every pair would take long. A hall is tried with Off, one of each other sort, and the next hall.
                    let plain = |k| matches!(k, Kind::Off | Kind::Natural | Kind::Room);
                    let next = (to as i32 - from as i32).abs() == 1;
                    if !next && (scene(from).is_some() && !plain(to) || scene(to).is_some() && !plain(from)) {
                        continue;
                    }
                    for speakers in [false, true] {
                        let mut d = Spatial::new(RATE);
                        d.set(&of(from));
                        let b: Vec<_> = a.iter().enumerate().map(|(i, &(l, r))| {
                            // Back again in the middle of the fade, then for good.
                            match i { 12000 | 14000 => d.set(&Surround { speakers, ..of(to) }), 12500 => d.set(&of(from)), _ => {} }
                            d.process(l, r)
                        }).collect();
                        note(step(&b), format!("{from:?} to {to:?}"));
                        // No silence: every 50 ms have sound.
                        assert!(b[2400..].chunks(2400).all(|c| power(c, |x| x.0) + power(c, |x| x.1) > 0.02), "{hz} {from:?} {to:?}");
                    }
                }
            }
            for speakers in [false, true] {
                // Straight through the head, and a jump from one corner to the other.
                let mut d = Spatial::new(RATE);
                let mut s = Surround { speakers, ..pure(Kind::Room) };
                let b: Vec<_> = a.iter().enumerate().map(|(i, &(l, r))| {
                    if i % 480 == 0 {
                        let x = if i < 12000 { i as f32 / 6000.0 - 1.0 } else if i % 9600 < 4800 { 1.0 } else { -1.0 };
                        s.spots = [spot(x, if i < 12000 { 0.0 } else { x }); 4];
                        s.spots[1].x = -x;
                        s.amount = if i % 9600 < 4800 { 100 } else { 20 };
                        s.echo = if i % 4800 < 2400 { 100 } else { 0 };
                        s.turn = if i % 4800 < 2400 { 3.0 } else { 30.0 };
                        d.set(&s);
                    }
                    d.process(l, r)
                }).collect();
                note(step(&b), format!("dragging, speakers {speakers}"));
            }
            println!("{hz} Hz: step {:.4} ({}), the sine's own {own:.4}", worst.0, worst.1);
            assert!(worst.0 < own + 0.1, "{hz} {} {}", worst.0, worst.1);
        }
    }

    #[test]
    fn echo_rings_and_dies_away() {
        let mut a = music(0.5, 0.3);
        a.resize(RATE as usize * 3, (0.0, 0.0));
        let tail = |echo| { let b = run(&Surround { echo, ..of(Kind::ThreeD) }, &a); (power(&b[25000..30000], |x| x.0), power(&b[RATE as usize * 2..], |x| x.0)) };
        let (with, without) = (tail(100), tail(0));
        assert!(with.0 > 1e-5 && with.1 < 1e-9 && without.0 < 1e-9, "{with:?} {without:?}");
    }

    #[test]
    fn hard_left_stays_left() {
        for kind in ALL.into_iter().filter(|k| !matches!(k, Kind::EightD | Kind::SixteenD)) {
            for speakers in [false, true] {
                for amount in [70, 100] {
                    for echo in [0, 25] {
                        let s = Surround { speakers, amount, echo, ..of(kind) };
                        let left: Vec<f32> = [250.0, 500.0, 1000.0, 2000.0, 4000.0].into_iter().map(|hz| {
                            let a: Vec<_> = sine(hz, 0.5).iter().map(|x| (x.0, 0.0)).collect();
                            let b = run(&s, &a);
                            db(power(&b[12000..], |x| x.0), power(&b[12000..], |x| x.1))
                        }).collect();
                        println!("{kind:?} speakers {speakers} amount {amount} echo {echo}: left louder by {left:.1?} dB");
                        // Natural on purpose lets low notes cross over.
                        assert!(left.iter().all(|&v| v > 0.5), "{kind:?} {left:?}");
                    }
                    if matches!(kind, Kind::ThreeD | Kind::Room) && !speakers {
                        let a: Vec<_> = music(1.0, 0.0).iter().map(|x| (x.0, 0.0)).collect();
                        let b = run(&Surround { amount, echo: 0, ..of(kind) }, &a);
                        let like = |lag: i32| (10000..40000).map(|i| b[i].0 * b[(i as i32 + lag) as usize].1).sum::<f32>();
                        let lag = (-60..60).max_by(|&x, &y| like(x).total_cmp(&like(y))).unwrap();
                        println!("{kind:?} amount {amount}: left ear {lag} samples earlier");
                        assert!(lag >= 8, "{lag}");
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_vanishes_on_the_way_round() {
        let (mid, other) = (music(4.5, 0.0), music(4.5, 1.0));
        // Voice in the middle, a guitar left, keys right, and noise with nothing in common.
        let note = |hz: f32, i: usize, every: usize| (TAU * (hz * i as f32 / RATE as f32).fract()).sin() * (-((i % every) as f32) / (every as f32 * 0.6)).exp();
        let song = mid.iter().zip(&other).enumerate().map(|(i, (m, o))| {
            let (voice, guitar, keys) = (m.0 * 0.6 + note(330.0, i, 30000) * 0.15, (note(196.0, i, 12000) + note(588.0, i, 12000)) * 0.12, (note(523.0, i, 18000) + note(1318.0, i, 18000)) * 0.1);
            (voice + guitar + o.0 * 0.15, voice + keys + o.1 * 0.15)
        }).collect();
        let sounds: [(&str, Vec<(f32, f32)>); 6] = [
            ("like a song", song),
            ("left only", mid.iter().map(|x| (x.0, 0.0)).collect()),
            ("right only", mid.iter().map(|x| (0.0, x.0)).collect()),
            ("mono", mid.clone()),
            ("mostly side", mid.iter().zip(&other).map(|(m, o)| (m.0 * 0.3 + o.1, m.0 * 0.3 - o.1)).collect()),
            ("side only", mid.iter().map(|x| (x.0, -x.0)).collect()),
        ];
        for kind in [Kind::EightD, Kind::SixteenD] {
            for speakers in [false, true] {
                for amount in [70, 100] {
                    for (what, a) in &sounds {
                        let b = run(&Surround { speakers, amount, turn: 4.0, ..of(kind) }, a);
                        let both = |x: &[(f32, f32)]| power(x, |x| x.0) + power(x, |x| x.1);
                        let (low, high) = a.chunks(9600).zip(b.chunks(9600)).map(|(a, b)| db(both(b), both(a))).fold((99f32, -99f32), |m, v| (m.0.min(v), m.1.max(v)));
                        println!("{kind:?} speakers {speakers} amount {amount} {what}: {low:.1} to {high:.1} dB");
                        assert!(low > -3.0 && high < 2.0, "{kind:?} {what} {low} {high}");
                    }
                }
            }
        }
    }

    /// Level of one note in one channel, in dB of its power.
    fn note(a: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0f64, 0f64);
        for (i, v) in a.iter().enumerate() {
            let w = 1.0 - (std::f64::consts::TAU * i as f64 / a.len() as f64).cos();
            let p = std::f64::consts::TAU * hz as f64 * i as f64 / RATE as f64;
            re += *v as f64 * w * p.cos();
            im += *v as f64 * w * p.sin();
        }
        (10.0 * ((re * re + im * im) / (a.len() as f64).powi(2) + 1e-20).log10()) as f32
    }

    /// Level of one note through a full turn of 8 s, both ears together: the lowest against the average, and the average against the song.
    fn round(s: &Surround, hz: f32, a: &[(f32, f32)]) -> (f32, f32) {
        let b = run(&Surround { echo: 0, turn: 8.0, ..s.clone() }, a);
        let level = |x: &[(f32, f32)]| {
            let (l, r): (Vec<f32>, Vec<f32>) = x.iter().copied().unzip();
            10f32.powf(note(&l, hz) / 10.0) + 10f32.powf(note(&r, hz) / 10.0)
        };
        let all: Vec<f32> = b[RATE as usize..].chunks_exact(4800).map(level).collect();
        let mean = all.iter().sum::<f32>() / all.len() as f32;
        (db(all.iter().fold(f32::MAX, |m, v| m.min(*v)), mean), db(mean, level(&a[RATE as usize..RATE as usize + 4800])))
    }

    #[test]
    fn sixteen_d_is_not_eight_d_on_speakers() {
        let a = music(9.0, 0.9);
        let out = |kind| run(&Surround { speakers: true, echo: 0, ..of(kind) }, &a);
        let (x, y) = (out(Kind::EightD), out(Kind::SixteenD));
        let apart: Vec<_> = x.iter().zip(&y).map(|(x, y)| (x.0 - y.0, x.1 - y.1)).collect();
        let d = db(power(&apart, |x| x.0), power(&x, |x| x.0));
        println!("16D against 8D on speakers: {d:.1} dB");
        assert!(d > -20.0);
    }

    #[test]
    fn nothing_vanishes_under_a_voice() {
        let mut bad = Vec::new();
        for kind in [Kind::EightD, Kind::SixteenD] {
            for speakers in [false, true] {
                for amount in [70, 100] {
                    for hz in [500.0, 2000.0] {
                        for (what, right) in [("wide", -1.0), ("left only", 0.0)] {
                            let mut line = Vec::new();
                            for voice in [0.0, 0.5, 0.75, 1.0, 2.0, 4.0] {
                                let a: Vec<_> = sine(hz, 9.0).iter().zip(sine(1000.0, 9.0)).map(|(s, v)| (s.0 * 0.1 + v.0 * 0.1 * voice, s.0 * 0.1 * right + v.0 * 0.1 * voice)).collect();
                                let (low, mean) = round(&Surround { speakers, amount, ..of(kind) }, hz, &a);
                                line.push(format!("{low:.1}/{mean:.1}"));
                                // With headphones a note from one side can reach the ear twice, by the voice's way as well, and get thinner. It must not go.
                                let least = if speakers { -4.5 } else if hz < 1000.0 { -6.5 } else { -9.0 };
                                if low < least || mean < -4.0 { bad.push((kind, speakers, amount, hz, what, voice, low, mean)) }
                            }
                            println!("{kind:?} speakers {speakers} amount {amount} {hz} Hz {what}: {line:?}");
                        }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{} {bad:?}", bad.len());
    }

    #[test]
    fn a_song_in_mono_keeps_its_colour() {
        for kind in ALL.into_iter().filter(|k| !matches!(k, Kind::EightD | Kind::SixteenD)) {
            for speakers in [false, true] {
                // All notes at once, so that the loudness correction cannot hide a missing one.
                let hz = [200.0, 300.0, 500.0, 700.0, 1000.0, 1400.0, 2000.0, 2800.0, 4000.0, 6000.0, 8000.0];
                let a: Vec<_> = (0..RATE).map(|i| { let v = hz.iter().enumerate().map(|(n, h)| (TAU * (h * i as f32 / RATE as f32).fract() + n as f32 * n as f32).sin()).sum::<f32>() * 0.05; (v, v) }).collect();
                let b = run(&Surround { speakers, echo: 0, ..of(kind) }, &a);
                for ear in 0..2 {
                    let pick = |x: &[(f32, f32)]| x[24000..].iter().map(|x| if ear == 0 { x.0 } else { x.1 }).collect::<Vec<f32>>();
                    let (x, y) = (pick(&a), pick(&b));
                    let level = hz.map(|h| note(&y, h) - note(&x, h));
                    println!("{kind:?} speakers {speakers} ear {ear}: {level:.1?}");
                    assert!(level.iter().all(|v| v.abs() < 3.0), "{kind:?} {level:?}");
                }
            }
        }
    }

    #[test]
    fn no_hole_at_the_crossover() {
        for kind in [Kind::EightD, Kind::SixteenD] {
            for speakers in [false, true] {
                for amount in [1, 70, 100] {
                    for (what, right) in [("mono", 1.0), ("left only", 0.0)] {
                        let hz = [60.0, 80.0, 110.0, 130.0, 150.0, 170.0, 200.0, 250.0, 350.0];
                        let a: Vec<_> = (0..RATE * 7 / 2).map(|i| { let v = hz.iter().enumerate().map(|(n, h)| (TAU * ((*h as f64 * i as f64 / RATE as f64).fract() as f32) + n as f32 * n as f32).sin()).sum::<f32>() * 0.05; (v, v * right) }).collect();
                        let b = run(&Surround { speakers, amount, echo: 0, turn: 3.0, ..of(kind) }, &a);
                        // Half-second pieces all around the circle, both ears together.
                        let mut deepest = 0f32;
                        for at in (24000..RATE as usize * 7 / 2 - 24000).step_by(12000) {
                            let pick = |f: fn(&(f32, f32)) -> f32| b[at..at + 24000].iter().map(f).collect::<Vec<f32>>();
                            let (x, y) = (pick(|x| x.0), pick(|x| x.1));
                            let level = hz.map(|h| 10.0 * (10f32.powf(note(&x, h) / 10.0) + 10f32.powf(note(&y, h) / 10.0)).log10());
                            for n in 1..hz.len() - 1 {
                                let (below, above) = (level[..n].iter().fold(-99f32, |m, v| m.max(*v)), level[n + 1..].iter().fold(-99f32, |m, v| m.max(*v)));
                                deepest = deepest.max(below.min(above) - level[n]);
                            }
                        }
                        println!("{kind:?} speakers {speakers} amount {amount} {what}: deepest hole {deepest:.1} dB");
                        assert!(deepest < 2.0, "{kind:?} {what} {deepest}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_little_is_close_to_plain() {
        for kind in ALL.into_iter().filter(|k| !matches!(k, Kind::Natural | Kind::Wide)) {
            for speakers in [false, true] {
                for (what, left, right) in [("mono", 1.0, 1.0), ("left only", 1.0, 0.0), ("upside down", 1.0, -1.0), ("more left", 1.0, 0.4)] {
                    for hz in if scene(kind).is_some() { vec![150.0, 1000.0] } else { vec![80.0, 150.0, 1000.0, 5000.0] } {
                        let a: Vec<_> = sine(hz, 1.5).iter().map(|x| (x.0 * left, x.0 * right)).collect();
                        let b = run(&Surround { speakers, amount: 1, ..of(kind) }, &a);
                        let (a, b) = (&a[24000..], &b[24000..]);
                        let gone = |f: fn(&(f32, f32)) -> f32| if power(a, f) > 0.0 { db(power(b, f), power(a, f)) } else { 0.0 };
                        let (l, r) = (gone(|x| x.0), gone(|x| x.1));
                        assert!(l.abs() < 0.5 && r.abs() < 0.5, "{kind:?} {speakers} {what} {hz}: {l} {r}");
                        // The ears stay in step: what is left after taking one from the other is the sine of the angle between them.
                        if right != 0.0 {
                            let angle = (power(b, |x| x.0).sqrt().recip(), power(b, |x| x.1).sqrt().recip() * f32::signum(right));
                            let off = (b.iter().map(|x| (x.0 * angle.0 - x.1 * angle.1).powi(2)).sum::<f32>() / b.len() as f32).sqrt().to_degrees();
                            // The delays are a hundredth of their full length, which is more of a turn for high notes.
                            assert!(off < if hz > 1000.0 { 8.0 } else { 3.0 }, "{kind:?} {speakers} {what} {hz}: {off} degrees");
                        } else {
                            assert!(db(power(b, |x| x.1), power(b, |x| x.0)) < -30.0, "{kind:?} {speakers} {hz}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn two_notes_do_not_tremble() {
        for (one, two) in [(440.0, 554.0), (1000.0, 1030.0), (300.0, 2100.0)] {
            for kind in [Kind::ThreeD, Kind::Room] {
                for speakers in [false, true] {
                    let a: Vec<_> = sine(one, 3.0).iter().zip(sine(two, 3.0)).map(|(a, b)| (a.0, b.0)).collect();
                    let b = run(&Surround { speakers, ..pure(kind) }, &a);
                    let gap: f32 = two - one;
                    let worst = [0, 1].into_iter().map(|ear| {
                        let x: Vec<f32> = b[48000..].iter().map(|x| if ear == 0 { x.0 } else { x.1 }).collect();
                        let loud = note(&x, one).max(note(&x, two));
                        [one - gap, two + gap, one - 2.0 * gap, two + 2.0 * gap].into_iter().filter(|h| *h > 20.0).map(|h| note(&x, h) - loud).fold(-199.0, f32::max)
                    }).fold(-199.0, f32::max);
                    println!("{kind:?} speakers {speakers} {one} and {two} Hz: sidebands {worst:.0} dB");
                    assert!(worst < -40.0, "{worst}");
                }
            }
        }
    }

    #[test]
    fn sixteen_d_does_not_hollow_out_the_voice() {
        for speakers in [false, true] {
            for amount in [70, 100] {
                for hz in [200.0, 300.0, 500.0, 700.0, 1000.0, 1500.0, 2000.0, 3000.0, 4000.0] {
                    let b = run(&Surround { speakers, amount, echo: 0, turn: 3.0, ..of(Kind::SixteenD) }, &sine(hz, 3.5));
                    // Both ears together, in short pieces.
                    let level: Vec<f32> = b[24000..].chunks_exact(2400).map(|c| db(power(c, |x| x.0) + power(c, |x| x.1), 0.25)).collect();
                    let (low, high) = level.iter().fold((99f32, -99f32), |m, &v| (m.0.min(v), m.1.max(v)));
                    println!("16D speakers {speakers} amount {amount} {hz} Hz: {low:.1} to {high:.1} dB");
                    assert!(high - low < 5.0, "{hz} {low} {high}");
                }
            }
        }
    }

    #[test]
    fn a_loud_start_with_echo_does_not_step() {
        let a: Vec<_> = sine(400.0, 0.6).iter().map(|x| (x.0 * 1.8, x.1 * 1.8)).collect();
        let own = step(&a);
        for kind in ALL.into_iter().filter(|k| !matches!(k, Kind::Natural | Kind::Wide)) {
            for amount in [70, 100] {
                // From Off, and from another kind.
                for from in [Kind::Off, Kind::Natural] {
                    let mut d = Spatial::new(RATE);
                    d.set(&of(from));
                    let b: Vec<_> = a.iter().enumerate().map(|(i, &(l, r))| {
                        if i == 12000 { d.set(&Surround { amount, echo: 100, ..of(kind) }) }
                        d.process(l, r)
                    }).collect();
                    // The bend between samples shows a step that hides in the slope of the tone.
                    let bend = b.windows(3).map(|w| (w[2].0 - 2.0 * w[1].0 + w[0].0).abs().max((w[2].1 - 2.0 * w[1].1 + w[0].1).abs())).fold(0.0, f32::max);
                    println!("{from:?} to {kind:?} amount {amount}: step {:.3}, bend {bend:.3}, the tone's own step {own:.3}", step(&b));
                    assert!(step(&b) < own + 0.1 && bend < 0.03, "{kind:?} {} {bend}", step(&b));
                }
            }
        }
    }

    #[test]
    fn damaged_settings_load_as_something_sensible() {
        let read = |t: &str| serde_json::from_str::<Surround>(t).unwrap();
        let usual = Surround::default();
        let s = read(r#"{"kind":"Ninety","speakers":"yes","amount":300,"turn":1e39,"echo":-5,"spots":[{"x":7,"y":null,"motion":"Jump"},{"x":0.5,"y":-1e39,"motion":"Circle"},4]}"#);
        assert_eq!((s.kind, s.speakers, s.amount, s.turn, s.echo), (Kind::Off, false, 100, 30.0, 0));
        assert_eq!(s.spots, [Spot { x: 1.0, y: 0.0, motion: Motion::Still }, Spot { x: 0.5, y: -1.0, motion: Motion::Circle }, usual.spots[2], usual.spots[3]]);
        assert_eq!(read(r#"{"kind":null,"amount":null,"turn":null,"echo":"x","spots":null}"#), usual);
        assert_eq!(read(r#"{"amount":55.6,"turn":1,"spots":[{},{},{},{},{}]}"#), Surround { amount: 56, turn: 3.0, spots: [spot(0.0, 0.0); 4], ..usual.clone() });
        assert_eq!(read("{}"), usual);
        // What is not a number is saved as null and must load again.
        let bad = Surround { turn: f32::NAN, spots: [spot(f32::INFINITY, f32::NAN); 4], ..usual.clone() };
        assert_eq!(read(&serde_json::to_string(&bad).unwrap()), Surround { spots: [spot(0.0, 0.0); 4], ..usual.clone() });
        let mine = Surround { kind: Kind::Room, speakers: true, amount: 41, turn: 7.5, echo: 99, distance: 12, bass: 34, tone: 56, spots: [Spot { x: 0.25, y: -0.5, motion: Motion::Swing }; 4] };
        assert_eq!(read(&serde_json::to_string(&mine).unwrap()), mine);
    }

    #[test]
    fn clock_stays_precise() {
        let mut d = Spatial::new(8000);
        let s = Surround { turn: 3.0, ..of(Kind::EightD) };
        d.set(&s);
        (0..8000 * 301).for_each(|_| { d.process(0.0, 0.0); });
        assert!(d.clock() <= 300.0, "{}", d.clock());
        let (is, should) = (places(&s, d.clock())[0], places(&s, 1.0)[0]);
        assert!((is.0 - should.0).hypot(is.1 - should.1) < 1e-2);
    }

    #[test]
    fn dry_and_wet_are_in_step() {
        // A voice straight ahead must sound the same however much is mixed in: a delay between the two would take notes away.
        let a = music(2.0, 0.0);
        for (speakers, most) in [(true, -25.0), (false, -12.0)] {
            let of = |amount| run(&Surround { speakers, amount, spots: [spot(0.0, 0.5); 4], ..pure(Kind::Room) }, &a);
            let (half, full) = (of(50), of(100));
            let off: Vec<_> = half.iter().zip(&full).map(|(a, b)| (a.0 - b.0, 0.0)).skip(RATE as usize).collect();
            let off = db(power(&off, |x| x.0), power(&full[RATE as usize..], |x| x.0));
            println!("speakers {speakers}: differs by {off:.1} dB");
            assert!(off < most, "{off}");
        }
    }

    #[test]
    fn no_old_echo_comes_back() {
        let mut d = Spatial::new(RATE);
        let s = Surround { echo: 100, ..of(Kind::ThreeD) };
        d.set(&s);
        music(1.0, 0.3).iter().for_each(|&(l, r)| { d.process(l, r); });
        d.set(&of(Kind::Natural));
        (0..RATE).for_each(|_| { d.process(0.0, 0.0); });
        d.set(&s);
        assert!((0..RATE).all(|_| { let o = d.process(0.0, 0.0); o.0.abs() < 1e-4 && o.1.abs() < 1e-4 }));
    }

    #[test]
    fn a_voice_among_wide_instruments_keeps_its_colour() {
        let hz = [200.0, 300.0, 500.0, 700.0, 1000.0, 1400.0, 2000.0, 2800.0, 4000.0, 6000.0, 8000.0];
        let noise = music(2.0, 1.0);
        let voice: Vec<f32> = (0..noise.len()).map(|i| hz.iter().enumerate().map(|(n, h)| (TAU * ((*h as f64 * i as f64 / RATE as f64).fract() as f32) + (n * n) as f32).sin()).sum::<f32>() * 0.05).collect();
        let (loud, wide) = ((voice.iter().map(|x| x * x).sum::<f32>() / voice.len() as f32).sqrt(), power(&noise, |x| x.0 - x.1).sqrt() * 0.5);
        for kind in [Kind::ThreeD, Kind::Room] {
            for amount in [70, 100] {
                for side in [0.3, 0.6] {
                    let a: Vec<_> = voice.iter().zip(&noise).map(|(v, n)| { let s = (n.0 - n.1) * 0.5 / wide * loud * side; (v + s, v - s) }).collect();
                    let b = run(&Surround { amount, echo: 0, ..of(kind) }, &a);
                    let middle = |x: &[(f32, f32)]| x[48000..].iter().map(|x| (x.0 + x.1) * 0.5).collect::<Vec<f32>>();
                    let (x, y) = (middle(&a), middle(&b));
                    let level = hz.map(|h| note(&y, h) - note(&x, h));
                    println!("voice, {kind:?} amount {amount}, sides at {side}: {level:.1?}");
                    // With sides at 0.6 some notes still get lost, which one comparison for all notes together cannot avoid.
                    assert!(side > 0.3 || level.iter().all(|v| v.abs() < 3.0), "{kind:?} {level:?}");
                }
            }
        }
    }

    #[test]
    fn a_guitar_on_the_left_stays_there_under_a_voice() {
        let hz = [250.0, 500.0, 1000.0, 2000.0, 4000.0];
        let voice = music(2.0, 0.0);
        for kind in [Kind::ThreeD, Kind::Room] {
            for amount in [70, 100] {
                for loud in [0.5, 1.0, 2.0] {
                    let a: Vec<_> = voice.iter().enumerate().map(|(i, v)| (v.0 * 0.25 * loud + hz.iter().map(|h| (TAU * ((*h as f64 * i as f64 / RATE as f64).fract() as f32)).sin()).sum::<f32>() * 0.05, v.0 * 0.25 * loud)).collect();
                    let b = run(&Surround { amount, echo: 0, ..of(kind) }, &a);
                    let (x, y): (Vec<f32>, Vec<f32>) = b[48000..].iter().copied().unzip();
                    let left = hz.map(|h| note(&x, h) - note(&y, h));
                    println!("guitar, {kind:?} amount {amount}, voice at {loud}: left louder by {left:.1?} dB");
                    // Under a voice much louder than the guitar, some of its notes get drawn to the middle.
                    assert!(loud > 1.0 || left.iter().all(|v| *v > 2.0), "{kind:?} {left:?}");
                }
            }
        }
    }

    const HALL: [Kind; 7] = [Kind::SmallRoom, Kind::Club, Kind::Cinema, Kind::ConcertHall, Kind::Cathedral, Kind::OpenAir, Kind::FrontRow];

    /// Kick and bass, a voice with pauses in the middle, a guitar on the left, keys on the right, and a little noise around.
    fn song(seconds: f32) -> Vec<(f32, f32)> {
        let noise = music(seconds, 1.0);
        noise.iter().enumerate().map(|(i, n)| {
            let t = i as f64 / RATE as f64;
            let tone = |hz: f64| (TAU * (hz * t).fract() as f32).sin();
            let fade = |every: f64, over: f64| (-(t % every) / over).exp() as f32;
            let low = tone(55.0) * fade(0.5, 0.09) * 0.35 + tone(82.0) * fade(0.25, 0.2) * 0.15;
            let voice = if t % 3.0 < 2.2 { (tone(220.0) + tone(440.0) * 0.7 + tone(660.0) * 0.5 + tone(1320.0) * 0.3 + tone(2640.0) * 0.2) * 0.12 } else { 0.0 };
            let guitar = (tone(196.0) + tone(392.0) * 0.6 + tone(1176.0) * 0.4) * fade(0.375, 0.2) * 0.14;
            let keys = (tone(523.0) + tone(659.0) + tone(1318.0) * 0.4) * fade(0.75, 0.3) * 0.1;
            (low + voice + guitar + n.0 * 0.15, low + voice + keys + n.1 * 0.15)
        }).collect()
    }
    fn both(a: &[(f32, f32)]) -> f32 {
        power(a, |x| x.0) + power(a, |x| x.1)
    }
    /// How much of `a` two outputs differ by, in dB.
    fn apart(a: &[(f32, f32)], b: &[(f32, f32)]) -> f32 {
        let d: Vec<_> = a.iter().zip(b).map(|(a, b)| (a.0 - b.0, a.1 - b.1)).collect();
        db(both(&d), both(a))
    }

    #[test]
    fn every_hall_sounds_different_and_no_louder() {
        let a = song(4.0);
        for speakers in [false, true] {
            let all: Vec<_> = ALL.iter().map(|&k| (k, run(&Surround { speakers, ..of(k) }, &a))).collect();
            for (i, (kind, b)) in all.iter().enumerate() {
                if scene(*kind).is_none() {
                    continue;
                }
                let least = all.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| (apart(b, &o.1), o.0)).min_by(|x, y| x.0.total_cmp(&y.0)).unwrap();
                let (level, peak) = (db(both(b), both(&a)), b.iter().fold(0f32, |m, x| m.max(x.0.abs()).max(x.1.abs())));
                println!("{kind:?} speakers {speakers}: nearest {least:.1?}, level {level:.2} dB, peak {peak:.2}");
                assert!(least.0 > -25.0 && level.abs() < 1.0 && peak < 1.0, "{kind:?}");
                let b = run(&Surround { speakers, amount: 100, echo: 100, distance: 100, tone: 100, ..of(*kind) }, &a);
                let level = db(both(&b), both(&a));
                assert!(level < 1.0, "{kind:?} with the most echo: {level}");
            }
        }
    }

    #[test]
    fn distance_bass_and_tone_can_be_heard() {
        // With a bass that is not the same left and right, for the kinds which leave a bass in the middle where it is.
        let a: Vec<_> = song(1.2).iter().zip(sine(70.0, 1.2)).map(|(x, s)| (x.0 + s.0 * 0.3, x.1)).collect();
        for kind in ALL {
            for speakers in [false, true] {
                let usual = Surround { speakers, ..of(kind) };
                let b = run(&usual, &a);
                let heard = |s: Surround| apart(&b, &run(&s, &a));
                let (near, far) = (heard(Surround { distance: 0, ..usual.clone() }), heard(Surround { distance: 100, ..usual.clone() }));
                let bass = heard(Surround { bass: 0, ..usual.clone() });
                let tone = [0, 100].map(|tone| heard(Surround { tone, ..usual.clone() }));
                println!("{kind:?} speakers {speakers}: near {near:.1}, far {far:.1}, bass {bass:.1}, tone {tone:.1?} dB");
                assert!(near > -30.0 && far > -30.0 && bass > -30.0, "{kind:?}");
                // Kinds without an echo have none to colour.
                let echo = scene(kind).is_some() || !speakers && !matches!(kind, Kind::Natural | Kind::Wide);
                assert!(!echo || tone[0] > -50.0 && tone[1] > -60.0, "{kind:?}");
            }
        }
    }

    #[test]
    fn nothing_vanishes_in_a_hall() {
        let mut bad = Vec::new();
        for kind in HALL {
            for speakers in [false, true] {
                for (what, right) in [("wide", -1.0), ("left only", 0.0)] {
                    for voice in [0.0, 0.75, 1.0, 2.0] {
                        // Three notes at once, so that the loudness correction cannot hide a missing one.
                        let hz = [300.0, 1400.0, 2000.0];
                        let side: Vec<f32> = hz.map(|h| sine(h, 1.2)).iter().fold(vec![0.0; RATE as usize * 6 / 5], |m, a| m.iter().zip(a).map(|(m, a)| m + a.0 * 0.1).collect());
                        let a: Vec<_> = side.iter().zip(sine(1000.0, 1.2)).map(|(s, v)| (s + v.0 * 0.17 * voice, s * right + v.0 * 0.17 * voice)).collect();
                        let b = run(&Surround { speakers, amount: 100, echo: 0, ..of(kind) }, &a);
                        let level = |x: &[(f32, f32)], hz: f32| {
                            let (l, r): (Vec<f32>, Vec<f32>) = x[RATE as usize..].iter().copied().unzip();
                            10f32.powf(note(&l, hz) / 10.0) + 10f32.powf(note(&r, hz) / 10.0)
                        };
                        let v = hz.map(|h| db(level(&b, h), level(&a, h)));
                        println!("{kind:?} speakers {speakers} {what}, voice at {voice}: {v:.1?} dB");
                        if v.iter().any(|v| *v < -4.0) { bad.push((kind, speakers, what, voice, v)) }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{} {bad:?}", bad.len());
    }

    #[test]
    fn a_quiet_song_after_a_loud_one_is_as_loud_as_alone() {
        for kind in [Kind::Cathedral, Kind::OpenAir, Kind::SmallRoom] {
            let (loud, quiet) = (music(3.0, 1.0), music(11.0, 0.0));
            let quiet: Vec<_> = quiet.iter().map(|x| (x.0 * 0.1, x.1 * 0.1)).collect();
            let alone = run(&of(kind), &quiet);
            let both: Vec<_> = loud.iter().chain(&quiet).copied().collect();
            let after = run(&of(kind), &both);
            let end = |a: &[(f32, f32)]| power(&a[a.len() - 2 * RATE as usize..], |x| x.0) + power(&a[a.len() - 2 * RATE as usize..], |x| x.1);
            let v = db(end(&after), end(&alone));
            println!("{kind:?}: {v:.2} dB");
            assert!(v.abs() < 0.5, "{kind:?} {v}");
        }
    }

    #[test]
    fn halls_survive_the_sum_of_both_speakers() {
        let (one, two) = (music(2.0, 0.0), music(2.0, 1.0));
        let sounds: [(&str, Vec<(f32, f32)>); 4] = [("song", song(2.0)), ("middle", one.clone()), ("left only", one.iter().map(|x| (x.0, 0.0)).collect()), ("nothing in common", two)];
        for kind in HALL {
            for (what, a) in &sounds {
                for echo in [25, 100] {
                    let b = run(&Surround { speakers: true, echo, ..of(kind) }, a);
                    let v = db(power(&b[24000..], |x| x.0 + x.1), power(&a[24000..], |x| x.0 + x.1));
                    println!("{kind:?} echo {echo} {what}: {v:.1} dB in the room");
                    assert!(v > -3.0 && v < 3.0, "{kind:?} {what} {v}");
                }
            }
        }
    }

    #[test]
    fn echo_begins_on_its_side_and_lasts_as_it_should() {
        let mut last = Vec::new();
        for kind in HALL {
            for right in [false, true] {
                let mut a: Vec<_> = music(0.3, 0.0).iter().map(|x| if right { (0.0, x.0) } else { (x.0, 0.0) }).collect();
                let end = a.len();
                // The right side only says on which side it begins.
                a.resize(end + if right { 6000 } else { RATE as usize * 4 }, (0.0, 0.0));
                let with = run(&of(kind), &a);
                let without = run(&Surround { echo: 0, ..of(kind) }, &a[..end + 6000]);
                let own = |x: &(f32, f32)| if right { x.1 } else { x.0 };
                let other = |x: &(f32, f32)| if right { x.0 } else { x.1 };
                let tail = &with[end + 500..end + 6000];
                let side = db(power(tail, own), power(tail, other));
                assert!(side > 1.0, "{kind:?} {side}");
                assert!(db(both(&without[end + 500..]), both(tail)) < -40.0, "{kind:?} rings without echo");
                println!("{kind:?} right {right}: {side:.1} dB more on its side");
                if right { continue }
                // The time until it is 40 dB weaker than at first.
                let first = both(&with[end + 500..end + 2900]);
                let time = with[end + 500..].chunks(2400).position(|c| db(both(c), first) < -40.0).unwrap_or(99) as f32 * 0.05;
                println!("{kind:?}: 40 dB down after {time:.2} s");
                last.push(time);
            }
        }
        let [small, .., hall, church, open, front] = last[..] else { panic!() };
        assert!(small < 0.4 && hall > 0.9 && church > 1.5 * hall && open < 0.8 && front < 0.9, "{last:?}");
    }

    #[test]
    fn a_song_comes_back_as_loud_after_a_break() {
        let mut a = music(3.0, 0.4);
        a[RATE as usize..RATE as usize * 2].fill((0.0, 0.0));
        for kind in HALL {
            for speakers in [false, true] {
                let b = run(&Surround { speakers, ..of(kind) }, &a);
                let v = [0, 1, 2].map(|i| { let at = RATE as usize * 2 + i * 4800; db(both(&b[at..at + 4800]), both(&a[at..at + 4800])) });
                println!("{kind:?} speakers {speakers}: {v:.1?} dB");
                assert!(v.iter().all(|v| v.abs() < 2.5), "{kind:?} {v:?}");
            }
        }
    }

    #[test]
    fn new_settings_do_not_click() {
        let a: Vec<_> = sine(60.0, 1.0).iter().zip(sine(1300.0, 1.0)).map(|(a, b)| (a.0 * 0.5 + b.0 * 0.5, a.1 * 0.5 - b.1 * 0.5)).collect();
        let own = step(&a);
        for kind in ALL {
            for speakers in [false, true] {
                let mut d = Spatial::new(RATE);
                let mut s = Surround { speakers, ..of(kind) };
                d.set(&s);
                let b: Vec<_> = a.iter().enumerate().map(|(i, &(l, r))| {
                    if i % 2400 == 0 {
                        let v = if i % 4800 == 0 { 0 } else { 100 };
                        (s.distance, s.bass, s.tone) = (v, 100 - v, v);
                        d.set(&s);
                    }
                    d.process(l, r)
                }).collect();
                let most = run(&Surround { speakers, distance: 0, bass: 0, ..of(kind) }, &a);
                println!("{kind:?} speakers {speakers}: step {:.3}, {:.3} at rest, the sound's own {own:.3}", step(&b), step(&most));
                assert!(step(&b) < own.max(step(&most)) + 0.05, "{kind:?}");
            }
        }
    }

    #[test]
    fn a_hall_has_memory_only_while_it_is_on() {
        for rate in [8000, 48000, 192000, 384000] {
            let mut d = Spatial::new(rate);
            let plain = d.bytes();
            assert!(plain <= 150 * 1024, "{plain}");
            let mut go = |kind, amount| {
                d.set(&Surround { amount, ..of(kind) });
                (0..rate / 10).for_each(|_| { d.process(0.1, 0.2); });
                d.bytes()
            };
            let most = HALL.map(|k| go(k, 70)).into_iter().max().unwrap();
            println!("{rate} Hz: {plain} bytes, {most} in a hall");
            assert!(most > plain && most < 2_000_000);
            assert_eq!([go(Kind::ThreeD, 70), go(Kind::Cathedral, 70), go(Kind::Off, 70), go(Kind::Cathedral, 70), go(Kind::Cathedral, 0)], [plain, most, plain, most, plain]);
        }
        // Changed again before the memory is there, and ended at any time.
        for n in 0..200 {
            let mut d = Spatial::new(8000);
            for k in 0..n % 7 {
                d.set(&of(if k % 2 == 0 { Kind::Club } else { Kind::Off }));
                (0..n).for_each(|_| { let o = d.process(0.1, 0.1); assert!(o.0.is_finite()); });
            }
        }
    }

    #[test]
    fn fast_enough() {
        let d = Spatial::new(RATE);
        println!("{} bytes at {RATE} Hz, {} at 192 kHz", d.bytes(), Spatial::new(192000).bytes());
        let (loud, quiet) = (music(2.0, 0.5), vec![(0.0, 0.0); RATE as usize * 2]);
        for (what, a) in [("music", &loud), ("silence after music", &quiet)] {
            for (kind, name, _) in KINDS {
                let mut s = Surround { turn: 3.0, echo: 100, ..of(kind) };
                s.spots.iter_mut().for_each(|p| p.motion = Motion::Circle);
                let mut d = Spatial::new(RATE);
                d.set(&s);
                loud.iter().for_each(|&(l, r)| { d.process(l, r); });
                // The best of several parts: other programs take time as well.
                let ns = a.chunks(4800).map(|a| {
                    let (from, mut sum) = (std::time::Instant::now(), 0f32);
                    for &(l, r) in a {
                        let o = d.process(l, r);
                        sum += o.0 - o.1;
                    }
                    std::hint::black_box(sum);
                    from.elapsed().as_nanos() as f32 / a.len() as f32
                }).fold(f32::MAX, f32::min);
                println!("{what}, {name}: {ns:.0} ns per frame");
                assert!(cfg!(debug_assertions) || ns < 450.0, "{name} {ns}");
            }
        }
    }
}
