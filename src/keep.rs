//! Playlists that are kept offline: which of their songs are on this PC, which one is saved next, and when saving may go on. The saving itself is done by `save`.
use crate::model::{Service, Track};
use crate::{energy, recycle, save, store, win};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const FILE: &str = "offline.json";
const DAY: u64 = 24 * 60 * 60;
/// A song that didn't work is tried so often in all.
pub const TRIES: u8 = 3;
/// YouTube's own lists are looked at again after this many seconds.
pub const RENEW: u64 = 6 * 60 * 60;
/// So much of the drive stays free.
pub const ROOM: u64 = 2 << 30;
pub const MAX_LISTS: usize = 100;

// ---- what is kept between runs ----

/// A playlist that is kept offline.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct One {
    /// As `ListId::key` gives it.
    pub key: String,
    pub name: String,
    /// The songs of a list on YouTube, so that it opens without a connection. Empty for a list that is on this PC anyway.
    pub tracks: Arc<Vec<Track>>,
    /// When YouTube was asked for it last, in seconds since 1970.
    pub looked: u64,
    /// YouTube may have more songs in it than came. What is in it is known, but not what isn't.
    pub cut: bool,
    /// An answer with fewer songs than YouTube names: which songs, and when it came first.
    pub short: Option<(u64, u64)>,
    /// More songs than are ever read. Every song it once had stays in `tracks`.
    pub long: bool,
    /// The user deleted the playlist. Only then does a missing one have no songs; otherwise its songs aren't known.
    pub gone: bool,
}

/// A file that was saved, and what it was like then. Another file in its place isn't it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub path: Arc<Path>,
    pub len: u64,
    /// When it was written, in nanoseconds since 1970.
    pub time: u64,
    /// The number of its drive. Another stick in the same place has another one.
    #[serde(default)]
    pub vol: Option<u32>,
}

impl Saved {
    /// None when it can't be said.
    pub fn of(p: &Path) -> Option<Saved> {
        let m = fs::symlink_metadata(p).ok().filter(|m| m.is_file())?;
        let time = nanos(m.modified().ok()?)?;
        Some(Saved { path: p.into(), len: m.len(), time, vol: volume(p) })
    }

    fn same(&self) -> bool {
        self.path.extension().is_some_and(|e| e == "m4a") && Saved::of(&self.path).as_ref() == Some(self)
    }
}

/// Windows takes names that differ only in capitals for the same.
pub fn path_key(p: &Path) -> Arc<str> {
    p.to_string_lossy().replace('/', "\\").to_lowercase().into()
}

/// The path without links and other ways around. None when it can't be followed.
fn real(p: &Path) -> Option<Arc<str>> {
    fs::canonicalize(p).ok().map(|p| path_key(&p))
}

/// Real paths that were looked up, by the written ones.
type Ways = HashMap<Arc<str>, Option<Arc<str>>>;

/// Whether the other path may lead to the same file. Of one that can't be followed now, only the name speaks.
fn may_be(real_one: &str, p: &Path, other: &Arc<str>, ways: &mut Ways) -> bool {
    match ways.entry(other.clone()).or_insert_with(|| real(Path::new(&**other))) {
        Some(o) => **o == *real_one,
        None => file_name(other) == file_name(&path_key(p)),
    }
}

/// The name at the end of a `path_key`.
pub fn file_name(key: &str) -> &str {
    key.rsplit('\\').next().unwrap_or(key)
}

/// A file with playlists that was damaged and set aside.
#[derive(Clone, Debug, PartialEq)]
pub struct Damage {
    pub path: PathBuf,
    /// When that was found, as in `Saved`.
    pub time: u64,
}

impl Damage {
    /// Songs saved before it may have been in it. Later ones weren't, and the user may know better.
    pub fn counts(&self, oldest: u64, trusted: u64) -> bool {
        self.time > oldest && self.time > trusted
    }
}

impl PartialEq for One {
    fn eq(&self, o: &One) -> bool {
        self.key == o.key && self.name == o.name && self.looked == o.looked && self.cut == o.cut && self.short == o.short && self.long == o.long && self.gone == o.gone && (Arc::ptr_eq(&self.tracks, &o.tracks) || self.tracks == o.tracks)
    }
}

/// A song that couldn't be saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Try {
    pub n: u8,
    pub at: u64,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub lists: Vec<One>,
    /// Files that were saved for these lists and not by the user's own order, by the song's id. Only such a file is ever offered for deletion.
    pub got: BTreeMap<Arc<str>, Saved>,
    /// What the user saved by an order: songs by their id, files by their path. They are never offered, and no window takes this back.
    pub yours: BTreeSet<Arc<str>>,
    /// Damage up to this moment doesn't count: the user says that the playlists are right.
    pub trusted: u64,
    /// Songs whose saving began, and the folder. Something unfinished of them may lie there.
    pub began: BTreeMap<Arc<str>, Arc<Path>>,
    pub tries: BTreeMap<Arc<str>, Try>,
}

impl Book {
    pub fn list(&self, key: &str) -> Option<&One> {
        self.lists.iter().find(|l| l.key == key)
    }

    /// Note that this song didn't work.
    pub fn missed(&mut self, id: &Arc<str>, why: &str, now: u64) {
        let t = self.tries.entry(id.clone()).or_default();
        *t = Try { n: (t.n + 1).min(TRIES), at: now, why: why.chars().take(160).collect() };
    }

    /// Take in what another window changed. Where both changed the same thing, mine stays.
    pub fn join(&mut self, base: &Book, theirs: &Book) {
        store::merge(&mut self.lists, &base.lists, theirs.lists.clone(), |a, b| a.key == b.key, |a, b| a == b);
        join(&mut self.got, &base.got, &theirs.got);
        join(&mut self.tries, &base.tries, &theirs.tries);
        join(&mut self.began, &base.began, &theirs.began);
        self.trusted = self.trusted.max(theirs.trusted);
        self.yours.extend(theirs.yours.iter().cloned());
        self.leave_yours();
    }

