//! For practising: a part of a song again and again, slower or faster with the same pitch, higher or lower at the same speed.
//! It sits between the buffer and the speakers, so places in the buffer stay places in the song.
use crate::audio::RATE;
use std::collections::VecDeque;
use std::sync::OnceLock;

/// One moment of sound: left and right.
pub type Frame = [f32; 2];

/// Percent of the song's own speed.
pub const SPEEDS: std::ops::RangeInclusive<i32> = 50..=150;
/// Half steps up or down.
pub const STEPS: std::ops::RangeInclusive<i32> = -6..=6;
/// Parts up to this long are kept in memory and start again without a gap: 45 seconds are 8 MB. Longer ones jump back.
pub const KEPT: usize = RATE as usize * 45;
/// The end of a part goes over into its start within 5 ms.
const JOIN: usize = RATE as usize / 200;

// ---- speed and pitch ----

/// Frames from one cut to the next, of which the first LAP go over from the old place to the new one.
const PIECE: usize = 1792;
const LAP: usize = 768;
/// So far from its ideal place a cut may be, to find sound that fits: a whole swing of a 43 Hz note.
const SEEK: usize = 512;
/// Within 6 ms of its ideal place the sound runs on without a cut.
const LOOSE: f64 = 256.0;
/// The sound never gets further than this from its ideal place.
const FAR: usize = 4096;

// A hit, like that of a drum, must be heard once: a cut back over it plays it twice, a cut ahead over it leaves it out.
// So cuts are made before or after it, and the sound catches up there.

/// Sound is searched for hits in blocks of this many frames. A hit is this much louder than the blocks before it.
const BLOCK: usize = 64;
const RISE: f32 = 2.5;
const BEFORE: usize = 18;
/// Hits are looked for so far ahead.
const AHEAD: usize = 4096;
/// A cut ends this long before a hit, and after one it waits this long: 2 and 9 ms.
const CLEAR: usize = 96;
const RING: usize = 384;
/// The furthest a cut goes, and the shortest: a hit could be heard twice in its own echo.
const MOST: usize = 2400;
const LEAST: usize = 256;
/// So far from its ideal place the sound no longer waits for hits to pass.
const LOST: i64 = 3000;
/// Near hits there are fewer places for a cut. When even the best one fits worse than this, a held note would dip for a moment, so the
/// cut waits. Further off than the first of these places it becomes less strict, and at the second one it takes what there is.
const FITS: f32 = 0.7;
const WAITS: [f64; 2] = [1000.0, 2000.0];
/// Frames that one frame between two others is made of, and the places between two frames that are worked out beforehand.
const TAPS: usize = 32;
const HALF: usize = TAPS / 2;
const PHASES: usize = 128;

/// Changes the speed of sound and keeps its pitch, or the other way round. Works alone: give it the sound through `pull` and
/// call `set` as often as you like while it runs; a change is heard within 25 ms and never clicks, so tempos can glide. Around
/// drums it can be beside its place for a moment: for the listener up to 139 ms at speed 0.5 with very dense hits, up to 85 ms at
/// 0.7; see `beside`. It reads about 0.1 s ahead.
/// At speed 1 and 0 half steps the sound passes bit for bit. `run` takes no memory and never waits.
pub struct Stretch {
    speed: f64,
    /// Pitch as a factor: now, and where it glides to.
    ratio: f64,
    goal: f64,
    /// Which filter belongs to `ratio`.
    tone: usize,
    /// Sound that was pulled. It is read at `c`, and ideally would be at `t`.
    b: Vec<Frame>,
    c: usize,
    t: f64,
    /// Frames until the next cut may be made.
    run: usize,
    /// So much of `b` was searched for hits, and where each of them begins and was last loud. A hit can lie before `b`.
    searched: usize,
    hits: Vec<(i64, i64)>,
    /// How loud the last blocks were: the sound, and its high notes.
    loud: [[f32; 2]; BEFORE],
    blocks: usize,
    /// Sound with its new length, read at `m` and `part` of a frame. The frames before `m` are still needed for the pitch.
    mid: Vec<Frame>,
    m: usize,
    part: f64,
}

/// Filters for reading between frames: one for each half step up, which would otherwise fold the highest notes down.
fn filters() -> &'static [f32] {
    static ALL: OnceLock<Vec<f32>> = OnceLock::new();
    ALL.get_or_init(|| {
        use std::f64::consts::PI;
        let mut all = Vec::with_capacity(7 * (PHASES + 1) * TAPS);
        for step in 0..7 {
            let top = if step == 0 { 1.0 } else { 0.97 / (step as f64 / 12.0).exp2() };
            for p in 0..=PHASES {
                let row: [f64; TAPS] = std::array::from_fn(|k| {
                    let x = k as f64 - (HALF - 1) as f64 - p as f64 / PHASES as f64;
                    let sinc = if x == 0.0 { top } else { (PI * x * top).sin() / (PI * x) };
                    let w = (x / HALF as f64).clamp(-1.0, 1.0) * PI;
                    sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
                });
                let sum: f64 = row.iter().sum();
                all.extend(row.map(|v| (v / sum) as f32));
            }
        }
        all
    })
}

/// How alike two pieces are. Left and right count together, so they always move together.
fn dot(a: &[Frame], b: &[Frame]) -> f32 {
    let (a, b) = (a.as_flattened().as_chunks::<8>(), b.as_flattened().as_chunks::<8>());
    let mut sum = [0f32; 8];
    for (x, y) in a.0.iter().zip(b.0) {
        for i in 0..8 {
            sum[i] += x[i] * y[i];
        }
    }
    sum.iter().sum::<f32>() + a.1.iter().zip(b.1).map(|(x, y)| x * y).sum::<f32>()
}

/// Every four frames as one.
fn coarse(from: &[Frame], to: &mut [Frame]) {
    for (f, o) in from.as_chunks::<4>().0.iter().zip(to) {
        *o = [0, 1].map(|c| f[0][c] + f[1][c] + f[2][c] + f[3][c]);
    }
}

impl Stretch {
    pub fn new() -> Stretch {
        filters();
        let mut mid = Vec::with_capacity(8192);
        mid.resize(HALF, [0.0; 2]);
        Stretch { speed: 1.0, ratio: 1.0, goal: 1.0, tone: 0, b: Vec::with_capacity(16384), c: 0, t: 0.0, run: 0, searched: 0, hits: Vec::with_capacity(80), loud: [[0.0; 2]; BEFORE], blocks: 0, mid, m: HALF, part: 0.0 }
    }

    /// The same as `set` before the first sound: nothing glides.
    pub fn begin(&mut self, speed: f64, half_steps: f64) {
        self.set(speed, half_steps);
        self.glide(f64::MAX);
    }

    /// Speed as a factor (1 is the song's own) from 0.5 to 1.5 and 2% more, pitch in half steps from -6 to 6. The buffers hold no more.
    pub fn set(&mut self, speed: f64, half_steps: f64) {
        self.set_speed(speed);
        self.goal = (half_steps.clamp(*STEPS.start() as f64, *STEPS.end() as f64) / 12.0).exp2();
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.clamp(*SPEEDS.start() as f64 / 102.0, *SPEEDS.end() as f64 / 98.0);
    }

    #[cfg(test)]
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Speed and pitch are the song's own.
    fn plain(&self) -> bool {
        self.speed == 1.0 && self.ratio == 1.0 && self.goal == 1.0 && self.part == 0.0
    }

    /// Frames that were pulled and not used yet.
    pub fn held(&self) -> usize {
        self.b.len() - self.c
    }

    /// How many frames of the source the place that is heard lies behind the last one that was pulled, when so many frames that were made
    /// are still on their way.
    pub fn behind(&self, inside: usize) -> usize {
        let wait = (self.mid.len() - self.m.min(self.mid.len())) as f64 * self.speed / self.ratio;
        (self.b.len() as f64 - self.t + wait + inside as f64 * self.speed).round().max(0.0) as usize
    }

