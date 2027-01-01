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
/// Parts up to this long are kept in memory and start again without a gap: 90 seconds are 32 MB. Longer ones jump back.
pub const KEPT: usize = RATE as usize * 90;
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
/// Frames that one frame between two others is made of, and the places between two frames that are worked out beforehand.
const TAPS: usize = 32;
const HALF: usize = TAPS / 2;
const PHASES: usize = 128;

/// Changes the speed of sound and keeps its pitch, or the other way round. Works alone: give it the sound through `pull` and
/// call `set` as often as you like while it runs; a change is heard within 25 ms and never clicks, so tempos can glide.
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
        Stretch { speed: 1.0, ratio: 1.0, goal: 1.0, tone: 0, b: Vec::with_capacity(16384), c: 0, t: 0.0, run: 0, mid, m: HALF, part: 0.0 }
    }

    /// The same as `set` before the first sound: nothing glides.
    pub fn begin(&mut self, speed: f64, half_steps: f64) {
        self.set(speed, half_steps);
        self.glide(f64::MAX);
    }

    /// Speed as a factor (1 is the song's own), pitch in half steps.
    pub fn set(&mut self, speed: f64, half_steps: f64) {
        self.speed = speed.clamp(0.25, 4.0);
        self.goal = (half_steps.clamp(-12.0, 6.0) / 12.0).exp2();
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Frames that were pulled and not used yet.
    pub fn held(&self) -> usize {
        self.b.len() - self.c
    }

    /// How many frames of the source the place that is heard lies behind the last one that was pulled.
    pub fn behind(&self) -> usize {
        let wait = (self.mid.len() - self.m.min(self.mid.len())) as f64 * self.speed / self.ratio;
        (self.b.len() as f64 - self.t + wait).round().max(0.0) as usize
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

    /// Put more sound into `mid`. False when there is none.
    fn cut(&mut self, pull: &mut impl FnMut(&mut [Frame]) -> usize) -> bool {
        if self.m > 2048 {
            let done = self.m.min(self.mid.len()) - HALF;
            self.mid.drain(..done);
            self.m -= done;
        }
        let old = self.c.min((self.t as usize).saturating_sub(SEEK + PIECE / 2 + 8));
        if old > FAR {
            self.b.drain(..old);
            self.c -= old;
            self.t -= old as f64;
        }
        let pace = self.speed / self.ratio;
        if (pace - 1.0).abs() < 1e-9 {
            (self.t, self.run) = (self.c as f64, 0);
        } else if self.run == 0 && (self.t - self.c as f64).abs() > LOOSE {
            self.t = self.t.clamp(self.c as f64 - FAR as f64, (self.c + FAR) as f64).max(0.0);
            // The middle of the next piece belongs at its ideal place, so its ends are equally far from theirs.
            let ideal = (self.t + PIECE as f64 * (pace - 1.0) / 2.0) as usize;
            let to = ideal + SEEK;
            if self.have(to.max(self.c) + LAP, pull) {
                let (p, like) = self.best(ideal.saturating_sub(SEEK), to);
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
                self.run = PIECE - LAP;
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
    fn best(&self, lo: usize, hi: usize) -> (usize, f32) {
        const C: usize = LAP / 4;
        let now = &self.b[self.c..self.c + LAP];
        let (mut a, mut b) = ([[0f32; 2]; C], [[0f32; 2]; C + SEEK / 2]);
        coarse(now, &mut a);
        coarse(&self.b[lo..hi + LAP], &mut b);
        let like = |xy: f32, yy: f32| xy / (yy + 1e-6).sqrt();
        // Of places that fit equally well the nearest to the ideal one is taken.
        let (far, ideal) = (0.1 * dot(&a, &a).sqrt() / SEEK as f32, hi - SEEK);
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

/// A part of a song, in frames.
pub struct Part {
    from: u64,
    to: Option<u64>,
    /// Its sound, from the start as far as it was heard without a jump.
    kept: Vec<Frame>,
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
    /// Frames read since the place last jumped back.
    since: usize,
    /// What would have followed the end of the part.
    tail: [Frame; JOIN],
    /// The end of a part that isn't kept whole has passed.
    again: bool,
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
        if let Some(p) = &mut self.part {
            if let Some(i) = p.next {
                let (n, join) = ((p.kept.len() - i).min(out.len()), JOIN.min(p.kept.len() / 2));
                out[..n].copy_from_slice(&p.kept[i..i + n]);
                for k in i..join.min(i + n) {
                    let w = (k + 1) as f32 / (join + 1) as f32;
                    out[k - i] = [0, 1].map(|c| self.tail[k][c] * (1.0 - w) + out[k - i][c] * w);
                }
                p.next = Some(i + n);
                self.at += n as u64;
                self.since += n;
                if i + n == p.kept.len() {
                    self.turn(sound);
                }
                return n;
            }
        }
        let n;
        if let Some((r, i)) = self.rest.as_mut().and_then(|r| r.next.map(|i| (r, i))) {
            n = (r.kept.len() - i).min(out.len());
            out[..n].copy_from_slice(&r.kept[i..i + n]);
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
            p.kept.extend(got[(next - self.at) as usize..].iter().take(most));
        }
    }

    /// Back to the start of the part.
    fn turn(&mut self, sound: &VecDeque<f32>) {
        let Some(p) = &mut self.part else { return };
        let join = JOIN.min(p.kept.len() / 2);
        for (i, t) in self.tail.iter_mut().take(join).enumerate() {
            // At the end of what there is, the sound goes back the way it came.
            *t = if sound.len() >= join * 2 { [sound[i * 2], sound[i * 2 + 1]] } else { p.kept[p.kept.len() - 1 - i] };
        }
        p.next = Some(0);
        self.at = p.from;
        self.since = 0;
    }

    /// The place so many frames before the next one.
    fn back(&self, n: usize) -> u64 {
        let over = n.saturating_sub(self.since) as u64;
        match self.part.as_ref().filter(|p| p.next.is_some()).or(self.rest.as_ref()).and_then(|p| Some((p.from, p.to?))) {
            Some((from, to)) if over > 0 => to - 1 - (over - 1) % (to - from),
            _ => self.at.saturating_sub(n as u64),
        }
    }
}

/// How one song is played: its place, its speed and pitch, and the part that is repeated.
pub struct Play {
    pub stretch: Stretch,
    tape: Tape,
}

impl Play {
    pub fn new(at: u64) -> Play {
        Play { stretch: Stretch::new(), tape: Tape { at, part: None, rest: None, since: 0, tail: [[0.0; 2]; JOIN], again: false } }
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

    /// Fill `out` from the song's buffer; silence where it has nothing.
    pub fn run(&mut self, sound: &mut VecDeque<f32>, out: &mut [f32]) {
        let out = out.as_chunks_mut::<2>().0;
        let n = self.stretch.run(out, |b| self.tape.read(sound, b));
        out[n..].fill([0.0; 2]);
    }

    /// The frame of the song that is played now.
    pub fn place(&self) -> u64 {
        self.tape.back(self.stretch.behind())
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
        (!self.round()).then(|| ((self.stretch.behind() + self.resting() + buffer) as f64 / self.stretch.speed / RATE as f64) as f32)
    }

    /// Start or end a part here, or let it go. `room` is for its sound. Says where to jump when its sound isn't all here,
    /// and gives back what is no longer needed, to be thrown away where time doesn't matter.
    pub fn mark(&mut self, m: Mark, sound: &mut VecDeque<f32>, mut room: Vec<Frame>) -> (Option<u64>, Option<Part>) {
        let (held, t) = (self.stretch.held(), &mut self.tape);
        let here = t.back(held);
        match m {
            Mark::Start => {
                if t.part.as_ref().is_some_and(|p| p.next.is_some()) {
                    return (None, None);
                }
                if held <= t.since && held <= room.capacity() {
                    room.extend_from_slice(&self.stretch.b[self.stretch.c..]);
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
                    for f in self.stretch.b.drain(self.stretch.c..).rev() {
                        sound.push_front(f[1]);
                        sound.push_front(f[0]);
                    }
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
            Mark::Off => match t.part.take() {
                Some(p) if p.next.is_some() => (None, t.rest.replace(p)),
                p => (None, p),
            },
        }
    }

    /// Start and end of the part in frames.
    pub fn part(&self) -> Option<(u64, Option<u64>)> {
        self.tape.part.as_ref().map(|p| (p.from, p.to))
    }

    /// Where to jump because the part has ended and isn't kept. Once.
    pub fn again(&mut self) -> Option<u64> {
        let from = self.tape.part.as_ref()?.from;
        std::mem::take(&mut self.tape.again).then_some(from)
    }

    /// What isn't needed any more.
    pub fn sweep(&mut self) -> (Option<Part>, Vec<Frame>) {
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
            // As far as a cut may look and half a piece drifts, in the time of the listener.
            let most = (SEEK as f64 + (PIECE / 2) as f64 * (speed - 1.0).abs() + 128.0) / speed / RATE as f64 * 1000.0;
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

    // ---- parts ----

    struct Song {
        all: Vec<Frame>,
        at: usize,
        ring: VecDeque<f32>,
        play: Play,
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
            assert_eq!(s.play.place(), 1000);
            let out = s.hear(2000);
            assert_eq!(out[JOIN..], all[1000 + JOIN..3000], "round {round}");
            assert_ne!(out[..JOIN], all[1000..1000 + JOIN], "the end goes over into the start");
        }
        s.hear(500);
        assert_eq!((s.play.place(), s.play.left(5)), (1500, None));
        s.mark(Mark::Off);
        assert_eq!(s.hear(6000), all[1500..7500], "not a frame is missing after it");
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
                assert!((5000..5000 + n as u64).contains(&s.play.place()), "{n}: {}", s.play.place());
                if speed == 1.0 {
                    let join = JOIN.min(n / 2);
                    assert!((0..8000).all(|i| i % n < join || out[i] == all[5000 + i % n]), "{n}");
                }
                s.mark(Mark::Off);
                s.play.stretch.set(1.0, 0.0);
                let out = s.hear(6000);
                assert_eq!(out[5990..], all[s.play.place() as usize - 10..][..10]);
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
        assert_eq!(s.hear(6000)[JOIN..], all[1000 + JOIN..7000]);
        // Into the part, before it and behind it.
        s.jump(5000);
        assert_eq!(s.hear(2000), all[5000..7000]);
        assert_eq!(s.hear(6000)[JOIN..], all[1000 + JOIN..7000]);
        s.jump(200);
        assert_eq!(s.hear(6800), all[200..7000]);
        assert_eq!(s.hear(1000)[JOIN..], all[1000 + JOIN..2000]);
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
        assert_eq!(s.hear(5000), all[2000..7000]);
        assert_eq!(s.mark(Mark::End), None);
        assert_eq!(s.hear(5000)[JOIN..], all[2000 + JOIN..7000]);
        // Both within the old one: its sound comes by a jump.
        s.mark(Mark::Off);
        s.mark(Mark::Start);
        s.hear(700);
        assert_eq!(s.mark(Mark::End), Some(2000));
        s.jump(2000);
        s.hear(700);
        assert_eq!(s.hear(700)[JOIN..], all[2000 + JOIN..2700]);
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
        assert_eq!(s.hear(200), all[21_900..22_100]);
        assert_eq!((s.play.again(), s.play.again()), (Some(0), None));
    }

    #[test]
    fn the_place_is_right_at_every_speed() {
        for (speed, half) in [(0.5, 0.0), (0.75, 0.0), (1.25, 0.0), (1.5, 0.0), (1.0, 5.0), (0.5, -6.0), (1.5, 6.0)] {
            let mut s = Song::new(noise(200_000));
            s.play.stretch.begin(speed, half);
            let (mut heard, mut last) = (0, 0);
            while heard < 120_000 {
                heard += s.hear(441).len();
                let at = s.play.place();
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