    /// True when this is the user's, by the song or by the file.
    pub fn is_yours(&self, id: &str, p: &Path) -> bool {
        self.yours.contains(id) || self.yours.contains(&path_key(p))
    }

    pub fn leave_yours(&mut self) {
        let mut got = std::mem::take(&mut self.got);
        got.retain(|id, s| !self.is_yours(id, &s.path));
        self.began.retain(|id, _| !self.yours.contains(id));
        self.got = got;
    }
}

/// The same for thousands of entries.
fn join<V: Clone + PartialEq>(mine: &mut BTreeMap<Arc<str>, V>, base: &BTreeMap<Arc<str>, V>, theirs: &BTreeMap<Arc<str>, V>) {
    mine.retain(|k, v| theirs.contains_key(k) || base.get(k) != Some(v));
    for (k, v) in theirs {
        let was = base.get(k);
        match mine.get_mut(k) {
            Some(m) if was == Some(m) => *m = v.clone(),
            Some(_) => {}
            None if was.is_none() => _ = mine.insert(k.clone(), v.clone()),
            None => {}
        }
    }
}

/// When songs are saved by themselves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// Also while the PC runs on its battery.
    pub battery: bool,
    /// Also over a network with a data limit.
    pub metered: bool,
}

// ---- what is to be done ----

/// A list and the songs that are in it now.
pub struct Songs {
    pub name: String,
    /// None when they can't be read now.
    pub tracks: Option<Vec<Track>>,
}

/// Where a song of YouTube's is.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Here,
    /// On a drive that isn't connected.
    Away,
    Missing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub all: usize,
    pub here: usize,
    /// Songs of Spotify and Apple Music. They are never saved.
    pub online: usize,
    /// Each song once.
    pub left: usize,
    /// Of those, the ones that aren't tried any more.
    pub given_up: usize,
    /// About so many bytes for what is left.
    pub bytes: u64,
    /// On a drive that isn't connected.
    pub away: usize,
    /// The songs can't be read now.
    pub unknown: bool,
}

#[derive(Default)]
pub struct Plan {
    /// One for each list, in their order.
    pub counts: Vec<Count>,
    /// The song that is saved next, and for which list.
    pub next: Option<(Track, String)>,
    /// YouTube's songs in these lists.
    pub wanted: HashSet<Arc<str>>,
}

/// About the size of the saved song: YouTube's sound has 16 KB a second, and a cover comes on top.
pub fn size(t: &Track) -> u64 {
    60_000 + if t.secs == 0 { 240 } else { t.secs as u64 } * 16_200
}

/// The song may be tried now: three times in all, and once a day.
fn may_try(t: Option<&Try>, now: u64) -> bool {
    // After the clock was set back, a time that is still to come says nothing.
    t.is_none_or(|t| t.n < TRIES && (t.at > now || now - t.at >= DAY))
}

/// `ready` says whether a song may have its turn, after trouble that wasn't its fault.
pub fn plan(lists: &[Songs], place: impl Fn(&str) -> Place, ready: impl Fn(&str) -> bool, tries: &BTreeMap<Arc<str>, Try>, now: u64) -> Plan {
    let mut p = Plan::default();
    for l in lists {
        let Some(tracks) = &l.tracks else {
            p.counts.push(Count { unknown: true, ..Count::default() });
            continue;
        };
        let (mut c, mut seen) = (Count { all: tracks.len(), ..Count::default() }, HashSet::new());
        for t in tracks {
            match t.service {
                Service::Local => c.here += 1,
                Service::Spotify | Service::Apple | Service::Podcast => c.online += 1,
                Service::YouTube => {
                    p.wanted.insert(t.id.clone());
                    let at = place(&t.id);
                    if at == Place::Here {
                        c.here += 1;
                    } else if at == Place::Away {
                        c.away += 1;
                    } else if seen.insert(&*t.id) {
                        c.left += 1;
                        let tried = tries.get(&t.id);
                        if tried.is_some_and(|t| t.n >= TRIES) {
                            c.given_up += 1;
                        } else {
                            c.bytes += size(t);
                        }
                        if p.next.is_none() && may_try(tried, now) && ready(&t.id) {
                            p.next = Some((t.clone(), l.name.clone()));
                        }
                    }
                }
            }
        }
        p.counts.push(c);
    }
    p
}

/// What is at fault when a song couldn't be saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// The song. That counts as a try.
    Song,
    /// Nobody knows: the next song may work. It counts after a few times.
    Slow,
    /// yt-dlp, the connection or the drive: another song wouldn't work now either.
    Else,
}

pub fn fault(why: &str) -> Fault {
    let has = |signs: &[&str]| signs.iter().any(|s| why.contains(s));
    if has(&["termi-play update", "this network"]) {
        Fault::Else
    } else if has(&["timed out", "too long to answer", " answered ", "busy right now", "refused the audio", "only gave the start", "something unexpected"]) {
        Fault::Slow
    } else if has(&["onnection", "Windows", "disk", "folder", "another program"]) {
        Fault::Else
    } else {
        Fault::Song
    }
}

// ---- when it may be done ----

/// What the PC says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// This window does the saving; another one may have been first.
    pub turn: bool,
    pub mains: bool,
    pub online: bool,
    /// A network with a data limit. None when Windows doesn't say.
    pub metered: Option<bool>,
    /// Bytes free where songs are saved.
    pub free: Option<u64>,
    /// Files that were asked for and are gone, by the song's id. None when none were asked for.
    pub gone: Option<HashSet<Arc<str>>>,
    /// Of those, the ones on a drive that isn't connected, and the ones that aren't the file any more that was saved.
    pub away: HashSet<Arc<str>>,
    pub other: HashSet<Arc<str>>,
    /// The last file with playlists that was damaged, and one that couldn't be read at the start.
    pub damage: Option<Damage>,
    pub unread: Option<String>,
    /// Files that are none of these others with the same name.
    pub apart: Vec<(Arc<str>, Vec<Arc<str>>)>,
    /// What another window wrote, and which state of the file that is.
    pub book: Option<Book>,
    pub stamp: Option<Stamp>,
}