    /// How far the sound is from its ideal place now, in frames of the source: more than 0 when it is ahead. For mixing beat on beat.
    #[allow(dead_code)]
    pub fn beside(&self) -> f64 {
        self.c as f64 - self.t
    }

    /// Nothing is left that could be heard.
    pub fn dry(&self) -> bool {
        self.held() == 0 && self.m >= self.mid.len()
    }

    /// Fill `out`. `pull` writes the next frames of the source and says how many; 0 when there are none now.
    /// Returns how many frames were made; fewer than asked for only when the source had no more.
    pub fn run(&mut self, out: &mut [Frame], mut pull: impl FnMut(&mut [Frame]) -> usize) -> usize {
        let mut n = 0;
        while n < out.len() {
            let left = self.mid.len().saturating_sub(self.m);
            if self.ratio != 1.0 || self.goal != 1.0 || self.part != 0.0 {
                if left <= HALF + 2 && self.cut(&mut pull) {
                    continue;
                }
                // Without more sound the last frames are played as if silence followed.
                if left == 0 {
                    break;
                }
                out[n] = self.between();
                n += 1;
                self.onward();
            } else if left > 0 {
                let k = left.min(out.len() - n);
                out[n..n + k].copy_from_slice(&self.mid[self.m..self.m + k]);
                self.m += k;
                n += k;
            } else if self.speed == 1.0 {
                // Untouched, straight from the source.
                let k = self.held().min(out.len() - n);
                let k = if k > 0 {
                    out[n..n + k].copy_from_slice(&self.b[self.c..self.c + k]);
                    self.c += k;
                    k
                } else {
                    self.b.clear();
                    self.c = 0;
                    self.forget();
                    pull(&mut out[n..])
                };
                (self.t, self.run) = (self.c as f64, 0);
                if k == 0 {
                    break;
                }
                self.recall(&out[n..n + k]);
                n += k;
            } else if !self.cut(&mut pull) {
                break;
            }
        }
        n
    }

    /// Keep the last frames that were heard: a change of pitch goes on from them.
    fn recall(&mut self, heard: &[Frame]) {
        self.mid.extend_from_slice(&heard[heard.len().saturating_sub(HALF)..]);
        self.mid.drain(..self.mid.len() - HALF);
        self.m = HALF;
    }

    fn glide(&mut self, most: f64) {
        if self.ratio != self.goal {
            let d = self.goal - self.ratio;
            self.ratio = if d.abs() <= most { self.goal } else { self.ratio + most.copysign(d) };
            self.tone = (12.0 * self.ratio.log2() - 0.01).ceil().clamp(0.0, 6.0) as usize;
        }
    }

    /// The next place in `mid`.
    fn onward(&mut self) {
        // 20 ms for the widest change.
        self.glide(0.0006);
        if self.ratio == 1.0 && self.goal == 1.0 {
            // Slide to a whole frame, far too slowly to be heard. From there on the sound is untouched.
            self.part += 0.002f64.min(1.0 - self.part);
            self.m += 1;
        } else {
            self.part += self.ratio;
        }
        let whole = (self.part + 1e-9).floor();
        self.m += whole as usize;
        self.part = (self.part - whole).max(0.0);
        if self.part < 1e-9 {
            self.part = 0.0;
        }
    }

    /// The sound between two frames of `mid`.
    fn between(&self) -> Frame {
        let p = self.part * PHASES as f64;
        let (row, k) = (p as usize, p.fract() as f32);
        let at = (self.tone * (PHASES + 1) + row) * TAPS;
        let (a, b) = filters()[at..at + 2 * TAPS].split_at(TAPS);
        let mut o = [0.0; 2];
        for (i, x) in self.mid[self.m + 1 - HALF..].iter().take(TAPS).enumerate() {
            let w = a[i] + (b[i] - a[i]) * k;
            o[0] += x[0] * w;
            o[1] += x[1] * w;
        }
        o
    }

    /// Have so many frames in `b`.
    fn have(&mut self, n: usize, pull: &mut impl FnMut(&mut [Frame]) -> usize) -> bool {
        while self.b.len() < n {
            let was = self.b.len();
            self.b.resize(n, [0.0; 2]);
            let got = pull(&mut self.b[was..]);
            self.b.truncate(was + got);
            if got == 0 {
                return false;
            }
        }
        true
    }

    /// What was found in `b` after the place that is read isn't true any more.
    fn forget(&mut self) {
        self.hits.retain(|h| h.0 < self.c as i64);
        self.searched = self.searched.min(self.c);
        if self.searched == 0 {
            self.blocks = 0;
        }
    }

    /// Look for hits in what was pulled.
    fn search(&mut self) {
        for b in self.b[self.searched..].as_chunks::<BLOCK>().0 {
            let mut now = [0f32; 2];
            let mut last = if self.searched > 0 { self.b[self.searched - 1] } else { b[0] };
            for f in b {
                for c in 0..2 {
                    now[0] += f[c] * f[c];
                    now[1] += (f[c] - last[c]) * (f[c] - last[c]);
                }
                last = *f;
            }
            let before = &self.loud[..self.blocks.min(BEFORE)];
            // Not in what is hardly heard, and not before there is anything to compare with.
            let hit = self.blocks >= 4 && [1e-6, 1e-7].iter().enumerate().any(|(i, least)| now[i] > RISE * before.iter().fold(0.0, |m, l| l[i].max(m)) + least * (2 * BLOCK) as f32);
            let at = self.searched as i64;
            if hit {
                let full = self.hits.len() == self.hits.capacity();
                match self.hits.last_mut() {
                    Some(h) if full || at - h.1 <= RING as i64 => h.1 = at,
                    _ => self.hits.push((at, at)),
                }
            }
            self.loud[self.blocks % BEFORE] = now;
            // Counts on from where every place has been filled.
            self.blocks = if self.blocks + 1 < 2 * BEFORE { self.blocks + 1 } else { BEFORE };
            self.searched += BLOCK;
        }
    }

    /// The last hit before this place, and the first one from there on.
    fn around(&self, at: usize) -> (Option<i64>, Option<i64>) {
        let i = self.hits.partition_point(|h| h.0 < at as i64);
        (i.checked_sub(1).map(|i| self.hits[i].0), self.hits.get(i).map(|h| h.0))
    }

    /// No hit is near.
    fn steady(&self, at: usize) -> bool {
        let (last, next) = self.around(at);
        last.is_none_or(|l| at as i64 - l > 2 * AHEAD as i64) && next.is_none_or(|n| n > (at + AHEAD) as i64)
    }

    /// How well a cut has to fit here. In steady sound there is always a place.
    fn must_fit(&self) -> f32 {
        let [from, to] = WAITS;
        if self.steady(self.c) { 0.0 } else { FITS * ((to - self.beside().abs()) / (to - from)).clamp(0.0, 1.0) as f32 }
    }

