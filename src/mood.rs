//! What a song is like: its tempo and where its beats are, how lively it is, and how much is sung. It listens to each song as it arrives,
//! and reads the songs on this PC ahead. Of every song a few small numbers are kept, never its sound, and nothing leaves this PC.
use crate::audio::RATE;
use crate::lyrics::Lyrics;
use crate::model::{Service, Track};
use crate::store;
use crate::stream::Song;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};
mod beat;
mod ear;
pub mod words;
use ear::Ear;

const FILE: &str = "moods.json";
/// Songs kept; the ones heard longest ago go first. Reading ahead stops before, so that it pushes nothing out.
const SONGS: usize = 10_000;
const AHEAD: usize = 8_000;
/// Seconds after which the first answer is there, and after which it is looked at again.
const EVERY: f64 = 30.0;
/// A shorter piece of a song says too little, unless it is the whole song.
const LEAST: f64 = 20.0;
/// No song is listened to for longer.
const MOST: f64 = 8.0 * 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mood {
    /// Beats in a minute; 0 without a clear beat.
    pub bpm: f64,
    /// From 0, still, to 1, wild.
    pub energy: f32,
    /// From 0, nothing is sung, to 1, sung all the way.
    pub voice: f32,
    /// Seconds from the start of the song to a beat. The others are at `beat_at + n * 60 / bpm`, as far as `sure` goes.
    pub beat_at: f64,
    /// How certain it is that the beats lie there through the whole song: from 0.7 on, mixing on them is safe.
    /// Low when the tempo changes or is played by hand, and at most 0.5 when the song wasn't heard from its start, as its places are less exact after a jump,
    /// or when a Spotify song came from YouTube, whose recording may begin elsewhere.
    pub sure: f32,
    /// How certain it is that this is the tempo people count, and not half or double of it. The beats are right either way.
    pub clear: f32,
}

/// What is known of this song, once it was heard or read.
pub fn of(t: &Track) -> Option<Mood> {
    all().of(t)
}

/// The songs of this program. Tests make their own.
pub fn all() -> &'static Moods {
    static ALL: LazyLock<Moods> = LazyLock::new(Moods::default);
    &ALL
}

