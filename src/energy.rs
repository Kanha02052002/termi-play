//! How loud a song is at each place, for the progress line. Of every song only 120 small numbers are kept, never its sound.
use crate::audio::RATE;
use crate::model::Track;
use crate::even::Even;
use crate::mood::mark::Marks;
use crate::mood::{Item, Next, Reading, State, Todo};
use crate::stream::Song;
use crate::{store, win};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::{Acquire, Relaxed, Release}};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Places per song.
pub const STEPS: usize = 120;
/// Different heights of the line. Each one is a picture of its own, so they are few.
pub const LEVELS: u8 = 8;
const SONGS: usize = 2000;
const FILE: &str = "energy.json";

/// Loudness at each place: 0 is unknown, then 1 to 26 in steps of 1.5 dB, which the file writes as letters.
pub type Steps = [u8; STEPS];
const MOST: u8 = 26;
#[cfg(test)]
pub const QUIET: u8 = 1;
/// The quietest step. The scale is the same for every song, so nothing changes its height while a song plays.
const FLOOR: f64 = -42.0;

/// Loudness from the mean square of the sound.
fn value(power: f64) -> u8 {
    let db = 10.0 * power.max(1e-12).log10();
    ((db - FLOOR) / 1.5).clamp(1.0, MOST as f64) as u8
}

/// The height of the line for a loudness: 0 when unknown, otherwise 1 to LEVELS, one for every 3 dB.
/// Today's songs are at -8 to -20 dB most of the time, so the highest begins near -10 dB and the lowest holds all below -28.
fn level(v: u8) -> u8 {
    if v == 0 { 0 } else { (v.saturating_sub(7) / 2 + 1).min(LEVELS) }
}

/// The height in cell `x` of a line `w` cells long: the loudest place in it.
pub fn at(s: &Steps, x: usize, w: usize) -> u8 {
    let from = (x * STEPS / w.max(1)).min(STEPS - 1);
    let to = ((x + 1) * STEPS).div_ceil(w.max(1)).clamp(from + 1, STEPS);
    level(s[from..to].iter().copied().max().unwrap_or(0))
}