pub type Stamp = (SystemTime, u64);

/// Why nothing is saved now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    Turn,
    Online,
    Mains,
    Metered,
    Unknown,
    Room,
    Player,
    Yours,
    /// Until this second.
    Rest(u64),
}

impl Wait {
    pub fn say(self, now: u64) -> String {
        match self {
            Wait::Turn => "Another TermiPlay window saves the songs.".into(),
            Wait::Online => "Waiting for the internet.".into(),
            Wait::Mains => "Waiting until the PC is plugged in.".into(),
            Wait::Metered => "Waiting for a network without a data limit.".into(),
            Wait::Unknown => "Waiting: Windows doesn't say whether this network has a data limit.".into(),
            Wait::Room => "Stopped: the drive needs 2 GB of free space, and there is less.".into(),
            Wait::Player => "Waiting: the playing song needs the connection.".into(),
            Wait::Yours => "Waiting for the songs that you save yourself.".into(),
            Wait::Rest(until) => format!("It goes on in {} min.", until.saturating_sub(now).div_ceil(60).max(1)),
        }
    }
}

/// What the PC has against saving a song of this size.
pub fn against(f: &Facts, r: &Rules, size: u64) -> Option<Wait> {
    if !f.turn {
        Some(Wait::Turn)
    } else if !f.online {
        Some(Wait::Online)
    } else if !f.mains && !r.battery {
        Some(Wait::Mains)
    } else if !r.metered && f.metered != Some(false) {
        Some(if f.metered.is_none() { Wait::Unknown } else { Wait::Metered })
    } else if f.free.is_none_or(|b| b < ROOM + size) {
        Some(Wait::Room)
    } else {
        None
    }
}

// ---- asking the PC, never on the screen's thread ----

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    /// Ask the PC. With files: which of them are gone.
    Look { turn: bool, files: Option<Vec<(Arc<str>, Arc<Path>, Option<Saved>)>>, stamp: Option<Stamp>, twins: Vec<Twins> },
    /// Save this song for a list.
    Save(u64, Track, String),
    /// The player finds this song on this PC from now on.
    Here(Arc<str>, Arc<Path>),
    /// The book, and what the file held when it was read or written last.
    Write(Book, Book),
    /// Move these to the Recycle Bin, if they still are what was saved and nothing needs them.
    Delete(Ask),
    /// Delete what is unfinished of these songs in these folders.
    Clean(Vec<(Arc<str>, Arc<Path>)>),
    /// Spotify's own player plays, so only a little is asked for.
    Slow(bool),
}

/// A song, its file, and other files with the same name, which may be the same one.
pub type Twins = (Arc<str>, Arc<Path>, Vec<Arc<str>>);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub files: Vec<(Arc<str>, Saved)>,
    /// Songs that this window needs, and the lists whose songs it knows.
    pub needed: HashSet<Arc<str>>,
    pub known: HashSet<String>,
    pub trusted: u64,
}

#[derive(Debug)]
pub enum News {
    Facts(Facts),
    Written(Result<(Book, Option<Stamp>), String>),
    /// Songs whose files are gone now, how many stayed, and why.
    Deleted(Vec<Arc<str>>, usize, String),
    Cleaned(Vec<Arc<str>>),
    /// The song with this number was saved, and the file is like this.
    Saved(u64, Option<Saved>),
}

/// Held by the one window that saves songs by itself.
static TURN: Mutex<Option<File>> = Mutex::new(None);

fn take_turn(want: bool) -> bool {
    let mut t = TURN.lock().unwrap_or_else(|e| e.into_inner());
    if !want {
        *t = None;
    } else if t.is_none() {
        let _ = fs::create_dir_all(store::data_dir());
        *t = OpenOptions::new().write(true).create(true).truncate(false).open(store::data_dir().join("offline.lock")).ok().filter(|f| f.try_lock().is_ok());
    }
    t.is_some()
}

fn stamp() -> Option<Stamp> {
    let m = fs::metadata(store::data_dir().join(FILE)).ok()?;
    Some((m.modified().ok()?, m.len()))
}

pub fn load() -> Book {
    store::load(FILE)
}

/// Do what was asked. `folder` is where songs are saved.
pub fn work(o: Order, folder: &Path) -> Option<News> {
    Some(match o {
        Order::Look { turn, files, stamp: was, twins } => {
            let now = stamp();
            let book = if now.is_some() && now != was { store::current(FILE).ok().flatten() } else { None };
            News::Facts(Facts { turn: take_turn(turn), mains: win::mains(), online: win::online(), metered: metered(), free: free(folder), book, stamp: now, damage: damage(&store::data_dir()), unread: store::held(), apart: apart(twins), ..files.map(found).unwrap_or_default() })
        }
        Order::Write(mut mine, base) => News::Written(write(&mut mine, &base).map(|_| (mine, stamp()))),
        Order::Delete(ask) => to_the_bin(&store::data_dir(), ask, &recycle::recycle),
        Order::Clean(songs) => {
            // What the user started in another window goes on there.
            let yours = store::look::<Book>(&store::data_dir().join(FILE)).ok().flatten().unwrap_or_default().yours;
            let mut done = Vec::new();
            for f in songs.iter().map(|s| &s.1).collect::<HashSet<_>>() {
                let here = || songs.iter().filter(|s| s.1 == *f && !yours.contains(&s.0)).map(|s| &*s.0);
                if save::clean(f, &here().collect()) {
                    done.extend(songs.iter().filter(|s| s.1 == *f).map(|s| s.0.clone()));
                }
            }
            News::Cleaned(done)
        }
        Order::Save(..) | Order::Here(..) | Order::Slow(_) => return None,
    })
}

