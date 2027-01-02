//! Playlists that are kept offline: which of their songs are on this PC, which one is saved next, and when saving may go on. The saving itself is done by `save`.
use crate::model::{Service, Track};
use crate::{energy, store, win};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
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
}

impl PartialEq for One {
    fn eq(&self, o: &One) -> bool {
        self.key == o.key && self.name == o.name && self.looked == o.looked && (Arc::ptr_eq(&self.tracks, &o.tracks) || self.tracks == o.tracks)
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
    pub got: BTreeMap<Arc<str>, Arc<Path>>,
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
    pub tracks: Vec<Track>,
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

pub fn plan(lists: &[Songs], here: impl Fn(&str) -> bool, tries: &BTreeMap<Arc<str>, Try>, now: u64) -> Plan {
    let mut p = Plan::default();
    for l in lists {
        let (mut c, mut seen) = (Count { all: l.tracks.len(), ..Count::default() }, HashSet::new());
        for t in &l.tracks {
            match t.service {
                Service::Local => c.here += 1,
                Service::Spotify | Service::Apple => c.online += 1,
                Service::YouTube => {
                    p.wanted.insert(t.id.clone());
                    if here(&t.id) {
                        c.here += 1;
                    } else if seen.insert(&*t.id) {
                        c.left += 1;
                        let tried = tries.get(&t.id);
                        if tried.is_some_and(|t| t.n >= TRIES) {
                            c.given_up += 1;
                        } else {
                            c.bytes += size(t);
                        }
                        if p.next.is_none() && may_try(tried, now) {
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

/// Whether the song is at fault. Otherwise another one wouldn't work now either, and it doesn't count as a try.
pub fn song_fault(why: &str) -> bool {
    !(why == crate::youtube::MISSING || ["onnection", "timed out", "too long to answer", "server answered", "busy right now", "this network", "Windows", "disk", "folder", "another program"].iter().any(|s| why.contains(s)))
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
    Look { turn: bool, files: Option<Vec<(Arc<str>, Arc<Path>)>>, stamp: Option<Stamp> },
    /// Save this song for a list.
    Save(u64, Track, String),
    /// The player finds this song on this PC from now on.
    Here(Arc<str>, Arc<Path>),
    /// The book, and what the file held when it was read or written last.
    Write(Book, Book),
    Delete(Vec<(Arc<str>, Arc<Path>)>),
}

#[derive(Debug)]
pub enum News {
    Facts(Facts),
    Written(Result<(Book, Option<Stamp>), String>),
    /// Songs whose files are gone now, and how many couldn't be deleted.
    Deleted(Vec<Arc<str>>, usize),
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
        Order::Look { turn, files, stamp: was } => {
            let now = stamp();
            let book = if now.is_some() && now != was { store::current(FILE).ok().flatten() } else { None };
            News::Facts(Facts { turn: take_turn(turn), mains: win::mains(), online: win::online(), metered: metered(), free: free(folder), gone: files.map(gone), book, stamp: now })
        }
        Order::Write(mut mine, base) => News::Written(write(&mut mine, &base).map(|_| (mine, stamp()))),
        Order::Delete(files) => {
            let all = files.len();
            // A file that is gone already is what was wanted.
            let ok = |p: &Path| p.extension().is_some_and(|e| e == "m4a") && fs::remove_file(p).map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |_| true);
            let done: Vec<_> = files.into_iter().filter(|f| ok(&f.1)).map(|f| f.0).collect();
            let left = all - done.len();
            News::Deleted(done, left)
        }
        Order::Save(..) | Order::Here(..) => return None,
    })
}

fn write(mine: &mut Book, base: &Book) -> Result<(), String> {
    // Reading, adding and writing of two windows must not be mixed.
    let _one = energy::turn(&store::data_dir().join("offline-write.lock")).ok_or("offline.json is in use by another program. It is saved later.")?;
    if let Some(theirs) = store::current::<Book>(FILE)? {
        mine.join(base, &theirs);
    }
    store::save(FILE, mine)
}

/// Files that are no longer there. One on a drive that isn't connected only waits for its drive.
fn gone(files: Vec<(Arc<str>, Arc<Path>)>) -> HashSet<Arc<str>> {
    let mut drives: HashMap<PathBuf, bool> = HashMap::new();
    let mut away = |p: &Path| {
        let root = p.ancestors().last().unwrap_or(p).to_path_buf();
        !*drives.entry(root).or_insert_with_key(|r| r.exists())
    };
    files.into_iter().filter(|(_, p)| !p.is_file() && !away(p)).map(|f| f.0).collect()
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
        let l = Songs { name: "L".into(), tracks: vec![t(Service::Local, "C:/a.mp3"), t(Service::Spotify, "s"), t(Service::Apple, "p"), yt("here"), yt("new"), yt("new"), yt("dead")] };
        let mut b = Book::default();
        (0..5).for_each(|_| b.missed(&"dead".into(), "This song is private.", 0));
        let p = plan(&[l], |id| id == "here", &b.tries, 10 * DAY);
        assert_eq!(p.counts, [Count { all: 7, here: 2, online: 2, left: 2, given_up: 1, bytes: size(&yt("new")) }]);
        assert_eq!(p.next, Some((yt("new"), "L".into())), "a song that is there twice is saved once");
        assert_eq!(p.wanted.len(), 3);
    }

    #[test]
    fn a_song_is_tried_once_a_day_and_three_times() {
        let l = || [Songs { name: "L".into(), tracks: vec![yt("x")] }];
        let (mut b, mut tried, mut now) = (Book::default(), Vec::new(), 1000 * DAY);
        for hour in 0..24 * 9 {
            if plan(&l(), |_| false, &b.tries, now).next.is_some() {
                tried.push(hour);
                b.missed(&"x".into(), "no", now);
            }
            now += 3600;
        }
        assert_eq!(tried, [0, 24, 48]);
        // A clock that was set back doesn't lock it for years.
        b = Book::default();
        b.missed(&"x".into(), "no", now);
        assert!(plan(&l(), |_| false, &b.tries, 5).next.is_some());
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
            assert!(song_fault(&crate::youtube::explain(e)), "{e}");
        }
        for e in ["getaddrinfo failed", "read timed out", "HTTP Error 503", "confirm you're not a bot"] {
            assert!(!song_fault(&crate::youtube::explain(e)), "{e}");
        }
        for e in [crate::youtube::MISSING, "No connection.", "The connection timed out.", "The disk is full. Make room, then save the song again.", "The folder for saved songs is gone. Choose another one, or connect its drive.", "The file can't be written. Another program may be using it, or the folder is protected.", "The song couldn't be written to the disk.", "The path of the folder for saved songs is too long. Choose a folder with a shorter one.", "Windows couldn't start saving the song."] {
            assert!(!song_fault(e), "{e}");
        }
    }

    #[test]
    fn two_windows_keep_each_others_lists_and_songs() {
        let one = |k: &str, n: usize| One { key: k.into(), name: k.into(), tracks: Arc::new((0..n).map(|i| yt(&i.to_string())).collect()), looked: 0 };
        let file = |p: &str| -> Arc<Path> { Path::new(p).into() };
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
    }

    /// The file, the turn and the questions to Windows, in the folder for tests.
    #[test]
    fn the_file_is_shared_and_only_one_window_saves() {
        let dir = store::data_dir();
        fs::create_dir_all(&dir).unwrap();
        let _ = fs::remove_file(dir.join(FILE));
        let look = |turn, files, stamp| match work(Order::Look { turn, files, stamp }, &dir.join("not/there/yet")) { Some(News::Facts(f)) => f, n => panic!("{n:?}") };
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
        let f = look(false, Some(vec![("there".into(), of(&there)), ("gone".into(), of(&dir.join("no.m4a"))), ("away".into(), of(&free.join("a.m4a")))]), None);
        assert_eq!(f.gone, Some(HashSet::from(["gone".into()])));
        // Only songs are deleted.
        let text = dir.join("offline-there.txt");
        fs::write(&text, "x").unwrap();
        let Some(News::Deleted(done, left)) = work(Order::Delete(vec![("there".into(), of(&there)), ("gone".into(), of(&dir.join("no.m4a"))), ("text".into(), of(&text))]), &dir) else { panic!() };
        assert!(done == ["there".into(), "gone".into()] && left == 1 && !there.exists() && text.exists());
        let _ = (fs::remove_file(text), fs::remove_file(dir.join(FILE)));
    }

    #[test]
    fn five_thousand_songs_are_planned_in_an_instant() {
        let songs: Vec<Track> = (0..5000).map(|i| yt(&format!("song{i:07}"))).collect();
        let here: HashSet<Arc<str>> = songs.iter().step_by(2).map(|t| t.id.clone()).collect();
        let l = [Songs { name: "L".into(), tracks: songs }];
        let at = std::time::Instant::now();
        let p = plan(&l, |id| here.contains(id), &BTreeMap::new(), 0);
        println!("plan of 5,000 songs: {:?}", at.elapsed());
        assert!(p.counts[0].left == 2500 && at.elapsed().as_millis() < 100);
        assert_eq!((amount(105_000_000), amount(3 << 30)), ("101 MB".into(), "3.0 GB".into()));
    }
}
