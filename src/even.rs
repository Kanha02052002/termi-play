//! Quiet and loud songs sound equally loud. Each song is measured as ITU-R BS.1770-4 says, where it is decoded, and gets one gain of its own before anything else happens to it.
//! A known song has its gain from the first sample and keeps it. One that is heard for the first time starts at a likely gain and comes near its own so slowly that nobody hears it.
//! Such a song is never made louder than it is: nobody knows yet how high its peaks are. Of every song a few numbers are kept, never its sound.
use crate::audio::RATE;
use crate::dsp::{Equalizer, MAX_VOLUME};
use crate::model::Track;
use crate::mood::key;
use crate::{energy, store};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

/// How loud every song is meant to be, in LUFS, and how far one is turned for it, in dB.
const TARGET: f32 = -14.0;
const LOWEST: f32 = -12.0;
const HIGHEST: f32 = 6.0;
/// The gain of a song that nobody knows, as long as no others are known.
const LIKELY: f32 = -3.0;
/// From this share on a song counts as heard whole; and as heard well enough not to be turned any more while it plays.
const WHOLE: f32 = 0.95;
const MOSTLY: f32 = 0.5;
const SONGS: usize = 10_000;
const FILE: &str = "loudness.json";

fn times(db: f32) -> f32 {
    if db == 0.0 { 1.0 } else { 10f32.powf(db / 20.0) }
}

// ---- the gain at work: on the sound's thread, so nothing here takes memory or waits ----

/// So many frames go in one straight line from one gain to the next.
const LINE: usize = 64;
/// dB a second: as a rule, at most when a song is far too loud, and when the user switches.
const SLOW: f32 = 0.5;
const FAST: f32 = 2.0;
const SWITCH: f32 = 12.0;
/// After so many frames of a song it moves no further than `REST` dB in all.
const FREE: u64 = RATE as u64 * 30;
const REST: f32 = 1.0;

/// The gain of one song, in dB. At 0 the sound passes bit for bit.
#[derive(Clone, Copy)]
pub struct Lift {
    now: f32,
    goal: f32,
    gain: f32,
    quick: bool,
    played: u64,
    rest: f32,
}

impl Lift {
    pub fn new() -> Lift {
        Lift { now: 0.0, goal: 0.0, gain: 1.0, quick: false, played: 0, rest: REST }
    }

    /// This gain from the first sample on.
    pub fn set(&mut self, db: f32) {
        *self = Lift { now: db, goal: db, gain: times(db), ..Lift::new() };
    }

    /// More is known of the song now.
    pub fn aim(&mut self, db: f32) {
        if self.played == 0 { self.set(db) } else { self.goal = db }
    }

    /// The user switched: soon, but without a step. What follows is as for a song that begins.
    pub fn switch(&mut self, db: f32) {
        self.aim(db);
        (self.quick, self.played, self.rest) = (self.now != db, self.played.min(1), REST);
    }

    #[cfg(test)]
    pub fn now(&self) -> f32 {
        self.now
    }

    pub fn run(&mut self, out: &mut [[f32; 2]]) {
        let free = self.played;
        self.played += out.len() as u64;
        if self.now == self.goal {
            if self.gain != 1.0 {
                out.as_flattened_mut().iter_mut().for_each(|x| *x *= self.gain);
            }
            return;
        }
        for (i, line) in out.chunks_mut(LINE).enumerate() {
            let was = self.gain;
            self.step(line.len(), free + (i * LINE) as u64 >= FREE);
            let by = (self.gain - was) / line.len() as f32;
            for (n, f) in line.iter_mut().enumerate() {
                let g = if by == 0.0 { self.gain } else { was + by * (n + 1) as f32 };
                *f = [f[0] * g, f[1] * g];
            }
        }
    }

    fn step(&mut self, frames: usize, late: bool) {
        let d = self.goal - self.now;
        let pace = if self.quick { SWITCH } else if d > 0.0 { SLOW } else { (SLOW + (-d - 2.0).max(0.0) * 0.5).min(FAST) };
        let mut most = pace * frames as f32 / RATE as f32;
        if late && !self.quick {
            most = most.min(self.rest);
            self.rest -= most.min(d.abs());
        }
        if d.abs() <= most {
            (self.now, self.quick) = (self.goal, false);
        } else if most <= 0.0 {
            self.goal = self.now;
        } else {
            self.now += most.copysign(d);
        }
        self.gain = times(self.now);
    }
}