const UNREAD: &str = "A playlist can't be read now, so nobody knows whether it needs the files.";

fn damage(dir: &Path) -> Option<Damage> {
    let ours = |p: &PathBuf| p.file_name().is_some_and(|n| ["playlists.damaged", "library.damaged"].iter().any(|d| n.to_string_lossy().starts_with(d)));
    let all = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(ours);
    all.map(|path| Damage { time: fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(nanos).unwrap_or(u64::MAX), path }).max_by_key(|d| d.time)
}

fn nanos(t: SystemTime) -> Option<u64> {
    t.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_nanos() as u64)
}

fn apart(all: Vec<Twins>) -> Vec<(Arc<str>, Vec<Arc<str>>)> {
    let mut ways = Ways::new();
    all.into_iter().filter(|(_, p, others)| real(p).is_some_and(|r| !others.iter().any(|o| may_be(&r, p, o, &mut ways)))).map(|t| (t.0, t.2)).collect()
}

/// What needs a file, read afresh: another window may have changed it a moment ago.
struct Needs {
    book: Book,
    songs: HashSet<Arc<str>>,
    /// Files of other downloads, each with its song, and files that are in a playlist as songs of this PC.
    downloads: Vec<(Arc<str>, Arc<str>)>,
    local: HashSet<Arc<str>>,
}

fn needs(dir: &Path, ask: &Ask) -> Option<Needs> {
    fn get<T: serde::de::DeserializeOwned + Default>(dir: &Path, n: &str) -> Option<T> {
        store::look(&dir.join(n)).ok().map(Option::unwrap_or_default)
    }
    let book: Book = get(dir, FILE)?;
    let oldest = book.got.values().chain(ask.files.iter().map(|f| &f.1)).map(|s| s.time).min().unwrap_or(0);
    if store::held().is_some() || damage(dir).is_some_and(|d| d.counts(oldest, book.trusted.max(ask.trusted))) {
        return None;
    }
    let (own, library) = (get::<crate::playlist::Playlists>(dir, "playlists.json")?, get::<store::Library>(dir, "library.json")?);
    let downloads: Vec<(Track, PathBuf)> = get(dir, "downloads.json")?;
    let mut session = Some(Box::new(get::<store::Session>(dir, "session.json")?));
    for l in &book.lists {
        let own = l.key.strip_prefix("own:").map(|n| l.gone || own.all.iter().any(|p| p.id.to_string() == n));
        if l.cut || l.tracks.is_empty() && !own.unwrap_or_else(|| ask.known.contains(&l.key)) {
            return None;
        }
    }
    let mut n = Needs { songs: ask.needed.clone(), downloads: downloads.iter().map(|d| (d.0.id.clone(), path_key(&d.1))).collect(), local: HashSet::new(), book };
    let mut add = |t: &Track| match t.service {
        Service::Local => _ = n.local.insert(path_key(Path::new(&*t.id))),
        Service::YouTube => _ = n.songs.insert(t.id.clone()),
        _ => {}
    };
    n.book.lists.iter().flat_map(|l| l.tracks.iter()).chain(own.all.iter().flat_map(|p| &p.tracks)).chain(&library.saved).for_each(&mut add);
    while let Some(s) = session {
        s.tracks().for_each(&mut add);
        session = s.work;
    }
    Some(n)
}

/// `bin` moves one file to the Recycle Bin; tests put their own in its place.
fn to_the_bin(dir: &Path, ask: Ask, bin: &dyn Fn(&Path) -> Result<(), String>) -> News {
    let all = ask.files.len();
    let (mut done, mut why, mut ways) = (Vec::new(), String::new(), Ways::new());
    for (id, s) in &ask.files {
        // Before each file, as many of them take a while. No window changes offline.json meanwhile.
        let one = energy::turn(&dir.join("offline-write.lock"));
        let Some(n) = needs(dir, &ask).filter(|_| one.is_some()) else {
            why = UNREAD.into();
            break;
        };
        let others = || n.local.iter().chain(n.book.yours.iter().filter(|y| y.contains('\\'))).chain(n.downloads.iter().filter(|d| d.0 != *id).map(|d| &d.1));
        let r = if n.songs.contains(id) || n.book.is_yours(id, &s.path) {
            Err("Something needs a file again.".into())
        } else if !s.path.exists() {
            // One that is gone already is what was wanted.
            if away(&s.path, s.vol) { Err("The drive isn't connected.".into()) } else { Ok(()) }
        } else if real(&s.path).is_none_or(|r| others().any(|o| may_be(&r, &s.path, o, &mut ways))) {
            Err("Something else uses a file, or may use it.".into())
        } else if !s.same() {
            Err("A file isn't the one any more that was saved.".into())
        } else {
            bin(&s.path)
        };
        match r {
            Ok(()) => done.push(id.clone()),
            Err(e) => why = e,
        }
    }
    let left = all - done.len();
    News::Deleted(done, left, why)
}

fn write(mine: &mut Book, base: &Book) -> Result<(), String> {
    // Reading, adding and writing of two windows must not be mixed.
    let _one = energy::turn(&store::data_dir().join("offline-write.lock")).ok_or("offline.json is in use by another program. It is saved later.")?;
    if let Some(theirs) = store::current::<Book>(FILE)? {
        mine.join(base, &theirs);
    }
    store::save(FILE, mine)
}