    /// Where the sound may go on with a cut made now: from, to, and the best place for it. None when it is better to wait.
    fn plan(&self, pace: f64) -> Option<(usize, usize, usize)> {
        const S: i64 = SEEK as i64;
        let (c, t) = (self.c as i64, self.t);
        let off = c as f64 - t;
        // The middle of the next piece belongs at its ideal place, so its ends are equally far from theirs.
        let mut ideal = t + PIECE as f64 * (pace - 1.0) / 2.0;
        let (lo, hi);
        if self.steady(self.c) {
            if off.abs() <= LOOSE {
                return None;
            }
            ideal = ideal.max(0.0);
            (lo, hi) = (ideal as i64 - S, ideal as i64 + S);
        } else {
            let (mut last, mut next) = self.around(self.c);
            next = next.filter(|n| *n as f64 <= t.max(c as f64) + AHEAD as f64);
            if off.abs() > LOST as f64 {
                (last, next) = (None, None);
            }
            let (last, next) = (last.unwrap_or(i64::MIN / 4), next.unwrap_or(i64::MAX / 4));
            // The last place where a cut is over before the next hit.
            let end = next - (CLEAR + LAP) as i64;
            if c > end {
                return None;
            }
            // How far off the sound would be at the next hit without a cut.
            let then = off + (next - c) as f64 * (1.0 - pace);
            if pace < 1.0 {
                // So near to a hit the cut is made that brings the hit to its place.
                if end - c < 128 {
                    if then <= LOOSE {
                        return None;
                    }
                    ideal = (next as f64 - (next as f64 - t) / pace).max((c - MOST as i64 - 100) as f64);
                } else if off <= LOOSE {
                    return None;
                }
                let first = (ideal as i64 - S).max(last + RING as i64).max(0);
                ideal = ideal.max((c - MOST as i64) as f64);
                hi = (ideal as i64 + S).max(first + S).min(c - (LEAST as i64).max(((c as f64 - ideal) * 0.6) as i64));
                lo = first.max(hi - 2 * S);
            } else {
                if c < last + RING as i64 {
                    return None;
                }
                let (need, have) = (pace * (CLEAR + LAP) as f64, next as f64 - t);
                if (need..need + 128.0 * pace + 1.0).contains(&have) && then < -LOOSE {
                    ideal = next as f64 - have / pace;
                } else if off >= -LOOSE {
                    return None;
                }
                let to = (ideal as i64 + S).min(end);
                let from = (ideal as i64 - S).min(to - S);
                ideal = ideal.min((c + MOST as i64) as f64);
                lo = from.max(c + (LEAST as i64).max(((ideal - c as f64) * 0.6) as i64));
                hi = to.min(lo + 2 * S);
            }
            if hi < lo {
                return None;
            }
        }
        let lo = lo.max(0);
        Some((lo as usize, hi as usize, (ideal as i64).clamp(lo, hi) as usize))
    }

    /// Put more sound into `mid`. False when there is none.
    fn cut(&mut self, pull: &mut impl FnMut(&mut [Frame]) -> usize) -> bool {
        if self.m > 2048 {
            let done = self.m.min(self.mid.len()) - HALF;
            self.mid.drain(..done);
            self.m -= done;
        }
        let old = self.c.saturating_sub(MOST + SEEK + 200).min((self.t as usize).saturating_sub(SEEK + PIECE / 2 + 8));
        if old > FAR / 2 {
            self.b.drain(..old);
            self.c -= old;
            self.t -= old as f64;
            if self.searched < old {
                (self.searched, self.blocks) = (old, 0);
            }
            self.searched -= old;
            self.hits.iter_mut().for_each(|h| (h.0, h.1) = (h.0 - old as i64, h.1 - old as i64));
            self.hits.retain(|h| h.0 > -2 * AHEAD as i64);
        }
        let pace = self.speed / self.ratio;
        if (pace - 1.0).abs() < 1e-9 {
            (self.t, self.run) = (self.c as f64, 0);
        } else if self.run == 0 {
            self.t = self.t.clamp(self.c as f64 - FAR as f64, (self.c + FAR) as f64).max(0.0);
            self.have(self.c.max(self.t as usize) + AHEAD + BLOCK, pull);
            self.search();
            let plan = self.plan(pace).filter(|p| p.1.max(self.c) + LAP <= self.b.len());
            if let Some((p, like)) = plan.map(|(lo, hi, ideal)| self.best(lo, hi, ideal)).filter(|b| b.1 >= self.must_fit()) {
                for i in 0..LAP {
                    let k = (i as f32 + 0.5) / LAP as f32;
                    let new = k * k * (3.0 - 2.0 * k);
                    let old = 1.0 - new;
                    // As loud as before, however much or little the two are alike.
                    let g = 1.0 / (new * new + old * old + 2.0 * like * new * old).sqrt();
                    let (x, y) = (self.b[self.c + i], self.b[p + i]);
                    self.mid.push([0, 1].map(|c| (x[c] * old + y[c] * new) * g));
                }
                self.c = p + LAP;
                self.t += LAP as f64 * pace;
                self.have(self.c + AHEAD + BLOCK, pull);
                self.search();
                // Between hits there are more places for a cut, so that the next one comes at the right moment.
                self.run = if self.steady(self.c) { PIECE - LAP } else { (PIECE - LAP) / 2 };
                return true;
            }
        }
        let n = if self.run > 0 { self.run.min(512) } else { 128 };
        self.have(self.c + n, pull);
        let n = n.min(self.held());
        self.mid.extend_from_slice(&self.b[self.c..self.c + n]);
        self.c += n;
        self.t += n as f64 * pace;
        self.run = self.run.saturating_sub(n);
        if n == 0 {
            // All of it was played, so the place is the end.
            self.t = self.c as f64;
        }
        n > 0
    }

    /// The place between `lo` and `hi` whose sound goes on like the sound at `c`, and how alike they are, 0 to 1.
    fn best(&self, lo: usize, hi: usize, ideal: usize) -> (usize, f32) {
        const C: usize = LAP / 4;
        let now = &self.b[self.c..self.c + LAP];
        let (mut a, mut b) = ([[0f32; 2]; C], [[0f32; 2]; C + SEEK / 2]);
        coarse(now, &mut a);
        coarse(&self.b[lo..hi + LAP], &mut b);
        let like = |xy: f32, yy: f32| xy / (yy + 1e-6).sqrt();
        // Of places that fit equally well the nearest to the ideal one is taken.
        let far = 0.1 * dot(&a, &a).sqrt() / SEEK as f32;
        let mut top = (f32::MIN, lo);
        for i in 0..=(hi - lo) / 4 {
            let y = &b[i..i + C];
            let v = like(dot(&a, y), dot(y, y)) - far * ideal.abs_diff(lo + i * 4) as f32;
            if v > top.0 {
                top = (v, lo + i * 4);
            }
        }
        let near = top.1;
        top.0 = f32::MIN;
        for p in near.saturating_sub(4).max(lo)..=(near + 4).min(hi) {
            let y = &self.b[p..p + LAP];
            let v = like(dot(now, y), dot(y, y));
            if v > top.0 {
                top = (v, p);
            }
        }
        let x = dot(now, now);
        (top.1, if x < 1e-6 { 1.0 } else { (top.0 / x.sqrt()).clamp(0.0, 1.0) })
    }
}

// ---- a part again and again ----

/// What the key for a part does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Start,
    End,
    Off,
}

/// Parts are kept in 16 bits, with room for peaks twice as loud as a song may be. What is lost by it is 95 dB below the music.
type Small = [i16; 2];
fn small(f: &Frame) -> Small {
    f.map(|v| (v * 16384.0).round() as i16)
}
fn large(f: &Small) -> Frame {
    f.map(|v| v as f32 / 16384.0)
}

/// A part of a song, in frames.
pub struct Part {
    from: u64,
    to: Option<u64>,
    /// Its sound, from the start as far as it was heard without a jump.
    kept: Vec<Small>,
    /// It is played from `kept`, and this frame is next.
    next: Option<usize>,
}

impl Part {
    fn whole(&self) -> bool {
        self.to.is_some_and(|to| self.kept.len() as u64 == to - self.from)
    }
}

/// The song as it is played: from the buffer, or from the part that is kept.
struct Tape {
    /// The frame of the song that is read next.
    at: u64,
    part: Option<Part>,
    /// A part that was let go. It is played to its end; there the buffer goes on.
    rest: Option<Part>,
    /// Frames read since the place last jumped back, and from which part it did; and all of them.
    since: usize,
    was: Option<(u64, u64)>,
    all: usize,
    /// What would have followed the end of the part.
    tail: [Frame; JOIN],
    /// The end of a part that isn't kept whole was read. Nothing more is, until the jump back.
    again: bool,
    /// The jump was asked for.
    told: bool,
}

