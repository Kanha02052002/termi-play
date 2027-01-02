//! What is kept between runs, under %APPDATA%\termi-play. Each file is replaced in one step, so a crash can't leave half of one.
use crate::dsp::Equalizer;
use crate::model::Track;
use crate::queue::{Context, Entry, Repeat};
use crate::youtube::Login;
use serde_json::Value;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

fn base(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

pub fn data_dir() -> PathBuf {
    // A test never touches what the person keeps.
    if cfg!(test) && std::env::var_os("TERMI_PLAY_HOME").is_none() {
        return std::env::temp_dir().join("tp-tests");
    }
    std::env::var_os("TERMI_PLAY_HOME").map(PathBuf::from).unwrap_or_else(|| base("APPDATA").join("termi-play"))
}

/// Where the program and yt-dlp live.
pub fn tools_dir() -> PathBuf {
    std::env::var_os("TERMI_PLAY_TOOLS").map(PathBuf::from).unwrap_or_else(|| base("LOCALAPPDATA").join("Programs").join("termi-play"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub visualizer: String,
    /// When the visualizer changes by itself: never, song or time.
    pub visualizer_turns: String,
    /// full, calm or off
    pub effects: String,
    pub roomy: bool,
    /// The left and right side, folded away.
    pub folded: [bool; 2],
    /// The groups of playlists on the left that are folded in: made here, Spotify, YouTube.
    pub closed: [bool; 3],
    pub volume: u16,
    /// False in settings from before the volume got its present curve, where 200 was far quieter.
    #[serde(default)]
    pub cubed: bool,
    pub equalizer: Equalizer,
    pub surround: crate::spatial::Surround,
    pub karaoke: crate::karaoke::Settings,
    pub youtube: Option<Login>,
    /// Everything about saving songs to the PC.
    pub saving: crate::save::Saving,
    /// Seconds over which one song fades into the next; 0 for none.
    pub fade: u8,
    /// Seconds over which a song fades out when another one is chosen; 0 for none.
    pub switch: u8,
    /// Similar songs follow when the queue ends.
    pub endless: bool,
    /// Leave out the talking in music videos.
    pub skip: bool,
    pub lyrics: bool,
    /// Folders with the user's own music.
    pub folders: Vec<PathBuf>,
    /// What others see when listening together; empty until the user chooses one.
    pub room_name: String,
    /// Milliseconds by which the speakers are later than Windows knows, as some wireless ones are. Counts when listening together.
    pub room_late: i16,
    /// Ambient light: off, soft or full. Empty until it is chosen: then it comes with the theme "Cover".
    pub ambient: String,
    /// What each ear gets a little more of.
    pub hearing: crate::hearing::Hearing,
    /// Lengths of work and break, and what plays in the break.
    pub focus: crate::focus::Plan,
    /// The group of Apple Music's lists on the left is folded in.
    pub closed_apple: bool,
    pub tube: Tube,
    /// Listen to the songs on this PC in the background. None until the page that needs it was opened once.
    pub listen: Option<bool>,
    /// The next song comes in on a beat of the playing one. Counts when `fade` isn't 0.
    pub beat: bool,
    /// Quiet and loud songs sound equally loud.
    pub even: bool,
    /// When the songs of offline playlists are saved.
    pub offline: crate::keep::Rules,
    /// Connect to the headphones themselves, for their batteries and switches.
    pub earphones: bool,
    /// What happens by itself around headphones.
    pub habits: crate::buds::place::Habits,
}

/// How the YouTube page is used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tube {
    /// All of YouTube instead of its music.
    pub all: bool,
    /// Shorts are shown too.
    pub shorts: bool,
    /// It was said that videos are only heard.
    pub told: bool,
}

impl Settings {
    /// Songs may come in on the beat.
    pub fn mixes(&self) -> bool {
        self.beat && self.fade > 0
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { theme: "Festival".into(), visualizer: "Bars".into(), visualizer_turns: "never".into(), effects: "full".into(), roomy: false, folded: [false; 2], closed: [false; 3], volume: 100, cubed: true, equalizer: Equalizer::default(), surround: Default::default(), karaoke: Default::default(), youtube: None, saving: Default::default(), fade: 0, switch: 2, endless: true, skip: true, lyrics: true, folders: Vec::new(), focus: Default::default(), ambient: String::new(), hearing: Default::default(), tube: Tube::default(), room_name: String::new(), room_late: 0, closed_apple: false, listen: None, beat: true, even: true, offline: Default::default(), earphones: true, habits: Default::default() }
    }
}

impl Settings {
    /// Take in what another window changed, where this one didn't. True when the hearing profile is another one now.
    pub fn theirs(&mut self, kept: &Settings, file: Settings) -> bool {
        if self.youtube == kept.youtube {
            self.youtube = file.youtube;
        }
        if self.listen == kept.listen {
            self.listen = file.listen;
        }
        if self.beat == kept.beat {
            self.beat = file.beat;
        }
        if self.fade == kept.fade {
            self.fade = file.fade;
        }
        if self.even == kept.even {
            self.even = file.even;
        }
        if self.offline == kept.offline {
            self.offline = file.offline;
        }
        self.habits.theirs(&kept.habits, file.habits);
        let was = self.hearing.clone();
        if self.hearing == kept.hearing {
            self.hearing = file.hearing;
        } else if self.hearing.made == kept.hearing.made {
            // Only switched on or off here. A profile that was deleted there doesn't come back.
            self.hearing = crate::hearing::Hearing { on: self.hearing.on && file.hearing.made.is_some(), made: file.hearing.made };
        }
        self.hearing != was
    }
}

/// Songs saved on this PC, and playlists added by link: (id, name).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub saved: Vec<Track>,
    pub playlists: Vec<(String, String)>,
    /// YouTube channels followed here: (id, name).
    pub channels: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub added: Vec<Entry>,
    pub context: Option<Context>,
    pub now: Option<Track>,
    pub at: f64,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// False in a session from before lists started again by themselves.
    pub looped: bool,
    /// The queue of the work, when something chosen in a break plays on.
    pub work: Option<Box<Session>>,
    /// Added songs that a room interrupted, by their number, and where they go on.
    pub left: Vec<(u64, Track, f64)>,
    /// What was heard of `now` and of the songs in `left`, only while somebody is signed in to ListenBrainz or Last.fm.
    pub listen: Option<crate::scrobble::Listen>,
    pub left_heard: Vec<(u64, crate::scrobble::Listen)>,
}

impl Session {
    /// Every song in it, without those of the work.
    pub fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.added.iter().map(|e| &e.track).chain(self.context.iter().flat_map(|c| &c.list.tracks)).chain(&self.now).chain(self.left.iter().map(|l| &l.1))
    }

    /// Nothing has changed since `o`, so it needn't be written again. Lists are only looked at by where they lie: a changed one is another one.
    pub fn same(&self, o: &Session) -> bool {
        let list = |a: &Context, b: &Context| Arc::ptr_eq(&a.list, &b.list) && Arc::ptr_eq(&a.order, &b.order) && a.pos == b.pos;
        let lists = match (&self.context, &o.context) { (Some(a), Some(b)) => list(a, b), (a, b) => a.is_none() && b.is_none() };
        let work = match (&self.work, &o.work) { (Some(a), Some(b)) => a.same(b), (a, b) => a.is_none() && b.is_none() };
        // How much was heard only grows while the place moves on, and that is looked at below.
        let of = |s: &Session| s.listen.iter().map(|l| (0, l.sent)).chain(s.left_heard.iter().map(|l| (l.0, l.1.sent))).collect::<Vec<_>>();
        lists && work && self.now == o.now && self.now.as_ref().map(|t| t.secs) == o.now.as_ref().map(|t| t.secs)
            && (self.at, self.shuffle, self.repeat, self.looped) == (o.at, o.shuffle, o.repeat, o.looped) && self.added == o.added && self.left == o.left && of(self) == of(o)
    }
}