/// Names a song by a number, so the file holds no titles, paths or addresses. It must stay the same for ever (FNV-1a).
/// `other` is 0, or tells apart what has the same id: another file at the same path, or a Spotify song played from YouTube.
fn key(t: &Track, other: u64) -> u64 {
    let more = if other == 0 { &[][..] } else { &other.to_le_bytes()[..] };
    t.service.name().bytes().chain([0]).chain(t.id.bytes()).chain(more.iter().copied()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

// ---- what is kept ----

/// The songs that are known, the last heard at the end.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct Book(Vec<(u64, Steps)>);

/// The same as it is in the file: a number and 120 letters for each song.
#[derive(Default, Serialize, Deserialize)]
struct Written {
    #[serde(default)]
    songs: Vec<(String, String)>,
}

impl From<Book> for Written {
    fn from(b: Book) -> Written {
        let letter = |v: &u8| if *v == 0 { '-' } else { (b'a' + v.min(&MOST) - 1) as char };
        Written { songs: b.0.iter().map(|(k, s)| (format!("{k:016x}"), s.iter().map(letter).collect())).collect() }
    }
}

impl From<Written> for Book {
    fn from(w: Written) -> Book {
        let mut b = Book::default();
        for (k, s) in w.songs {
            let steps: Option<Steps> = s.bytes().map(|c| if c.is_ascii_lowercase() { c - b'a' + 1 } else { 0 }).collect::<Vec<_>>().try_into().ok();
            if let (Ok(k), Some(s)) = (u64::from_str_radix(&k, 16), steps) {
                b.0.push((k, s));
            }
        }
        b.0.drain(..b.0.len().saturating_sub(SONGS));
        b
    }
}

impl Book {
    fn get(&self, k: u64) -> Option<&Steps> {
        self.0.iter().rev().find(|s| s.0 == k).map(|s| &s.1)
    }

    /// This song is now the last heard. What is known of it stays, so the line doesn't change again.
    fn put(&mut self, k: u64, new: &Steps) {
        let mut s = self.0.iter().rposition(|s| s.0 == k).map_or([0; STEPS], |i| self.0.remove(i).1);
        s.iter_mut().zip(new).filter(|(s, _)| **s == 0).for_each(|(s, n)| *s = *n);
        self.0.push((k, s));
        self.0.drain(..self.0.len().saturating_sub(SONGS));
    }
}

// ---- measuring ----

/// Measures the sound of one song as it comes by.
struct Tap {
    key: u64,
    /// Frames of the whole song, and where in it the next sound belongs.
    all: u64,
    at: u64,
    sum: f64,
    n: u64,
}

impl Tap {
    /// None for a song of unknown length: nobody can say where its places are.
    fn new(key: u64, secs: u32, at: f64) -> Option<Tap> {
        (secs > 0).then(|| Tap { key, all: secs as u64 * RATE as u64, at: (at.max(0.0) * RATE as f64) as u64, sum: 0.0, n: 0 })
    }

    /// Take in left and right samples. Tells each place that is complete, and how loud it is.
    fn add(&mut self, sound: &[f32], set: &mut dyn FnMut(usize, u8)) {
        let (mut left, steps) = (sound, STEPS as u64);
        while left.len() > 1 && self.at < self.all {
            let step = self.at * steps / self.all;
            let to = ((step + 1) * self.all).div_ceil(steps);
            let (now, rest) = left.split_at(((to - self.at) as usize).min(left.len() / 2) * 2);
            self.sum += now.iter().map(|v| (*v as f64).powi(2)).sum::<f64>();
            self.n += now.len() as u64 / 2;
            self.at += now.len() as u64 / 2;
            left = rest;
            if self.at == to {
                self.close(step as usize, set);
            }
        }
    }

    /// A step is over. It counts when at least half of it was heard.
    fn close(&mut self, step: usize, set: &mut dyn FnMut(usize, u8)) {
        if self.n * 2 * STEPS as u64 >= self.all && step < STEPS {
            set(step, value(self.sum / (self.n * 2) as f64));
        }
        (self.sum, self.n) = (0.0, 0);
    }

    /// The sound stopped here.
    fn end(&mut self, set: &mut dyn FnMut(usize, u8)) {
        if self.n > 0 {
            self.close((self.at * STEPS as u64 / self.all) as usize, set);
        }
    }
}

/// A song that is read ahead. Its steps are handed over without a lock: Windows may let the reader wait for long, and nobody else may have to wait with it.
struct Ahead {
    key: u64,
    stop: AtomicBool,
    done: AtomicBool,
    steps: [AtomicU8; STEPS],
}

struct Job {
    file: PathBuf,
    /// The first step that isn't known, and its second.
    first: usize,
    from: f64,
    /// None for a song of unknown length.
    tap: Option<Tap>,
    to: Arc<Ahead>,
    /// Tempo and mood are found out in the same go.
    mood: Option<Reading>,
    /// And how loud the whole song is.
    loud: Option<crate::even::Reading>,
    /// The song, whatever file it is in.
    song: u64,
}

/// What the one reader is asked for.
enum Order {
    /// The song that plays. It comes before everything else.
    Play(Job),
    /// The song that plays next, for its tempo and its loudness, and which sound of it was measured already.
    Soon(Next, Option<u64>),
    /// What there is to do beside that. Takes the place of the list before.
    Idle(Todo),
}

#[derive(Default)]
struct Inner {
    book: Book,
    /// Songs that changed since the file was written.
    fresh: Vec<u64>,
    /// The playing song and the one that fades out, each with its turn.
    taps: Vec<(u64, Tap)>,
    /// The song that plays and the one before, each with its key, which can depend on the file and on where the sound comes from.
    names: Vec<(Track, u64)>,
    ahead: Option<Arc<Ahead>>,
    /// The way to the one thread that reads ahead.
    reader: Option<Sender<Order>>,
    /// Files that are better left alone.
    marks: Marks,
    even: Even,
}

impl Inner {
    fn put(&mut self, k: u64, s: &Steps) {
        self.book.put(k, s);
        if !self.fresh.contains(&k) {
            self.fresh.push(k);
        }
    }

    fn with(&mut self, turn: u64, f: impl FnOnce(&mut Tap, &mut dyn FnMut(usize, u8))) {
        let Some((_, tap)) = self.taps.iter_mut().find(|t| t.0 == turn) else { return };
        let (mut new, mut any) = ([0; STEPS], false);
        f(tap, &mut |i, v| (new[i], any) = (v, true));
        let k = tap.key;
        if any {
            self.put(k, &new);
        }
    }

    fn key(&self, t: &Track) -> u64 {
        self.names.iter().rev().find(|n| n.0 == *t).map_or_else(|| key(t, 0), |n| n.1)
    }

    /// Hand this to the reader, which starts with the first one.
    fn order(&mut self, o: Order) -> bool {
        if self.reader.is_none() {
            let (tx, rx) = channel();
            if std::thread::Builder::new().name("energy".into()).spawn({ let (marks, even) = (self.marks.clone(), self.even.ahead()); move || reader(rx, marks, even) }).is_ok() {
                self.reader = Some(tx);
            }
        }
        self.reader.as_ref().is_some_and(|r| r.send(o).is_ok())
    }

    fn tap(&mut self, turn: u64, t: &Track, k: u64, at: f64) {
        let extra = self.taps.len().saturating_sub(1);
        self.taps.drain(..extra);
        self.taps.extend(Tap::new(k, t.secs, at).map(|t| (turn, t)));
    }

    /// Take over what was read ahead so far.
    fn collect(&mut self) {
        let Some(a) = self.ahead.clone() else { return };
        // Asked first, so that steps which come in between aren't forgotten.
        let done = a.done.load(Acquire);
        let new: Steps = std::array::from_fn(|i| a.steps[i].load(Relaxed));
        let known = self.book.get(a.key).copied().unwrap_or([0; STEPS]);
        if new.iter().zip(known).any(|(n, k)| *n > 0 && k == 0) {
            self.put(a.key, &new);
        }
        if done {
            self.ahead = None;
        }
    }
}

/// Everything about loudness. Cheap to clone: the decoders and the screen share it.
#[derive(Clone, Default)]
pub struct Energy(Arc<Mutex<Inner>>);

impl Energy {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Files that ended the program before are left out from now on. To be told before anything is read.
    pub fn heed(&self, m: &Marks) {
        self.lock().marks = m.clone();
    }

    /// Songs that are read for something else are measured for this too. To be told before anything is read.
    pub fn level(&self, e: &Even) {
        self.lock().even = e.clone();
    }

    pub fn load(&self) {
        self.load_from(FILE);
    }

    /// A whole path instead of a name leads out of the usual folder; the tests use that.
    fn load_from(&self, name: &str) {
        let b = store::load(name);
        self.lock().book = b;
    }

    /// What is known of this song. Files on this PC are known once they have begun to play.
    pub fn steps(&self, t: Option<&Track>) -> Steps {
        let mut i = self.lock();
        i.collect();
        t.and_then(|t| i.book.get(i.key(t)).copied()).unwrap_or([0; STEPS])
    }

    /// The sound of this turn belongs to this song, from so many seconds on. `other` tells different sounds of the same song apart.
    pub fn begin(&self, turn: u64, t: &Track, at: f64, other: u64) {
        self.came(t, other);
        self.lock().tap(turn, t, key(t, other), at);
    }

    /// This song comes in by itself later. Its sound is on its way already, but the playing one is still the last that began.
    pub fn early(&self, turn: u64, t: &Track, other: u64) {
        self.lock().taps.extend(Tap::new(key(t, other), t.secs, 0.0).map(|t| (turn, t)));
    }

    /// It doesn't come.
    pub fn forget(&self, turn: u64) {
        self.lock().taps.retain(|t| t.0 != turn);
    }

    /// It has come in.
    pub fn came(&self, t: &Track, other: u64) {
        let mut i = self.lock();
        let k = key(t, other);
        i.collect();
        if let Some(a) = i.ahead.take_if(|a| a.key != k) {
            a.stop.store(true, Relaxed);
        }
        if i.book.get(k).is_some() {
            i.put(k, &[0; STEPS]);
        }
        i.names.retain(|n| n.0 != *t);
        let extra = i.names.len().saturating_sub(1);
        i.names.drain(..extra);
        i.names.push((t.clone(), k));
    }

    /// The song that began last goes on at another place.
    pub fn jump(&self, turn: u64, at: f64) {
        let mut i = self.lock();
        if let Some((t, k)) = i.names.last().cloned() {
            i.tap(turn, &t, k, at);
        }
    }

    /// Sound of this turn, before volume and equalizer.
    pub fn add(&self, turn: u64, sound: &[f32]) {
        self.lock().with(turn, |t, set| t.add(sound, set));
    }

    pub fn end(&self, turn: u64) {
        self.lock().with(turn, |t, set| t.end(set));
    }

    /// Read a song on this PC ahead of its playing, until another one begins. One thread does this for all songs, so quick switching can't pile up more.
    /// `mood` listens along for tempo and mood, and `loud` for even loudness. Both want the whole song.
    pub fn read(&self, t: &Track, file: PathBuf, mood: Option<Reading>, loud: Option<crate::even::Reading>) {
        let mut i = self.lock();
        let k = i.key(t);
        if i.ahead.as_ref().is_some_and(|a| a.key == k) {
            return;
        }
        let first = if mood.is_some() || loud.is_some() { Some(0) } else { i.book.get(k).map_or(Some(0), |s| s.iter().position(|v| *v == 0)) };
        let Some(first) = first else { return };
        let from = first as f64 * t.secs as f64 / STEPS as f64;
        let tap = Tap::new(k, t.secs, from);
        if tap.is_none() && mood.is_none() && loud.is_none() {
            return;
        }
        let to = Arc::new(Ahead { key: k, stop: AtomicBool::new(false), done: AtomicBool::new(false), steps: std::array::from_fn(|_| AtomicU8::new(0)) });
        if i.order(Order::Play(Job { file, first, from, tap, to: to.clone(), mood, loud, song: key(t, 0) })) {
            i.ahead = Some(to);
        }
    }

    /// Listen to the song that plays next, for its tempo.
    pub fn soon(&self, s: Next) {
        let mut i = self.lock();
        let known = i.even.known(s.item.key());
        i.order(Order::Soon(s, known));
    }

    /// Listen to these songs when there is nothing better to do. An empty list ends it.
    pub fn idle(&self, t: Todo) {
        let mut i = self.lock();
        // Without anything to do no thread is started.
        if i.reader.is_some() || !t.items.is_empty() {
            i.order(Order::Idle(t));
        }
    }

    /// Write what is new. Takes a moment, so not while drawing.
    pub fn save(&self) {
        self.save_to(FILE);
    }

    fn save_to(&self, name: &str) {
        // A save that is on its way has taken the new songs already: quitting waits for it.
        let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        if self.lock().fresh.is_empty() {
            return;
        }
        // Another window may write too: reading its songs, adding ours and writing must not be mixed with that. What can't be written now is written the next time.
        let Some(_turn) = turn(&store::data_dir().join(name).with_extension("lock")) else { return };
        let (book, fresh) = {
            let mut i = self.lock();
            (i.book.clone(), std::mem::take(&mut i.fresh))
        };
        if store::current::<Book>(name).and_then(|b| store::save(name, &joined(&book, &fresh, b))).is_err() {
            let mut i = self.lock();
            let new: Vec<u64> = fresh.into_iter().filter(|k| !i.fresh.contains(k)).collect();
            i.fresh.extend(new);
        }
    }
}

static SAVING: Mutex<()> = Mutex::new(());

/// The right to change the file, among all windows, until this is dropped or the window ends. None when it isn't to be had within two seconds.
pub(crate) fn turn(path: &Path) -> Option<File> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    let f = OpenOptions::new().write(true).create(true).truncate(false).open(path).ok()?;
    let end = Instant::now() + Duration::from_secs(2);
    while f.try_lock().is_err() {
        if Instant::now() > end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    Some(f)
}

/// The one thread that reads files: the song that plays, then the one that comes next, then those that wait.
fn reader(orders: Receiver<Order>, marks: Marks, even: crate::even::Ahead) {
    win::behind();
    let mut r = Reader { orders, soon: None, todo: None, turn: None, seen: HashMap::new(), marks, even };
    let mut next: Option<Order> = None;
    // How long it is quiet before something is read that isn't playing.
    let mut rest = PAUSE;
    loop {
        let got = match next.take() {
            Some(o) => Ok(o),
            None if r.soon.is_some() || r.todo.is_some() => r.orders.recv_timeout(rest),
            None => r.orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match got {
            Ok(Order::Play(job)) => {
                if !r.play(job) {
                    return;
                }
                rest = PAUSE;
            }
            Ok(o) => {
                r.keep(o);
                rest = PAUSE;
            }
            Err(RecvTimeoutError::Timeout) => (next, rest) = r.idle(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

const PAUSE: Duration = Duration::from_millis(500);

struct Reader {
    orders: Receiver<Order>,
    soon: Option<(Next, Option<u64>)>,
    todo: Option<Todo>,
    /// Held as long as this window reads ahead.
    turn: Option<File>,
    /// What was read since the start, or couldn't be, each with its stamp: a list doesn't know yet what came of it.
    seen: HashMap<u64, u64>,
    marks: Marks,
    even: crate::even::Ahead,
}

impl Reader {
    fn keep(&mut self, o: Order) {
        match o {
            Order::Soon(s, known) => self.soon = Some((s, known)),
            Order::Idle(t) => {
                // The list before may have said something else a moment ago.
                t.progress.set(t.first);
                // One whose reading was interrupted would otherwise be the first at every start.
                let late = self.marks.late();
                self.todo = Some(t).filter(|t| !t.items.is_empty());
                if let Some(t) = self.todo.as_mut().filter(|_| !late.is_empty()) {
                    t.items.make_contiguous().sort_by_key(|i| late.contains(&i.key()));
                }
                if self.todo.is_none() {
                    self.turn = None;
                }
            }
            Order::Play(_) => {}
        }
    }

    /// Always the newest that was asked for. False when nobody asks any more.
    fn play(&mut self, mut job: Job) -> bool {
        // The song itself starts first, and one that is only passed by isn't read.
        loop {
            match self.orders.recv_timeout(PAUSE) {
                Ok(Order::Play(newer)) => job = newer,
                Ok(o) => self.keep(o),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        // A file that can't be read shows that when it plays. Over a network reading would fetch the whole song once more.
        if !job.to.stop.load(Relaxed) && !win::far(&job.file) {
            let key = job.mood.as_ref().map(Reading::key);
            if let (Ok((stamp, true)), Some(k)) = (read(&mut job, &self.marks), key) {
                self.seen.insert(k, stamp);
            }
        }
        job.to.done.store(true, Release);
        true
    }

    /// Read one song that isn't playing. Returns the order that came in between, and how long to rest.
    fn idle(&mut self) -> (Option<Order>, Duration) {
        if let Some(s) = self.soon.take() {
            let o = if s.0.now() { self.listen(&s.0.item, Some(s.1)).1 } else { None };
            // Only a song that plays takes its place.
            if self.soon.is_none() && o.as_ref().is_some_and(|o| matches!(o, Order::Idle(_))) {
                self.soon = Some(s);
            }
            return (o, Duration::from_millis(20));
        }
        const LATER: Duration = Duration::from_secs(30);
        let Some(mut t) = self.todo.take() else { return (None, PAUSE) };
        if !(t.mains)() {
            t.progress.set(State::Battery);
            self.todo = Some(t);
            return (None, LATER);
        }
        if let (None, Some(p)) = (&self.turn, &t.turn) {
            let f = p.parent().and_then(|d| std::fs::create_dir_all(d).ok()).and_then(|_| OpenOptions::new().write(true).create(true).truncate(false).open(p).ok());
            self.turn = f.filter(|f| f.try_lock().is_ok());
            if self.turn.is_none() {
                t.progress.set(State::Other);
                self.todo = Some(t);
                return (None, LATER);
            }
        }
        let Some(s) = t.items.pop_front() else {
            t.progress.set(State::Done);
            self.turn = None;
            return (None, PAUSE);
        };
        if s.fresh() && t.room == 0 {
            t.progress.set(State::Full);
            // Files that were replaced are still looked at.
            t.items.retain(|i| !i.fresh());
            if t.items.is_empty() {
                self.turn = None;
            } else {
                self.todo = Some(t);
            }
            return (None, Duration::ZERO);
        }
        if t.room > 0 {
            t.progress.set(State::Busy);
        }
        let from = Instant::now();
        let (did, order) = if win::fixed(&s.file) { self.listen(&s, None) } else { (Did::Missed, None) };
        match did {
            Did::Read if s.fresh() => {
                t.room -= 1;
                t.progress.read();
            }
            Did::Missed if s.fresh() => t.progress.miss(),
            Did::Stopped => t.items.push_front(s),
            _ => {}
        }
        // A new list takes the place of this one.
        self.todo = Some(t);
        // Half of the time it rests. What is only looked at takes no time.
        (order, if did == Did::Read { from.elapsed().clamp(Duration::from_millis(20), Duration::from_secs(5)) } else { Duration::from_millis(1) })
    }

    /// Listen to a file for its tempo and mood, until something else is asked for. How loud it is at each place isn't kept: thousands of songs that may never play would push out those that did.
    /// `soon`: it plays next, so its loudness is reason enough, unless it is that of the sound that is known.
    fn listen(&mut self, s: &Item, soon: Option<Option<u64>>) -> (Did, Option<Order>) {
        let stamp = Song::stamp_of(std::fs::metadata(&s.file));
        if self.seen.get(&s.key()) == Some(&stamp) {
            return (Did::Read, None);
        }
        let (mut mood, mut loud) = (s.start(stamp), self.even.read(s.key(), s.other(stamp), soon.flatten()));
        if mood.is_none() && (loud.is_none() || soon.is_none()) {
            return (Did::Knew, None);
        }
        let Some(hold) = self.marks.begin(s.key(), stamp) else { return (Did::Missed, None) };
        let Ok(mut song) = Song::open_file(&s.file) else {
            hold.fine();
            self.seen.insert(s.key(), stamp);
            return (Did::Missed, None);
        };
        let ended = loop {
            match self.orders.try_recv() {
                Ok(o) => return (Did::Stopped, Some(o)),
                Err(TryRecvError::Disconnected) => return (Did::Stopped, None),
                Err(TryRecvError::Empty) => {}
            }
            match song.next() {
                Ok(true) => {
                    if let Some(m) = &mut mood {
                        m.add(&song.out);
                    }
                    if let Some(l) = &mut loud {
                        l.add(&song.out);
                    }
                }
                Ok(false) => break true,
                Err(_) => break false,
            }
            if mood.as_ref().is_some_and(|m| m.enough(song.secs)) {
                break false;
            }
        };
        hold.fine();
        self.seen.insert(s.key(), stamp);
        if let Some(m) = mood {
            m.end(ended);
        }
        if let Some(l) = loud.filter(|_| ended) {
            l.end();
        }
        (Did::Read, None)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Did {
    Read,
    Knew,
    Missed,
    Stopped,
}

/// Read the song that plays. Tells its stamp, and whether it came to its end.
fn read(job: &mut Job, marks: &Marks) -> Result<(u64, bool), String> {
    let hold = marks.begin(job.song, Song::stamp_of(std::fs::metadata(&job.file))).ok_or("This song's audio can't be read.")?;
    let r = read_on(job);
    // Broken off it says nothing about the rest of the file.
    if !matches!(r, Ok((_, false))) {
        hold.fine();
    }
    r
}

fn read_on(job: &mut Job) -> Result<(u64, bool), String> {
    let mut song = Song::open_file(&job.file)?;
    if job.first > 0 {
        song.seek(job.from)?;
    }
    let to = job.to.clone();
    let mut set = |i: usize, v: u8| to.steps[i].store(v, Relaxed);
    let mut ended = false;
    while !to.stop.load(Relaxed) {
        if !song.next()? {
            ended = true;
            break;
        }
        if let Some(t) = &mut job.tap {
            t.add(&song.out, &mut set);
        }
        if let Some(m) = job.mood.take_if(|m| m.enough(song.secs)) {
            m.end(false);
        }
        if let Some(m) = &mut job.mood {
            m.add(&song.out);
        }
        if let Some(l) = &mut job.loud {
            l.add(&song.out);
        }
    }
    if let Some(l) = job.loud.take().filter(|_| ended) {
        l.end();
    }
    if let Some(t) = &mut job.tap {
        t.end(&mut set);
    }
    if let Some(m) = job.mood.take().filter(|_| ended) {
        m.end(true);
    }
    Ok((song.stamp, ended))
}

/// The file's songs with the new ones of this window.
fn joined(mine: &Book, fresh: &[u64], file: Option<Book>) -> Book {
    let Some(mut b) = file else { return mine.clone() };
    for k in fresh {
        if let Some(s) = mine.get(*k) {
            b.put(*k, s);
        }
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Service;

    fn song(id: &str, secs: u32) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: "".into(), artist: "".into(), secs, cover: None }
    }

    /// So many seconds of a tone, as left and right samples.
    fn tone(secs: f64, loud: f32) -> Vec<f32> {
        (0..(secs * RATE as f64) as usize).flat_map(|i| [(i as f32 * 0.06).sin() * loud; 2]).collect()
    }

    fn feed(e: &Energy, turn: u64, sound: &[f32]) {
        sound.chunks(2048).for_each(|c| e.add(turn, c));
    }

    #[test]
    fn quitting_waits_for_a_save_that_is_on_its_way() {
        let busy = SAVING.lock().unwrap();
        let t = std::thread::spawn(|| Energy::default().save_to("energy-none.json"));
        std::thread::sleep(Duration::from_millis(80));
        assert!(!t.is_finished());
        drop(busy);
        t.join().unwrap();
    }

    #[test]
    fn a_song_is_measured_while_it_plays() {
        let (e, t) = (Energy::default(), song("a", 24));
        e.begin(1, &t, 0.0, 0);
        // Steps of 0.2 seconds: half of the song quiet, a quarter loud.
        feed(&e, 1, &tone(12.0, 0.03));
        let half = e.steps(Some(&t));
        feed(&e, 1, &tone(6.05, 0.9));
        let s = e.steps(Some(&t));
        assert!(half[..60].iter().all(|v| *v == half[0] && *v > 0) && half[60..].iter().all(|v| *v == 0), "{half:?}");
        assert_eq!(s[..60], half[..60], "what is shown doesn't change");
        assert!(s[60..90].iter().all(|v| *v == s[60]) && level(s[60]) >= level(s[0]) + 4, "{s:?}");
        assert!(s[90..].iter().all(|v| *v == 0));
        // Sound of a turn nobody knows, and the other song, change nothing.
        feed(&e, 9, &tone(1.0, 0.5));
        assert!(e.steps(Some(&t)) == s && e.steps(Some(&song("b", 24))) == [0; STEPS] && e.steps(None) == [0; STEPS]);
    }

    #[test]
    fn a_jump_fills_only_what_was_heard() {
        let (e, t) = (Energy::default(), song("a", 120));
        e.begin(1, &t, 0.0, 0);
        feed(&e, 1, &tone(3.2, 0.5));
        e.jump(2, 60.7);
        // Less than half of second 60, then whole ones.
        feed(&e, 2, &tone(2.35, 0.5));
        let known: Vec<usize> = e.steps(Some(&t)).iter().enumerate().filter(|s| *s.1 > 0).map(|s| s.0).collect();
        assert_eq!(known, [0, 1, 2, 61, 62]);
        // The song before is still measured while it fades out; the one before that isn't.
        e.begin(3, &song("b", 120), 0.0, 0);
        feed(&e, 2, &tone(1.0, 0.5));
        e.begin(4, &song("c", 120), 0.0, 0);
        feed(&e, 2, &tone(1.0, 0.5));
        let s = e.steps(Some(&t));
        assert!(s[63] > 0 && s[64] == 0);
    }

    #[test]
    fn odd_lengths_and_odd_sound_do_no_harm() {
        let e = Energy::default();
        let live = song("live", 0);
        e.begin(1, &live, 0.0, 0);
        feed(&e, 1, &tone(1.0, 0.5));
        e.end(1);
        assert_eq!(e.steps(Some(&live)), [0; STEPS]);
        // Longer than it says, started behind its end, no number at all, silence.
        let t = song("short", 2);
        e.begin(2, &t, 0.0, 0);
        feed(&e, 2, &tone(3.0, 0.5));
        e.end(2);
        assert!(e.steps(Some(&t)).iter().all(|v| *v > 0));
        e.begin(3, &t, 99.0, 0);
        feed(&e, 3, &tone(1.0, 0.5));
        let t = song("bad", 2);
        e.begin(4, &t, 0.0, 0);
        feed(&e, 4, &[f32::NAN; RATE as usize]);
        feed(&e, 4, &vec![0.0; RATE as usize]);
        feed(&e, 4, &[f32::INFINITY; RATE as usize]);
        e.end(4);
        assert!(e.steps(Some(&t)).iter().all(|v| *v <= MOST));
        // A song that ends in the middle of a step.
        let t = song("ends", 120);
        e.begin(5, &t, 118.0, 0);
        feed(&e, 5, &tone(1.8, 0.5));
        e.end(5);
        assert!(e.steps(Some(&t))[118..].iter().all(|v| *v > 0));
    }

    #[test]
    fn levels_rise_with_loudness_and_cover_every_width() {
        let v: Vec<u8> = (0..=60).map(|db| level(value(10f64.powf((db as f64 - 60.0) / 10.0)))).collect();
        assert!(v.windows(2).all(|w| w[0] <= w[1]) && v[0] == 1 && v[60] == LEVELS && level(0) == 0, "{v:?}");
        assert!((1..=LEVELS).all(|l| v.contains(&l)), "{v:?}");
        let mut s = [0; STEPS];
        s[STEPS - 1] = MOST;
        s[7] = MOST;
        for w in [1, 64, 80, 119, 120, 121, 209, 500] {
            let l: Vec<u8> = (0..w).map(|x| at(&s, x, w)).collect();
            assert_eq!(l[w - 1], LEVELS, "{w}");
            assert!(w < 64 || l.iter().any(|v| *v == 0), "{w}");
            assert!(l[..(w / 2).max(1)].contains(&LEVELS), "{w}");
        }
    }

    #[test]
    fn the_file_is_small_and_forgets_the_oldest() {
        let mut b = Book::default();
        for i in 0..SONGS as u64 + 5 {
            b.put(i, &[(i % 27) as u8; STEPS]);
        }
        b.put(9, &[3; STEPS]);
        let j = serde_json::to_vec(&b).unwrap();
        assert!(j.len() < 400_000 && b.0.len() == SONGS, "{}", j.len());
        assert!(b.get(4).is_none() && b.get(5).is_some() && b.0.last().unwrap().0 == 9);
        let back: Book = serde_json::from_slice(&j).unwrap();
        assert!(back.0 == b.0);
        // Lines somebody changed by hand are left out.
        let odd: Book = serde_json::from_str(r#"{"songs":[["zz","a"],["0a","abc"]]}"#).unwrap();
        assert!(odd.0.is_empty() && serde_json::from_str::<Book>("{}").unwrap().0.is_empty());
    }

    #[test]
    fn two_windows_keep_each_others_songs() {
        let one = |v: u8| { let mut s = [0; STEPS]; s[v as usize] = v; s };
        let (mut mine, mut file) = (Book::default(), Book::default());
        (1..4).for_each(|k| mine.put(k, &one(1)));
        file.put(8, &one(2));
        file.put(2, &one(2));
        let b = joined(&mine, &[2, 3], Some(file));
        assert_eq!(b.0.iter().map(|s| s.0).collect::<Vec<_>>(), [8, 2, 3]);
        assert_eq!(b.get(2).unwrap()[1..3], [1, 2]);
        assert_eq!(joined(&mine, &[2], None).0.len(), 3);
    }

    /// A file of so many seconds, its second half louder.
    fn wav(name: &str, secs: u32) -> PathBuf {
        let n = secs * RATE * 2;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n).to_le_bytes());
        b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        b.extend(RATE.to_le_bytes());
        b.extend((RATE * 2).to_le_bytes());
        b.extend(b"\x02\0\x10\0data");
        b.extend(n.to_le_bytes());
        let half = tone(secs as f64 / 2.0, 1.0);
        b.extend([0.02, 0.8].iter().flat_map(|k| half.chunks(2).map(move |f| (f[0] * k * 32767.0) as i16)).flat_map(i16::to_le_bytes));
        let p = std::env::temp_dir().join(format!("tp-energy-{name}-{}.wav", std::process::id()));
        std::fs::write(&p, b).unwrap();
        p
    }

    fn wait(e: &Energy) {
        for _ in 0..600 {
            e.steps(None);
            if e.lock().ahead.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("still reading");
    }

    #[test]
    fn a_file_is_read_ahead_and_another_song_stops_it() {
        let p = wav("ahead", 30);
        let (e, t) = (Energy::default(), song("file", 30));
        e.begin(1, &t, 0.0, 0);
        e.read(&t, p.clone(), None, None);
        e.read(&t, p.clone(), None, None);
        // A jump in the song doesn't end it.
        e.jump(2, 9.0);
        wait(&e);
        let s = e.steps(Some(&t));
        assert!(s.iter().all(|v| *v > 0) && level(s[10]) + 4 <= level(s[100]), "{s:?}");
        // Known songs aren't read again, and the next song ends the reading of this one.
        e.read(&t, p.clone(), None, None);
        assert!(e.lock().ahead.is_none());
        let u = song("other", 30);
        e.begin(3, &u, 0.0, 0);
        e.read(&u, p.clone(), None, None);
        e.begin(4, &t, 0.0, 0);
        assert!(e.lock().ahead.is_none());
        std::thread::sleep(Duration::from_millis(900));
        assert_eq!(e.steps(Some(&u)), [0; STEPS]);
        // A file that isn't there.
        e.read(&u, p.with_extension("gone"), None, None);
        wait(&e);
        let _ = std::fs::remove_file(p);
    }

    /// An empty folder for the files of one test.
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tp-energy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn what_was_learned_is_there_after_a_restart() {
        let d = folder("restart");
        let (e, t, name) = (Energy::default(), song("a", 24), d.join("energy.json").display().to_string());
        e.save_to(&name);
        assert!(!d.exists(), "nothing new, nothing written");
        e.begin(1, &t, 0.0, 0);
        feed(&e, 1, &tone(6.0, 0.5));
        e.save_to(&name);
        let next = Energy::default();
        next.load_from(&name);
        assert!(next.steps(Some(&t)) == e.steps(Some(&t)) && next.steps(Some(&t))[20] > 0);
        // While another window holds the file, nothing is lost and nobody waits for long.
        feed(&e, 1, &tone(6.0, 0.5));
        let held = turn(&d.join("energy.lock")).unwrap();
        let at = Instant::now();
        e.save_to(&name);
        assert!(at.elapsed() < Duration::from_secs(4));
        drop(held);
        e.save_to(&name);
        next.load_from(&name);
        assert!(next.steps(Some(&t))[50] > 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn two_windows_that_write_at_once_lose_nothing() {
        let d = folder("two");
        let name = d.join("energy.json").display().to_string();
        std::thread::scope(|all| {
            for window in 0..2u64 {
                let name = &name;
                all.spawn(move || {
                    let e = Energy::default();
                    for i in 0..25 {
                        e.lock().put(window * 100 + i, &[5; STEPS]);
                        e.save_to(name);
                    }
                    assert!(e.lock().fresh.is_empty());
                });
            }
        });
        let e = Energy::default();
        e.load_from(&name);
        let lost: Vec<u64> = (0..25).chain(100..125).filter(|k| e.lock().book.get(*k).is_none()).collect();
        assert!(lost.is_empty(), "{lost:?}");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn another_sound_of_the_same_song_has_its_own_values() {
        let (e, t) = (Energy::default(), song("same", 24));
        e.begin(1, &t, 0.0, 7);
        feed(&e, 1, &tone(6.0, 0.9));
        let loud = e.steps(Some(&t));
        e.begin(2, &t, 0.0, 8);
        assert_eq!(e.steps(Some(&t)), [0; STEPS]);
        e.jump(3, 6.0);
        feed(&e, 3, &tone(6.0, 0.03));
        assert!(e.steps(Some(&t))[40] > 0 && e.steps(Some(&t))[10] == 0);
        e.begin(4, &t, 0.0, 7);
        assert_eq!(e.steps(Some(&t)), loud);
        // A file that was replaced is noticed.
        let p = wav("stamp", 1);
        let (one, again) = (Song::open_file(&p).unwrap().stamp, Song::open_file(&p).unwrap().stamp);
        std::fs::copy(wav("stamp2", 2), &p).unwrap();
        let two = Song::open_file(&p).unwrap().stamp;
        assert!(one == again && one != two && one != 0);
        let _ = (std::fs::remove_file(&p), std::fs::remove_file(wav("stamp2", 2)));
    }

    #[test]
    fn quick_switching_reads_only_the_last_song_and_nothing_far_away() {
        let p = wav("quick", 10);
        let e = Energy::default();
        for n in 0..50 {
            let t = song(&format!("s{n}"), 10);
            e.begin(n, &t, 0.0, 0);
            e.read(&t, p.clone(), None, None);
        }
        wait(&e);
        let known = (0..50).filter(|n| e.steps(Some(&song(&format!("s{n}"), 10))) != [0; STEPS]).collect::<Vec<_>>();
        assert_eq!(known, [49]);
        assert!(!win::far(&p) && !win::far(&std::fs::canonicalize(&p).unwrap()));
        assert!(win::far(Path::new(r"\\server\music\a.mp3")) && win::far(Path::new(r"\\?\UNC\server\music\a.mp3")) && win::far(Path::new("//server/music/a.mp3")));
        let _ = std::fs::remove_file(p);
    }

    /// What it costs: cargo test --release live_energy -- --ignored --nocapture. ENERGY_FILE can name a real song.
    #[test]
    #[ignore]
    fn live_energy_cost() {
        let sound = tone(240.0, 0.5);
        let (e, t) = (Energy::default(), song("a", 240));
        e.begin(1, &t, 0.0, 0);
        let at = std::time::Instant::now();
        feed(&e, 1, &sound);
        println!("measuring 4 minutes of sound: {:?}", at.elapsed());
        (0..SONGS as u64).for_each(|i| e.lock().put(i, &[9; STEPS]));
        let at = std::time::Instant::now();
        (0..1000).for_each(|_| _ = std::hint::black_box(e.steps(Some(&song("none", 1)))));
        println!("asking once, song unknown, file full: {:?}", at.elapsed() / 1000);
        if let Some(f) = std::env::var_os("ENERGY_FILE").map(PathBuf::from) {
            let secs = Song::open_file(&f).unwrap().secs;
            let (t, before) = (song("real", secs), win::memory_mb());
            let at = std::time::Instant::now();
            e.read(&t, f, None, None);
            std::thread::sleep(Duration::from_millis(700));
            println!("memory {before} MB, while reading {} MB", win::memory_mb());
            wait(&e);
            println!("{secs} s of a real file read in {:?}, with half a second of waiting", at.elapsed());
            println!("{}", e.steps(Some(&t)).iter().map(|v| char::from(b'0' + level(*v))).collect::<String>());
        }
    }
}