/// By how many dB what comes after this may raise a peak. A song isn't turned up into the limiter.
pub fn boost(volume: u16, eq: &Equalizer, around: bool) -> f32 {
    let most = eq.gain.iter().fold(0f32, |m, g| m.max(*g)).min(12.0);
    // Beside the highest band its neighbours lift a little too, and turned phases raise peaks.
    let bands = if eq.on { eq.preamp - if eq.headroom { most * 0.5 } else { 0.0 } + if most > 0.0 { most * 1.25 + 1.5 } else { 0.0 } } else { 0.0 };
    let wide = if eq.on { eq.width.saturating_sub(100).min(100) as f32 * 0.06 } else { 0.0 };
    let loud = 60.0 * (volume.clamp(100, MAX_VOLUME) as f32 / 100.0).log10();
    (bands.max(0.0) + wide + loud + if around { 6.0 } else { 0.0 }).max(0.0)
}

// ---- measuring ----

/// A block of 400 ms begins every 100 ms.
const PART: usize = RATE as usize / 10;
/// Blocks are counted in steps of 0.1 LU, from the absolute gate on.
const GATE: f64 = -70.0;
const BINS: usize = 900;
/// Longer than any song. What comes after it isn't measured.
const LONGEST: u64 = RATE as u64 * 3600 * 24;

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.max(1e-30).log10()
}

/// The two filters of the K-weighting, worked out for our rate: a shelf for what the head does, and then no lowest notes.
fn weights() -> [[f64; 5]; 2] {
    let (k, q) = ((std::f64::consts::PI * 1681.974450955533 / RATE as f64).tan(), 0.7071752369554196);
    let high = 10f64.powf(3.999843853973347 / 20.0);
    let band = high.powf(0.4996667741545416);
    let a = 1.0 + k / q + k * k;
    let shelf = [(high + band * k / q + k * k) / a, 2.0 * (k * k - high) / a, (high - band * k / q + k * k) / a, 2.0 * (k * k - 1.0) / a, (1.0 - k / q + k * k) / a];
    let (k, q) = ((std::f64::consts::PI * 38.13547087602444 / RATE as f64).tan(), 0.5003270373238773);
    let a = 1.0 + k / q + k * k;
    [shelf, [1.0, -2.0, 1.0, 2.0 * (k * k - 1.0) / a, (1.0 - k / q + k * k) / a]]
}

/// Measures one song, also in pieces. What was heard twice counts once.
pub struct Meter {
    c: [[f64; 5]; 2],
    /// What the filters hold, for both sides.
    s: [[[f64; 2]; 2]; 2],
    /// The frame that comes next.
    at: u64,
    sum: f64,
    /// Frames of this part so far, and the three parts before it.
    n: usize,
    last: [f64; 3],
    before: usize,
    bins: Vec<(f64, u32)>,
    /// A bit for each part that was heard, and how many there are.
    seen: Vec<u64>,
    heard: u32,
    peak: f32,
}

impl Meter {
    pub fn new(at: u64) -> Meter {
        Meter { c: weights(), s: Default::default(), at, sum: 0.0, n: 0, last: [0.0; 3], before: 0, bins: vec![(0.0, 0); BINS], seen: Vec::new(), heard: 0, peak: 0.0 }
    }

    /// The next sound comes from another place.
    pub fn jump(&mut self, at: u64) {
        (self.at, self.sum, self.n, self.before, self.s) = (at, 0.0, 0, 0, Default::default());
    }

    pub fn add(&mut self, sound: &[f32]) {
        let mut left = sound.as_chunks::<2>().0;
        while !left.is_empty() && self.at < LONGEST {
            let to = PART - (self.at % PART as u64) as usize;
            let (now, rest) = left.split_at(to.min(left.len()));
            self.frames(now);
            self.at += now.len() as u64;
            self.n += now.len();
            left = rest;
            if now.len() == to {
                self.close();
            }
        }
    }