/// Names a song by a number, so the file holds no titles, paths or addresses. It must stay the same for ever (FNV-1a), and is the same as in the energy line.
fn key(t: &Track) -> u64 {
    t.service.name().bytes().chain([0]).chain(t.id.bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

// ---- what is kept ----

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Known {
    mood: Mood,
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
        self.heard > 0 && if self.start == old.start { self.heard >= old.heard } else { self.start && self.heard >= 60 || old.heard == 0 }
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

/// The same as it is in the file, the last heard at the end: a name, then tempo, beat, energy, voice, both certainties, seconds heard, from the start, words.
#[derive(Default, Serialize, Deserialize)]
struct Written {
    #[serde(default)]
    songs: Vec<(String, [u32; 9])>,
}

impl From<Book> for Written {
    fn from(b: Book) -> Written {
        let mut v: Vec<(u64, Known)> = b.songs.into_iter().collect();
        v.sort_by_key(|s| s.1.turn);
        let part = |x: f32| (x.clamp(0.0, 1.0) * 100.0).round() as u32;
        Written { songs: v.into_iter().map(|(k, s)| (format!("{k:016x}"), [(s.mood.bpm * 1e5).round() as u32, (s.mood.beat_at * 1e4).round() as u32, part(s.mood.energy), part(s.mood.voice), part(s.mood.sure), part(s.mood.clear), s.heard, s.start as u32, s.words])).collect() }
    }
}

impl From<Written> for Book {
    fn from(w: Written) -> Book {
        let mut b = Book::default();
        let part = |x: u32| x.min(100) as f32 / 100.0;
        let over = w.songs.len().saturating_sub(SONGS);
        for (k, v) in w.songs.into_iter().skip(over) {
            let Ok(k) = u64::from_str_radix(&k, 16) else { continue };
            let mood = Mood { bpm: (v[0] as f64 / 1e5).min(400.0), beat_at: v[1] as f64 / 1e4, energy: part(v[2]), voice: part(v[3]), sure: part(v[4]), clear: part(v[5]) };
            b.turn += 1;
            b.songs.insert(k, Known { mood, heard: v[6], start: v[7] > 0, words: v[8].min(101), turn: b.turn });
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
struct Tap {
    key: u64,
    ear: Ear,
    /// Where in the song it began, in seconds.
    from: f64,
    /// It is the recording itself, not another one of the same song.
    own: bool,
    /// Seconds of sound after which it is looked at.
    next: f64,
    over: bool,
}

impl Tap {
    fn new(key: u64, from: f64, own: bool) -> Tap {
        Tap { key, ear: Ear::new(), from, own, next: EVERY, over: false }
    }

    /// What is known by now, when it is time to look.
    fn add(&mut self, sound: &[f32]) -> Option<Known> {
        if self.over {
            return None;
        }
        self.ear.add(sound);
        if self.ear.secs() < self.next {
            return None;
        }
        self.next += EVERY;
        self.over = self.next > MOST;
        Some(self.known())
    }

    /// The sound is over.
    fn end(&mut self) -> Option<Known> {
        let enough = self.ear.secs() >= LEAST || (self.from == 0.0 && self.ear.secs() > 1.0);
        (!std::mem::replace(&mut self.over, true) && enough).then(|| self.known())
    }

    fn known(&self) -> Known {
        let (mut mood, start) = (self.ear.mood(), self.from < 0.001);
        if !start && mood.bpm > 0.0 {
            mood.beat_at = (mood.beat_at + self.from) % (60.0 / mood.bpm);
        }
        if !start || !self.own {
            mood.sure = mood.sure.min(0.5);
        }
        Known { mood, heard: self.ear.secs().round().max(1.0) as u32, start, ..Known::default() }
    }
}

#[derive(Default)]
struct Inner {
    book: Book,
    /// Songs that changed since the file was written.
    fresh: HashSet<u64>,
    /// The playing song and the one that fades out, each with its turn.
    taps: Vec<(u64, Arc<Mutex<Tap>>)>,
    /// Songs on this PC that wait to be read: those that play soon, then the others.
    soon: VecDeque<(u64, PathBuf)>,
    todo: VecDeque<(u64, PathBuf)>,
    reading: bool,
    /// Files that couldn't be read. They aren't tried again until the next start.
    bad: HashSet<u64>,
}

impl Inner {
    fn put(&mut self, k: u64, new: Known) {
        self.book.put(k, new);
        self.fresh.insert(k);
    }

    /// Nothing more can be learned about it.
    fn done(&self, k: u64) -> bool {
        self.bad.contains(&k) || self.book.songs.get(&k).is_some_and(|s| s.start && s.heard >= EVERY as u32)
    }

    fn next(&mut self) -> Option<(u64, PathBuf, bool)> {
        while let Some((k, p)) = self.soon.pop_front() {
            if !self.done(k) {
                return Some((k, p, true));
            }
        }
        while let Some((k, p)) = self.todo.pop_front() {
            if !self.done(k) && self.book.songs.len() < AHEAD {
                return Some((k, p, false));
            }
        }
        None
    }
}

/// Everything that is known about songs. Cheap to clone: the decoders, the reader and the screen share it.
#[derive(Clone, Default)]
pub struct Moods(Arc<Mutex<Inner>>);

impl Moods {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn load(&self) {
        let b = store::load(FILE);
        self.lock().book = b;
    }

    pub fn of(&self, t: &Track) -> Option<Mood> {
        self.lock().book.songs.get(&key(t))?.mood()
    }

    /// How many songs were listened to.
    pub fn count(&self) -> usize {
        self.lock().book.songs.values().filter(|s| s.heard > 0).count()
    }

    /// The sound of this turn belongs to this song, from so many seconds on. `own` is false when it is another recording of it.
    pub fn begin(&self, turn: u64, t: &Track, at: f64, own: bool) {
        let (mut i, k) = (self.lock(), key(t));
        let extra = i.taps.len().saturating_sub(1);
        i.taps.drain(..extra);
        // A song that was heard to its end before isn't listened to again. Of one that broke off, more can be learned.
        let whole = i.book.songs.get(&k).is_some_and(|s| s.start && t.secs > 0 && s.heard as f64 + 5.0 >= (t.secs as f64).min(MOST));
        if i.book.songs.contains_key(&k) {
            i.put(k, Known::default());
        }
        if !whole {
            i.taps.push((turn, Arc::new(Mutex::new(Tap::new(k, at.max(0.0), own)))));
        }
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

    // ---- reading ahead ----

    /// Read these songs on this PC one after the other, slowly, behind everything else. The list takes the place of the one before.
    pub fn read_all(&self, songs: impl Iterator<Item = (Track, PathBuf)>) {
        let todo: VecDeque<(u64, PathBuf)> = songs.map(|(t, p)| (key(&t), p)).collect();
        self.lock().todo = todo;
        self.work();
    }

    /// Read this one first: it plays soon.
    pub fn read_soon(&self, t: &Track, file: PathBuf) {
        self.lock().soon.push_back((key(t), file));
        self.work();
    }

    fn work(&self) {
        {
            let mut i = self.lock();
            if i.reading || (i.todo.is_empty() && i.soon.is_empty()) {
                return;
            }
            i.reading = true;
        }
        let me = self.clone();
        let started = std::thread::Builder::new().name("mood".into()).spawn(move || {
            behind();
            // What was asked for starts first.
            std::thread::sleep(Duration::from_millis(500));
            let (mut n, mut saved) = (0, Instant::now());
            loop {
                let next = {
                    let mut i = me.lock();
                    let next = i.next();
                    i.reading = next.is_some();
                    next
                };
                let Some((k, file, soon)) = next else { break };
                let from = Instant::now();
                match listen(k, &file) {
                    Some(new) => me.lock().put(k, new),
                    None => _ = me.lock().bad.insert(k),
                }
                n += 1;
                if saved.elapsed() > Duration::from_secs(120) {
                    me.save();
                    saved = Instant::now();
                }
                if !soon && me.lock().soon.is_empty() {
                    // Half of the time it rests.
                    std::thread::sleep(from.elapsed().clamp(Duration::from_millis(20), Duration::from_secs(5)));
                }
            }
            if n > 0 {
                me.save();
            }
        });
        if started.is_err() {
            self.lock().reading = false;
        }
    }

    /// Write what is new. Another window may have written too, so it goes into what the file holds now.
    pub fn save(&self) {
        static ONE: Mutex<()> = Mutex::new(());
        // Tests keep nothing.
        if cfg!(test) {
            return;
        }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (book, fresh) = {
            let mut i = self.lock();
            if i.fresh.is_empty() {
                return;
            }
            (i.book.clone(), std::mem::take(&mut i.fresh))
        };
        if store::current::<Book>(FILE).and_then(|b| store::save(FILE, &joined(book, &fresh, b))).is_err() {
            self.lock().fresh.extend(fresh);
        }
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

/// Listen to a file without playing it.
fn listen(k: u64, file: &Path) -> Option<Known> {
    if !near(file) {
        return None;
    }
    let (mut song, mut tap) = (Song::open_file(file).ok()?, Tap::new(k, 0.0, true));
    // Only the end is looked at, not every half minute.
    tap.next = MOST;
    while song.next().ok()? {
        if let Some(k) = tap.add(&song.out) {
            return Some(k);
        }
    }
    tap.end()
}

/// The file is on a drive of this PC. One that is only online, or on another computer, isn't fetched for this.
fn near(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        const ONLINE_ONLY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
        const REMOTE: u32 = 4;
        let root: Vec<u16> = p.as_os_str().encode_wide().take(3).chain([0]).collect();
        if root.len() < 4 || root[1] != b':' as u16 || unsafe { GetDriveTypeW(root.as_ptr()) } == REMOTE {
            return false;
        }
        std::fs::metadata(p).is_ok_and(|m| m.file_attributes() & ONLINE_ONLY == 0)
    }
    #[cfg(not(windows))]
    p.is_file()
}

/// Let everything else go before this thread, at the processor and at the disk.
fn behind() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

/// The file of a song that is on this PC.
pub fn file_of(t: &Track, saved: &HashMap<String, PathBuf>) -> Option<PathBuf> {
    if t.service == Service::Local { Some(PathBuf::from(&*t.id)) } else { saved.get(&*t.id).cloned() }
}

#[cfg(test)]
mod tests;