impl Tape {
    /// The next frames, as many as there are.
    fn read(&mut self, sound: &mut VecDeque<f32>, out: &mut [Frame]) -> usize {
        let mut n = 0;
        while n < out.len() {
            let k = self.some(sound, &mut out[n..]);
            if k == 0 {
                break;
            }
            n += k;
        }
        n
    }

    fn some(&mut self, sound: &mut VecDeque<f32>, out: &mut [Frame]) -> usize {
        if self.again {
            return 0;
        }
        if let Some(p) = &mut self.part {
            if let Some(i) = p.next {
                let (n, join) = ((p.kept.len() - i).min(out.len()), JOIN.min(p.kept.len() / 2));
                out.iter_mut().zip(&p.kept[i..i + n]).for_each(|(o, f)| *o = large(f));
                for k in i..join.min(i + n) {
                    let w = (k + 1) as f32 / (join + 1) as f32;
                    out[k - i] = [0, 1].map(|c| self.tail[k][c] * (1.0 - w) + out[k - i][c] * w);
                }
                p.next = Some(i + n);
                self.at += n as u64;
                self.since += n;
                self.all += n;
                if i + n == p.kept.len() {
                    self.turn(sound);
                }
                return n;
            }
        }
        let n;
        if let Some((r, i)) = self.rest.as_mut().and_then(|r| r.next.map(|i| (r, i))) {
            n = (r.kept.len() - i).min(out.len());
            out.iter_mut().zip(&r.kept[i..i + n]).for_each(|(o, f)| *o = large(f));
            r.next = (i + n < r.kept.len()).then_some(i + n);
        } else {
            let end = self.part.as_ref().and_then(|p| p.to).filter(|to| *to > self.at).map_or(usize::MAX, |to| (to - self.at) as usize);
            n = out.len().min(sound.len() / 2).min(end);
            let mut from = sound.drain(..n * 2);
            out[..n].fill_with(|| [from.next().unwrap_or(0.0), from.next().unwrap_or(0.0)]);
        }
        self.keep(&out[..n]);
        self.at += n as u64;
        self.since += n;
        self.all += n;
        if let Some(p) = self.part.as_ref().filter(|p| n > 0 && p.to == Some(self.at)) {
            if p.whole() { self.turn(sound) } else { self.again = true }
        }
        n
    }

    /// Keep what belongs to the part. Room for it was made beforehand.
    fn keep(&mut self, got: &[Frame]) {
        let Some(p) = &mut self.part else { return };
        let next = p.from + p.kept.len() as u64;
        if (self.at..self.at + got.len() as u64).contains(&next) {
            let most = p.to.map_or(usize::MAX, |to| (to - next) as usize).min(p.kept.capacity() - p.kept.len());
            p.kept.extend(got[(next - self.at) as usize..].iter().take(most).map(small));
        }
    }

    /// Back to the start of the part.
    fn turn(&mut self, sound: &VecDeque<f32>) {
        let Some(p) = &mut self.part else { return };
        let join = JOIN.min(p.kept.len() / 2);
        for (i, t) in self.tail.iter_mut().take(join).enumerate() {
            // At the end of what there is, the sound goes back the way it came.
            *t = if sound.len() >= join * 2 { [sound[i * 2], sound[i * 2 + 1]] } else { large(&p.kept[p.kept.len() - 1 - i]) };
        }
        p.next = Some(0);
        self.was = p.to.map(|to| (p.from, to));
        self.at = p.from;
        self.since = 0;
    }

    /// The place so many frames before the next one. Never before the place where the song was entered: what came before was another one.
    fn back(&self, n: usize) -> u64 {
        let n = n.min(self.all);
        let over = n.saturating_sub(self.since) as u64;
        match self.was {
            Some((from, to)) if over > 0 => to - 1 - (over - 1) % (to - from),
            _ => self.at.saturating_sub(n as u64),
        }
    }
}

/// How one song is played: its place, its speed and pitch, and the part that is repeated.
pub struct Play {
    pub stretch: Stretch,
    tape: Tape,
    /// The tempo of a song that came in beat on beat, until it is its own again.
    pub glide: Option<crate::mix::Glide>,
    /// The song's own gain, so that it goes with it through every fade, mix and part.
    pub even: crate::even::Lift,
}

impl Play {
    pub fn new(at: u64) -> Play {
        Play { stretch: Stretch::new(), tape: Tape { at, part: None, rest: None, since: 0, was: None, all: 0, tail: [[0.0; 2]; JOIN], again: false, told: false }, glide: None, even: crate::even::Lift::new() }
    }

    /// Take the part over from before a jump in the same song.
    pub fn take_part(&mut self, before: &mut Play) {
        self.tape.part = before.tape.part.take().map(|mut p| {
            p.next = None;
            // A jump lands a little beside its place, so two pieces would not fit together.
            if !p.whole() {
                p.kept.clear();
            }
            p
        });
    }

    /// Another song comes, and this one fades out. What isn't heard of its parts is given back.
    pub fn leave(&mut self) -> [Option<Part>; 2] {
        let t = &mut self.tape;
        [t.part.take_if(|p| p.next.is_none()), t.rest.take_if(|r| r.next.is_none())]
    }

    /// How many parts take memory here, and whether one of them is the part that is marked now.
    pub fn parts(&self) -> (usize, bool) {
        let has = |p: &Option<Part>| p.as_ref().is_some_and(|p| p.kept.capacity() > 0);
        (has(&self.tape.part) as usize + has(&self.tape.rest) as usize, has(&self.tape.part))
    }

    /// Fill `out` from the song's buffer; silence where it has nothing.
    pub fn run(&mut self, sound: &mut VecDeque<f32>, out: &mut [f32]) {
        let out = out.as_chunks_mut::<2>().0;
        if let Some(g) = &mut self.glide {
            let speed = g.next(out.len());
            self.stretch.set_speed(speed);
            if speed == 1.0 {
                self.glide = None;
            }
        }
        let n = self.stretch.run(out, |b| self.tape.read(sound, b));
        self.even.run(&mut out[..n]);
        out[n..].fill([0.0; 2]);
    }

    /// The frame of the song that is heard when so many frames that were played already still have to come out.
    pub fn place(&self, inside: usize) -> u64 {
        self.tape.back(self.stretch.behind(inside))
    }

    /// It passes as it is, without a change of speed or pitch and without a part, so a place in it can be met to the sample.
    pub fn plain(&self) -> bool {
        self.glide.is_none() && self.stretch.plain() && self.tape.part.is_none() && self.resting() == 0
    }

    /// The frame that is taken from the buffer next.
    pub fn next_frame(&self) -> u64 {
        self.tape.at
    }

    /// Sound from memory is heard.
    pub fn repeats(&self) -> bool {
        self.round() || self.resting() > 0
    }

    /// The part comes from memory, so it goes on whatever the buffer does.
    fn round(&self) -> bool {
        self.tape.part.as_ref().is_some_and(|p| p.next.is_some())
    }

    fn resting(&self) -> usize {
        self.tape.rest.as_ref().map_or(0, |r| r.next.map_or(0, |i| r.kept.len() - i))
    }

    /// Nothing is left here but what the buffer holds.
    pub fn dry(&self) -> bool {
        !self.round() && self.resting() == 0 && self.stretch.dry()
    }

    /// Seconds until the sound that is here is over, with so many frames in the buffer. None when a part goes on for ever.
    pub fn left(&self, buffer: usize) -> Option<f32> {
        (!self.round()).then(|| ((self.stretch.behind(0) + self.resting() + buffer) as f64 / self.stretch.speed / RATE as f64) as f32)
    }