/// On a drive that isn't connected. Another stick may be in the same place; when nobody knows, a missing folder speaks for that.
fn away(p: &Path, vol: Option<u32>) -> bool {
    let root = p.ancestors().last().unwrap_or(p);
    !root.exists() || match (vol, volume(p)) {
        (Some(was), Some(is)) => was != is,
        _ => !win::fixed(root) && p.parent().is_some_and(|d| !d.is_dir()),
    }
}

/// The number that a drive got when it was formatted.
fn volume(p: &Path) -> Option<u32> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
    let root: Vec<u16> = p.ancestors().last()?.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0;
    // SAFETY: the text ends with 0, and what isn't wanted may be left out.
    let ok = unsafe { GetVolumeInformationW(root.as_ptr(), null_mut(), 0, &mut n, null_mut(), null_mut(), null_mut(), 0) };
    (ok != 0).then_some(n)
}

/// Files that are no longer there. One on a drive that isn't connected only waits for its drive.
fn found(files: Vec<(Arc<str>, Arc<Path>, Option<Saved>)>) -> Facts {
    let (mut drives, mut f, mut all) = (HashMap::new(), Facts::default(), HashSet::new());
    for (id, p, saved) in files {
        if !p.is_file() {
            // A whole folder is asked about once.
            let vol = saved.and_then(|s| s.vol);
            if *drives.entry((p.parent().map(Path::to_path_buf), vol)).or_insert_with(|| away(&p, vol)) {
                f.away.insert(id);
            } else {
                all.insert(id);
            }
        } else if saved.is_some_and(|s| !s.same()) {
            f.other.insert(id);
        }
    }
    f.gone = Some(all);
    f
}

/// Bytes free for this user in this folder, or where it will be.
fn free(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let there = folder.ancestors().find(|p| p.is_dir())?;
    let wide: Vec<u16> = there.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0;
    // SAFETY: the text ends with 0, and the two numbers that aren't wanted may be left out.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(n)
}

/// Whether the network has a data limit. None when Windows doesn't say. Nothing is sent for this.
fn metered() -> Option<bool> {
    use windows::Win32::Networking::NetworkListManager::{INetworkCostManager, NetworkListManager};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    let mut cost = 0u32;
    // SAFETY: this thread's own use of COM, given back at the end.
    unsafe {
        let mine = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let said = CoCreateInstance::<_, INetworkCostManager>(&NetworkListManager, None, CLSCTX_ALL).and_then(|m| m.GetCost(&mut cost, std::ptr::null())).is_ok();
        if mine {
            CoUninitialize();
        }
        if said { limited(cost) } else { None }
    }
}

fn limited(cost: u32) -> Option<bool> {
    const FREE: u32 = 1;
    const FIXED_OR_COUNTED: u32 = 2 | 4;
    /// Over the limit, roaming, or close to the limit.
    const DEAR: u32 = 0x1_0000 | 0x4_0000 | 0x8_0000;
    if cost & (FIXED_OR_COUNTED | DEAR) != 0 { Some(true) } else if cost & FREE != 0 { Some(false) } else { None }
}