/// A file was damaged and has been put aside.
pub static DAMAGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Files that couldn't be read at the start. They are never written over.
static HELD: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    let p = data_dir().join(name);
    // A virus scanner or a backup may hold the file for a moment.
    for _ in 0..8 {
        match std::fs::read(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(60)),
            Err(_) => return T::default(),
            Ok(b) => return parse(&p, &b),
        }
    }
    log(&format!("{name} couldn't be read"));
    HELD.lock().unwrap().push(name.into());
    T::default()
}

/// The first file that couldn't be read at the start.
pub fn held() -> Option<String> {
    HELD.lock().unwrap().first().cloned()
}

/// What another TermiPlay window wrote into this file, if it isn't what this one read or wrote last.
pub fn news<T: DeserializeOwned + Serialize>(name: &str, last: &T) -> Option<T> {
    let b = bytes(&data_dir().join(name)).ok()??;
    if serde_json::to_vec(last).is_ok_and(|l| l == b) {
        return None;
    }
    read(name, &b)
}

/// Take in what another window changed. `base` is what both started from; where both changed the same thing, mine stays.
pub fn merge<T: Clone>(mine: &mut Vec<T>, base: &[T], theirs: Vec<T>, one: impl Fn(&T, &T) -> bool, same: impl Fn(&T, &T) -> bool) {
    mine.retain(|m| !base.iter().any(|b| one(b, m) && same(b, m)) || theirs.iter().any(|t| one(t, m)));
    for (i, t) in theirs.into_iter().enumerate() {
        let was = base.iter().find(|b| one(b, &t));
        match mine.iter_mut().find(|m| one(m, &t)) {
            Some(m) => {
                if was.is_some_and(|b| same(b, m) && !same(b, &t)) {
                    *m = t;
                }
            }
            None if was.is_none() => mine.insert(i.min(mine.len()), t),
            None => {}
        }
    }
}

