//! Saves YouTube songs as files on this PC, for listening without a connection, and writes title, artist and cover into them.
use crate::model::{Service, Track};
use crate::youtube::{self, Link};
use crate::{engine, net, store};
use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

// ---- settings ----

/// Folders inside the chosen one.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Folders {
    None,
    Artist,
    Playlist,
}

/// What to do when a file with the song's name is there already.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Exists {
    Skip,
    Replace,
    Both,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Saving {
    /// None is the folder TermiPlay in the user's Music folder.
    #[serde(deserialize_with = "dir")]
    pub dir: Option<PathBuf>,
    /// The file's name, in which {artist} and {title} are filled in.
    #[serde(deserialize_with = "pattern")]
    pub name: String,
    #[serde(deserialize_with = "folders")]
    pub folders: Folders,
    #[serde(deserialize_with = "yes")]
    pub tags: bool,
    #[serde(deserialize_with = "yes")]
    pub cover: bool,
    /// Put the words into a file beside the song.
    #[serde(deserialize_with = "no")]
    pub lyrics: bool,
    /// How many songs are saved at once, 1 to 4.
    #[serde(deserialize_with = "at_once")]
    pub at_once: u8,
    #[serde(deserialize_with = "exists")]
    pub exists: Exists,
    /// Play the saved file instead of the song on the web.
    #[serde(deserialize_with = "yes")]
    pub play_saved: bool,
    /// Not a setting: this song is saved by itself, and leaves the connection to the playing one.
    #[serde(skip)]
    pub behind: bool,
}

const NAME: &str = "{artist} - {title}";

impl Default for Saving {
    fn default() -> Self {
        Saving { dir: None, name: NAME.into(), folders: Folders::None, tags: true, cover: true, lyrics: false, at_once: 2, exists: Exists::Skip, play_saved: true, behind: false }
    }
}

/// A value from the settings file, which people edit by hand. One wrong value must not cost them the others.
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

fn dir<'de, D: Deserializer<'de>>(d: D) -> Result<Option<PathBuf>, D::Error> {
    loose(d, None)
}
fn pattern<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Some(loose(d, String::new())?).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| NAME.into()))
}
fn folders<'de, D: Deserializer<'de>>(d: D) -> Result<Folders, D::Error> {
    loose(d, Folders::None)
}
fn yes<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    loose(d, true)
}
fn no<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    loose(d, false)
}
fn at_once<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(loose(d, 2f64)?.round().clamp(1.0, 4.0) as u8)
}
fn exists<'de, D: Deserializer<'de>>(d: D) -> Result<Exists, D::Error> {
    loose(d, Exists::Skip)
}

// ---- names ----

/// Longest whole path, in the units Windows counts. It allows 259, and the unfinished file's name is a little longer.
const MAX_PATH: usize = 239;
const MAX_FOLDER: usize = 60;
/// Shortest room for a name. With a number behind it, a few letters are still left.
const MIN_NAME: usize = 8;
const TOO_DEEP: &str = "The path of the folder for saved songs is too long. Choose a folder with a shorter one.";

fn units(p: &Path) -> usize {
    p.to_string_lossy().encode_utf16().count()
}

/// The start of a text, cut between letters as people see them.
fn cut(s: &str, max: usize) -> &str {
    let mut n = 0;
    let end = s.grapheme_indices(true).find(|(_, g)| {
        n += g.encode_utf16().count();
        n > max
    });
    end.map_or(s, |(i, _)| &s[..i])
}

/// Text that Windows accepts as one name and that can't lead into another folder. Empty when nothing is left.
fn safe(s: &str, max: usize) -> String {
    // These can't be seen, and some turn text around, which makes a file look like another kind of file.
    let unseen = |c: char| matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let edge = |c: char| c == '.' || c.is_whitespace() || matches!(c, '\u{200c}' | '\u{200d}');
    let s: String = s.chars().filter(|c| !unseen(*c)).map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let mut s = cut(s.trim_matches(edge), max - 1).trim_end_matches(edge).to_string();
    // ABCDEF~1 can be Windows' short name for another file.
    if let Some(i) = s.rfind('~').filter(|i| s[i + 1..].parse::<u32>().is_ok()) {
        s.replace_range(i..=i, "-");
    }
    // Windows keeps these names for devices, whatever follows the first dot.
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|d| stem.strip_prefix(d).is_some_and(|n| n.chars().count() == 1 && n.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c))));
    if numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) { format!("_{s}") } else { s }
}

/// The pattern with the song's own words in it.
fn filled(pattern: &str, artist: &str, title: &str) -> String {
    let (mut out, mut rest) = (String::new(), pattern);
    while let Some(i) = rest.find('{') {
        out += &rest[..i];
        rest = &rest[i..];
        let (word, len) = if rest.starts_with("{artist}") {
            (artist, 8)
        } else if rest.starts_with("{title}") {
            (title, 7)
        } else {
            ("{", 1)
        };
        out += word;
        rest = &rest[len..];
    }
    out + rest
}

fn music() -> PathBuf {
    use windows_sys::Win32::UI::Shell::{FOLDERID_Music, SHFree, SHGetKnownFolderPath};
    let mut p = std::ptr::null_mut();
    // SAFETY: on success p is a text that ends with 0. Either way it must be freed, and null is fine for that.
    let found = unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_Music, 0, std::ptr::null_mut(), &mut p) == 0 && !p.is_null();
        let s = ok.then(|| {
            let len = (0..).take_while(|i| *p.add(*i) != 0).count();
            <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(std::slice::from_raw_parts(p, len))
        });
        SHFree(p.cast());
        s
    };
    found.map(PathBuf::from).unwrap_or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Music"))
}

/// The folder that songs are saved in.
pub fn folder(s: &Saving) -> PathBuf {
    s.dir.clone().filter(|d| d.is_absolute()).unwrap_or_else(|| music().join("TermiPlay"))
}

/// Where this song is saved. Does not look at the disk. Longer than Windows allows only when the folder leaves no room, and then `add` refuses it.
pub fn path_for(t: &Track, list: &str, s: &Saving) -> PathBuf {
    let mut dir = folder(s);
    let room = |d: &Path| MAX_PATH.saturating_sub(units(d) + "\\.m4a".len()).max(MIN_NAME);
    let sub = match s.folders {
        Folders::None => "",
        Folders::Artist => &t.artist,
        Folders::Playlist => list,
    };
    let sub = safe(sub, MAX_FOLDER.min(room(&dir) / 3));
    if !sub.is_empty() {
        dir.push(sub);
    }
    let room = room(&dir);
    let pattern = match s.name.trim() {
        "" => NAME.into(),
        n if n.contains("{title}") => n.to_string(),
        // Otherwise many songs would share one name.
        n => format!("{n} - {{title}}"),
    };
    // A long row of artists must not push the title out.
    let (artist, title) = (cut(t.artist.trim(), room / 2).trim_end(), t.title.trim());
    let mut name = filled(&pattern, artist, title);
    if artist.is_empty() || title.is_empty() {
        name = name.trim_matches([' ', '-']).into();
    }
    let name = Some(safe(&name, room)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Song".into());
    dir.join(name + ".m4a")
}

/// The same path with a number, for songs that share a name.
fn numbered(p: &Path, n: u32) -> PathBuf {
    let (stem, end) = (p.file_stem().unwrap_or_default().to_string_lossy(), format!(" ({n})"));
    let over = (units(p) + end.len()).saturating_sub(MAX_PATH);
    let keep = stem.encode_utf16().count().saturating_sub(over);
    p.with_file_name(format!("{}{end}.m4a", cut(&stem, keep).trim_end()))
}

/// Windows takes names that differ only in capitals for the same.
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

// ---- the list of songs to save ----

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    /// How a song starts out. The saver never reports it.
    Waiting,
    /// Bytes on the disk and in all; `all` is 0 until YouTube has told it.
    Running { done: u64, all: u64 },
    /// The Saver wrote this file for this very song.
    Done(PathBuf),
    /// Nothing was saved, because this file has the song's name. It may be another song.
    Here(PathBuf),
    Failed(String),
    Stopped,
}

/// A song on the Downloads page.
#[derive(Clone, Debug)]
pub struct Item {
    pub n: u64,
    pub track: Track,
    pub list: String,
    pub state: State,
}

/// What comes from the web. Tests put their own in its place.
struct Web {
    lookup: Box<dyn Fn(&str, &AtomicBool) -> Result<Link, String> + Send + Sync>,
    forget: Box<dyn Fn(&str) + Send + Sync>,
    /// Address, first and last byte.
    piece: Box<dyn Fn(&str, (u64, u64)) -> Result<Vec<u8>, String> + Send + Sync>,
    cover: Box<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>,
    /// The playing song needs the connection now.
    needed: Box<dyn Fn() -> bool + Send + Sync>,
    /// How long a song that is saved by itself rests after each piece.
    rest: Box<dyn Fn() -> Duration + Send + Sync>,
    /// How long to wait after the first answer that went wrong.
    wait: Duration,
}

/// Spotify's own player has the connection, so songs that are saved by themselves only take a little of it.
pub static SLOW: AtomicBool = AtomicBool::new(false);

struct Job {
    n: u64,
    track: Track,
    list: String,
    how: Saving,
    lyrics: Option<String>,
    path: PathBuf,
}

impl Job {
    /// The lyrics, if they are to be written.
    fn words(&self) -> Option<&str> {
        self.lyrics.as_deref().filter(|l| self.how.lyrics && !l.is_empty())
    }
}

/// A song that is being saved.
struct Busy {
    n: u64,
    stop: Arc<AtomicBool>,
    /// The name it asked for, and the one it got. They differ when both files are kept.
    wanted: String,
    taken: String,
}

struct Desk {
    waiting: VecDeque<Job>,
    busy: Vec<Busy>,
    at_once: usize,
    closed: bool,
}

struct Shared {
    web: Web,
    tell: Box<dyn Fn(u64, State) + Send + Sync>,
    desk: Mutex<Desk>,
    ended: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn tell(&self, n: u64, s: State) {
        if !self.desk().closed {
            (self.tell)(n, s);
        }
    }
}

/// Saves songs on threads of its own. Dropping it stops them; what they have so far is continued when the song is added again.
pub struct Saver(Arc<Shared>);