    /// Start or end a part here, or let it go. `room` is for its sound. Says where to jump when its sound isn't all here,
    /// and gives back what is no longer needed, to be thrown away where time doesn't matter.
    pub fn mark(&mut self, m: Mark, sound: &mut VecDeque<f32>, mut room: Vec<Small>) -> (Option<u64>, Option<Part>) {
        let (held, t) = (self.stretch.held(), &mut self.tape);
        let here = t.back(held);
        match m {
            Mark::Start => {
                if t.part.as_ref().is_some_and(|p| p.next.is_some()) {
                    return (None, None);
                }
                if held <= t.since && held <= room.capacity() {
                    room.extend(self.stretch.b[self.stretch.c..].iter().map(small));
                }
                (None, t.part.replace(Part { from: here, to: None, kept: room, next: None }))
            }
            Mark::End => {
                let Some(p) = t.part.as_mut().filter(|p| p.to.is_none()) else { return (None, None) };
                let (a, b) = (p.from.min(here), p.from.max(here).max(p.from.min(here) + 1));
                let n = (b - a) as usize;
                let resting = t.rest.as_ref().is_some_and(|r| r.next.is_some());
                if a == p.from && p.kept.len() >= n && here == b && !resting && held <= t.since {
                    p.kept.truncate(n);
                    p.to = Some(b);
                    // What was taken out for later belongs after the part.
                    t.all -= held.min(t.all);
                    for f in self.stretch.b.drain(self.stretch.c..).rev() {
                        sound.push_front(f[1]);
                        sound.push_front(f[0]);
                    }
                    self.stretch.forget();
                    t.turn(sound);
                    return (None, None);
                }
                let mut kept = std::mem::take(&mut p.kept);
                kept.clear();
                if kept.capacity() < n {
                    std::mem::swap(&mut kept, &mut room);
                }
                let (keep, gone) = if n <= KEPT { (kept, room) } else { (Vec::new(), kept) };
                t.part = Some(Part { from: a, to: Some(b), kept: keep, next: None });
                (Some(a), Some(Part { from: 0, to: None, kept: gone, next: None }))
            }
            Mark::Off => {
                (t.again, t.told) = (false, false);
                match t.part.take() {
                    Some(p) if p.next.is_some() => (None, t.rest.replace(p)),
                    p => (None, p),
                }
            }
        }
    }

    /// A part that was marked before. `room` is for its sound, which is kept as it is heard. Says where to jump when the song is past it.
    pub fn set_part(&mut self, from: u64, to: Option<u64>, room: Vec<Small>) -> (Option<u64>, Option<Part>) {
        let (held, t) = (self.stretch.held(), &mut self.tape);
        let past = to.is_some_and(|to| to <= t.back(held) || to <= t.at);
        (t.again, t.told) = (false, false);
        (past.then_some(from), t.part.replace(Part { from, to: to.map(|to| to.max(from + 1)), kept: room, next: None }))
    }

    /// Start and end of the part in frames.
    pub fn part(&self) -> Option<(u64, Option<u64>)> {
        self.tape.part.as_ref().map(|p| (p.from, p.to))
    }

    /// Where to jump because the part has ended and isn't kept. Once, when all of it was heard.
    pub fn again(&mut self) -> Option<u64> {
        let from = self.tape.part.as_ref()?.from;
        let now = self.tape.again && !self.tape.told && self.stretch.dry();
        self.tape.told |= now;
        now.then_some(from)
    }

    /// Seconds until then. None when no jump will be needed.
    pub fn until_again(&self) -> Option<f64> {
        let t = &self.tape;
        let p = t.part.as_ref().filter(|p| p.next.is_none() && !t.told)?;
        let to = p.to.filter(|to| t.at < *to || t.again)?;
        // All of it is being kept right now.
        if p.kept.capacity() as u64 >= to - p.from && p.from + p.kept.len() as u64 >= t.at && !t.again {
            return None;
        }
        Some(((to - t.at) as f64 + self.stretch.behind(0) as f64) / self.stretch.speed / RATE as f64)
    }