    fn frames(&mut self, now: &[[f32; 2]]) {
        let [[a0, a1, a2, a3, a4], [b0, b1, b2, b3, b4]] = self.c;
        for side in 0..2 {
            let [mut s, mut t] = self.s[side];
            for f in now {
                let x = if f[side].is_finite() { f[side] } else { 0.0 };
                self.peak = self.peak.max(x.abs());
                let x = x as f64;
                let y = a0 * x + s[0];
                s = [a1 * x - a3 * y + s[1], a2 * x - a4 * y];
                let z = b0 * y + t[0];
                t = [b1 * y - b3 * z + t[1], b2 * y - b4 * z];
                self.sum += z * z;
            }
            self.s[side] = [s, t];
        }
    }

    /// A part is over.
    fn close(&mut self) {
        // What is far too small to hear is slow to calculate with.
        self.s.as_flattened_mut().as_flattened_mut().iter_mut().filter(|s| s.abs() < 1e-30).for_each(|s| *s = 0.0);
        let (sum, whole) = (std::mem::take(&mut self.sum), std::mem::take(&mut self.n) == PART);
        if !whole {
            return;
        }
        let i = (self.at / PART as u64 - 1) as usize;
        if self.seen.len() <= i / 64 {
            self.seen.resize(i / 64 + 1, 0);
        }
        let new = self.seen[i / 64] >> (i % 64) & 1 == 0;
        if new {
            self.seen[i / 64] |= 1 << (i % 64);
            self.heard += 1;
        }
        if self.before == 3 && new {
            let power = (self.last.iter().sum::<f64>() + sum) / (4 * PART) as f64;
            let l = lufs(power);
            if l > GATE {
                let b = &mut self.bins[(((l - GATE) * 10.0) as usize).min(BINS - 1)];
                *b = (b.0 + power, b.1 + 1);
            }
        }
        self.last = [self.last[1], self.last[2], sum];
        self.before = (self.before + 1).min(3);
    }

    /// Seconds that were heard.
    fn secs(&self) -> f32 {
        self.heard as f32 / 10.0
    }