/// "110 MB" or "1.2 GB".
pub fn amount(bytes: u64) -> String {
    let mb = bytes.div_ceil(1 << 20);
    if mb < 1000 { format!("{mb} MB") } else { format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: Service, id: &str) -> Track {
        Track { service: s, id: id.into(), title: id.into(), artist: "A".into(), secs: 200, cover: None }
    }
    fn yt(id: &str) -> Track {
        t(Service::YouTube, id)
    }

    #[test]
    fn each_service_is_counted_as_what_it_is() {
        let l = Songs { name: "L".into(), tracks: Some(vec![t(Service::Local, "C:/a.mp3"), t(Service::Spotify, "s"), t(Service::Apple, "p"), yt("here"), yt("new"), yt("new"), yt("dead")]) };
        let mut b = Book::default();
        (0..5).for_each(|_| b.missed(&"dead".into(), "This song is private.", 0));
        let p = plan(&[l], |id| if id == "here" { Place::Here } else { Place::Missing }, |_| true, &b.tries, 10 * DAY);
        assert_eq!(p.counts, [Count { all: 7, here: 2, online: 2, left: 2, given_up: 1, bytes: size(&yt("new")), ..Count::default() }]);
        assert_eq!(p.next, Some((yt("new"), "L".into())), "a song that is there twice is saved once");
        assert_eq!(p.wanted.len(), 3);
    }

    #[test]
    fn a_song_is_tried_once_a_day_and_three_times() {
        let l = || [Songs { name: "L".into(), tracks: Some(vec![yt("x")]) }];
        let (mut b, mut tried, mut now) = (Book::default(), Vec::new(), 1000 * DAY);
        for hour in 0..24 * 9 {
            if plan(&l(), |_| Place::Missing, |_| true, &b.tries, now).next.is_some() {
                tried.push(hour);
                b.missed(&"x".into(), "no", now);
            }
            now += 3600;
        }
        assert_eq!(tried, [0, 24, 48]);
        // A clock that was set back doesn't lock it for years.
        b = Book::default();
        b.missed(&"x".into(), "no", now);
        assert!(plan(&l(), |_| Place::Missing, |_| true, &b.tries, 5).next.is_some());
    }

    #[test]
    fn everything_that_speaks_against_it_stops_it() {
        let good = Facts { turn: true, mains: true, online: true, metered: Some(false), free: Some(ROOM + 100), ..Facts::default() };
        let (no, all) = (Rules::default(), Rules { battery: true, metered: true });
        assert_eq!(against(&good, &no, 100), None);
        for (f, w, allowed) in [
            (Facts { turn: false, ..good.clone() }, Wait::Turn, false),
            (Facts { online: false, ..good.clone() }, Wait::Online, false),
            (Facts { mains: false, ..good.clone() }, Wait::Mains, true),
            (Facts { metered: Some(true), ..good.clone() }, Wait::Metered, true),
            (Facts { metered: None, ..good.clone() }, Wait::Unknown, true),
            (Facts { free: Some(ROOM + 99), ..good.clone() }, Wait::Room, false),
            (Facts { free: None, ..good.clone() }, Wait::Room, false),
        ] {
            assert_eq!(against(&f, &no, 100), Some(w));
            assert_eq!(against(&f, &all, 100).is_none(), allowed, "{w:?}");
        }
        assert!(against(&Facts::default(), &no, 0).is_some(), "nothing is known yet");
        // Windows' numbers: free, fixed, counted, roaming, over the limit, close to it, only slow, unknown.
        assert_eq!([1, 2, 4, 0x4_0001, 0x1_0001, 0x8_0001, 0x2_0001, 0].map(limited), [Some(false), Some(true), Some(true), Some(true), Some(true), Some(true), Some(false), None]);
    }

    #[test]
    fn a_lost_connection_is_not_the_songs_fault() {
        for e in ["ERROR: private video", "this video is unavailable", "has been removed", "confirm your age", "not available in your country", "requested format is not available", "premieres in 3 days"] {
            assert_eq!(fault(&crate::youtube::explain(e)), Fault::Song, "{e}");
        }
        for e in ["getaddrinfo failed", "read timed out", "HTTP Error 503", "confirm you're not a bot"] {
            assert_ne!(fault(&crate::youtube::explain(e)), Fault::Song, "{e}");
        }
        for e in [crate::youtube::MISSING, "No connection.", "The connection timed out.", "The disk is full. Make room, then save the song again.", "The folder for saved songs is gone. Choose another one, or connect its drive.", "The file can't be written. Another program may be using it, or the folder is protected.", "The song couldn't be written to the disk.", "The path of the folder for saved songs is too long. Choose a folder with a shorter one.", "Windows couldn't start saving the song."] {
            assert_ne!(fault(e), Fault::Song, "{e}");
        }
        assert_eq!(fault(&crate::youtube::explain("something new")), Fault::Else, "an old yt-dlp");
        for e in ["YouTube took too long to answer.", "YouTube answered 500.", "YouTube refused the audio (403).", "The connection timed out."] {
            assert_eq!(fault(e), Fault::Slow, "{e}");
        }
    }

    #[test]
    fn two_windows_keep_each_others_lists_and_songs() {
        let one = |k: &str, n: usize| One { key: k.into(), name: k.into(), tracks: Arc::new((0..n).map(|i| yt(&i.to_string())).collect()), ..One::default() };
        let file = |p: &str| Saved { path: Path::new(p).into(), len: 1, time: 1, vol: None };
        let base = Book { lists: vec![one("a", 3), one("b", 0)], got: [("1".into(), file("1")), ("2".into(), file("2"))].into(), ..Book::default() };
        let (mut mine, mut theirs) = (base.clone(), base.clone());
        mine.lists.push(one("c", 1));
        mine.got.insert("3".into(), file("3"));
        mine.got.remove("2");
        theirs.lists.remove(1);
        theirs.lists[0] = one("a", 5);
        theirs.got.remove("1");
        theirs.got.insert("4".into(), file("4"));
        theirs.missed(&"9".into(), "no", 7);
        mine.join(&base, &theirs);
        assert_eq!(mine.lists.iter().map(|l| (&*l.key, l.tracks.len())).collect::<Vec<_>>(), [("a", 5), ("c", 1)]);
        assert_eq!(mine.got.keys().map(|k| &**k).collect::<Vec<_>>(), ["3", "4"]);
        assert_eq!(mine.tries["9"].n, 1);
        // What is the user's stays the user's, although the other window still has the old book.
        let old = mine.clone();
        mine.yours.extend(["3".into(), path_key(Path::new("4"))]);
        mine.leave_yours();
        mine.join(&old, &old);
        assert!(mine.got.is_empty() && mine.yours.len() == 2);
        let mut other = old.clone();
        other.join(&old, &mine);
        assert!(other.got.is_empty() && other.yours.len() == 2);
    }

    /// The file, the turn and the questions to Windows, in the folder for tests.
    #[test]
    fn the_file_is_shared_and_only_one_window_saves() {
        let dir = store::data_dir();
        fs::create_dir_all(&dir).unwrap();
        let _ = fs::remove_file(dir.join(FILE));
        let look = |turn, files, stamp| match work(Order::Look { turn, files, stamp, twins: Vec::new() }, &dir.join("not/there/yet")) { Some(News::Facts(f)) => f, n => panic!("{n:?}") };
        let other = OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("offline.lock")).unwrap();
        other.try_lock().unwrap();
        assert!(!look(true, None, None).turn);
        drop(other);
        let f = look(true, None, None);
        assert!(f.turn && f.free.is_some_and(|b| b > 0) && f.book.is_none() && f.gone.is_none());
        println!("this PC: mains {}, online {}, metered {:?}", f.mains, f.online, f.metered);
        let again = OpenOptions::new().write(true).open(dir.join("offline.lock")).unwrap();
        assert!(again.try_lock().is_err());
        look(false, None, None);
        assert!(again.try_lock().is_ok(), "it is given back");
        // Two windows write one after the other.
        let list = |k: &str| Book { lists: vec![One { key: k.into(), ..One::default() }], ..Book::default() };
        let written = |b| match work(Order::Write(b, Book::default()), &dir) { Some(News::Written(Ok(w))) => w, n => panic!("{n:?}") };
        let (a, s) = written(list("a"));
        assert!(a.lists.len() == 1 && look(false, None, s).book.is_none(), "nothing new");
        let (b, _) = written(list("b"));
        assert_eq!(b.lists.len(), 2);
        assert_eq!(look(false, None, s).book, Some(b));
        // Files: gone, there, and on a drive that isn't.
        let there = dir.join("offline-there.m4a");
        fs::write(&there, "x").unwrap();
        let of = |p: &Path| -> Arc<Path> { p.into() };
        let free = (b'D'..=b'Z').rev().map(|c| PathBuf::from(format!("{}:\\", c as char))).find(|p| !p.exists()).unwrap();
        let f = look(false, Some(vec![("there".into(), of(&there), Saved::of(&there)), ("gone".into(), of(&dir.join("no.m4a")), None), ("away".into(), of(&free.join("a.m4a")), None), ("other".into(), of(&there), Some(Saved { len: 9, ..Saved::of(&there).unwrap() }))]), None);
        assert_eq!((f.gone, f.away, f.other), (Some(HashSet::from(["gone".into()])), HashSet::from(["away".into()]), HashSet::from(["other".into()])));
        let _ = fs::remove_file(there);
        let _ = fs::remove_file(dir.join(FILE));
    }

    // ---- deleting ----

    type Asked = (Arc<str>, Saved);

    fn asked(id: &str, p: &Path) -> Asked {
        (id.into(), Saved::of(p).unwrap())
    }

    fn bin(dir: &Path, files: Vec<Asked>) -> Vec<Arc<str>> {
        // A folder stands in for the Recycle Bin.
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        match to_the_bin(dir, Ask { files, ..Ask::default() }, &|p| fs::rename(p, bin.join(p.file_name().unwrap())).map_err(|e| e.to_string())) { News::Deleted(done, ..) => done, n => panic!("{n:?}") }
    }

    struct Folder(PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn place(name: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("tp-keep-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
    fn write_json(dir: &Path, name: &str, v: &impl Serialize) {
        fs::write(dir.join(name), serde_json::to_vec(v).unwrap()).unwrap();
    }

    #[test]
    fn only_the_very_file_that_was_saved_is_deleted() {
        let d = place("same");
        let p = d.0.join("Who - Title.m4a");
        fs::write(&p, "the saved song").unwrap();
        let a = asked("a", &p);
        // The user's own file is put in the same place.
        fs::write(&p, "something else of the user").unwrap();
        assert!(bin(&d.0, vec![a]).is_empty() && p.is_file(), "another file");
    }

    #[test]
    fn a_file_goes_to_the_bin_or_stays() {
        let d = place("bin");
        let (p, text) = (d.0.join("a.m4a"), d.0.join("b.txt"));
        fs::write(&p, "a").unwrap();
        fs::write(&text, "b").unwrap();
        let ask = Ask { files: vec![asked("a", &p), asked("b", &text)], ..Ask::default() };
        let News::Deleted(done, left, why) = to_the_bin(&d.0, ask.clone(), &|_| Err(recycle::NO_BIN.into())) else { panic!() };
        assert!(done.is_empty() && left == 2 && !why.is_empty() && p.is_file(), "without a bin it stays");
        // A list whose songs nobody knows: a playlist that isn't there, one that came cut short, one of another kind.
        for (l, ok) in [(One { key: "own:5".into(), ..One::default() }, false), (One { key: "own:5".into(), gone: true, ..One::default() }, true), (One { key: "PLx".into(), tracks: Arc::new(vec![yt("x")]), cut: true, ..One::default() }, false), (One { key: "PLx".into(), tracks: Arc::new(vec![yt("x")]), ..One::default() }, true), (One { key: "smart:1".into(), ..One::default() }, false)] {
            write_json(&d.0, FILE, &Book { lists: vec![l.clone()], ..Book::default() });
            assert_eq!(needs(&d.0, &ask).is_some(), ok, "{l:?}");
        }
        assert!(needs(&d.0, &Ask { known: ["smart:1".into()].into(), ..ask.clone() }).is_some());
        // Another window made it the user's, or keeps a list with it.
        for b in [Book { yours: ["a".into()].into(), ..Book::default() }, Book { yours: [path_key(&p)].into(), ..Book::default() }, Book { lists: vec![One { key: "PLx".into(), tracks: Arc::new(vec![yt("a")]), ..One::default() }], ..Book::default() }] {
            write_json(&d.0, FILE, &b);
            assert!(bin(&d.0, ask.files.clone()).is_empty() && p.is_file());
        }
        write_json(&d.0, FILE, &Book::default());
        fs::write(d.0.join("library.damaged"), "x").unwrap();
        fs::OpenOptions::new().write(true).open(d.0.join("library.damaged")).unwrap().set_modified(SystemTime::now() + std::time::Duration::from_secs(60)).unwrap();
        assert!(bin(&d.0, ask.files.clone()).is_empty());
        fs::remove_file(d.0.join("library.damaged")).unwrap();
        assert!(bin(&d.0, ask.files.clone()) == ["a".into()] && !p.exists() && d.0.join("bin/a.m4a").is_file() && text.is_file(), "only the song");
    }

    /// A second way to the same folder.
    fn way(to: &Path, from: &Path) {
        let done = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(from).arg(to).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    #[test]
    fn the_same_file_on_another_way_is_the_same_file() {
        let d = place("ways");
        let (songs, link) = (d.0.join("Songs"), d.0.join("Link"));
        fs::create_dir_all(&songs).unwrap();
        way(&songs, &link);
        let (real, p) = (songs.join("a.m4a"), link.join("a.m4a"));
        fs::write(&real, "x").unwrap();
        let mut own = crate::playlist::Playlists::default();
        let id = own.create("L");
        own.add_all(id, &[t(Service::Local, &real.to_string_lossy())]);
        write_json(&d.0, "playlists.json", &own);
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && real.is_file(), "a song from this PC");
        write_json(&d.0, "playlists.json", &crate::playlist::Playlists::default());
        write_json(&d.0, "downloads.json", &[(yt("a"), &p), (yt("b"), &real)]);
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && real.is_file(), "another download");
        write_json(&d.0, "downloads.json", &[(yt("a"), &p)]);
        write_json(&d.0, FILE, &Book { yours: [path_key(&real)].into(), ..Book::default() });
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && real.is_file(), "the user's own");
        // One with the same name that can't be reached now may be this one.
        write_json(&d.0, FILE, &Book { yours: [path_key(&d.0.join("off/a.m4a"))].into(), ..Book::default() });
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && real.is_file(), "nobody knows");
        write_json(&d.0, FILE, &Book { yours: [path_key(&d.0.join("off/other.m4a"))].into(), ..Book::default() });
        assert_eq!(bin(&d.0, vec![asked("a", &p)]), ["a".into()]);
        // The same is said of twins: one is another file, one is the same, one can't be followed.
        fs::write(&real, "x").unwrap();
        fs::create_dir_all(d.0.join("Else")).unwrap();
        fs::write(d.0.join("Else/a.m4a"), "x").unwrap();
        let twin = |o: &Path| apart(vec![("a".into(), p.as_path().into(), vec![path_key(o)])]).len();
        assert_eq!([&d.0.join("Else/a.m4a"), &real, &d.0.join("off/a.m4a")].map(|o| twin(o)), [1, 0, 0]);
        // Only the way goes, not what it leads to.
        let _ = fs::remove_dir(&link);
    }

    #[test]
    fn a_deleted_folder_is_not_a_missing_drive() {
        let d = place("folder");
        let p = d.0.join("a.m4a");
        fs::write(&p, "x").unwrap();
        let s = Saved::of(&p).unwrap();
        let other = Saved { path: d.0.join("no/a.m4a").as_path().into(), ..s.clone() };
        assert!(s.vol.is_some() && !away(&other.path, s.vol), "the drive is there, the folder is gone");
        assert!(away(&other.path, s.vol.map(|v| v ^ 1)), "another stick in the same place");
    }

    #[test]
    fn damage_from_before_the_files_does_not_count() {
        let d = place("damage");
        let (p, old) = (d.0.join("a.m4a"), d.0.join("library.damaged"));
        fs::write(&old, "x").unwrap();
        fs::OpenOptions::new().write(true).open(&old).unwrap().set_modified(SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
        fs::write(&p, "x").unwrap();
        fs::write(d.0.join("playlists.damaged"), "x").unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        fs::OpenOptions::new().write(true).open(d.0.join("playlists.damaged")).unwrap().set_modified(later).unwrap();
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && p.is_file(), "the later one counts");
        fs::remove_file(d.0.join("playlists.damaged")).unwrap();
        assert_eq!(bin(&d.0, vec![asked("a", &p)]), ["a".into()]);
    }

    #[test]
    fn what_another_window_wants_meanwhile_stays() {
        let d = place("meanwhile");
        let files: Vec<PathBuf> = ["a", "b"].iter().map(|n| d.0.join(format!("{n}.m4a"))).collect();
        files.iter().for_each(|p| fs::write(p, "x").unwrap());
        let ask = Ask { files: vec![asked("a", &files[0]), asked("b", &files[1])], ..Ask::default() };
        // While the first one is moved, the second one comes into a playlist.
        let News::Deleted(done, left, _) = to_the_bin(&d.0, ask, &|p| {
            write_json(&d.0, "library.json", &store::Library { saved: vec![yt("b")], ..Default::default() });
            fs::rename(p, d.0.join("gone")).map_err(|e| e.to_string())
        }) else { panic!() };
        assert!(done == ["a".into()] && left == 1 && files[1].is_file());
    }

    #[test]
    fn a_file_that_something_else_uses_stays() {
        let d = place("used");
        let p = d.0.join("Who - Title.m4a");
        fs::write(&p, "the saved song").unwrap();
        // Two uploads with the same artist and title share the file.
        write_json(&d.0, "downloads.json", &[(yt("a"), &p), (yt("b"), &p)]);
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && p.is_file(), "another download");
        write_json(&d.0, "downloads.json", &[(yt("a"), &p)]);
        // The file itself is in a playlist, as a song from this PC; another window did that.
        let mut own = crate::playlist::Playlists::default();
        let id = own.create("L");
        own.add_all(id, &[t(Service::Local, &p.to_string_lossy())]);
        write_json(&d.0, "playlists.json", &own);
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && p.is_file(), "a song from this PC");
        let mut own = crate::playlist::Playlists::default();
        let id = own.create("L");
        own.add_all(id, &[yt("a")]);
        write_json(&d.0, "playlists.json", &own);
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && p.is_file(), "the song is in a playlist");
        write_json(&d.0, "playlists.json", &crate::playlist::Playlists::default());
        write_json(&d.0, "library.json", &store::Library { saved: vec![yt("a")], ..Default::default() });
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && p.is_file(), "a saved song");
        fs::write(d.0.join("library.json"), "{damaged").unwrap();
        assert!(bin(&d.0, vec![asked("a", &p)]).is_empty() && p.is_file(), "nobody knows what is in it");
    }

    #[test]
    fn five_thousand_songs_are_planned_in_an_instant() {
        let songs: Vec<Track> = (0..5000).map(|i| yt(&format!("song{i:07}"))).collect();
        let here: HashSet<Arc<str>> = songs.iter().step_by(2).map(|t| t.id.clone()).collect();
        let l = [Songs { name: "L".into(), tracks: Some(songs) }];
        let at = std::time::Instant::now();
        let p = plan(&l, |id| if here.contains(id) { Place::Here } else { Place::Missing }, |_| true, &BTreeMap::new(), 0);
        println!("plan of 5,000 songs: {:?}", at.elapsed());
        assert!(p.counts[0].left == 2500 && at.elapsed().as_millis() < 100 * (if std::env::var_os("CI").is_some() { 5 } else { 1 }));
        assert_eq!((amount(105_000_000), amount(3 << 30)), ("101 MB".into(), "3.0 GB".into()));
    }
}