    /// Bytes that the sound of parts takes.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        fn size<T>(v: &Vec<T>) -> usize {
            v.capacity() * size_of::<T>()
        }
        [&self.tape.part, &self.tape.rest].into_iter().flatten().map(|p| size(&p.kept)).sum()
    }

    /// As when a part is too long to be kept.
    #[cfg(test)]
    pub fn forget(&mut self) {
        if let Some(p) = &mut self.tape.part {
            p.kept = Vec::new();
        }
    }

    /// What isn't needed any more.
    pub fn sweep(&mut self) -> (Option<Part>, Vec<Small>) {
        let t = &mut self.tape;
        // Longer than is kept: it will have to jump.
        let full = t.part.as_mut().filter(|p| !p.whole() && p.next.is_none() && !p.kept.is_empty() && p.kept.len() == p.kept.capacity());
        (t.rest.take_if(|r| r.next.is_none()), full.map_or(Vec::new(), |p| std::mem::take(&mut p.kept)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SECOND: usize = RATE as usize;

    fn tone(hz: f64, secs: f64) -> Vec<Frame> {
        (0..(secs * RATE as f64) as usize).map(|i| [((i as f64 * hz / RATE as f64 * TAU).sin() * 0.5) as f32; 2]).collect()
    }
    /// Every frame is different.
    fn noise(n: usize) -> Vec<Frame> {
        let mut x = 1u32;
        (0..n).map(|_| [0; 2].map(|_: i32| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 8) as f32 / (1 << 24) as f32 - 0.5 })).collect()
    }
    /// All of `from`, in pieces as a sound device asks for them. `f` may change things before each piece.
    fn through(s: &mut Stretch, from: &[Frame], mut f: impl FnMut(&mut Stretch, usize)) -> Vec<Frame> {
        let (mut all, mut at, mut out) = (Vec::new(), 0, [[0.0; 2]; 441]);
        loop {
            f(s, all.len());
            let n = s.run(&mut out, |b| {
                let n = b.len().min(from.len() - at);
                b[..n].copy_from_slice(&from[at..at + n]);
                at += n;
                n
            });
            all.extend(&out[..n]);
            if n < out.len() {
                return all;
            }
        }
    }
    /// The note, from the time between the first and the last rise through zero.
    fn hz(v: &[Frame]) -> f64 {
        let ups: Vec<f64> = v.windows(2).enumerate().filter(|(_, w)| w[0][0] < 0.0 && w[1][0] >= 0.0).map(|(i, w)| i as f64 + (w[0][0] / (w[0][0] - w[1][0])) as f64).collect();
        (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * RATE as f64
    }
    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }
    /// The widest step between two samples.
    fn step(v: &[Frame]) -> f64 {
        v.windows(2).map(|w| (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs())).fold(0.0, f32::max) as f64
    }
    fn steepest(hz: f64) -> f64 {
        0.5 * TAU * hz / RATE as f64
    }

    #[test]
    fn another_speed_keeps_the_pitch_and_has_the_right_length() {
        for speed in [0.5, 0.75, 0.94, 1.06, 1.25, 1.5] {
            for note in [55.0, 110.0, 440.0, 3000.0] {
                let mut s = Stretch::new();
                s.begin(speed, 0.0);
                let out = through(&mut s, &tone(note, 4.0), |_, _| {});
                let (off, want) = (cents(hz(&out), note), 4.0 * SECOND as f64 / speed);
                assert!(off.abs() < 3.0, "{note} Hz at {speed}: {off:.2} cents");
                // The very last moment is played at the song's own speed.
                assert!((out.len() as f64 - want).abs() < 0.07 * SECOND as f64, "{note} Hz at {speed}: {} frames, not {want}", out.len());
                assert!(step(&out) < steepest(note) * 1.1 + 0.002, "{note} Hz at {speed}: a click of {:.4}", step(&out));
                let loud = out.iter().map(|f| f[0] as f64 * f[0] as f64).sum::<f64>() / out.len() as f64;
                assert!((loud / 0.125 - 1.0).abs() < 0.03, "{note} Hz at {speed}: loudness {loud}");
            }
        }
    }

    #[test]
    fn another_pitch_keeps_the_speed() {
        for half in [-6.0, -1.0, 1.0, 6.0] {
            for speed in [0.5, 1.0, 1.5] {
                let mut s = Stretch::new();
                s.begin(speed, half);
                let out = through(&mut s, &tone(440.0, 4.0), |_, _| {});
                let note = 440.0 * (half / 12.0f64).exp2();
                assert!(cents(hz(&out), note).abs() < 3.0, "{half} at {speed}: {:.2} cents", cents(hz(&out), note));
                assert!((out.len() as f64 - 4.0 * SECOND as f64 / speed).abs() < 0.1 * SECOND as f64, "{half} at {speed}: {}", out.len());
                assert!(step(&out[..out.len() - 100]) < steepest(note) * 1.1 + 0.002, "{half} at {speed}: a click");
            }
        }
        // Notes too high for the new pitch are left out, not folded down.
        let mut s = Stretch::new();
        s.begin(1.0, 6.0);
        let out = through(&mut s, &tone(19_000.0, 1.0), |_, _| {});
        let loud = (out.iter().map(|f| f[0] * f[0]).sum::<f32>() / out.len() as f32).sqrt();
        assert!(loud < 0.02, "{loud}");
    }

    #[test]
    fn untouched_at_its_own_speed() {
        let from = noise(50_000);
        let mut s = Stretch::new();
        s.begin(1.0, 0.0);
        assert_eq!(through(&mut s, &from, |_, _| {}), from);
        // After a change, and back again, too.
        for (speed, half) in [(0.8, 0.0), (1.0, 3.0), (1.3, -2.0)] {
            let (mut s, mut at) = (Stretch::new(), 0);
            let out = through(&mut s, &from, |s, n| {
                at = n;
                match n / 441 {
                    5 => s.set(speed, half),
                    40 => s.set(1.0, 0.0),
                    _ => {}
                }
            });
            assert!(at > 0 && out[..5 * 441] == from[..5 * 441]);
            let end = from.len().min(out.len()) / 4;
            assert_eq!(out[out.len() - end..], from[from.len() - end..], "{speed} {half}");
        }
    }

    #[test]
    fn changes_while_it_runs_make_no_click() {
        for note in [80.0, 440.0, 1500.0] {
            let mut s = Stretch::new();
            let out = through(&mut s, &tone(note, 12.0), |s, n| {
                let k = n / 441;
                match k {
                    // A tempo that glides, as when songs are mixed.
                    0..200 => s.set(1.0 + 0.06 * (k as f64 / 199.0), 0.0),
                    200..400 => s.set(1.06 - 0.06 * ((k - 200) as f64 / 199.0), 0.0),
                    _ => s.set([1.0, 0.5, 1.5, 0.75, 1.0, 1.25][k / 7 % 6], 0.0),
                }
            });
            assert!(step(&out) < steepest(note) * 1.15 + 0.002, "{note} Hz: {:.4}, not {:.4}", step(&out), steepest(note));
            assert!(cents(hz(&out), note).abs() < 3.0);
            let mut s = Stretch::new();
            let out = through(&mut s, &tone(note, 6.0), |s, n| s.set([1.0, 0.7, 1.0][n / 441 / 30 % 3], [0.0, 6.0, 0.0, -6.0, 1.0][n / 441 / 11 % 5]));
            assert!(step(&out[..out.len() - 100]) < steepest(note) * 1.415 * 1.15 + 0.002, "{note} Hz, pitch: {:.4}", step(&out));
        }
    }

    #[test]
    fn left_and_right_stay_together() {
        // The right side is the left one turned over: mixed to one they would be silent.
        let from: Vec<Frame> = tone(300.0, 2.0).iter().zip(noise(2 * SECOND)).map(|(a, n)| { let v = a[0] + n[0] * 0.2; [v, -v] }).collect();
        for (speed, half) in [(0.6, 0.0), (1.4, 0.0), (0.9, 4.0)] {
            let mut s = Stretch::new();
            s.begin(speed, half);
            assert!(through(&mut s, &from, |_, _| {}).iter().all(|f| (f[0] + f[1]).abs() < 1e-5));
        }
        let mut s = Stretch::new();
        s.begin(0.6, 0.0);
        let from: Vec<Frame> = tone(300.0, 2.0).iter().map(|f| [f[0], -f[1]]).collect();
        assert!(cents(hz(&through(&mut s, &from, |_, _| {})), 300.0).abs() < 3.0);
    }

    /// What songs that are mixed beat on beat need.
    #[test]
    fn beats_stay_where_they_belong() {
        for speed in [0.5, 0.75, 0.94, 1.06, 1.5] {
            // A beat every half second over a quiet chord.
            let beat = SECOND / 2;
            let mut from = tone(220.0, 10.0);
            for (i, f) in from.iter_mut().enumerate() {
                let k = (i % beat) as f32;
                let hit = if i > 1000 { (-k / 1500.0).exp() * (k * 0.012).cos() } else { 0.0 };
                *f = f.map(|v| v * 0.1 + hit * 0.8);
            }
            let mut s = Stretch::new();
            s.begin(speed, 0.0);
            let out = through(&mut s, &from, |_, _| {});
            let mut widest = 0.0f64;
            for i in 1..19 {
                let want = (i * beat) as f64 / speed;
                let near = want as usize - 4000..want as usize + 4000;
                let at = near.clone().find(|k| out[*k][0] > 0.45).unwrap_or(near.end);
                widest = widest.max((at as f64 - want).abs() / RATE as f64 * 1000.0);
            }
            println!("speed {speed}: beats at most {widest:.1} ms beside their place");
            let most = match speed {
                0.5 => 33.0,
                0.75 | 1.5 => 20.0,
                _ => 10.0,
            };
            assert!(widest < most, "{speed}: {widest}, not {most}");
        }
    }

    /// In the program itself it is several times faster.
    #[test]
    fn it_costs_little_and_takes_no_memory() {
        let from = noise(10 * SECOND);
        for (speed, half) in [(0.5, 0.0), (1.5, 0.0), (0.75, 3.0), (1.5, -6.0), (0.5, 6.0)] {
            let mut s = Stretch::new();
            s.begin(speed, half);
            let room = (s.b.capacity(), s.mid.capacity());
            let (mut pieces, mut last) = (Vec::new(), std::time::Instant::now());
            let t = last;
            let out = through(&mut s, &from, |_, _| {
                pieces.push(last.elapsed().as_secs_f64() * 1000.0);
                last = std::time::Instant::now();
            });
            pieces.sort_by(f64::total_cmp);
            let each = t.elapsed().as_secs_f64() * 1000.0 / (out.len() as f64 / RATE as f64);
            println!("speed {speed}, {half} half steps: {each:.2} ms for a second of sound; 10 ms of it took {:.2} ms, one in a hundred {:.2} ms", pieces[pieces.len() / 2], pieces[pieces.len() * 99 / 100]);
            assert_eq!(room, (s.b.capacity(), s.mid.capacity()));
            assert!(each < 100.0, "{each} ms");
        }
    }

    /// Kick, hat, snare, hat over a quiet chord, and where the snares and hats are.
    fn drums(gap: usize, chord: f32, kick: f32) -> (Vec<Frame>, Vec<usize>, Vec<usize>) {
        let mut from: Vec<Frame> = (0..12 * SECOND).map(|i| [[110.0, 220.0, 277.2, 330.0].map(|f| (i as f64 * f / RATE as f64 * TAU).sin() as f32).iter().sum::<f32>() * chord / 2.0; 2]).collect();
        let (any, mut snares, mut hats) = (noise(from.len()), Vec::new(), Vec::new());
        for i in 0..(from.len() - SECOND / 2) / gap {
            let at = i * gap + SECOND / 10;
            for k in 0..SECOND / 4 {
                let (s, r) = (k as f32 / RATE as f32, any[at + k][0] * 2.0);
                let v = match i % 4 {
                    0 => (TAU as f32 * (50.0 * s + 8.0 * (1.0 - (-s * 30.0).exp()))).sin() * (-s * 12.0).exp() * kick,
                    2 => r * (-s * 25.0).exp() * 0.5,
                    _ => (r - any[at + k + 1][0] * 2.0) * (-s * 120.0).exp() * 0.25,
                };
                from[at + k] = from[at + k].map(|x| x + v);
            }
            match i % 4 {
                0 => {}
                2 => snares.push(at),
                _ => hats.push(at),
            }
        }
        (from, snares, hats)
    }

    /// How many of these hits are missing, and how many are heard twice: their first 6 ms are looked for around their place.
    fn hits(from: &[Frame], out: &[Frame], at: &[usize], pace: f64) -> (usize, usize) {
        const W: usize = 264;
        let (mut lost, mut twice) = (0, 0);
        // Only the high notes: the end of a kick is louder than a hat.
        let high = |v: &[Frame]| -> Vec<Frame> { v.windows(2).map(|w| [0, 1].map(|c| w[1][c] - w[0][c])).collect() };
        let (from, out) = (high(from), high(out));
        for s in at {
            let first = &from[*s..s + W];
            let loud = dot(first, first);
            let a = ((*s as f64 / pace) as usize).saturating_sub(4400);
            let found: Vec<usize> = (a..(a + 8800).min(out.len() - W)).filter(|i| dot(first, &out[*i..i + W]) > 0.5 * loud).collect();
            match found[..] {
                [] => lost += 1,
                [a, .., b] if b - a > 100 => twice += 1,
                _ => {}
            }
        }
        (lost, twice)
    }

    #[test]
    fn every_drum_is_heard_once() {
        let mut bad = Vec::new();
        for (gap, chord) in [(SECOND / 4, 0.0), (SECOND / 4, 0.1), (SECOND / 8, 0.02)] {
            let (from, snares, hats) = drums(gap, chord, 0.8);
            // The last ones are another pitch: -6, -3, 3 and 6 half steps are made by these speeds.
            for (speed, most) in [(0.5, 10), (0.75, 0), (0.9, 0), (1.06, 0), (1.25, 0), (1.5, 10), (1.4142, 10), (1.1892, 0), (0.8409, 0), (0.7071, 10)] {
                let mut s = Stretch::new();
                s.begin(speed, 0.0);
                let out = through(&mut s, &from, |_, _| {});
                let ((l, t), (hl, ht)) = (hits(&from, &out, &snares, speed), hits(&from, &out, &hats, speed));
                println!("a hit every {} ms, chord {chord}, speed {speed}: snares lost {l} twice {t} of {}, hats lost {hl} twice {ht} of {}", gap * 1000 / SECOND, snares.len(), hats.len());
                if (l + t) * 100 > snares.len() * most || (hl + ht) * 100 > hats.len() * most {
                    bad.push((gap, chord, speed));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// A cut that doesn't fit makes two swings cancel each other.
    #[test]
    fn a_held_note_does_not_dip_beside_drums() {
        let mut bad = Vec::new();
        for (what, notes, loud) in [("bass", &[55.0][..], 0.3), ("chord", &[220.0, 277.18, 329.63][..], 0.12)] {
            for gap in [SECOND / 2, SECOND / 4, SECOND / 8] {
                let (mut from, snares, hats) = drums(gap, 0.0, 0.0);
                for (i, f) in from.iter_mut().enumerate() {
                    let v: f64 = notes.iter().map(|hz| (i as f64 * hz / RATE as f64 * TAU).sin() * loud).sum();
                    *f = f.map(|x| x * 0.5 + v as f32);
                }
                for speed in [0.5, 0.75, 0.9, 1.06, 1.25, 1.5] {
                    let mut s = Stretch::new();
                    s.begin(speed, 0.0);
                    let out = through(&mut s, &from, |_, _| {});
                    // The level of the first note, in pieces of 50 ms that overlap.
                    const W: usize = SECOND / 20;
                    let mut levels: Vec<f64> = (SECOND / 2..out.len() - SECOND).step_by(W / 8).map(|a| {
                        let (mut x, mut y) = (0.0, 0.0);
                        for (i, f) in out[a..a + W].iter().enumerate() {
                            let (p, w) = (i as f64 * notes[0] / RATE as f64 * TAU, 0.5 - 0.5 * (i as f64 / W as f64 * TAU).cos());
                            (x, y) = (x + f[0] as f64 * w * p.sin(), y + f[0] as f64 * w * p.cos());
                        }
                        x.hypot(y)
                    }).collect();
                    levels.sort_by(f64::total_cmp);
                    let dip = 20.0 * (levels[0] / levels[levels.len() / 2]).log10();
                    let ((l, t), (hl, ht)) = (hits(&from, &out, &snares, speed), hits(&from, &out, &hats, speed));
                    println!("{what}, a hit every {} ms, speed {speed}: deepest dip {dip:.1} dB; hits lost {} twice {}", gap * 1000 / SECOND, l + hl, t + ht);
                    if dip < -3.0 || l + t + hl + ht > 0 {
                        bad.push((what, gap, speed));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn it_takes_only_what_its_buffers_hold() {
        // Much more than the program asks for, and drums, which move the cuts furthest.
        let (from, ..) = drums(SECOND / 8, 0.1, 0.8);
        for (speed, half) in [(0.01, 12.0), (100.0, -40.0), (0.5, 6.0), (1.5, -6.0)] {
            let mut s = Stretch::new();
            s.begin(speed, half);
            let room = (s.b.capacity(), s.mid.capacity());
            let mut most = 0;
            through(&mut s, &from, |s, _| most = most.max(s.b.len()));
            println!("{speed}, {half}: at most {most} frames");
            assert_eq!(room, (s.b.capacity(), s.mid.capacity()), "{speed}, {half}: it took memory");
            assert!((0.49..=1.54).contains(&s.speed()));
        }
    }

    // ---- parts ----

    struct Song {
        all: Vec<Frame>,
        at: usize,
        ring: VecDeque<f32>,
        play: Play,
    }

    /// Parts are kept in 16 bits.
    fn same(a: &[Frame], b: &[Frame]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) < 1.0 / 32_000.0)
    }

    impl Song {
        fn new(all: Vec<Frame>) -> Song {
            Song { all, at: 0, ring: VecDeque::new(), play: Play::new(0) }
        }
        /// The next frames that are heard; the decoder stays 2000 frames ahead.
        fn hear(&mut self, n: usize) -> Vec<Frame> {
            let mut out = vec![0.0; n * 2];
            for o in out.chunks_mut(200) {
                while self.ring.len() < 4000 && self.at < self.all.len() {
                    self.ring.extend(self.all[self.at]);
                    self.at += 1;
                }
                self.play.run(&mut self.ring, o);
            }
            out.as_chunks().0.to_vec()
        }
        fn mark(&mut self, m: Mark) -> Option<u64> {
            self.play.mark(m, &mut self.ring, Vec::with_capacity(20_000)).0
        }
        fn jump(&mut self, to: usize) {
            let mut before = std::mem::replace(&mut self.play, Play::new(to as u64));
            let speed = before.stretch.speed();
            self.play.stretch.begin(speed, 0.0);
            self.play.take_part(&mut before);
            self.ring.clear();
            self.at = to;
        }
    }

    #[test]
    fn a_part_starts_again_exactly_and_the_song_goes_on_after_it() {
        let all = noise(20_000);
        let mut s = Song::new(all.clone());
        assert_eq!(s.hear(1000), all[..1000]);
        assert_eq!(s.mark(Mark::Start), None);
        assert_eq!(s.hear(2000), all[1000..3000]);
        assert_eq!(s.mark(Mark::End), None);
        assert_eq!(s.play.part(), Some((1000, Some(3000))));
        for round in 0..3 {
            assert_eq!(s.play.place(0), 1000);
            let out = s.hear(2000);
            assert!(same(&out[JOIN..], &all[1000 + JOIN..3000]), "round {round}");
            assert_ne!(out[..JOIN], all[1000..1000 + JOIN], "the end goes over into the start");
        }
        s.hear(500);
        assert_eq!((s.play.place(0), s.play.left(5)), (1500, None));
        s.mark(Mark::Off);
        let out = s.hear(6000);
        assert!(same(&out, &all[1500..7500]) && out[1500..] == all[3000..7500], "not a frame is missing after it");
        assert!(s.play.sweep().0.is_some() && s.play.sweep().0.is_none());
    }

    #[test]
    fn a_part_makes_no_click() {
        for (speed, half) in [(1.0, 0.0), (0.5, 0.0), (1.25, 2.0)] {
            // From the top of a swing to the bottom of one.
            let (from, n) = (SECOND / 200 / 4 + 1000, 5230);
            let mut s = Song::new(tone(200.0, 2.0));
            s.play.stretch.begin(speed, half);
            s.hear(from);
            s.mark(Mark::Start);
            let mut out = s.hear(n);
            s.mark(Mark::End);
            out.extend(s.hear(30_000));
            s.mark(Mark::Off);
            out.extend(s.hear(9000));
            assert!(step(&out) < steepest(200.0) * 1.3 + 1.5 / JOIN as f64, "{speed}: {}", step(&out));
        }
    }

    #[test]
    fn a_very_short_part() {
        for n in [1, 2, 7, 100, 439, 441] {
            for speed in [1.0, 0.5, 1.5] {
                let all = noise(30_000);
                let mut s = Song::new(all.clone());
                s.hear(5000);
                s.mark(Mark::Start);
                s.hear(n);
                s.mark(Mark::End);
                s.play.stretch.set(speed, 0.0);
                let out = s.hear(8000);
                assert!(out.iter().all(|f| f[0].abs() < 1.5));
                assert!((5000..5000 + n as u64).contains(&s.play.place(0)), "{n}: {}", s.play.place(0));
                if speed == 1.0 {
                    let join = JOIN.min(n / 2);
                    assert!((0..8000).all(|i| i % n < join || same(&out[i..=i], &all[5000 + i % n..][..1])), "{n}");
                }
                s.mark(Mark::Off);
                s.play.stretch.set(1.0, 0.0);
                let out = s.hear(6000);
                assert_eq!(out[5990..], all[s.play.place(0) as usize - 10..][..10]);
            }
        }
    }

    #[test]
    fn a_jump_while_a_part_is_marked() {
        let all = noise(40_000);
        let mut s = Song::new(all.clone());
        s.hear(1000);
        s.mark(Mark::Start);
        s.hear(500);
        // Ahead to its end: the sound between is missing, so it is played from the start once.
        s.jump(6000);
        s.hear(1000);
        assert_eq!(s.mark(Mark::End), Some(1000));
        s.jump(1000);
        assert_eq!(s.hear(6000), all[1000..7000]);
        assert!(same(&s.hear(6000)[JOIN..], &all[1000 + JOIN..7000]));
        // Into the part, before it and behind it.
        s.jump(5000);
        assert_eq!(s.hear(2000), all[5000..7000]);
        assert!(same(&s.hear(6000)[JOIN..], &all[1000 + JOIN..7000]));
        s.jump(200);
        assert_eq!(s.hear(6800), all[200..7000]);
        assert!(same(&s.hear(1000)[JOIN..], &all[1000 + JOIN..2000]));
        s.jump(9000);
        assert_eq!(s.hear(5000), all[9000..14_000]);
        // The end marked before the start.
        s.mark(Mark::Off);
        s.mark(Mark::Start);
        s.jump(12_000);
        assert_eq!(s.mark(Mark::End), Some(12_000));
        assert_eq!(s.play.part(), Some((12_000, Some(14_000))));
    }

    #[test]
    fn a_new_part_right_after_an_old_one() {
        let all = noise(40_000);
        let mut s = Song::new(all.clone());
        s.hear(1000);
        s.mark(Mark::Start);
        s.hear(3000);
        s.mark(Mark::End);
        s.hear(1000);
        s.mark(Mark::Off);
        // The old part still runs to its end when the new one starts, and has ended when that ends.
        s.mark(Mark::Start);
        assert!(same(&s.hear(5000), &all[2000..7000]));
        assert_eq!(s.mark(Mark::End), None);
        assert!(same(&s.hear(5000)[JOIN..], &all[2000 + JOIN..7000]));
        // Both within the old one: its sound comes by a jump.
        s.mark(Mark::Off);
        s.mark(Mark::Start);
        s.hear(700);
        assert_eq!(s.mark(Mark::End), Some(2000));
        s.jump(2000);
        s.hear(700);
        assert!(same(&s.hear(700)[JOIN..], &all[2000 + JOIN..2700]));
    }

    #[test]
    fn a_part_that_is_too_long_jumps_back() {
        let mut s = Song::new(noise(60_000));
        s.mark(Mark::Start);
        // There is room for 20 000 frames here.
        s.hear(21_000);
        assert!(!s.play.sweep().1.is_empty(), "its sound isn't kept for nothing");
        s.hear(1000);
        let all = s.all.clone();
        let to = s.play.mark(Mark::End, &mut s.ring, Vec::new()).0;
        assert_eq!(to, Some(0));
        s.jump(0);
        s.hear(21_900);
        assert_eq!(s.play.again(), None);
        let out = s.hear(200);
        assert_eq!(out[..100], all[21_900..22_000]);
        assert!(out[100..].iter().all(|f| *f == [0.0; 2]), "it runs past its end");
        assert_eq!((s.play.again(), s.play.again()), (Some(0), None));
        // Slower, sound is taken out of the buffer long before it is heard. None of it is lost.
        s.jump(0);
        s.play.stretch.begin(0.5, 0.0);
        let mut n = 0;
        while s.play.again().is_none() {
            n += s.hear(100).len();
            assert!(n < 46_000);
        }
        // The very last moment is played at the song's own speed.
        assert!(n > 42_000, "{n}");
    }

    #[test]
    fn the_place_is_right_at_every_speed() {
        for (speed, half) in [(0.5, 0.0), (0.75, 0.0), (1.25, 0.0), (1.5, 0.0), (1.0, 5.0), (0.5, -6.0), (1.5, 6.0)] {
            let mut s = Song::new(noise(200_000));
            s.play.stretch.begin(speed, half);
            let (mut heard, mut last) = (0, 0);
            while heard < 120_000 {
                heard += s.hear(441).len();
                let at = s.play.place(0);
                // No cut is further from its ideal place than it may look, and half a piece drifts away from it.
                let pace = speed / (half / 12.0f64).exp2();
                let most = SEEK as f64 + (PIECE / 2) as f64 * (pace - 1.0).abs() + 128.0;
                assert!((at as f64 - heard as f64 * speed).abs() < most, "{speed}, {half}: {at} after {heard}");
                assert!(at >= last);
                last = at;
            }
        }
    }
}