    /// None as long as there was only silence.
    pub fn lufs(&self) -> Option<f32> {
        let mean = |from: f64| {
            let all = self.bins.iter().filter(|b| b.1 > 0 && lufs(b.0 / b.1 as f64) > from).fold((0.0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
            (all.1 > 0).then(|| lufs(all.0 / all.1 as f64))
        };
        mean(mean(GATE)? - 10.0).map(|l| l as f32)
    }

    /// What is known by now of a song of so many seconds, 0 when nobody knows. `ended`: the sound came to its end.
    fn loud(&self, secs: u32, ended: bool, other: u64) -> Option<Loud> {
        let here = self.at as f32 / RATE as f32;
        // It may have broken off.
        let all = if secs == 0 || (ended && here + 4.0 >= secs as f32) { here } else { secs as f32 };
        // The last part is never a whole one.
        let heard = ((self.secs() + 0.1) / all.max(0.1)).min(if ended || secs > 0 { 1.0 } else { 0.0 });
        (self.secs() >= 20.0 || (ended && heard >= WHOLE)).then(|| Loud { lufs: self.lufs().unwrap_or(GATE as f32), peak: self.peak, heard, other })
    }
}

// ---- what is kept ----

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loud {
    lufs: f32,
    peak: f32,
    /// The share of the song that was heard.
    heard: f32,
    /// Which sound of the song it was, as in `mood`.
    other: u64,
}

impl Loud {
    fn whole(&self) -> bool {
        self.heard >= WHOLE
    }

    /// The gain for it, when what comes after may raise peaks by so many dB.
    fn gain(&self, boost: f32) -> f32 {
        if self.lufs <= GATE as f32 {
            return 0.0;
        }
        let room = -20.0 * self.peak.max(1e-6).log10();
        let g = (TARGET - self.lufs).clamp(LOWEST, HIGHEST).min(room).max(LOWEST);
        // The limiter begins a little below full scale. Peaks that weren't heard are unknown.
        let up = if self.whole() { (room - 0.18 - boost).max(0.0) } else { 0.0 };
        g.min(up)
    }
}

/// The songs that are known, the last heard at the end.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
struct Book(Vec<(u64, Loud)>);

/// The same as it is in the file: a name, then loudness, peak, share heard, and which sound it was. Later versions may write more numbers behind them.
#[derive(Default, Serialize, Deserialize)]
struct Written {
    #[serde(default)]
    songs: Vec<(String, Vec<i64>)>,
}

impl From<Book> for Written {
    fn from(b: Book) -> Written {
        let n = |x: f32, by: f32| (x * by).round() as i64;
        // Rounded so that no peak is smaller in the file than it was, and nothing was heard more.
        Written { songs: b.0.iter().map(|(k, l)| (format!("{k:016x}"), vec![n(l.lufs, 100.0), (l.peak * 1e4).ceil() as i64, (l.heard * 100.0) as i64, l.other as i64])).collect() }
    }
}

impl From<Written> for Book {
    fn from(w: Written) -> Book {
        let over = w.songs.len().saturating_sub(SONGS);
        Book(w.songs.into_iter().skip(over).filter_map(|(k, v)| {
            let &[lufs, peak, heard, other, ..] = &v[..] else { return None };
            Some((u64::from_str_radix(&k, 16).ok()?, Loud { lufs: (lufs as f32 / 100.0).clamp(GATE as f32, 20.0), peak: (peak as f32 / 1e4).clamp(0.0, 1e3), heard: (heard as f32 / 100.0).clamp(0.0, 1.0), other: other as u64 }))
        }).collect())
    }
}

impl Book {
    fn get(&self, k: u64) -> Option<&Loud> {
        self.0.iter().rev().find(|s| s.0 == k).map(|s| &s.1)
    }

    /// This song is now the last heard. What was measured of the whole song stays, so its gain never changes again.
    fn put(&mut self, k: u64, new: Option<Loud>) -> bool {
        let old = self.0.iter().rposition(|s| s.0 == k).map(|i| self.0.remove(i).1);
        let keep = old.filter(|o| new.is_none_or(|n| n.other == o.other && (o.whole() || o.heard > n.heard)));
        let Some(l) = keep.or(new) else { return false };
        self.0.push((k, l));
        self.0.drain(..self.0.len().saturating_sub(SONGS));
        true
    }

    /// What songs usually get, for one that isn't known.
    fn likely(&self) -> f32 {
        let last = self.0.iter().rev().take(200).filter(|s| s.1.heard >= MOSTLY);
        // A handful says little yet.
        let (sum, n) = last.fold((LIKELY * 3.0, 3.0), |a, s| (a.0 + s.1.gain(0.0), a.1 + 1.0));
        (sum / n).min(0.0)
    }
}

// ---- the songs that play ----

struct Tap {
    turn: u64,
    key: u64,
    secs: u32,
    other: u64,
    meter: Meter,
    boost: f32,
    /// Where it began, where it should be now, and whether that stays.
    start: f32,
    aim: f32,
    fixed: bool,
    /// All of it is known, so nobody has to measure.
    done: bool,
    /// Seconds heard after which it is looked at again, and after which it is kept.
    next: f32,
    keep: f32,
}

impl Tap {
    /// Where the gain should go, by what was heard so far.
    fn guess(&self) -> Option<f32> {
        let (t, l) = (self.meter.secs(), self.meter.lufs()?);
        let to = Loud { lufs: l, peak: self.meter.peak, heard: 0.0, other: 0 }.gain(0.0);
        // Songs often begin quietly and grow: up it goes only when enough was heard.
        let sure = ((t - 10.0) / 15.0).clamp(0.0, 1.0);
        let goal = if to <= self.aim { to } else if sure == 0.0 { self.aim } else { (self.start + (to - self.start) * sure).min(to).max(self.aim) };
        ((goal - self.aim).abs() > 0.5).then_some(goal)
    }
}

struct Inner {
    book: Book,
    /// Songs that changed since the file was written.
    fresh: Vec<u64>,
    /// The song that comes in, the playing one and the one that fades out.
    taps: Vec<Tap>,
    /// The songs of the album that is played in its order.
    album: Vec<Track>,
    /// What was read ahead. The reader works in the background and must hold nothing others wait for.
    news: (Sender<(u64, Loud)>, Receiver<(u64, Loud)>),
}

impl Inner {
    fn put(&mut self, k: u64, new: Option<Loud>) {
        if self.book.put(k, new) && !self.fresh.contains(&k) {
            self.fresh.push(k);
        }
    }

    /// One gain for the album, by all of its songs.
    fn together(&self, t: &Track, boost: f32) -> Option<f32> {
        if self.album.len() < 2 || !self.album.contains(t) {
            return None;
        }
        let (mut power, mut secs, mut peak) = (0.0, 0.0, 0f32);
        for a in &self.album {
            let l = self.book.get(key(a)).filter(|l| l.whole())?;
            let n = a.secs.max(1) as f64;
            (power, secs, peak) = (power + n * 10f64.powf(l.lufs as f64 / 10.0), secs + n, peak.max(l.peak));
        }
        Some(Loud { lufs: (10.0 * (power / secs).log10()) as f32, peak, heard: 1.0, other: 0 }.gain(boost))
    }
}

/// Everything about even loudness. Cheap to clone: the decoders and the screen share it. The speakers' thread never asks it.
#[derive(Clone)]
pub struct Even(Arc<Mutex<Inner>>, Arc<AtomicBool>);

impl Default for Even {
    fn default() -> Self {
        Even(Arc::new(Mutex::new(Inner { book: Book::default(), fresh: Vec::new(), taps: Vec::new(), album: Vec::new(), news: channel() })), Arc::default())
    }
}

impl Even {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        let mut i = self.0.lock().unwrap_or_else(|e| e.into_inner());
        while let Ok((k, l)) = i.news.1.try_recv() {
            i.put(k, Some(l));
        }
        i
    }

    pub fn on(&self) -> bool {
        self.1.load(SeqCst)
    }

    pub fn load(&self) {
        self.load_from(FILE);
    }

    fn load_from(&self, name: &str) {
        let b = store::load(name);
        self.lock().book = b;
    }

    /// The songs of the album the next song is played from, in order; empty when it isn't.
    pub fn album(&self, songs: Vec<Track>) {
        self.lock().album = songs;
    }

    /// The sound of this turn belongs to this song, from so many seconds on. Gives the gain it begins with.
    pub fn begin(&self, turn: u64, t: &Track, at: f64, other: u64, boost: f32) -> f32 {
        let (mut i, k) = (self.lock(), key(t));
        let over = i.taps.len().saturating_sub(2);
        i.taps.drain(..over);
        let known = i.book.get(k).copied().filter(|l| l.other == other);
        let whole = known.is_some_and(|l| l.whole());
        let album = if whole { i.together(t, boost) } else { None };
        let start = album.or(known.map(|l| l.gain(boost))).unwrap_or_else(|| i.book.likely());
        i.put(k, None);
        i.taps.push(Tap { turn, key: k, secs: t.secs, other, meter: Meter::new((at.max(0.0) * RATE as f64) as u64), boost, start, aim: start, fixed: known.is_some_and(|l| l.heard >= MOSTLY), done: whole, next: 1.5, keep: 30.0 });
        if self.on() { start } else { 0.0 }
    }

    /// It doesn't come in after all.
    pub fn forget(&self, turn: u64) {
        self.lock().taps.retain(|t| t.turn != turn);
    }

    /// The song goes on at another place, with another turn.
    pub fn jump(&self, was: u64, turn: u64, at: f64) {
        if let Some(t) = self.lock().taps.iter_mut().find(|t| t.turn == was) {
            t.turn = turn;
            t.meter.jump((at.max(0.0) * RATE as f64) as u64);
        }
    }

    /// Sound of this turn, as it was decoded. Gives the gain to go to, when that is another one now.
    pub fn add(&self, turn: u64, sound: &[f32]) -> Option<f32> {
        let mut i = self.lock();
        let Inner { book, taps, .. } = &mut *i;
        let t = taps.iter_mut().find(|t| t.turn == turn).filter(|t| !t.done)?;
        if !self.on() {
            let to = t.meter.at + sound.len() as u64 / 2;
            t.meter.jump(to);
            return None;
        }
        t.meter.add(sound);
        let heard = t.meter.secs();
        if heard < t.next {
            return None;
        }
        t.next = heard + 0.5;
        let mut goal = None;
        if !t.fixed {
            // It can have been read to its end meanwhile.
            let all = book.get(t.key).filter(|l| l.whole() && l.other == t.other).map(|l| l.gain(t.boost));
            (t.fixed, goal) = (all.is_some(), all.or_else(|| t.guess()));
            t.aim = goal.unwrap_or(t.aim);
        }
        let keep = (heard >= t.keep).then(|| (t.key, t.meter.loud(t.secs, false, t.other)));
        if let Some((k, l)) = keep {
            t.keep = heard + 30.0;
            i.put(k, l);
        }
        goal
    }

    /// The sound of this turn is complete.
    pub fn end(&self, turn: u64) {
        let mut i = self.lock();
        let Some((k, l)) = i.taps.iter().find(|t| t.turn == turn && !t.done).map(|t| (t.key, t.meter.loud(t.secs, true, t.other))) else { return };
        if l.is_some() {
            i.put(k, l);
        }
    }

    /// On or off. Gives each song the gain that it should have now.
    pub fn switch(&self, on: bool) -> Vec<(u64, f32)> {
        self.1.store(on, SeqCst);
        self.lock().taps.iter().map(|t| (t.turn, if on { t.aim } else { 0.0 })).collect()
    }

    /// What the reader needs to measure the file of the song that begins. None when it is known, or nobody wants it.
    pub fn want(&self, t: &Track, other: u64) -> Option<Reading> {
        self.ahead().read(key(t), other, self.known(key(t)))
    }

    /// Which sound of this song is known as a whole.
    pub fn known(&self, key: u64) -> Option<u64> {
        self.lock().book.get(key).filter(|l| l.whole()).map(|l| l.other)
    }

    /// For the reader in the background, which takes no lock here: Windows may let it wait for long, and nobody else may have to wait with it.
    pub fn ahead(&self) -> Ahead {
        Ahead(self.lock().news.0.clone(), self.1.clone())
    }

    /// Write what is new. Takes a moment, so not while drawing.
    pub fn save(&self) {
        self.save_to(FILE);
    }

    fn save_to(&self, name: &str) {
        static ONE: Mutex<()> = Mutex::new(());
        // A save that is on its way has taken the new songs already: quitting waits for it.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if self.lock().fresh.is_empty() {
            return;
        }
        // Another window may write too. What can't be written now is written the next time.
        let Some(_turn) = energy::turn(&store::data_dir().join(name).with_extension("lock")) else { return };
        let (book, fresh) = {
            let mut i = self.lock();
            (i.book.clone(), std::mem::take(&mut i.fresh))
        };
        let joined = |file: Option<Book>| {
            let Some(mut b) = file else { return book.clone() };
            for k in &fresh {
                if let Some(l) = book.get(*k) {
                    b.put(*k, Some(*l));
                }
            }
            b
        };
        if store::current::<Book>(name).and_then(|b| store::save(name, &joined(b))).is_err() {
            let mut i = self.lock();
            let new: Vec<u64> = fresh.into_iter().filter(|k| !i.fresh.contains(k)).collect();
            i.fresh.extend(new);
        }
    }
}

pub struct Ahead(Sender<(u64, Loud)>, Arc<AtomicBool>);

impl Ahead {
    /// None when this sound is the one that is known, or nobody wants it.
    pub fn read(&self, key: u64, other: u64, known: Option<u64>) -> Option<Reading> {
        (self.1.load(SeqCst) && known != Some(other)).then(|| Reading { key, other, meter: Meter::new(0), to: self.0.clone() })
    }
}

/// A file that is measured without playing it.
pub struct Reading {
    key: u64,
    other: u64,
    meter: Meter,
    to: Sender<(u64, Loud)>,
}

impl Reading {
    pub fn add(&mut self, sound: &[f32]) {
        self.meter.add(sound);
    }

    /// The file was read to its end.
    pub fn end(self) {
        if let Some(l) = self.meter.loud(0, true, self.other) {
            let _ = self.to.send((self.key, l));
        }
    }
}

#[cfg(test)]
mod tests;
