//! What a song is like: its tempo and where its beats are, how lively it is, and how much is sung. It listens to each song as it arrives,
//! and reads the songs on this PC ahead. Of every song a few small numbers are kept, never its sound, and nothing leaves this PC.
use crate::lyrics::Lyrics;
use crate::model::{Service, Track};
use crate::{energy, store, win};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
mod beat;
mod ear;
pub mod words;
pub mod mark;
use ear::Ear;

const FILE: &str = "moods.json";
/// Songs kept; the ones heard longest ago go first. Reading ahead stops before, so that it pushes nothing out.
const SONGS: usize = 10_000;
pub const AHEAD: usize = 8_000;
/// Seconds after which the first answer is there, and after which it is looked at again.
const EVERY: f64 = 30.0;
/// A shorter piece of a song says too little, unless it is the whole song.
const LEAST: f64 = 20.0;
/// No more of a song goes into its tempo and its mood. Of a longer one only the end is listened to after this.
const MOST: f64 = 8.0 * 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mood {
    /// Beats in a minute; 0 without a clear beat.
    pub bpm: f64,
    /// From 0, still, to 1, wild.
    pub energy: f32,
    /// From 0, nothing is sung, to 1, sung all the way.
    pub voice: f32,
    /// Seconds from the start of the song to a beat. In most of the song the others are at `beat_at + n * 60 / bpm`.
    pub beat_at: f64,
    /// How certain it is that the beats lie there from the first to the last. It is at most 0.5 when the start or the end goes otherwise,
    /// so a song is mixed by `start` and `end`, not by this. It is a judgement of what was measured, never a promise.
    pub sure: f32,
    /// How certain it is that this is the tempo people count, and not half or double of it. The beats are right either way.
    pub clear: f32,
}

/// The beats in the first or the last 30 seconds of a song, found there alone. They are at `beat_at + n * 60 / bpm`, and only in that part.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// 0 without a clear beat.
    pub bpm: f64,
    /// Seconds from the start of the song to the first beat of this part.
    pub beat_at: f64,
    /// From 0.7 on nothing was found that speaks against these beats: bass and drums agree, no other tempo fits as well, and they stay in place to the outer end.
    /// That makes a mix on them likely to be right, not certain. Half or double is told by `Mood::clear`.
    /// At most 0.5 after a jump, where places are less exact, and for a Spotify song that came from YouTube, whose recording may begin elsewhere.
    pub sure: f32,
}

/// What is known of this song, once it was heard or read.
pub fn of(t: &Track) -> Option<Mood> {
    all().of(t)
}

/// The beats where the song begins. None when that part wasn't heard or has no beat.
pub fn start(t: &Track) -> Option<Place> {
    all().places(t)?.0
}

/// The beats in its last 30 seconds. None when it wasn't heard to its end, or has no beat there.
pub fn end(t: &Track) -> Option<Place> {
    all().places(t)?.1
}

/// The songs of this program. Tests make their own.
pub fn all() -> &'static Moods {
    static ALL: LazyLock<Moods> = LazyLock::new(Moods::default);
    &ALL
}

/// Names a song by a number, so the file holds no titles, paths or addresses. It must stay the same for ever (FNV-1a), and is the same as in the energy line.
pub(crate) fn key(t: &Track) -> u64 {
    key_of(t.service, &t.id)
}