impl Saver {
    /// `f` hears how each song is doing, mostly from other threads. It may call the saver.
    pub fn new(f: impl Fn(u64, State) + Send + Sync + 'static) -> Saver {
        let web = Web {
            lookup: Box::new(youtube::lookup),
            forget: Box::new(youtube::forget_link),
            piece: Box::new(|url, (from, to)| youtube::piece(url, from, to)),
            cover: Box::new(|url| net::bytes(url, 4 << 20)),
            needed: Box::new(|| crate::stream::ASKED.load(Relaxed) > 0),
            rest: Box::new(|| if SLOW.load(Relaxed) { Duration::from_secs(3) } else { Duration::ZERO }),
            wait: Duration::from_secs(1),
        };
        Saver::with(web, f)
    }

    fn with(web: Web, f: impl Fn(u64, State) + Send + Sync + 'static) -> Saver {
        let desk = Desk { waiting: VecDeque::new(), busy: Vec::new(), at_once: 1, closed: false };
        Saver(Arc::new(Shared { web, tell: Box::new(f), desk: Mutex::new(desk), ended: Condvar::new() }))
    }

    /// Save a song when its turn comes. `n` is the caller's number for it, and the newest settings say how many run at once.
    pub fn add(&self, n: u64, t: Track, list: String, s: Saving, lyrics: Option<String>) {
        if let Some(why) = refusal(t.service) {
            return self.0.tell(n, State::Failed(why.into()));
        }
        let path = path_for(&t, &list, &s);
        if units(&path) > MAX_PATH {
            return self.0.tell(n, State::Failed(TOO_DEEP.into()));
        }
        {
            let mut d = self.0.desk();
            d.at_once = s.at_once.clamp(1, 4) as usize;
            d.waiting.push_back(Job { n, track: t, list, how: s, lyrics, path });
        }
        start(&self.0);
    }

    /// The same with lyrics that are looked up first, which takes a while.
    pub fn add_with(&self, n: u64, t: Track, list: String, s: Saving, stopped: impl Fn() -> bool, words: impl FnOnce(&Track) -> Option<String>) {
        let w = if stopped() { None } else { words(&t) };
        if stopped() {
            return self.0.tell(n, State::Stopped);
        }
        self.add(n, t, list, s, w);
        // It may have been stopped just before the saver knew it.
        if stopped() {
            self.stop(n);
        }
    }

    pub fn stop(&self, n: u64) {
        let waited = {
            let mut d = self.0.desk();
            d.busy.iter().filter(|b| b.n == n).for_each(|b| b.stop.store(true, Relaxed));
            let before = d.waiting.len();
            d.waiting.retain(|j| j.n != n);
            d.waiting.len() < before
        };
        if waited {
            self.0.tell(n, State::Stopped);
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        let mut d = self.0.desk();
        d.closed = true;
        d.waiting.clear();
        d.busy.iter().for_each(|b| b.stop.store(true, Relaxed));
        // Let them finish what they are writing, but don't hold up the end of the program for a slow answer.
        let _ = self.0.ended.wait_timeout_while(d, Duration::from_secs(1), |d| !d.busy.is_empty());
    }
}

/// Why songs of this service aren't saved.
fn refusal(s: Service) -> Option<&'static str> {
    match s {
        Service::YouTube => None,
        Service::Spotify => Some("Spotify's songs can't be saved. Save the YouTube version instead."),
        Service::Local => Some("This song is already on your PC."),
        Service::Apple => Some("Apple Music's songs can't be saved. Save the YouTube version instead."),
        Service::Podcast => Some("Episodes can't be saved on this PC yet."),
    }
}

/// Start as many waiting songs as may run.
fn start(shared: &Arc<Shared>) {
    loop {
        let (job, stop) = {
            let mut d = shared.desk();
            if d.closed || d.busy.len() >= d.at_once {
                return;
            }
            // A song waits while another one writes the file it wants, and while its own last try comes to rest.
            let free = |j: &Job| {
                let wanted = key(&j.path);
                !d.busy.iter().any(|b| b.n == j.n || (b.wanted == wanted || b.taken == wanted) && (j.how.exists != Exists::Both || b.stop.load(Relaxed)))
            };
            let Some(job) = d.waiting.iter().position(free).and_then(|i| d.waiting.remove(i)) else { return };
            let (stop, wanted) = (Arc::new(AtomicBool::new(false)), key(&job.path));
            let taken = if job.how.exists == Exists::Both { String::new() } else { wanted.clone() };
            d.busy.push(Busy { n: job.n, stop: stop.clone(), wanted, taken });
            (job, stop)
        };
        let (s, mine, n) = (shared.clone(), stop.clone(), job.n);
        let run = move || {
            let end = match save(&s, &job, &mine) {
                Ok(s) => s,
                Err(_) if mine.load(Relaxed) => State::Stopped,
                Err(e) => State::Failed(e),
            };
            s.tell(job.n, end);
            leave(&s, &mine);
            start(&s);
        };
        if std::thread::Builder::new().name("save".into()).spawn(run).is_err() {
            shared.tell(n, State::Failed("Windows couldn't start saving the song.".into()));
            leave(shared, &stop);
        }
    }
}

fn leave(shared: &Shared, stop: &Arc<AtomicBool>) {
    shared.desk().busy.retain(|b| !Arc::ptr_eq(&b.stop, stop));
    shared.ended.notify_all();
}

/// Delete the unfinished files of these songs in this folder and the folders in it. The note beside such a file names its song; one without a note isn't ours. False when one is in use.
pub fn clean(folder: &Path, songs: &std::collections::HashSet<&str>) -> bool {
    let list = |d: &Path| fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
    let notes = list(folder).flat_map(|p| if p.is_dir() && !p.is_symlink() { list(&p).collect() } else { vec![p] }).take(20_000);
    let mut all = true;
    for note in notes.filter(|p| p.to_string_lossy().ends_with(".tp.part.len")) {
        if fs::metadata(&note).map_or(true, |m| !m.is_file() || m.len() > 200) {
            continue;
        }
        let about = fs::read_to_string(&note).unwrap_or_default();
        if about.split_once(' ').is_some_and(|(len, id)| len.parse::<u64>().is_ok() && songs.contains(id)) {
            let gone = |p: &Path| fs::remove_file(p).map_or_else(|e| e.kind() == ErrorKind::NotFound, |_| true);
            all &= gone(&note.with_extension("")) && gone(&note);
        }
    }
    all
}

// ---- one song ----

const PIECE: u64 = 1 << 20;
/// After wrong answers smaller pieces are asked for, which also get through on a slow connection.
const SMALL: u64 = 128 << 10;
const TRIES: u32 = 4;
const STOPPED: &str = "Stopped.";

/// The next name, counting on from `n`, that no file has and no other song is about to take.
fn claim(shared: &Shared, job: &Job, stop: &Arc<AtomicBool>, n: &mut u32) -> PathBuf {
    loop {
        *n += 1;
        let p = if *n == 1 { job.path.clone() } else { numbered(&job.path, *n) };
        {
            let (mut d, k) = (shared.desk(), key(&p));
            if d.busy.iter().any(|b| b.taken == k && !Arc::ptr_eq(&b.stop, stop)) {
                continue;
            }
            d.busy.iter_mut().filter(|b| Arc::ptr_eq(&b.stop, stop)).for_each(|b| b.taken = k.clone());
        }
        // The song and its lyrics have the same number.
        if !p.exists() && !(job.words().is_some() && p.with_extension("lrc").exists()) {
            return p;
        }
    }
}

fn save(shared: &Shared, job: &Job, stop: &Arc<AtomicBool>) -> Result<State, String> {
    let how = &job.how;
    let mut tried = 0;
    let mut path = match how.exists {
        Exists::Skip if job.path.exists() => return Ok(State::Here(job.path.clone())),
        Exists::Both => claim(shared, job, stop, &mut tried),
        _ => job.path.clone(),
    };
    shared.tell(job.n, State::Running { done: 0, all: 0 });
    fs::create_dir_all(path.parent().unwrap_or(&path)).map_err(|e| disk(&e))?;
    // Names no other program uses, so nothing that isn't ours is ever emptied.
    let (part, note) = (path.with_extension("tp.part"), path.with_extension("tp.part.len"));
    let file = fetch(shared, job, &part, &note, stop)?;
    let url = job.track.cover.as_deref().filter(|u| how.cover && youtube::cover_host(u));
    let cover = url.and_then(|u| (shared.web.cover)(u).ok());
    drop(file);
    if stop.load(Relaxed) {
        return Err(STOPPED.into());
    }
    if how.tags || cover.is_some() {
        let (title, artist, list) = if how.tags { (&*job.track.title, &*job.track.artist, &*job.list) } else { ("", "", "") };
        match tag(&part, title, artist, list, cover.as_deref()) {
            // The sound is all there, so the song is kept without them.
            Err(e) if e.kind() == ErrorKind::InvalidData => store::log("a saved song couldn't be tagged"),
            r => r.map_err(|e| disk(&e))?,
        }
    }
    loop {
        // Another program may have made such a file in the meantime.
        match patiently(|| if how.exists == Exists::Replace { fs::rename(&part, &path) } else { put(&part, &path) }) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists && how.exists == Exists::Both => path = claim(shared, job, stop, &mut tried),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&part);
                let _ = fs::remove_file(&note);
                return Ok(State::Here(path));
            }
            r => break r.map_err(|e| disk(&e))?,
        }
    }
    let _ = fs::remove_file(&note);
    if let Some(l) = job.words() {
        let file = path.with_extension("lrc");
        let done = if how.exists == Exists::Replace { store::replace(&file, l.as_bytes()).is_ok() } else { write_new(&file, l.as_bytes()).is_ok() };
        if !done {
            store::log("the lyrics of a saved song weren't written");
        }
    }
    Ok(State::Done(path))
}

/// Give a file another name, unless a file has that name already. `fs::rename` would replace it.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (from, to) = (wide(from), wide(to));
    // SAFETY: both are texts that end with 0 and live until the call is over.
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Write a file that must not be there yet. Half of one doesn't stay.
fn write_new(path: &Path, b: &[u8]) -> io::Result<()> {
    let mut f = File::create_new(path)?;
    f.write_all(b).inspect_err(|_| drop(fs::remove_file(path)))
}