/// What is in this file now, to write it again with more; None when it isn't there. One that can't be read is set aside. After an error it must not be written over: another window's changes may be in it.
pub fn current<T: DeserializeOwned>(name: &str) -> Result<Option<T>, String> {
    let path = data_dir().join(name);
    let Some(b) = bytes(&path).map_err(|_| format!("{name} is in use by another program. It is saved later."))? else { return Ok(None) };
    match read(name, &b) {
        Some(v) => Ok(Some(v)),
        None if aside(&path) => Ok(None),
        None => Err(format!("{name} can't be read, and not be set aside. It is saved later.")),
    }
}

/// What is in this file, which is left as it is. None when it isn't there, and an error when nobody can say.
pub fn look<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, ()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    bytes(path).map_err(drop)?.map(|b| read(name, &b).ok_or(())).transpose()
}

/// A virus scanner or a backup may hold a file for a moment.
fn bytes(p: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let mut left = 4;
    loop {
        match std::fs::read(p) {
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if left == 0 => return Err(e),
            Err(_) => left -= 1,
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

#[cfg(test)]
fn load_from<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path).map_or_else(|_| T::default(), |b| parse(path, &b))
}

/// Keep a file that can't be read, so nothing is lost for good.
pub fn aside(path: &Path) -> bool {
    let to = (1..100).map(|n| path.with_extension(if n == 1 { "damaged".into() } else { format!("damaged{n}") })).find(|p| !p.exists());
    to.is_some_and(|to| {
        let done = std::fs::rename(path, &to).is_ok();
        // When it was found, not when it was written: who looks at it later wants to know what was saved since.
        let _ = std::fs::OpenOptions::new().write(true).open(&to).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        done
    })
}

fn parse<T: DeserializeOwned + Default>(path: &Path, b: &[u8]) -> T {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    read(name, b).unwrap_or_else(|| {
        aside(path);
        DAMAGED.store(true, std::sync::atomic::Ordering::Relaxed);
        T::default()
    })
}

/// Files with songs of a service that only a later version knows. They are copied before they are written again.
static STRANGE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The first file from which songs were left out.
pub fn strange() -> Option<String> {
    STRANGE.lock().unwrap().first().cloned()
}

/// Every file is read here. Songs of an unknown service are left out, instead of refusing everything else with them.
fn read<T: DeserializeOwned>(name: &str, b: &[u8]) -> Option<T> {
    const SERVICE: &[u8] = b"\"service\":\"";
    let known = |r: &[u8]| ["Spotify\"", "YouTube\"", "Local\"", "Apple\"", "Podcast\""].iter().any(|s| r.starts_with(s.as_bytes()));
    // Inside a title the quotes would have a sign before them, so this only finds songs.
    if !b.windows(SERVICE.len()).enumerate().any(|(i, w)| w == SERVICE && !known(&b[i + SERVICE.len()..])) {
        return serde_json::from_slice(b).ok();
    }
    let mut v: Value = serde_json::from_slice(b).ok()?;
    leave_out(&mut v);
    let r = serde_json::from_value(v).ok()?;
    let mut all = STRANGE.lock().unwrap();
    if !all.iter().any(|n| n == name) {
        all.push(name.into());
    }
    Some(r)
}

/// Takes the songs of unknown services out of this. True when it can't stay itself.
fn leave_out(v: &mut Value) -> bool {
    match v {
        // A song with what belongs to it, such as a download and its file: one is nothing without the other.
        Value::Array(a) if a.iter().any(Value::is_object) && !a.iter().all(Value::is_object) => a.iter_mut().any(leave_out),
        Value::Array(a) => {
            a.retain_mut(|x| !leave_out(x));
            false
        }
        Value::Object(o) => {
            if o.get("service").is_some_and(|s| s.is_string() && crate::model::Service::deserialize(s).is_err()) {
                return true;
            }
            // The list that is playing: its order counts the songs by their place.
            if let (Some(Value::Array(order)), Some(tracks), Some(pos)) = (o.get("order"), o.get("list").and_then(|l| l["tracks"].as_array()), o.get("pos").and_then(Value::as_u64)) {
                let mut n = 0;
                let to: Vec<Option<usize>> = tracks.iter().map(|t| (!leave_out(&mut t.clone())).then(|| { n += 1; n - 1 })).collect();
                let new = |i: &Value| to.get(i.as_u64()? as usize).copied().flatten();
                let before = order.iter().take((pos as usize).saturating_add(1)).filter_map(new).count().saturating_sub(1);
                let order: Vec<Value> = order.iter().filter_map(new).map(Value::from).collect();
                o.insert("order".into(), order.into());
                o.insert("pos".into(), before.into());
            }
            let mut whole = true;
            for (k, x) in o.iter_mut() {
                if leave_out(x) {
                    *x = Value::Null;
                    whole &= k != "track";
                }
            }
            // An entry of the queue or the history is nothing without its song.
            !whole
        }
        _ => false,
    }
}

pub fn save<T: Serialize>(name: &str, v: &T) -> Result<(), String> {
    save_in(&data_dir(), name, v)
}

fn save_in<T: Serialize>(dir: &Path, name: &str, v: &T) -> Result<(), String> {
    if HELD.lock().unwrap().iter().any(|h| h == name) {
        return Err(format!("{name} couldn't be read at the start, so it isn't changed. Start TermiPlay again."));
    }
    let (path, new) = (dir.join(name), serde_json::to_vec(v).map_err(|e| e.to_string())?);
    let failed = |_| format!("{name} isn't changed, because a copy of it couldn't be made first.");
    if STRANGE.lock().unwrap().iter().any(|n| n == name) {
        if let Some(old) = bytes(&path).map_err(failed)? {
            put_by(&path, "left-out", &old).map_err(failed)?;
        }
        STRANGE.lock().unwrap().retain(|n| n != name);
    }
    // A version from before Apple Music can't read a file with one of its songs. Who goes back to it finds the playlists of before.
    let copy = path.with_extension("before-apple.json");
    if ["playlists.json", "library.json"].contains(&name) && !copy.exists() && apple(&new) {
        if let Some(old) = bytes(&path).map_err(failed)?.filter(|b| !apple(b)) {
            copy_once(&copy, &old).map_err(failed)?;
        }
    }
    replace(&path, &new)
}

fn apple(b: &[u8]) -> bool {
    const SONG: &[u8] = b"\"service\":\"Apple\"";
    b.windows(SONG.len()).any(|w| w == SONG)
}

/// Another window may have made the copy in the same moment: then it is there, and that is enough.
fn copy_once(path: &Path, b: &[u8]) -> std::io::Result<()> {
    write_new(path, b).or_else(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { Ok(()) } else { Err(e) })
}

/// Keeps these bytes beside the file, under a name that is free. Nothing is done when they are there already.
fn put_by(path: &Path, why: &str, b: &[u8]) -> std::io::Result<()> {
    for n in 1..100 {
        let to = path.with_extension(if n == 1 { format!("{why}.json") } else { format!("{why}{n}.json") });
        match std::fs::read(&to) {
            Ok(old) if old == b => return Ok(()),
            Ok(_) => {}
            Err(_) => match write_new(&to, b) {
                // Another window was faster.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                r => return r,
            },
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Never in the place of a file that is there. Half a copy isn't left behind.
fn write_new(path: &Path, b: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    let r = f.write_all(b).and_then(|_| f.sync_all());
    drop(f);
    r.inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

/// Write a file beside the old one, then swap them.
pub fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // Each window writes its own file. It must be on the disk before it takes the old one's place.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let new = path.with_extension(format!("new{}-{n}", std::process::id()));
    let write = || {
        use std::io::Write;
        let mut f = std::fs::File::create(&new)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&new, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    }).map_err(|e| format!("Couldn't save: {e}"))
}

/// Logins are kept and deleted one at a time, so that none comes back after signing out.
static LOGIN: Mutex<()> = Mutex::new(());

/// For tests that keep a login or sign out.
#[cfg(test)]
pub static KEPT: Mutex<()> = Mutex::new(());

/// Keep a login, unless its sign-in was stopped. Signing out stops it first and deletes then.
pub fn keep_login(stop: &AtomicBool, keep: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let _one = LOGIN.lock().unwrap_or_else(|e| e.into_inner());
    if stop.load(SeqCst) { Err("The sign-in was stopped.".into()) } else { keep() }
}

pub fn drop_login(delete: impl FnOnce()) {
    let _one = LOGIN.lock().unwrap_or_else(|e| e.into_inner());
    delete();
}

/// A short log, started again when it reaches 256 KB. Never give it links, searches or logins.
pub fn log(line: &str) {
    use std::io::Write;
    let p = data_dir().join("termi-play.log");
    let big = std::fs::metadata(&p).is_ok_and(|m| m.len() > 256 * 1024);
    let _ = std::fs::create_dir_all(data_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(&p) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(f, "{t} {line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_windows_keep_each_others_changes() {
        // (key, value)
        let m = |mine: &[(u8, u8)], base: &[(u8, u8)], theirs: &[(u8, u8)]| {
            let mut v = mine.to_vec();
            merge(&mut v, base, theirs.to_vec(), |a, b| a.0 == b.0, |a, b| a.1 == b.1);
            v
        };
        let base = [(1, 0), (2, 0), (3, 0)];
        assert_eq!(m(&[(1, 0), (2, 0), (3, 0), (4, 0)], &base, &[(1, 0), (2, 0), (3, 0), (5, 0)]), [(1, 0), (2, 0), (3, 0), (5, 0), (4, 0)]);
        assert_eq!(m(&[(1, 0), (2, 0), (3, 0)], &base, &[(1, 7), (3, 0)]), [(1, 7), (3, 0)], "their change and removal");
        assert_eq!(m(&[(1, 9), (3, 0)], &base, &[(1, 7), (2, 0), (3, 0)]), [(1, 9), (3, 0)], "my change and removal");
        assert_eq!(m(&[(1, 9), (2, 0), (3, 0)], &base, &[(2, 0), (3, 0)]), [(1, 9), (2, 0), (3, 0)], "changed here, removed there");
    }

    #[test]
    fn a_hearing_profile_is_the_same_in_both_windows() {
        use crate::hearing::{Hearing, Profile};
        let with = |g: f32| Settings { hearing: Hearing { on: true, made: Some(Profile { gain: [[g; 6]; 2], ..Default::default() }) }, ..Default::default() };
        // Deleted in the other window, or made there: this one, which changed only its volume, takes it over.
        for (kept, file) in [(with(3.0), Settings::default()), (Settings::default(), with(3.0))] {
            let mut mine = Settings { volume: 55, ..kept.clone() };
            assert!(mine.theirs(&kept, file.clone()) && mine.hearing == file.hearing && mine.volume == 55);
            assert!(!mine.theirs(&mine.clone(), file), "nothing new");
        }
        // Only switched here, and deleted or made again there.
        let off = |mut s: Settings| { s.hearing.on = false; s };
        let mut mine = off(with(3.0));
        assert!(mine.theirs(&with(3.0), Settings::default()) && mine.hearing == Hearing::default(), "deleted stays deleted");
        let mut mine = with(3.0);
        assert!(mine.theirs(&off(with(3.0)), Settings::default()) && mine.hearing == Hearing::default());
        let mut mine = off(with(3.0));
        assert!(mine.theirs(&with(3.0), with(5.0)) && mine.hearing == off(with(5.0)).hearing, "the new one, and off");
        let mut mine = off(with(3.0));
        assert!(!mine.theirs(&with(3.0), with(3.0)) && !mine.hearing.on);
        // What was changed here stays.
        let mut mine = Settings::default();
        assert!(!mine.theirs(&with(3.0), with(5.0)) && mine.hearing == Hearing::default());
    }

    fn song(service: &str, id: &str) -> String {
        format!(r#"{{"service":"{service}","id":"{id}","title":"\"service\":\"Zune\"","artist":"A","secs":9,"cover":null}}"#)
    }

    /// The names beside this file, in order.
    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_copy_is_kept_before_the_first_song_of_apple_music() {
        let d = std::env::temp_dir().join(format!("tp-store-apple-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let lib = |s: &[&str]| -> Library { serde_json::from_str(&format!("{{\"saved\":[{}]}}", s.iter().map(|s| song(s, s)).collect::<Vec<_>>().join(","))).unwrap() };
        for n in ["library.json", "playlists.json"] {
            save_in(&d, n, &lib(&["YouTube"])).unwrap();
        }
        assert_eq!(names(&d), ["library.json", "playlists.json"]);
        let was = std::fs::read(d.join("library.json")).unwrap();
        for n in ["library.json", "playlists.json"] {
            save_in(&d, n, &lib(&["YouTube", "Apple"])).unwrap();
        }
        assert_eq!(names(&d), ["library.before-apple.json", "library.json", "playlists.before-apple.json", "playlists.json"]);
        // Without Apple's songs and with them again: the copy stays the first one.
        for s in [&["Spotify"][..], &["Spotify", "Apple"]] {
            save_in(&d, "library.json", &lib(s)).unwrap();
        }
        // Another window made it a moment ago.
        copy_once(&d.join("library.before-apple.json"), b"later").unwrap();
        assert_eq!(std::fs::read(d.join("library.before-apple.json")).unwrap(), was);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn songs_of_an_unknown_service_are_left_out_and_not_lost() {
        let d = std::env::temp_dir().join(format!("tp-store-strange-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, z) = (song("YouTube", "a"), song("Apple", "b"), song("Zune", "z"));
        // Names of their own: other tests read files of the usual names at the same time.
        let p = d.join("strange-lists.json");
        let all = format!(r#"{{"all":[{{"id":1,"name":"Mixed","tracks":[{z},{a},{z},{b}]}},{{"id":2,"name":"Zune","tracks":[{z}]}}]}}"#);
        std::fs::write(&p, &all).unwrap();
        let l: crate::playlist::Playlists = load_from(&p);
        assert_eq!(l.all.iter().map(|p| (p.name.as_str(), p.tracks.len())).collect::<Vec<_>>(), [("Mixed", 2), ("Zune", 0)]);
        assert!(p.exists() && strange().is_some(), "it isn't damaged");
        save_in(&d, "strange-lists.json", &l).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("strange-lists.left-out.json")).unwrap(), all);
        // Once more the same, then another one: never written over.
        for (text, n) in [(all.clone(), 2), (all.replace("Mixed", "Other"), 3)] {
            std::fs::write(&p, &text).unwrap();
            let l: crate::playlist::Playlists = load_from(&p);
            save_in(&d, "strange-lists.json", &l).unwrap();
            save_in(&d, "strange-lists.json", &l).unwrap();
            assert_eq!(names(&d).len(), n);
        }
        // A download goes with its path, and the others stay.
        let p = d.join("strange-downloads.json");
        std::fs::write(&p, format!(r#"[[{a},"C:\\a.m4a"],[{z},"C:\\z.m4a"],[{b},"C:\\b.m4a"]]"#)).unwrap();
        let v: Vec<(Track, PathBuf)> = load_from(&p);
        assert_eq!(v.iter().map(|d| (&*d.0.id, d.1.to_str().unwrap())).collect::<Vec<_>>(), [("a", "C:\\a.m4a"), ("b", "C:\\b.m4a")]);
        // The queue keeps its place among the songs that stay.
        let p = d.join("strange-session.json");
        for (pos, now, want) in [(3, &b, 1), (2, &z, 0), (0, &z, 0)] {
            std::fs::write(&p, format!(r#"{{"added":[{{"uid":1,"track":{z}}},{{"uid":2,"track":{b}}}],"context":{{"list":{{"from":"","name":"L","tracks":[{z},{a},{z},{b}]}},"order":[0,1,2,3],"pos":{pos}}},"now":{now},"at":5.0}}"#)).unwrap();
            let s: Session = load_from(&p);
            let c = s.context.unwrap();
            assert_eq!((s.added.len(), c.list.tracks.len(), &**c.order, c.pos, s.now.is_some()), (1, 2, &[0, 1][..], want, now != &z), "{pos}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_file_in_use_is_not_taken_for_an_empty_one() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = std::env::temp_dir().join(format!("tp-store-held-{}.json", std::process::id()));
        assert!(matches!(bytes(&p), Ok(None)));
        std::fs::write(&p, b"[1]").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        assert!(bytes(&p).is_err());
        drop(held);
        assert_eq!(bytes(&p).unwrap().unwrap(), b"[1]");
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn round_trip_old_and_damaged_files() {
        let d = std::env::temp_dir().join(format!("tp-store-{}", std::process::id()));
        let p = d.join("config.json");
        let s = Settings { volume: 150, roomy: true, ..Default::default() };
        replace(&p, &serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(load_from::<Settings>(&p), s);
        std::fs::write(&p, br#"{"theme":"Mist"}"#).unwrap();
        let old: Settings = load_from(&p);
        assert_eq!((old.theme.as_str(), old.volume), ("Mist", 100));
        std::fs::write(&p, b"{half").unwrap();
        assert_eq!(load_from::<Settings>(&p), Settings::default());
        assert!(d.join("config.damaged").exists());
        let _ = std::fs::remove_dir_all(d);
    }
}
