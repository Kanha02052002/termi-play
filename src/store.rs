//! What is kept between runs, under %APPDATA%\termi-play. Each file is replaced in one step, so a crash can't leave half of one.
use crate::dsp::Equalizer;
use crate::model::Track;
use crate::queue::{Context, Entry, Repeat};
use crate::youtube::Login;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn base(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

pub fn data_dir() -> PathBuf {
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
    pub tube: Tube,
    /// Listen to the songs on this PC in the background. None until the page that needs it was opened once.
    pub listen: Option<bool>,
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

impl Default for Settings {
    fn default() -> Self {
        Settings { theme: "Festival".into(), visualizer: "Bars".into(), visualizer_turns: "never".into(), effects: "full".into(), roomy: false, folded: [false; 2], closed: [false; 3], volume: 100, cubed: true, equalizer: Equalizer::default(), surround: Default::default(), karaoke: Default::default(), youtube: None, saving: Default::default(), fade: 0, switch: 2, endless: true, skip: true, lyrics: true, folders: Vec::new(), focus: Default::default(), ambient: String::new(), hearing: Default::default(), tube: Tube::default(), room_name: String::new(), room_late: 0, listen: None }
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
    serde_json::from_slice(&b).ok()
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
    match serde_json::from_slice(&b) {
        Ok(v) => Ok(Some(v)),
        Err(_) if aside(&path) => Ok(None),
        Err(_) => Err(format!("{name} can't be read, and not be set aside. It is saved later.")),
    }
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
fn aside(path: &Path) -> bool {
    let to = (1..100).map(|n| path.with_extension(if n == 1 { "damaged".into() } else { format!("damaged{n}") })).find(|p| !p.exists());
    to.is_some_and(|to| std::fs::rename(path, to).is_ok())
}

fn parse<T: DeserializeOwned + Default>(path: &Path, b: &[u8]) -> T {
    serde_json::from_slice(b).unwrap_or_else(|_| {
        aside(path);
        DAMAGED.store(true, std::sync::atomic::Ordering::Relaxed);
        T::default()
    })
}

pub fn save<T: Serialize>(name: &str, v: &T) -> Result<(), String> {
    if HELD.lock().unwrap().iter().any(|h| h == name) {
        return Err(format!("{name} couldn't be read at the start, so it isn't changed. Start TermiPlay again."));
    }
    replace(&data_dir().join(name), &serde_json::to_vec(v).map_err(|e| e.to_string())?)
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