pub(crate) fn key_of(s: Service, id: &str) -> u64 {
    s.name().bytes().chain([0]).chain(id.bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Whether the file of the song that plays next may be read before it plays. This is the only place that says so: `listen` is the switch "Listen ahead", `mixing` that of mixing on the beat.
/// Who switched "Listen ahead" off wants nothing read ahead. Mains and the drive are asked when it is read.
pub fn may_read_next(listen: Option<bool>, mixing: bool) -> bool {
    listen.unwrap_or(mixing)
}

// ---- what is kept ----

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Known {
    mood: Mood,
    /// The beats in the first and in the last part.
    first: Place,
    last: Place,
    /// Which sound it was: 1 for a Spotify song from YouTube, for a file of the user's its size and age, otherwise 0.
    other: u64,
    /// Heard to its end, or as far as is listened.
    whole: bool,
    /// Seconds that were listened to; 0 when only the words are known.
    heard: u32,
    /// Heard from its start on.
    start: bool,
    /// From the lyrics: 0 unknown, otherwise 1 (nothing is sung) to 101.
    words: u32,
    /// Larger is later.
    turn: u32,
}

impl Known {
    fn better(&self, old: &Known) -> bool {
        if self.heard == 0 || old.heard == 0 {
            return self.heard > 0;
        }
        if self.other != old.other {
            // A file that took the other one's place is another song. But what came from YouTube never takes the place of Spotify's own.
            return self.other != 1;
        }
        if self.start == old.start { self.heard >= old.heard } else { self.start && self.heard >= 60 }
    }

    fn mood(&self) -> Option<Mood> {
        // Written lyrics say more about singing than listening does.
        let voice = if self.words > 0 { (self.words - 1) as f32 / 100.0 } else { self.mood.voice };
        (self.heard > 0).then_some(Mood { voice, ..self.mood })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
struct Book {
    songs: HashMap<u64, Known>,
    turn: u32,
}

/// The same as it is in the file, the last heard at the end: a name, then tempo, beat, energy, voice, both certainties, seconds heard, 1 from the start and 2 to the end, words,
/// tempo, beat and certainty of the first and of the last part, and which sound it was, in two halves.
#[derive(Default, Serialize, Deserialize)]
struct Written {
    #[serde(default)]
    songs: Vec<(String, Row)>,
}

/// Another version may write fewer numbers, or more, and other things behind them: those missing are 0, those behind are left out.
#[derive(Serialize)]
#[serde(transparent)]
struct Row([u32; 17]);

impl<'de> Deserialize<'de> for Row {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Row, D::Error> {
        struct Numbers;
        impl<'de> serde::de::Visitor<'de> for Numbers {
            type Value = Row;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a list of numbers")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut s: A) -> Result<Row, A::Error> {
                let mut row = [0; 17];
                for v in &mut row {
                    match s.next_element()? {
                        Some(n) => *v = n,
                        None => return Ok(Row(row)),
                    }
                }
                while s.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(Row(row))
            }
        }
        d.deserialize_seq(Numbers)
    }
}

impl From<Book> for Written {
    fn from(b: Book) -> Written {
        let mut v: Vec<(u64, Known)> = b.songs.into_iter().collect();
        v.sort_by_key(|s| s.1.turn);
        let part = |x: f32| (x.clamp(0.0, 1.0) * 100.0).round() as u32;
        let fine = |x: f64, by: f64| (x * by).round() as u32;
        // Rounded down, so that nothing is more certain in the file than it was.
        let sure = |x: f32| (x.clamp(0.0, 1.0) * 100.0) as u32;
        Written { songs: v.into_iter().map(|(k, s)| {
            let (m, a, b) = (s.mood, s.first, s.last);
            (format!("{k:016x}"), Row([
                fine(m.bpm, 1e5), fine(m.beat_at, 1e4), part(m.energy), part(m.voice), sure(m.sure), part(m.clear), s.heard, s.start as u32 + 2 * s.whole as u32, s.words,
                fine(a.bpm, 1e3), fine(a.beat_at, 1e4), sure(a.sure), fine(b.bpm, 1e3), fine(b.beat_at, 1e4), sure(b.sure), s.other as u32, (s.other >> 32) as u32,
            ]))
        }).collect() }
    }
}

impl From<Written> for Book {
    fn from(w: Written) -> Book {
        let mut b = Book::default();
        let part = |x: u32| x.min(100) as f32 / 100.0;
        let over = w.songs.len().saturating_sub(SONGS);
        for (k, Row(v)) in w.songs.into_iter().skip(over) {
            let Ok(k) = u64::from_str_radix(&k, 16) else { continue };
            let mood = Mood { bpm: (v[0] as f64 / 1e5).min(400.0), beat_at: v[1] as f64 / 1e4, energy: part(v[2]), voice: part(v[3]), sure: part(v[4]), clear: part(v[5]) };
            let place = |i: usize| Place { bpm: (v[i] as f64 / 1e3).min(400.0), beat_at: v[i + 1] as f64 / 1e4, sure: part(v[i + 2]) };
            b.turn += 1;
            b.songs.insert(k, Known { mood, first: place(9), last: place(12), other: v[15] as u64 | (v[16] as u64) << 32, heard: v[6], start: v[7] & 1 > 0, whole: v[7] & 2 > 0, words: v[8].min(101), turn: b.turn });
        }
        b
    }
}

impl Book {
    /// This song is now the last heard. The better of what was known and what is new stays.
    fn put(&mut self, k: u64, new: Known) {
        self.turn += 1;
        let old = self.songs.entry(k).or_default();
        let words = if new.words > 0 { new.words } else { old.words };
        if new.better(old) {
            *old = new;
        }
        (old.words, old.turn) = (words, self.turn);
        if self.songs.len() > SONGS {
            let first = self.songs.iter().min_by_key(|s| s.1.turn).map(|s| *s.0);
            first.map(|k| self.songs.remove(&k));
        }
    }
}

// ---- listening ----

/// Listens to one song as its sound comes by.
pub struct Tap {
    key: u64,
    ear: Ear,
    /// Where in the song it began, in seconds.
    from: f64,
    /// Seconds of the whole song, 0 when unknown.
    secs: u32,
    other: u64,
    /// Seconds of sound after which it is looked at.
    next: f64,
    over: bool,
}

impl Tap {
    fn new(key: u64, secs: u32, from: f64, other: u64) -> Tap {
        Tap { key, ear: Ear::new(), from, secs, other, next: EVERY, over: false }
    }

    /// What is known by now, when it is time to look.
    fn add(&mut self, sound: &[f32]) -> Option<Known> {
        if self.over {
            return None;
        }
        self.ear.add(sound);
        if self.ear.secs() < self.next || self.next > MOST {
            return None;
        }
        self.next += EVERY;
        Some(self.known(false))
    }

    /// The sound is over.
    fn end(&mut self) -> Option<Known> {
        let heard = self.ear.secs();
        let enough = heard >= LEAST || (self.from == 0.0 && heard > 1.0);
        // It may have broken off.
        let ended = self.secs == 0 || self.from + heard + 4.0 >= self.secs as f64;
        (!std::mem::replace(&mut self.over, true) && enough).then(|| self.known(ended))
    }

    fn known(&self, ended: bool) -> Known {
        let ((mut mood, mut first, mut last), start) = (self.ear.mood(), self.from < 0.001);
        if !start {
            first = Place::default();
            last.beat_at += self.from;
            if mood.bpm > 0.0 {
                mood.beat_at = (mood.beat_at + self.from) % (60.0 / mood.bpm);
            }
        }
        if !ended {
            last = Place::default();
        }
        if !start || self.other == 1 {
            for s in [&mut mood.sure, &mut first.sure, &mut last.sure] {
                *s = s.min(0.5);
            }
        }
        Known { mood, first, last, other: self.other, whole: start && ended, heard: self.ear.secs().round().max(1.0) as u32, start, ..Known::default() }
    }
}

// ---- reading ahead: what the reader of the energy line does for this ----

/// A file that is listened to without playing it. What comes of it is sent, not stored: no lock is held by a thread that others may have to wait for.
pub struct Reading {
    tap: Tap,
    to: Sender<(u64, Known)>,
}

impl Reading {
    pub fn key(&self) -> u64 {
        self.tap.key
    }

    pub fn add(&mut self, sound: &[f32]) {
        self.tap.ear.add(sound);
    }

    /// Enough was heard of a recording that is so long that nobody mixes its end.
    pub fn enough(&self, secs: u32) -> bool {
        const LONG: u32 = 1200;
        secs > LONG && self.tap.ear.secs() > MOST
    }

    /// `ended` when the file is read to its end.
    pub fn end(self, ended: bool) {
        // However short it is, there is no more of it.
        let k = self.tap.known(ended);
        let _ = self.to.send((self.tap.key, Known { whole: true, ..k }));
    }
}

/// A song with a file on this PC, and what is known of it.
pub struct Item {
    pub file: PathBuf,
    key: u64,
    secs: u32,
    /// Which sound it is. None for a file of the user's, which can have been replaced: the file itself tells.
    other: Option<u64>,
    known: Option<u64>,
    to: Sender<(u64, Known)>,
}

impl Item {
    pub fn key(&self) -> u64 {
        self.key
    }

    /// Which sound the file gives for its loudness, with this stamp: the same as `even::sound`.
    pub fn other(&self, stamp: u64) -> u64 {
        self.other.filter(|o| *o != 1).unwrap_or(stamp)
    }

    /// Nothing at all is known of it.
    pub fn fresh(&self) -> bool {
        self.known.is_none()
    }

    /// None when this very file is known already. `stamp` is its size and age.
    pub fn start(&self, stamp: u64) -> Option<Reading> {
        let other = self.other.unwrap_or(stamp);
        (!same(self.known, other)).then(|| Reading { tap: Tap::new(self.key, self.secs, 0.0, other), to: self.to.clone() })
    }
}

/// What the reader is doing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[repr(u8)]
pub enum State {
    #[default]
    Off,
    Busy,
    /// Waits for the mains.
    Battery,
    /// Another window does it.
    Other,
    /// As many are known as may be known in advance.
    Full,
    Done,
}

/// How far reading ahead is. The screen looks at it without waiting for anybody.
#[derive(Default)]
pub struct Progress {
    state: AtomicU8,
    /// Songs on this PC, those of them that nobody listened to yet, and those that can't be read or are on a drive that isn't built in.
    all: AtomicUsize,
    left: AtomicUsize,
    missed: AtomicUsize,
    /// The song that plays next may be read.
    next: AtomicBool,
}

impl Progress {
    pub fn set(&self, s: State) {
        self.state.store(s as u8, Relaxed);
    }
    pub fn read(&self) {
        let _ = self.left.try_update(Relaxed, Relaxed, |n| n.checked_sub(1));
    }
    pub fn miss(&self) {
        self.read();
        self.missed.fetch_add(1, Relaxed);
    }
    /// What it does, songs that are known, all, and those that can't be.
    pub fn now(&self) -> (State, usize, usize, usize) {
        let s = [State::Off, State::Busy, State::Battery, State::Other, State::Full, State::Done][self.state.load(Relaxed).min(5) as usize];
        let (all, missed) = (self.all.load(Relaxed), self.missed.load(Relaxed));
        (s, all.saturating_sub(self.left.load(Relaxed) + missed), all, missed)
    }
}

/// The song that plays next, to be read before it does.
pub struct Next {
    pub item: Item,
    may: Arc<Progress>,
    mains: fn() -> bool,
}

impl Next {
    /// Whether it may be read at this moment: nobody switched that off meanwhile, the PC isn't on its battery, and the file is really here. Asks the disk.
    pub fn now(&self) -> bool {
        self.may.next.load(Relaxed) && (self.mains)() && win::fixed(&self.item.file)
    }
}

/// Songs to read when there is nothing better to do.
pub struct Todo {
    pub items: VecDeque<Item>,
    /// How many more may be known in advance.
    pub room: usize,
    pub progress: Arc<Progress>,
    /// What it says when the reader takes this list.
    pub first: State,
    /// A file that one window holds as long as it reads, so that two don't do the same.
    pub turn: Option<PathBuf>,
    pub mains: fn() -> bool,
}

// ---- everything together ----

struct Inner {
    book: Book,
    /// Songs that changed since the file was written.
    fresh: HashSet<u64>,
    /// The playing song and the one that fades out, each with its turn.
    taps: Vec<(u64, Arc<Mutex<Tap>>)>,
    /// The song that began last: its key, its length and which sound it is.
    last: Option<(u64, u32, u64)>,
    /// What the reader found.
    news: (Sender<(u64, Known)>, Receiver<(u64, Known)>),
}

impl Inner {
    fn put(&mut self, k: u64, new: Known) {
        self.book.put(k, new);
        self.fresh.insert(k);
    }

    fn collect(&mut self) {
        while let Ok((k, new)) = self.news.1.try_recv() {
            self.put(k, new);
        }
    }

    fn known(&self, k: u64) -> Option<u64> {
        self.book.songs.get(&k).filter(|s| s.whole).map(|s| s.other)
    }

    fn tap(&mut self, turn: u64, at: f64) {
        let extra = self.taps.len().saturating_sub(1);
        self.taps.drain(..extra);
        // A song that was heard to its end before isn't listened to again. Of one that broke off, more can be learned.
        if let Some((k, secs, other)) = self.last.filter(|l| !same(self.known(l.0), l.2)) {
            self.taps.push((turn, Arc::new(Mutex::new(Tap::new(k, secs, at.max(0.0), other)))));
        }
    }
}

/// Everything that is known about songs. Cheap to clone: the decoders and the screen share it.
#[derive(Clone)]
pub struct Moods(Arc<Mutex<Inner>>, pub Arc<Progress>);

impl Default for Moods {
    fn default() -> Self {
        Moods(Arc::new(Mutex::new(Inner { book: Book::default(), fresh: HashSet::new(), taps: Vec::new(), last: None, news: channel() })), Arc::default())
    }
}

/// Which sound of this song a file or a stream gives: the same number as in the energy line.
pub fn other(t: &Track, stamp: u64) -> u64 {
    match t.service {
        Service::Local => stamp,
        Service::Spotify | Service::Apple => 1,
        Service::YouTube | Service::Podcast => 0,
    }
}

/// This sound is known. Of a Spotify song its own is enough, and better than the one from YouTube.
fn same(known: Option<u64>, other: u64) -> bool {
    known.is_some_and(|k| k == other || (other == 1 && k == 0))
}

impl Moods {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        let mut i = self.0.lock().unwrap_or_else(|e| e.into_inner());
        i.collect();
        i
    }

    pub fn load(&self) {
        self.load_from(FILE);
    }

    /// A whole path instead of a name leads out of the usual folder; the tests use that.
    fn load_from(&self, name: &str) {
        let b = store::load(name);
        self.lock().book = b;
    }

    pub fn of(&self, t: &Track) -> Option<Mood> {
        self.lock().book.songs.get(&key(t))?.mood()
    }

    pub(crate) fn places(&self, t: &Track) -> Option<(Option<Place>, Option<Place>)> {
        let i = self.lock();
        let k = i.book.songs.get(&key(t))?;
        let some = |p: Place| (p.bpm > 0.0).then_some(p);
        Some((some(k.first), some(k.last)))
    }

    /// What is known was learned from this very sound, not from another recording or from a file that was replaced.
    pub fn is(&self, t: &Track, other: u64) -> bool {
        self.lock().book.songs.get(&key(t)).is_some_and(|k| k.heard > 0 && k.other == other)
    }

    /// This song comes in by itself later. Its sound is on its way already, but the playing one is still the last that began.
    pub fn early(&self, turn: u64, t: &Track, other: u64) {
        let (mut i, k) = (self.lock(), key(t));
        if !same(i.known(k), other) {
            i.taps.push((turn, Arc::new(Mutex::new(Tap::new(k, t.secs, 0.0, other)))));
        }
    }

    /// It has come in.
    pub fn came(&self, t: &Track, other: u64) {
        let (mut i, k) = (self.lock(), key(t));
        if i.book.songs.contains_key(&k) {
            i.put(k, Known::default());
        }
        i.last = Some((k, t.secs, other));
    }

    /// It doesn't come.
    pub fn forget(&self, turn: u64) {
        self.lock().taps.retain(|t| t.0 != turn);
    }

    /// A number that grows whenever something is learned.
    pub(crate) fn turn(&self) -> u32 {
        self.lock().book.turn
    }

    /// How many songs were listened to.
    pub fn count(&self) -> usize {
        self.lock().book.songs.values().filter(|s| s.heard > 0).count()
    }

    /// The sound of this turn belongs to this song, from so many seconds on. `other` tells different sounds of the same song apart.
    pub fn begin(&self, turn: u64, t: &Track, at: f64, other: u64) {
        let (mut i, k) = (self.lock(), key(t));
        if i.book.songs.contains_key(&k) {
            i.put(k, Known::default());
        }
        i.last = Some((k, t.secs, other));
        i.tap(turn, at);
    }

    /// The song that began last goes on at another place.
    pub fn jump(&self, turn: u64, at: f64) {
        // Back at the very start is a jump too, and less exact than a real beginning.
        self.lock().tap(turn, at.max(0.001));
    }

    /// The tap is worked with outside the lock, so that the screen never waits for it.
    fn with(&self, turn: u64, f: impl FnOnce(&mut Tap) -> Option<Known>) {
        let Some(tap) = self.lock().taps.iter().find(|t| t.0 == turn).map(|t| t.1.clone()) else { return };
        let mut tap = tap.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(new) = f(&mut tap) {
            self.lock().put(tap.key, new);
        }
    }

    /// Sound of this turn, before volume and equalizer. Called where sound is decoded, never where the speakers take it.
    pub fn add(&self, turn: u64, sound: &[f32]) {
        self.with(turn, |t| t.add(sound));
    }

    pub fn end(&self, turn: u64) {
        self.with(turn, Tap::end);
        self.lock().taps.retain(|t| t.0 != turn);
    }

    /// The lyrics of a song are here: they tell whether anything is sung.
    pub fn sung(&self, t: &Track, l: &Lyrics) {
        let lines = match l {
            Lyrics::None => return,
            Lyrics::Instrumental => 0,
            Lyrics::Timed(v) => v.iter().filter(|l| !l.text.trim().is_empty()).count(),
            Lyrics::Plain(v) => v.iter().filter(|l| !l.trim().is_empty()).count(),
        };
        // A line takes about four seconds.
        let share = if lines == 0 { 0.0 } else { (lines as f32 * 4.0 / if t.secs > 0 { t.secs as f32 } else { 200.0 }).clamp(0.2, 1.0) };
        self.lock().put(key(t), Known { words: 1 + (share * 100.0).round() as u32, ..Known::default() });
    }

    /// What the reader needs to listen to the file of the song that begins. None when it is known.
    pub fn want(&self, t: &Track, other: u64) -> Option<Reading> {
        let i = self.lock();
        (!same(i.known(key(t)), other)).then(|| Reading { tap: Tap::new(key(t), t.secs, 0.0, other), to: i.news.0.clone() })
    }

    /// A song that plays soon.
    pub fn item(&self, t: &Track, file: PathBuf) -> Item {
        self.lock().item(t, file)
    }

    /// The songs on this PC, to be read when there is nothing better to do.
    pub fn todo(&self, songs: impl Iterator<Item = (Track, PathBuf)>) -> Todo {
        let (i, mut all, mut seen) = (self.lock(), 0, HashSet::new());
        // What can't have changed since isn't looked at again.
        let items: VecDeque<Item> = songs.map(|(t, p)| i.item(&t, p)).filter(|i| seen.insert(i.key)).inspect(|_| all += 1).filter(|i| i.other.is_none_or(|o| !same(i.known, o))).collect();
        let p = &self.1;
        p.all.store(all, Relaxed);
        p.left.store(items.iter().filter(|i| i.fresh()).count(), Relaxed);
        p.missed.store(0, Relaxed);
        let first = if items.is_empty() { State::Done } else { State::Busy };
        p.set(first);
        Todo { items, room: AHEAD.saturating_sub(i.book.songs.len()), progress: p.clone(), first, turn: None, mains: win::mains }
    }

    /// What the switches say about the song that plays next. To be told at the start and when one of them changes.
    pub fn read_next(&self, listen: Option<bool>, mixing: bool) {
        self.1.next.store(may_read_next(listen, mixing), Relaxed);
    }

    pub fn next_too(&self) -> bool {
        self.1.next.load(Relaxed)
    }

    /// The song that plays next, for the reader. None when it isn't to be read.
    pub fn next(&self, t: &Track, file: &Path) -> Option<Next> {
        self.1.next.load(Relaxed).then(|| Next { item: self.item(t, file.into()), may: self.1.clone(), mains: win::mains })
    }

    /// Nothing more is read.
    pub fn nothing(&self) -> Todo {
        let t = self.todo(std::iter::empty());
        self.1.set(State::Off);
        Todo { first: State::Off, ..t }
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
        // Another window may write too: reading its songs, adding ours and writing must not be mixed with that. What can't be written now is written the next time.
        let Some(_turn) = energy::turn(&store::data_dir().join(name).with_extension("lock")) else { return };
        let (book, fresh) = {
            let mut i = self.lock();
            (i.book.clone(), std::mem::take(&mut i.fresh))
        };
        if store::current::<Book>(name).and_then(|b| store::save(name, &joined(book, &fresh, b))).is_err() {
            self.lock().fresh.extend(fresh);
        }
    }
}

impl Inner {
    fn item(&self, t: &Track, file: PathBuf) -> Item {
        let k = key(t);
        Item { file, key: k, secs: t.secs, other: (t.service != Service::Local).then(|| other(t, 0)), known: self.known(k), to: self.news.0.clone() }
    }
}

/// The file's songs with the new ones of this window.
fn joined(mine: Book, fresh: &HashSet<u64>, file: Option<Book>) -> Book {
    let Some(mut b) = file else { return mine };
    let mut new: Vec<(u64, Known)> = fresh.iter().filter_map(|k| Some((*k, *mine.songs.get(k)?))).collect();
    new.sort_by_key(|s| s.1.turn);
    new.into_iter().for_each(|(k, s)| b.put(k, s));
    b
}

/// The file of a song that is on this PC.
pub fn file_of(t: &Track, saved: &HashMap<String, PathBuf>) -> Option<PathBuf> {
    if t.service == Service::Local { Some(PathBuf::from(&*t.id)) } else { saved.get(&*t.id).cloned() }
}

#[cfg(test)]
mod tests;