/// Bring the whole song into its unfinished file, going on where an earlier try ended if YouTube still has the same file.
fn fetch(shared: &Shared, job: &Job, part: &Path, note: &Path, stop: &AtomicBool) -> Result<File, String> {
    // Held open until the song is whole, so that another window of TermiPlay can't mix its own pieces in.
    const OTHERS_MAY_READ: u32 = 1;
    let open = || OpenOptions::new().write(true).create(true).truncate(false).share_mode(OTHERS_MAY_READ).open(part);
    let mut file = None;
    let id = &*job.track.id;
    let mut renewed = false;
    loop {
        let link = find(&shared.web, id, stop)?;
        if link.len == 0 {
            return Err("YouTube sent an empty song.".into());
        }
        let mut f = match file.take() {
            Some(f) => f,
            None => patiently(open).map_err(|e| disk(&e))?,
        };
        let at = begin(&mut f, note, id, link.len).map_err(|e| disk(&e))?;
        match pieces(shared, job, &link, &mut f, at, stop) {
            Err(e) if e.contains("refused") => {
                (shared.web.forget)(id);
                if renewed {
                    return Err(e);
                }
                (renewed, file) = (true, Some(f));
            }
            r => return r.map(|_| f),
        }
    }
}

/// Ask for the song's address, which only one may do at a time. A song that is about to play waits for the same lock and goes first.
fn find(web: &Web, id: &str, stop: &AtomicBool) -> Result<Link, String> {
    let mut quiet = false;
    loop {
        if stop.load(Relaxed) {
            return Err(STOPPED.into());
        }
        let turn = match engine::HELPER.try_lock() {
            Ok(g) => Some(g),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        // Free twice in a row: nobody else was waiting for it.
        match turn {
            Some(_one) if quiet => return (web.lookup)(id, stop),
            t => quiet = t.is_some(),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How much of the song is there already. The note beside the unfinished file names its song and length.
fn begin(part: &mut File, note: &Path, id: &str, len: u64) -> io::Result<u64> {
    let about = format!("{len} {id}");
    let have = part.metadata()?.len();
    if have <= len && fs::read(note).is_ok_and(|n| n == about.as_bytes()) {
        return part.seek(SeekFrom::End(0));
    }
    // Emptied first, so that the new note never stands beside the old sound.
    part.set_len(0)?;
    part.sync_all()?;
    fs::write(note, about)?;
    part.seek(SeekFrom::Start(0))
}

fn pieces(shared: &Shared, job: &Job, link: &Link, part: &mut File, mut at: u64, stop: &AtomicBool) -> Result<(), String> {
    let (mut size, mut wrong) = (if job.how.behind { SMALL } else { PIECE }, 0);
    // The song was called running just now, so the first number comes with the next piece.
    let mut told = Instant::now();
    while at < link.len {
        if stop.load(Relaxed) {
            return Err(STOPPED.into());
        }
        if job.how.behind && (shared.web.needed)() {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let to = (at + size - 1).min(link.len - 1);
        let e = match (shared.web.piece)(&link.url, (at, to)) {
            Ok(mut b) if !b.is_empty() => {
                b.truncate((to - at + 1) as usize);
                // On the disk before the next one, or a power cut could leave zeros that look like sound.
                part.write_all(&b).and_then(|_| part.sync_data()).map_err(|e| disk(&e))?;
                at += b.len() as u64;
                wrong = 0;
                let from = Instant::now();
                while job.how.behind && at < link.len && from.elapsed() < (shared.web.rest)() && !stop.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if told.elapsed() >= Duration::from_millis(200) {
                    told = Instant::now();
                    shared.tell(job.n, State::Running { done: at, all: link.len });
                }
                continue;
            }
            Ok(_) => "The song ended early.".to_string(),
            Err(e) if e.contains("refused") => return Err(e),
            Err(e) => e,
        };
        wrong += 1;
        if wrong >= TRIES {
            return Err(e);
        }
        size = (size / 2).max(SMALL);
        let until = Instant::now() + shared.web.wait * (1 << (wrong - 1));
        while Instant::now() < until && !stop.load(Relaxed) {
            std::thread::sleep(shared.web.wait.min(Duration::from_millis(50)));
        }
    }
    Ok(())
}

/// Access denied, or the file is open or locked elsewhere.
fn in_use(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// A virus scanner may hold a new file for a moment.
fn patiently<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..8 {
        match f() {
            Err(e) if in_use(&e) => std::thread::sleep(Duration::from_millis(60)),
            r => return r,
        }
    }
    f()
}

/// What went wrong on the disk, as one plain sentence. Windows' own would name the file.
fn disk(e: &io::Error) -> String {
    // Not ready, no such device, not connected.
    let away = matches!(e.raw_os_error(), Some(21 | 53 | 55 | 67 | 433 | 1167));
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "The disk is full. Make room, then save the song again.",
        ErrorKind::NotFound => "The folder for saved songs is gone. Choose another one, or connect its drive.",
        _ if away => "The folder for saved songs is gone. Choose another one, or connect its drive.",
        _ if in_use(e) => "The file can't be written. Another program may be using it, or the folder is protected.",
        _ => "The song couldn't be written to the disk.",
    }
    .into()
}

// ---- tags ----

/// Larger than in any real song. A damaged file must not fill the memory.
const MAX_BOX: u64 = 8 << 20;
const MAX_BOXES: usize = 100_000;
/// Boxes in boxes. Real files have about six.
const MAX_DEPTH: u32 = 10;
const NAME_TAG: [u8; 4] = *b"\xa9nam";
const ARTIST_TAG: [u8; 4] = *b"\xa9ART";
const ALBUM_TAG: [u8; 4] = *b"\xa9alb";
const COVER_TAG: [u8; 4] = *b"covr";

fn bad() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn number(b: &[u8]) -> u64 {
    b.iter().fold(0, |n, b| n << 8 | *b as u64)
}

/// An MP4 file is made of boxes: a size, a kind, and content that is often more boxes. Gives size, kind and where the content starts.
fn head(b: &[u8], left: u64) -> io::Result<(u64, [u8; 4], usize)> {
    let kind = b.get(4..8).and_then(|k| k.try_into().ok()).ok_or_else(bad)?;
    let (size, start) = match number(&b[..4]) {
        0 => (left, 8),
        1 => (number(b.get(8..16).ok_or_else(bad)?), 16),
        n => (n, 8),
    };
    if size < start as u64 || size > left { Err(bad()) } else { Ok((size, kind, start)) }
}

/// The boxes in `b`: kind, whole box, content.
fn boxes(mut b: &[u8]) -> io::Result<Vec<([u8; 4], &[u8], &[u8])>> {
    let mut out = Vec::new();
    // Some programs end a list with a zero.
    while b.len() >= 8 || b.iter().any(|x| *x != 0) {
        let (size, kind, start) = head(b, b.len() as u64)?;
        if out.len() == MAX_BOXES {
            return Err(bad());
        }
        let (one, rest) = b.split_at(size as usize);
        out.push((kind, one, &one[start..]));
        b = rest;
    }
    Ok(out)
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let len = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut b = Vec::with_capacity(len);
    b.extend((len as u32).to_be_bytes());
    b.extend(kind);
    parts.iter().for_each(|p| b.extend(*p));
    b
}

/// Content types of a tag.
const TEXT: u32 = 1;
const JPEG: u32 = 13;
const PNG: u32 = 14;

/// The box moov with new tags in it. Everything else that was there is kept.
fn tagged(moov: &[u8], texts: [([u8; 4], &str); 3], cover: Option<(u32, &[u8])>) -> io::Result<Vec<u8>> {
    let (mut body, mut user, mut more, mut tags) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let replaced = |k: &[u8; 4]| texts.iter().any(|t| t.0 == *k) || *k == COVER_TAG && cover.is_some();
    for (kind, whole, content) in boxes(moov)? {
        if kind != *b"udta" {
            body.extend(whole);
            continue;
        }
        for (kind, whole, content) in boxes(content)? {
            if kind != *b"meta" {
                user.extend(whole);
                continue;
            }
            // Four bytes of version and flags come first.
            for (kind, whole, content) in boxes(content.get(4..).ok_or_else(bad)?)? {
                match &kind {
                    b"ilst" => boxes(content)?.into_iter().filter(|b| !replaced(&b.0)).for_each(|b| tags.extend(b.1)),
                    // Another kind of tags, which ours can't be mixed with.
                    b"hdlr" if content.get(8..12) != Some(b"mdir") => return Err(bad()),
                    b"hdlr" => {}
                    _ => more.extend(whole),
                }
            }
        }
    }
    let mut put = |kind: &[u8; 4], what: u32, b: &[u8]| tags.extend(boxed(kind, &[&boxed(b"data", &[&what.to_be_bytes(), &[0; 4], b])]));
    texts.iter().filter(|t| !t.1.is_empty()).for_each(|(kind, s)| put(kind, TEXT, s.as_bytes()));
    if let Some((what, b)) = cover {
        put(&COVER_TAG, what, b);
    }
    let handler = boxed(b"hdlr", &[&[0; 8], b"mdirappl", &[0; 9]]);
    let meta = boxed(b"meta", &[&[0; 4], &handler, &boxed(b"ilst", &[&tags]), &more]);
    user.extend(meta);
    body.extend(boxed(b"udta", &[&user]));
    Ok(boxed(b"moov", &[&body]))
}

/// Places in the file that are written down in tables move along when something before them grows: all from `past` on, by `by`.
fn shift(mut b: &mut [u8], past: u64, by: i64, depth: u32) -> io::Result<()> {
    if depth > MAX_DEPTH {
        return Err(bad());
    }
    let place = |b: &mut [u8]| {
        let was = number(b);
        if was >= past {
            let now = was.checked_add_signed(by).ok_or_else(bad)?.to_be_bytes();
            let (high, low) = now.split_at(8 - b.len());
            if high.iter().any(|x| *x != 0) {
                return Err(bad());
            }
            b.copy_from_slice(low);
        }
        Ok(())
    };
    while b.len() >= 8 {
        let (size, kind, start) = head(b, b.len() as u64)?;
        let (one, rest) = b.split_at_mut(size as usize);
        let body = &mut one[start..];
        match &kind {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"moof" | b"traf" => shift(body, past, by, depth + 1)?,
            b"stco" | b"co64" => {
                let width = if kind == *b"stco" { 4 } else { 8 };
                let count = number(body.get(4..8).ok_or_else(bad)?) as usize;
                let table = body[8..].get_mut(..count.saturating_mul(width)).ok_or_else(bad)?;
                table.chunks_exact_mut(width).try_for_each(place)?;
            }
            // A piece of a fragmented file may say where its sound is counted from.
            b"tfhd" if body.get(3).is_some_and(|flags| flags & 1 != 0) => place(body.get_mut(8..16).ok_or_else(bad)?)?,
            _ => {}
        }
        b = rest;
    }
    Ok(())
}

/// Write title, artist, playlist (as the album) and cover into an MP4 song. An empty text removes what was there.
/// A cover that is neither JPEG nor PNG, or none, leaves the old one. `InvalidData` means that this file can't be tagged; it stays as it was.
fn tag(file: &Path, title: &str, artist: &str, list: &str, cover: Option<&[u8]>) -> io::Result<()> {
    let cover = cover.and_then(|c| match c {
        [0xff, 0xd8, 0xff, ..] => Some((JPEG, c)),
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some((PNG, c)),
        _ => None,
    });
    let mut from = File::open(file)?;
    let len = from.metadata()?.len();
    let mut all = Vec::new();
    let mut at = 0;
    while at < len {
        let mut b = Vec::new();
        from.seek(SeekFrom::Start(at))?;
        (&mut from).take(16).read_to_end(&mut b)?;
        let (size, kind, start) = head(&b, len - at)?;
        if all.len() == MAX_BOXES {
            return Err(bad());
        }
        all.push((kind, at, size, start));
        at += size;
    }
    let read = |from: &mut File, (_, at, size, _): ([u8; 4], u64, u64, usize)| {
        if size > MAX_BOX {
            return Err(bad());
        }
        let mut b = vec![0; size as usize];
        from.seek(SeekFrom::Start(at))?;
        from.read_exact(&mut b).map(|_| b)
    };
    let old = *all.iter().find(|b| b.0 == *b"moov").ok_or_else(bad)?;
    let mut moov = tagged(&read(&mut from, old)?[old.3..], [(NAME_TAG, title), (ARTIST_TAG, artist), (ALBUM_TAG, list)], cover)?;
    let (past, by) = (old.1 + old.2, moov.len() as i64 - old.2 as i64);
    shift(&mut moov, past, by, 0)?;

    let mut new = file.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    let write = || {
        let mut to = File::create(&new)?;
        for one in all {
            match &one.0 {
                b"moov" if one.1 == old.1 => to.write_all(&moov)?,
                b"moof" => {
                    let mut b = read(&mut from, one)?;
                    shift(&mut b, past, by, 0)?;
                    to.write_all(&b)?;
                }
                // A table for jumping, with places that are no longer right. Players do without it.
                b"mfra" => {
                    let mut b = read(&mut from, one)?;
                    b[4..8].copy_from_slice(b"free");
                    to.write_all(&b)?;
                }
                _ => {
                    from.seek(SeekFrom::Start(one.1))?;
                    io::copy(&mut (&mut from).take(one.2), &mut to)?;
                }
            }
        }
        to.sync_all()?;
        drop((to, from));
        patiently(|| fs::rename(&new, file))
    };
    write().inspect_err(|_| drop(fs::remove_file(&new)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::fs;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, channel};

    const LIMIT: Duration = Duration::from_secs(30);

    fn track(id: &str, artist: &str, title: &str) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: title.into(), artist: artist.into(), secs: 0, cover: None }
    }

    /// A folder of its own for each test, removed at the end.
    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Place {
            let d = std::env::temp_dir().join(format!("tp-save-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Place(d)
        }
        fn saving(&self, exists: Exists) -> Saving {
            Saving { dir: Some(self.0.clone()), name: "{title}".into(), tags: false, cover: false, exists, ..Saving::default() }
        }
        fn files(&self) -> Vec<String> {
            let mut v: Vec<_> = fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            v.sort();
            v
        }
        fn read(&self, name: &str) -> Vec<u8> {
            fs::read(self.0.join(name)).unwrap()
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Bytes that differ between songs and between places in a song.
    fn sound(id: &str, len: u64) -> Vec<u8> {
        let seed = id.bytes().fold(7u64, |a, b| a * 31 + b as u64);
        (0..len).map(|i| ((i + seed).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 56) as u8).collect()
    }

    fn link(id: &str, len: u64) -> Link {
        let mut l = Link::made_up(len);
        l.url = id.into();
        l
    }

    /// Every song has this length and comes at once.
    fn web(len: u64) -> Web {
        Web {
            lookup: Box::new(move |id, _| Ok(link(id, len))),
            forget: Box::new(|_| {}),
            piece: Box::new(move |url, (from, to)| Ok(sound(url, len)[from as usize..=to as usize].to_vec())),
            cover: Box::new(|_| Err("No connection.".into())),
            needed: Box::new(|| false),
            rest: Box::new(|| Duration::ZERO),
            wait: Duration::from_millis(5),
        }
    }

    fn saver(w: Web) -> (Saver, Receiver<(u64, State)>) {
        let (tx, rx) = channel();
        (Saver::with(w, move |n, s| drop(tx.send((n, s)))), rx)
    }

    /// How this song ended.
    fn end(rx: &Receiver<(u64, State)>, n: u64) -> State {
        loop {
            let (i, s) = rx.recv_timeout(LIMIT).expect("no answer");
            if i == n && !matches!(s, State::Running { .. }) {
                return s;
            }
        }
    }

    // ---- saved by itself ----

    #[test]
    fn a_song_that_is_saved_by_itself_leaves_the_connection_to_the_player() {
        let place = Place::new("behind");
        let (needed, asked) = (Arc::new(AtomicBool::new(true)), Arc::new(Mutex::new(Vec::new())));
        let (n, a, w) = (needed.clone(), asked.clone(), web(SMALL * 3 + 5));
        let (s, rx) = saver(Web {
            needed: Box::new(move || n.load(Relaxed)),
            piece: Box::new(move |u, r| {
                a.lock().unwrap().push(r.1 - r.0 + 1);
                (w.piece)(u, r)
            }),
            ..web(SMALL * 3 + 5)
        });
        let how = Saving { behind: true, ..place.saving(Exists::Both) };
        s.add(1, track("abc", "", "one"), String::new(), how.clone(), None);
        std::thread::sleep(Duration::from_millis(300));
        assert!(asked.lock().unwrap().is_empty());
        // One that the user saves doesn't wait, and a waiting one can be stopped.
        s.add(2, track("def", "", "two"), String::new(), Saving { at_once: 2, ..place.saving(Exists::Both) }, None);
        assert!(matches!(end(&rx, 2), State::Done(_)));
        s.stop(1);
        assert_eq!(end(&rx, 1), State::Stopped);
        needed.store(false, Relaxed);
        asked.lock().unwrap().clear();
        s.add(3, track("abc", "", "one"), String::new(), how, None);
        assert!(matches!(end(&rx, 3), State::Done(_)));
        assert_eq!(*asked.lock().unwrap(), [SMALL, SMALL, SMALL, 5], "small pieces, so that the player never waits long");
        assert_eq!(place.read("one.m4a"), sound("abc", SMALL * 3 + 5));
    }

    #[test]
    fn a_song_stopped_while_its_lyrics_are_looked_up_says_so() {
        let place = Place::new("words-stopped");
        let (s, rx) = saver(web(10));
        let stop = AtomicBool::new(true);
        s.add_with(1, track("abc", "", "one"), String::new(), place.saving(Exists::Both), || stop.load(Relaxed), |_| panic!("not looked up"));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).ok(), Some((1, State::Stopped)));
        stop.store(false, Relaxed);
        s.add_with(2, track("abc", "", "one"), String::new(), place.saving(Exists::Both), || stop.load(Relaxed), |_| {
            stop.store(true, Relaxed);
            None
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).ok(), Some((2, State::Stopped)));
    }

    #[test]
    fn it_rests_after_each_piece_while_spotify_plays() {
        let place = Place::new("slow");
        let rest = Duration::from_millis(120);
        let (s, rx) = saver(Web { rest: Box::new(move || rest), ..web(SMALL * 3) });
        let (how, at) = (Saving { behind: true, ..place.saving(Exists::Both) }, Instant::now());
        s.add(1, track("abc", "", "one"), String::new(), how.clone(), None);
        assert!(matches!(end(&rx, 1), State::Done(_)) && at.elapsed() >= rest * 2);
        let (s, rx) = saver(Web { rest: Box::new(|| Duration::from_secs(60)), ..web(SMALL * 3) });
        s.add(2, track("def", "", "two"), String::new(), how, None);
        std::thread::sleep(Duration::from_millis(300));
        s.stop(2);
        assert_eq!(end(&rx, 2), State::Stopped, "a resting one can be stopped");
    }

    #[test]
    fn unfinished_files_go_only_when_they_are_ours() {
        let place = Place::new("clean");
        let sub = place.0.join("Road trip");
        fs::create_dir_all(&sub).unwrap();
        let put = |p: PathBuf, t: &str| fs::write(&p, t).map(|_| p).unwrap();
        let ours = [put(place.0.join("A.tp.part"), "x"), put(place.0.join("A.tp.part.len"), "12 aaaaaaaaaaa"), put(sub.join("B (2).tp.part"), "x"), put(sub.join("B (2).tp.part.len"), "9 bbbbbbbbbbb")];
        let others = [put(place.0.join("C.tp.part"), "x"), put(place.0.join("C.tp.part.len"), "12 ccccccccccc"), put(place.0.join("D.tp.part"), "without a note"), put(place.0.join("A.m4a"), "a song"), put(place.0.join("E.tp.part.len"), "aaaaaaaaaaa"), put(place.0.join("F.len"), "12 aaaaaaaaaaa")];
        let songs = ["aaaaaaaaaaa", "bbbbbbbbbbb"].into();
        // While it is being written it stays, with its note.
        let held = OpenOptions::new().write(true).share_mode(1).open(&ours[0]).unwrap();
        assert!(!clean(&place.0, &songs) && ours[0].exists() && ours[1].exists());
        drop(held);
        assert!(clean(&place.0, &songs));
        assert!(ours.iter().all(|p| !p.exists()) && others.iter().all(|p| p.exists()));
    }

    // ---- settings ----

    #[test]
    fn wrong_settings_fall_back_one_by_one() {
        let read = |t: &str| serde_json::from_str::<Saving>(t).unwrap();
        let usual = Saving::default();
        assert_eq!(usual, Saving { dir: None, name: "{artist} - {title}".into(), folders: Folders::None, tags: true, cover: true, lyrics: false, at_once: 2, exists: Exists::Skip, play_saved: true, behind: false });
        assert_eq!(read("{}"), usual);
        assert_eq!(read(r#"{"dir":7,"name":[],"folders":"Moon","tags":"no","cover":null,"lyrics":{},"at_once":"two","exists":3,"play_saved":1.5,"new":true}"#), usual);
        assert_eq!(read(r#"{"folders":"Moon","exists":"Both","tags":false}"#), Saving { exists: Exists::Both, tags: false, ..usual.clone() });
        for (n, is) in [("0", 1), ("-3", 1), ("3", 3), ("99", 4), ("2.6", 3)] {
            assert_eq!(read(&format!("{{\"at_once\":{n}}}")).at_once, is);
        }
        assert_eq!(read(r#"{"name":"  "}"#), usual);
        let mine = Saving { dir: Some("D:\\Songs".into()), name: "{title}".into(), folders: Folders::Playlist, tags: false, cover: false, lyrics: true, at_once: 4, exists: Exists::Replace, play_saved: false, behind: false };
        assert_eq!(read(&serde_json::to_string(&mine).unwrap()), mine);
    }

    // ---- names ----

    fn name(artist: &str, title: &str, pattern: &str) -> String {
        let s = Saving { dir: Some("D:\\Songs".into()), name: pattern.into(), ..Saving::default() };
        let p = path_for(&track("x", artist, title), "", &s);
        assert_eq!(p.parent(), Some(Path::new("D:\\Songs")), "{p:?}");
        p.file_name().unwrap().to_str().unwrap().into()
    }

    #[test]
    fn names_are_safe_for_windows() {
        for (title, is) in [
            ("CON", "_CON.m4a"), ("con.x", "_con.x.m4a"), ("Com1", "_Com1.m4a"), ("LPT³", "_LPT³.m4a"), ("COM10", "COM10.m4a"), ("a/b: c?", "a_b_ c_.m4a"), ("Wait...", "Wait.m4a"), ("..\\..\\x", "_.._x.m4a"),
            ("...", "Song.m4a"), ("", "Song.m4a"), ("x\u{202e}gpj", "xgpj.m4a"), ("a\nb", "a_b.m4a"), ("夜 🎵", "夜 🎵.m4a"), ("Mr. Blue", "Mr. Blue.m4a"), ("ABCDEF~1", "ABCDEF-1.m4a"), ("a~b 1", "a~b 1.m4a"),
        ] {
            assert_eq!(name("Who", title, "{title}"), is);
        }
        assert_eq!(name("AC/DC", "T.N.T.", "{artist} - {title}"), "AC_DC - T.N.T.m4a");
        assert_eq!(name("", "Alone", "{artist} - {title}"), "Alone.m4a");
        assert_eq!(name("{title}", "{artist}", "{artist} - {title}"), "{title} - {artist}.m4a", "names are not patterns");
    }

    #[test]
    fn a_pattern_cannot_lead_out_or_lose_the_title() {
        assert_eq!(name("A", "T", "..\\..\\{title}"), "_.._T.m4a");
        assert_eq!(name("A", "T", "../{artist}/{title}"), "_A_T.m4a");
        assert_eq!(name("A", "T", ".."), "- T.m4a");
        assert_eq!(name("A", "T", "{artist}"), "A - T.m4a", "all songs of an artist would share one name");
        assert_eq!(name("A", "T", " "), "A - T.m4a");
        assert_eq!(name("A", "T", "{what} {title"), "{what} {title - T.m4a");
    }

    #[test]
    fn long_names_are_cut_between_letters() {
        use unicode_segmentation::UnicodeSegmentation;
        let hindi: String = "क्षत्रिय की ज़िन्दगी ".chars().cycle().take(300).collect();
        let long = |p: &Path| p.to_str().unwrap().encode_utf16().count();
        for (dir, folders) in [("D:\\Songs", Folders::None), ("D:\\Songs", Folders::Artist), ("D:\\Songs", Folders::Playlist), (&*format!("D:\\{}", "d".repeat(150)), Folders::Artist)] {
            let s = Saving { dir: Some(dir.into()), folders, ..Saving::default() };
            let p = path_for(&track("x", &hindi, &hindi), &hindi, &s);
            assert!(long(&p) < 240, "{} {p:?}", long(&p));
            assert!(long(&p) > 200, "cut more than needed: {}", long(&p));
            assert!(long(&numbered(&p, 12)) < 240);
            assert_ne!(numbered(&p, 2), p);
            let stem = p.file_stem().unwrap().to_str().unwrap();
            let (artist, title) = stem.split_once(" - ").expect("the title is still there");
            for part in [artist, title] {
                let whole: HashSet<&str> = hindi.graphemes(true).collect();
                assert!(part.graphemes(true).all(|g| whole.contains(g)), "{part}");
            }
        }
        assert_eq!(numbered(Path::new("D:\\a.b.m4a"), 2), Path::new("D:\\a.b (2).m4a"));
    }

    #[test]
    fn folders_per_artist_and_playlist() {
        let p = |artist: &str, list: &str, folders| path_for(&track("x", artist, "T"), list, &Saving { dir: Some("D:\\S".into()), name: "{title}".into(), folders, ..Saving::default() });
        assert_eq!(p("A/B", "L", Folders::Artist), Path::new("D:\\S\\A_B\\T.m4a"));
        assert_eq!(p("A", "..", Folders::Playlist), Path::new("D:\\S\\T.m4a"));
        assert_eq!(p("A", "aux", Folders::Playlist), Path::new("D:\\S\\_aux\\T.m4a"));
        assert_eq!(p("", "L", Folders::Artist), Path::new("D:\\S\\T.m4a"));
        let usual = folder(&Saving::default());
        assert!(usual.is_absolute() && usual.ends_with("TermiPlay"), "{usual:?}");
        assert_eq!(folder(&Saving { dir: Some("songs".into()), ..Saving::default() }), usual, "a folder without its drive could be anywhere");
    }

    // ---- saving ----

    #[test]
    fn a_song_is_saved_whole() {
        let p = Place::new("whole");
        let len = PIECE * 2 + 77;
        let (s, rx) = saver(web(len));
        let mut how = p.saving(Exists::Skip);
        how.lyrics = true;
        how.dir = Some(p.0.join("new").join("deep"));
        s.add(1, track("aaa", "A", "One"), String::new(), how.clone(), Some("[00:01.00]la".into()));
        assert_eq!(end(&rx, 1), State::Done(p.0.join("new\\deep\\One.m4a")));
        assert_eq!(p.read("new\\deep\\One.m4a"), sound("aaa", len));
        assert_eq!(p.read("new\\deep\\One.lrc"), b"[00:01.00]la");
        how.lyrics = false;
        s.add(2, track("bbb", "A", "Two"), String::new(), how, Some("la".into()));
        assert!(matches!(end(&rx, 2), State::Done(_)));
        assert_eq!(fs::read_dir(p.0.join("new\\deep")).unwrap().count(), 3, "nothing else is left");
    }

    #[test]
    fn only_youtube_songs_are_saved() {
        let p = Place::new("services");
        let (s, rx) = saver(Web { lookup: Box::new(|_, _| panic!("asked")), ..web(5) });
        for (n, service, why) in [(1, Service::Spotify, "Spotify's songs can't be saved. Save the YouTube version instead."), (2, Service::Local, "This song is already on your PC.")] {
            s.add(n, Track { service, ..track("a", "A", "T") }, String::new(), p.saving(Exists::Skip), None);
            assert_eq!(end(&rx, n), State::Failed(why.into()));
        }
        assert!(p.files().is_empty());
    }

    #[test]
    fn a_file_that_exists() {
        let p = Place::new("exists");
        let (s, rx) = saver(web(500));
        let old = p.0.join("T.m4a");
        for (n, how, file, kept) in [(1, Exists::Skip, "T.m4a", true), (2, Exists::Both, "T (2).m4a", true), (3, Exists::Both, "T (3).m4a", true), (4, Exists::Replace, "T.m4a", false)] {
            fs::write(&old, "old").unwrap();
            s.add(n, track("aaa", "A", "T"), String::new(), p.saving(how), None);
            let path = p.0.join(file);
            assert_eq!(end(&rx, n), if how == Exists::Skip { State::Here(path) } else { State::Done(path) });
            assert_eq!(p.read("T.m4a") == b"old", kept);
            if how != Exists::Skip {
                assert_eq!(p.read(file), sound("aaa", 500));
            }
        }
        assert_eq!(p.files(), ["T (2).m4a", "T (3).m4a", "T.m4a"]);
    }

    /// Windows sees no difference between "Same" and "same".
    #[test]
    fn two_songs_with_one_name_at_once() {
        for (how, files, looked) in [(Exists::Skip, &["Same.m4a"][..], 1), (Exists::Replace, &["Same.m4a"], 2), (Exists::Both, &["Same.m4a", "same (2).m4a"], 2)] {
            let p = Place::new(&format!("same{how:?}"));
            let asked = Arc::new(AtomicUsize::new(0));
            let (count, w) = (asked.clone(), web(PIECE + 9));
            let (s, rx) = saver(Web {
                lookup: Box::new(move |id, _| {
                    count.fetch_add(1, Relaxed);
                    Ok(link(id, PIECE + 9))
                }),
                piece: Box::new(move |u, r| {
                    // The second song ends last, so it is known which one replaces the other.
                    std::thread::sleep(Duration::from_millis(if u.contains("bbb") { 120 } else { 40 }));
                    (w.piece)(u, r)
                }),
                ..web(0)
            });
            s.add(1, track("aaa", "A", "Same"), String::new(), p.saving(how), None);
            s.add(2, track("bbb", "A", "same"), String::new(), p.saving(how), None);
            let mut ends = Vec::new();
            while ends.len() < 2 {
                match rx.recv_timeout(LIMIT).unwrap() {
                    (_, State::Running { .. }) => {}
                    e => ends.push(e),
                }
            }
            // The second file is another song's, so it must not be taken for this one.
            assert_eq!(ends.contains(&(2, State::Here(p.0.join("same.m4a")))), how == Exists::Skip, "{ends:?}");
            let mut found = p.files();
            found.sort_by_key(|f| f.to_lowercase().replace(" (", "~"));
            assert_eq!(found.iter().map(|f| f.to_lowercase()).collect::<Vec<_>>(), files.iter().map(|f| f.to_lowercase()).collect::<Vec<_>>());
            assert_eq!(asked.load(Relaxed), looked);
            if how == Exists::Both {
                // Either may start first and get the plain name; each is whole in its own file.
                for (n, e) in &ends {
                    let State::Done(f) = e else { panic!("{ends:?}") };
                    assert_eq!(fs::read(f).unwrap(), sound(if *n == 1 { "aaa" } else { "bbb" }, PIECE + 9));
                }
            } else {
                assert_eq!(p.read("Same.m4a"), sound(if how == Exists::Replace { "bbb" } else { "aaa" }, PIECE + 9));
            }
        }
    }

    #[test]
    fn only_so_many_at_once() {
        let p = Place::new("many");
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (n, m, w) = (now.clone(), most.clone(), web(PIECE * 2));
        let (s, rx) = saver(Web {
            piece: Box::new(move |u, r| {
                m.fetch_max(n.fetch_add(1, Relaxed) + 1, Relaxed);
                std::thread::sleep(Duration::from_millis(150));
                n.fetch_sub(1, Relaxed);
                (w.piece)(u, r)
            }),
            ..web(PIECE * 2)
        });
        for i in 0..6 {
            s.add(i, track("aaa", "A", &format!("T{i}")), String::new(), Saving { at_once: 3, ..p.saving(Exists::Skip) }, None);
        }
        let mut left: HashSet<u64> = (0..6).collect();
        while !left.is_empty() {
            let (i, s) = rx.recv_timeout(LIMIT).unwrap();
            if let State::Done(_) = s {
                left.remove(&i);
            }
        }
        let most = most.load(Relaxed);
        assert!((2..=3).contains(&most), "{most}");
        assert_eq!(p.files().len(), 6);
    }

    #[test]
    fn stop_and_continue() {
        for how in [Exists::Skip, Exists::Both] {
            let p = Place::new(&format!("stop{how:?}"));
            let len = PIECE * 8;
            let got = Arc::new(Mutex::new(Vec::new()));
            let (seen, w) = (got.clone(), web(len));
            let (s, rx) = saver(Web {
                piece: Box::new(move |u, r| {
                    std::thread::sleep(Duration::from_millis(60));
                    seen.lock().unwrap().push(r.0);
                    (w.piece)(u, r)
                }),
                ..web(len)
            });
            let go = || s.add(1, track("aaa", "A", "T"), String::new(), p.saving(how), None);
            go();
            let mut told = Vec::new();
            loop {
                let (_, state) = rx.recv_timeout(LIMIT).unwrap();
                let State::Running { done, all } = state else { panic!("{state:?}") };
                told.push(Instant::now());
                if done > 0 {
                    assert_eq!(all, len);
                    break;
                }
            }
            assert!(told.windows(2).all(|t| t[1] - t[0] > Duration::from_millis(150)), "too many reports");
            // Added again before the first try has come to rest: it must not start beside it.
            s.stop(1);
            go();
            assert_eq!(end(&rx, 1), State::Stopped);
            assert_eq!(end(&rx, 1), State::Done(p.0.join("T.m4a")));
            assert_eq!(p.read("T.m4a"), sound("aaa", len));
            assert_eq!(*got.lock().unwrap(), (0..8).map(|i| i * PIECE).collect::<Vec<_>>(), "nothing is fetched twice");
            assert_eq!(p.files(), ["T.m4a"]);
        }
    }

    #[test]
    fn stopping_songs_that_wait() {
        let p = Place::new("waiting");
        let (s, rx) = saver(Web {
            lookup: Box::new(|_, stop| {
                while !stop.load(Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err("Cancelled.".into())
            }),
            ..web(5)
        });
        for i in 0..3 {
            s.add(i, track("aaa", "A", &format!("T{i}")), String::new(), Saving { at_once: 1, ..p.saving(Exists::Skip) }, None);
        }
        s.stop(2);
        assert_eq!(end(&rx, 2), State::Stopped);
        s.stop(1);
        s.stop(0);
        let mut left: HashSet<u64> = [0, 1].into();
        while !left.is_empty() {
            match rx.recv_timeout(LIMIT).unwrap() {
                (i, State::Stopped) => assert!(left.remove(&i)),
                (i, s) => assert!(i == 0 && matches!(s, State::Running { .. }), "{i} {s:?}"),
            }
        }
        assert!(p.files().is_empty());
    }

    #[test]
    fn an_unfinished_file_is_only_continued_when_it_fits() {
        let len = PIECE + 5000;
        let all = sound("aaa", len);
        for (case, begun, note, from) in [("fits", &all[..1000], format!("{len} aaa"), 1000), ("longer", &all[..1000], format!("{} aaa", len + 1), 0), ("other", b"zzz", format!("{len} bbb"), 0), ("none", b"zzz", String::new(), 0), ("over", &[&all[..], b"tags"].concat(), format!("{len} aaa"), 0), ("whole", &all, format!("{len} aaa"), len)] {
            let p = Place::new(&format!("part{case}"));
            fs::write(p.0.join("T.tp.part"), begun).unwrap();
            if !note.is_empty() {
                fs::write(p.0.join("T.tp.part.len"), note).unwrap();
            }
            let first = Arc::new(Mutex::new(None));
            let (f, w) = (first.clone(), web(len));
            let (s, rx) = saver(Web {
                piece: Box::new(move |u, r| {
                    f.lock().unwrap().get_or_insert(r.0);
                    (w.piece)(u, r)
                }),
                ..web(len)
            });
            s.add(1, track("aaa", "A", "T"), String::new(), p.saving(Exists::Skip), None);
            assert!(matches!(end(&rx, 1), State::Done(_)), "{case}");
            assert_eq!(first.lock().unwrap().unwrap_or(len), from, "{case}");
            assert_eq!(p.read("T.m4a"), all, "{case}");
            assert_eq!(p.files(), ["T.m4a"], "{case}");
        }
    }

    /// Refuses the second piece so many times. The link after that may be for a file of another length.
    fn refusing(times: usize, lens: [u64; 2]) -> (Web, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (looked, forgot, refused) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), AtomicUsize::new(0));
        let (l, f) = (looked.clone(), forgot.clone());
        let w = Web {
            lookup: Box::new(move |id, _| Ok(link(id, lens[l.fetch_add(1, Relaxed).min(1)]))),
            forget: Box::new(move |_| {
                f.fetch_add(1, Relaxed);
            }),
            piece: Box::new(move |u, (from, to)| {
                if from == PIECE && refused.fetch_add(1, Relaxed) < times {
                    return Err("YouTube refused the audio (403).".into());
                }
                Ok(sound(u, lens[1].max(lens[0]))[from as usize..=to as usize].to_vec())
            }),
            ..web(0)
        };
        (w, looked, forgot)
    }

    #[test]
    fn a_refused_link_is_asked_for_again_once() {
        let len = PIECE * 2 + 3;
        for (times, lens, good) in [(1, [len; 2], true), (1, [len, len + 50], true), (2, [len; 2], false)] {
            let p = Place::new(&format!("refused{times}{}", lens[1]));
            let (w, looked, forgot) = refusing(times, lens);
            let (s, rx) = saver(w);
            s.add(1, track("aaa", "A", "T"), String::new(), p.saving(Exists::Skip), None);
            let e = end(&rx, 1);
            assert_eq!((looked.load(Relaxed), forgot.load(Relaxed)), (2, times));
            if good {
                assert_eq!(e, State::Done(p.0.join("T.m4a")));
                assert_eq!(p.read("T.m4a"), sound("aaa", lens[1]));
            } else {
                assert!(matches!(&e, State::Failed(e) if e.contains("refused")), "{e:?}");
                assert!(!p.0.join("T.m4a").exists());
            }
        }
    }

    #[test]
    fn short_empty_and_broken_answers() {
        let p = Place::new("short");
        let len = PIECE + 999;
        let turn = AtomicUsize::new(0);
        let (s, rx) = saver(Web {
            piece: Box::new(move |u, (from, to)| match turn.fetch_add(1, Relaxed) % 4 {
                0 => Ok(sound(u, len)[from as usize..=(from + (to - from) / 3) as usize].to_vec()),
                1 => Err("No connection.".into()),
                2 => Ok(Vec::new()),
                _ => Ok([&sound(u, len)[from as usize..=to as usize], b"more than asked for"].concat()),
            }),
            ..web(len)
        });
        s.add(1, track("aaa", "A", "T"), String::new(), p.saving(Exists::Skip), None);
        assert_eq!(end(&rx, 1), State::Done(p.0.join("T.m4a")));
        assert_eq!(p.read("T.m4a"), sound("aaa", len));

        for (title, answer) in [("Off", Err("No connection.".to_string())), ("Empty", Ok(Vec::new()))] {
            let (s, rx) = saver(Web { piece: Box::new(move |_, _| answer.clone()), ..web(len) });
            s.add(1, track("aaa", "A", title), String::new(), p.saving(Exists::Skip), None);
            assert!(matches!(end(&rx, 1), State::Failed(_)));
            assert!(!p.0.join(format!("{title}.m4a")).exists());
        }
    }

    #[test]
    fn the_folder_goes_away() {
        let p = Place::new("gone");
        let dir = p.0.clone();
        let (s, rx) = saver(Web {
            lookup: Box::new(move |id, _| {
                fs::remove_dir_all(&dir).unwrap();
                Ok(link(id, 500))
            }),
            ..web(500)
        });
        s.add(1, track("aaa", "A", "T"), String::new(), p.saving(Exists::Skip), None);
        assert_eq!(end(&rx, 1), State::Failed(disk(&io::ErrorKind::NotFound.into())));
        assert!(!p.0.exists());
        assert!(disk(&io::ErrorKind::NotFound.into()).contains("gone"));
        assert!(disk(&io::Error::from_raw_os_error(112)).contains("full"));
    }

    /// Someone's own words for a song are worth more than ours.
    #[test]
    fn lyrics_files_that_exist() {
        for (how, song, words, old) in [(Exists::Skip, "T.m4a", None, "mine"), (Exists::Both, "T (2).m4a", Some("T (2).lrc"), "mine"), (Exists::Replace, "T.m4a", Some("T.lrc"), "la")] {
            let p = Place::new(&format!("lrc{how:?}"));
            fs::write(p.0.join("T.lrc"), "mine").unwrap();
            let (s, rx) = saver(web(500));
            s.add(1, track("aaa", "A", "T"), String::new(), Saving { lyrics: true, ..p.saving(how) }, Some("la".into()));
            assert_eq!(end(&rx, 1), State::Done(p.0.join(song)));
            assert_eq!(p.read("T.lrc"), old.as_bytes(), "{how:?}");
            if let Some(w) = words {
                assert_eq!(p.read(w), b"la");
            }
        }
    }

    #[test]
    fn a_file_that_appears_meanwhile_is_kept() {
        for how in [Exists::Skip, Exists::Both] {
            let p = Place::new(&format!("meanwhile{how:?}"));
            let (f, w) = (p.0.join("T.m4a"), web(500));
            let (s, rx) = saver(Web {
                piece: Box::new(move |u, r| {
                    fs::write(&f, "theirs").unwrap();
                    (w.piece)(u, r)
                }),
                ..web(500)
            });
            s.add(1, track("aaa", "A", "T"), String::new(), p.saving(how), None);
            let both = how == Exists::Both;
            assert_eq!(end(&rx, 1), if both { State::Done(p.0.join("T (2).m4a")) } else { State::Here(p.0.join("T.m4a")) });
            assert_eq!(p.read("T.m4a"), b"theirs");
            assert_eq!(p.files().len(), 1 + both as usize, "{:?}", p.files());
        }
        // No look at the disk before the move can be quick enough, so the move itself refuses.
        let p = Place::new("move");
        let (a, b) = (p.0.join("a"), p.0.join("b"));
        fs::write(&a, "new").unwrap();
        fs::write(&b, "old").unwrap();
        assert_eq!(put(&a, &b).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!((p.read("a"), p.read("b")), (b"new".to_vec(), b"old".to_vec()));
        fs::remove_file(&b).unwrap();
        put(&a, &b).unwrap();
        assert_eq!(p.files(), ["b"]);
    }

    /// Two windows, two songs, one name.
    #[test]
    fn another_window_cannot_mix_its_song_in() {
        let p = Place::new("windows");
        let len = PIECE * 2;
        let (w, started, go) = (web(len), channel(), channel::<()>());
        let go_on = Mutex::new(go.1);
        let (one, heard) = saver(Web {
            piece: Box::new(move |u, r| {
                if r.0 == PIECE {
                    let _ = started.0.send(());
                    let _ = go_on.lock().unwrap().recv_timeout(LIMIT);
                }
                (w.piece)(u, r)
            }),
            ..web(len)
        });
        one.add(1, track("aaa", "A", "T"), String::new(), p.saving(Exists::Skip), None);
        started.1.recv_timeout(LIMIT).unwrap();
        let (two, other) = saver(web(len));
        two.add(1, track("bbb", "A", "T"), String::new(), p.saving(Exists::Skip), None);
        assert!(matches!(end(&other, 1), State::Failed(_)));
        go.0.send(()).unwrap();
        assert_eq!(end(&heard, 1), State::Done(p.0.join("T.m4a")));
        assert_eq!(p.read("T.m4a"), sound("aaa", len));
        assert_eq!(p.files(), ["T.m4a"]);
    }

    #[test]
    fn deep_folders_get_short_names_or_a_plain_no() {
        let deep = |n: usize, folders| Saving { dir: Some(format!("D:\\{}", "d".repeat(n - 3)).into()), folders, ..Saving::default() };
        let t = track("aaa", "The artist", "A title that is long enough");
        for n in 180..=226 {
            let p = path_for(&t, "", &deep(n, Folders::None));
            assert!(units(&p) < 240 && units(&numbered(&p, 12)) < 240, "{n} {p:?}");
            assert!(units(Path::new(p.file_stem().unwrap())) >= 7, "{n} {p:?}");
        }
        for n in 180..=215 {
            assert!(units(&path_for(&t, "", &deep(n, Folders::Artist))) < 240, "{n}");
        }
        let (s, rx) = saver(Web { lookup: Box::new(|_, _| panic!("asked")), ..web(5) });
        for (i, folders) in [Folders::None, Folders::Artist].into_iter().enumerate() {
            s.add(i as u64, t.clone(), String::new(), deep(236, folders), None);
            assert_eq!(end(&rx, i as u64), State::Failed(TOO_DEEP.into()));
        }
    }

    #[test]
    fn dropping_the_saver_ends_its_work() {
        let p = Place::new("drop");
        let (asked, told) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (a, t, w) = (asked.clone(), told.clone(), web(PIECE * 50));
        let (tx, rx) = channel();
        let s = Saver::with(
            Web {
                piece: Box::new(move |u, r| {
                    a.fetch_add(1, Relaxed);
                    let _ = tx.send(());
                    std::thread::sleep(Duration::from_millis(50));
                    (w.piece)(u, r)
                }),
                ..web(PIECE * 50)
            },
            move |_, _| {
                t.fetch_add(1, Relaxed);
            },
        );
        for i in 0..4 {
            s.add(i, track("aaa", "A", &format!("T{i}")), String::new(), p.saving(Exists::Skip), None);
        }
        rx.recv_timeout(LIMIT).unwrap();
        drop(s);
        let before = (asked.load(Relaxed), told.load(Relaxed));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!((asked.load(Relaxed), told.load(Relaxed)), before);
        assert!(p.files().iter().all(|f| f.contains(".part")), "{:?}", p.files());
    }

    /// The player waits for the helper's lock while two songs are saved. It gets it before the second one.
    #[test]
    fn a_song_about_to_play_goes_first() {
        let p = Place::new("turn");
        let order = Arc::new(Mutex::new(Vec::new()));
        let (o, started) = (order.clone(), channel());
        let (s, rx) = saver(Web {
            lookup: Box::new(move |id, _| {
                assert!(engine::HELPER.try_lock().is_err(), "looked up without the lock");
                o.lock().unwrap().push(id.to_string());
                let _ = started.0.send(());
                std::thread::sleep(Duration::from_millis(200));
                Ok(link(id, 50))
            }),
            ..web(50)
        });
        s.add(1, track("song", "A", "T1"), String::new(), p.saving(Exists::Skip), None);
        s.add(2, track("song", "A", "T2"), String::new(), p.saving(Exists::Skip), None);
        started.1.recv_timeout(LIMIT).unwrap();
        {
            let _one = engine::HELPER.lock().unwrap_or_else(|e| e.into_inner());
            order.lock().unwrap().push("player".into());
        }
        let mut done = 0;
        while done < 2 {
            done += matches!(rx.recv_timeout(LIMIT).unwrap().1, State::Done(_)) as u32;
        }
        assert_eq!(*order.lock().unwrap(), ["song", "player", "song"]);
    }

    // ---- tags ----

    fn bx(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let body = parts.concat();
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
    }

    /// The content of the box at this path.
    fn inside<'a>(mut b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
        'next: for want in path {
            while b.len() >= 8 {
                let n = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
                if &b[4..8] == *want {
                    b = &b[if *want == b"meta" { 12 } else { 8 }..n];
                    continue 'next;
                }
                b = &b[n..];
            }
            return None;
        }
        Some(b)
    }

    fn count(b: &[u8], what: &[u8]) -> usize {
        b.windows(what.len()).filter(|w| *w == what).count()
    }

    const CHUNKS: [&[u8]; 3] = [b"first chunk", b"second", b"the third"];

    fn plain(wide: bool, moov_first: bool) -> Vec<u8> {
        let ftyp = bx(b"ftyp", &[b"M4A \0\0\0\0"]);
        let mdat = bx(b"mdat", &CHUNKS);
        let moov = |start: u64| {
            let mut at = start + 8;
            let mut table = [0u32.to_be_bytes(), 3u32.to_be_bytes()].concat();
            for c in CHUNKS {
                if wide { table.extend(at.to_be_bytes()) } else { table.extend((at as u32).to_be_bytes()) }
                at += c.len() as u64;
            }
            let stbl = bx(b"stbl", &[&bx(b"stsd", &[b"12345678"]), &bx(if wide { b"co64" } else { b"stco" }, &[&table])]);
            bx(b"moov", &[&bx(b"mvhd", &[&[7; 20]]), &bx(b"trak", &[&bx(b"mdia", &[&bx(b"minf", &[&stbl])])])])
        };
        if moov_first {
            let n = moov(0).len() as u64;
            [&ftyp[..], &moov(ftyp.len() as u64 + n), &mdat].concat()
        } else {
            [&ftyp[..], &mdat, &moov(ftyp.len() as u64)].concat()
        }
    }

    fn chunks_are_found(b: &[u8], wide: bool) {
        let t = inside(b, &[b"moov", b"trak", b"mdia", b"minf", b"stbl", if wide { b"co64" } else { b"stco" }]).unwrap();
        for (i, c) in CHUNKS.iter().enumerate() {
            let w = if wide { 8 } else { 4 };
            let at = t[8 + i * w..8 + (i + 1) * w].iter().fold(0usize, |a, b| a << 8 | *b as usize);
            assert_eq!(&b[at..at + c.len()], *c);
        }
    }

    fn text<'a>(b: &'a [u8], kind: &[u8; 4]) -> Option<(u32, &'a [u8])> {
        let d = inside(b, &[b"moov", b"udta", b"meta", b"ilst", kind, b"data"])?;
        Some((u32::from_be_bytes(d[..4].try_into().unwrap()), &d[8..]))
    }

    const JPEG: &[u8] = b"\xff\xd8\xff\xe0 picture";
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n picture";

    #[test]
    fn tags_keep_the_sound_where_the_tables_say() {
        let p = Place::new("tags");
        let f = p.0.join("a.m4a");
        for wide in [false, true] {
            for first in [false, true] {
                fs::write(&f, plain(wide, first)).unwrap();
                chunks_are_found(&fs::read(&f).unwrap(), wide);
                tag(&f, "ज़िन्दगी", "Who & Co", "My list", Some(JPEG)).unwrap();
                let b = fs::read(&f).unwrap();
                chunks_are_found(&b, wide);
                assert_eq!(text(&b, b"\xa9nam"), Some((1, "ज़िन्दगी".as_bytes())));
                assert_eq!(text(&b, b"\xa9ART"), Some((1, &b"Who & Co"[..])));
                assert_eq!(text(&b, b"\xa9alb"), Some((1, &b"My list"[..])));
                assert_eq!(text(&b, b"covr"), Some((13, JPEG)));
                assert_eq!(&inside(&b, &[b"moov", b"udta", b"meta", b"hdlr"]).unwrap()[8..16], b"mdirappl");
                // Again, with shorter ones: they take the place of the first, and the cover stays.
                tag(&f, "T", "A", "", None).unwrap();
                let b = fs::read(&f).unwrap();
                chunks_are_found(&b, wide);
                assert_eq!((text(&b, b"\xa9nam"), text(&b, b"\xa9ART"), text(&b, b"\xa9alb")), (Some((1, &b"T"[..])), Some((1, &b"A"[..])), None));
                assert_eq!(text(&b, b"covr"), Some((13, JPEG)));
                assert_eq!((count(&b, b"udta"), count(&b, b"ilst"), count(&b, b"\xa9nam")), (1, 1, 1));
                assert_eq!(p.files(), ["a.m4a"]);
            }
        }
    }

    #[test]
    fn other_data_in_the_file_is_kept() {
        let p = Place::new("kept");
        let f = p.0.join("a.m4a");
        let data = bx(b"data", &[&[0, 0, 0, 21, 0, 0, 0, 0, 9]]);
        let ilst = bx(b"ilst", &[&bx(b"tmpo", &[&data]), &bx(b"\xa9nam", &[&data])]);
        let udta = bx(b"udta", &[&bx(b"name", &[b"mine"]), &bx(b"meta", &[&[0; 4], &ilst, &bx(b"ID32", &[b"more"])]), &[0; 4]]);
        fs::write(&f, [bx(b"ftyp", &[b"M4A \0\0\0\0"]), bx(b"moov", &[&udta])].concat()).unwrap();
        tag(&f, "T", "A", "L", Some(PNG)).unwrap();
        let b = fs::read(&f).unwrap();
        assert_eq!(inside(&b, &[b"moov", b"udta", b"name"]), Some(&b"mine"[..]));
        assert_eq!(text(&b, b"tmpo"), Some((21, &[9][..])));
        assert_eq!(text(&b, b"\xa9nam"), Some((1, &b"T"[..])));
        assert_eq!(text(&b, b"covr"), Some((14, PNG)));
        assert_eq!(inside(&b, &[b"moov", b"udta", b"meta", b"ID32"]), Some(&b"more"[..]));
    }

    /// Boxes in boxes, 8 bytes each, would fill the stack and end the program.
    #[test]
    fn a_hostile_file_is_refused() {
        let p = Place::new("hostile");
        let f = p.0.join("a.m4a");
        let deep: Vec<u8> = (1..=50_000u32).rev().flat_map(|n| [(n * 8).to_be_bytes(), *b"trak"]).flatten().collect();
        let (ftyp, good) = (bx(b"ftyp", &[b"M4A "]), bx(b"moov", &[&bx(b"mvhd", &[b"1234"])]));
        for b in [[&ftyp[..], &bx(b"moov", &[&deep])].concat(), [&ftyp[..], &good, &bx(b"moof", &[&deep])].concat(), [&ftyp[..], &good, &bx(b"free", &[]).repeat(200_000)].concat()] {
            fs::write(&f, &b).unwrap();
            assert_eq!(tag(&f, "T", "A", "L", None).unwrap_err().kind(), ErrorKind::InvalidData);
            assert!(fs::read(&f).unwrap() == b);
            assert_eq!(p.files(), ["a.m4a"]);
        }
    }

    /// As YouTube sends them: the sound is in pieces behind moov, and the table in moov is empty.
    #[test]
    fn tags_in_a_fragmented_file() {
        let p = Place::new("frag");
        let f = p.0.join("a.m4a");
        let ftyp = bx(b"ftyp", &[b"dash\0\0\0\0"]);
        let stbl = bx(b"stbl", &[&bx(b"stco", &[&[0; 8]])]);
        let moov = bx(b"moov", &[&bx(b"trak", &[&bx(b"mdia", &[&bx(b"minf", &[&stbl])])]), &bx(b"mvex", &[b"12345678"])]);
        let sidx = bx(b"sidx", &[&[3; 24]]);
        // The first piece counts from its own start, the second from the start of the file.
        let one = bx(b"moof", &[&bx(b"traf", &[&bx(b"tfhd", &[&[0, 2, 0, 0, 0, 0, 0, 1]])])]);
        let start = [&ftyp[..], &moov, &sidx, &one, &bx(b"mdat", &[b"sound one"])].concat();
        let base = (start.len() as u64).to_be_bytes();
        let two = bx(b"moof", &[&bx(b"traf", &[&bx(b"tfhd", &[&[0, 0, 0, 1, 0, 0, 0, 1], &base])])]);
        let all = [&start[..], &two, &bx(b"mfra", &[b"places"]), &bx(b"mdat", &[b"sound two"])].concat();
        fs::write(&f, &all).unwrap();
        tag(&f, "T", "A", "L", Some(JPEG)).unwrap();
        let b = fs::read(&f).unwrap();
        assert_eq!(text(&b, b"\xa9nam"), Some((1, &b"T"[..])));
        let grown = b.len() - all.len();
        let at = start.len() + grown;
        assert_eq!(&b[at + 4..at + 8], b"moof");
        assert_eq!(inside(&b[at..], &[b"moof", b"traf", b"tfhd"]).unwrap()[8..], (at as u64).to_be_bytes());
        // Between moov and the second piece nothing else changed.
        assert!(b[..at].ends_with(&start[ftyp.len() + moov.len()..]));
        assert!(b.ends_with(b"sound two"));
        assert_eq!((count(&b, b"mfra"), count(&b, b"freeplaces")), (0, 1), "its places are no longer right");
    }

    #[test]
    fn a_file_that_is_not_mp4_stays_as_it_is() {
        let p = Place::new("not");
        let f = p.0.join("a.m4a");
        let good = plain(false, true);
        for b in [&b""[..], b"abc", b"This is only some text, and nothing else.", &[0; 64], &good[..good.len() - 3], &bx(b"ftyp", &[b"M4A "])] {
            fs::write(&f, b).unwrap();
            assert_eq!(tag(&f, "T", "A", "L", None).unwrap_err().kind(), ErrorKind::InvalidData);
            assert_eq!(fs::read(&f).unwrap(), b);
            assert_eq!(p.files(), ["a.m4a"]);
        }
        assert!(tag(&p.0.join("nothing.m4a"), "T", "A", "L", None).is_err());
        assert_eq!(p.files(), ["a.m4a"]);
    }

    #[test]
    fn saved_songs_are_tagged_with_a_cover_that_players_know() {
        for (case, cover, is) in [("jpeg", Ok(JPEG.to_vec()), Some((13, JPEG))), ("png", Ok(PNG.to_vec()), Some((14, PNG))), ("webp", Ok(b"RIFF0000WEBP".to_vec()), None), ("none", Err("No connection.".to_string()), None)] {
            let p = Place::new(&format!("cover{case}"));
            let song = plain(false, true);
            let len = song.len() as u64;
            let (s, rx) = saver(Web { piece: Box::new(move |_, (from, to)| Ok(song[from as usize..=to as usize].to_vec())), cover: Box::new(move |_| cover.clone()), ..web(len) });
            let t = Track { cover: Some("https://i.ytimg.com/x.jpg".into()), ..track("aaa", "A", "T") };
            s.add(1, t, "L".into(), Saving { tags: true, cover: true, ..p.saving(Exists::Skip) }, None);
            assert_eq!(end(&rx, 1), State::Done(p.0.join("T.m4a")));
            let b = p.read("T.m4a");
            chunks_are_found(&b, false);
            assert_eq!(text(&b, b"\xa9alb"), Some((1, &b"L"[..])));
            assert_eq!(text(&b, b"covr"), is, "{case}");
            assert_eq!(p.files(), ["T.m4a"]);
        }
        // A file that can't take tags is still a saved song.
        let p = Place::new("untagged");
        let (s, rx) = saver(web(300));
        s.add(1, track("aaa", "A", "T"), String::new(), Saving { tags: true, ..p.saving(Exists::Skip) }, None);
        assert_eq!(end(&rx, 1), State::Done(p.0.join("T.m4a")));
        assert_eq!(p.read("T.m4a"), sound("aaa", 300));
    }

    /// Decode the whole file as the player does, and count.
    fn samples(f: &Path) -> usize {
        use symphonia::core::formats::{TrackType, probe::Hint};
        use symphonia::core::io::MediaSourceStream;
        let s = MediaSourceStream::new(Box::new(fs::File::open(f).unwrap()), Default::default());
        let mut format = symphonia::default::get_probe().probe(Hint::new().with_extension("m4a"), s, Default::default(), Default::default()).unwrap();
        let t = format.default_track(TrackType::Audio).unwrap();
        let mut d = symphonia::default::get_codecs().make_audio_decoder(t.codec_params.as_ref().unwrap().audio().unwrap(), &Default::default()).unwrap();
        let mut n = 0;
        while let Some(p) = format.next_packet().unwrap() {
            n += d.decode(&p).unwrap().samples_interleaved();
        }
        n
    }

    /// Needs the network and yt-dlp: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_save_and_tag() {
        let p = Place::new("live");
        let (tx, rx) = channel();
        let s = Saver::new(move |n, s| drop(tx.send((n, s))));
        let t = Instant::now();
        s.add(1, track("jNQXAC9IVRw", "jawed", "Me at the zoo"), String::new(), p.saving(Exists::Skip), None);
        let State::Done(f) = end(&rx, 1) else { panic!("not saved") };
        println!("saved {} bytes in {:?}", fs::metadata(&f).unwrap().len(), t.elapsed());
        let before = samples(&f);
        let cover = net::bytes("https://i.ytimg.com/vi/jNQXAC9IVRw/default.jpg", 100_000).unwrap();
        tag(&f, "Me at the zoo", "jawed", "Firsts", Some(&cover)).unwrap();
        println!("{before} samples");
        assert!(before > 44100 * 10);
        assert_eq!(samples(&f), before);
        let b = fs::read(&f).unwrap();
        assert_eq!(text(&b, b"\xa9nam"), Some((1, &b"Me at the zoo"[..])));
        assert_eq!(text(&b, b"covr"), Some((13, &cover[..])));
    }
}
