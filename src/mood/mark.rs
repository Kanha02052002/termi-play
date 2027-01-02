//! Files at which TermiPlay ended. The reader of some kinds of files can break down over a damaged one, and the whole program with it, at every start anew.
//! Each thread knows which song it reads (`here`), at no cost. When it breaks down, the hook for that writes the song into a small note, by numbers only: that is proof, and the file isn't touched again.
//! What is read for its tempo or loudness is noted in a file beforehand too, for an end without that hook. The note is wiped when the reading is over. One that is left can come from a power cut or a closed window: only the third in a row counts, and only in the background. Such a file still plays, and when it plays or is read well, that is forgotten.
use super::key;
use crate::model::{Service, Track};
use crate::stream::Song;
use crate::{energy, store};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

const FILE: &str = "unreadable.json";
/// So often a note without a proof may be left before the file is left alone in the background.
const TIMES: u8 = 3;
/// Files that are remembered.
const MOST: usize = 500;

#[derive(Clone, Serialize, Deserialize)]
struct Bad {
    key: u64,
    /// Size and age of the file. Another one in its place gets a new chance.
    stamp: u64,
    times: u8,
    /// The user knows.
    told: bool,
    /// It was seen to break down.
    #[serde(default)]
    sure: bool,
}

impl Bad {
    fn out(&self) -> bool {
        self.sure || self.times >= TIMES
    }
}

/// A note of this process. It stays open and locked, which tells other windows that somebody is there.
struct Note {
    file: File,
    path: PathBuf,
    used: bool,
}

impl Note {
    fn wipe(&mut self) {
        self.used = false;
        let _ = self.file.set_len(0).and_then(|_| self.file.seek(SeekFrom::Start(0)));
    }
}

/// None of these is held while something waits for another window.
#[derive(Default)]
struct Shared {
    /// Where the files are; None does nothing, so that tests keep away from the user's.
    home: Mutex<Option<PathBuf>>,
    notes: Mutex<Vec<Note>>,
    bad: Mutex<Vec<Bad>>,
}

#[derive(Clone, Default)]
pub struct Marks(Arc<Shared>);

/// Those of this program. Tests make their own.
pub fn all() -> &'static Marks {
    static ALL: LazyLock<Marks> = LazyLock::new(Marks::default);
    &ALL
}

thread_local! {
    /// The song this thread reads, and its stamp.
    static NOW: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

/// As long as this is there, this thread reads that song. It takes no lock and writes nothing.
pub struct Here {
    before: Option<(u64, u64)>,
    /// It belongs to its thread.
    _stay: PhantomData<*const ()>,
}

pub fn here(key: u64, stamp: u64) -> Here {
    Here { before: NOW.replace(Some((key, stamp))), _stay: PhantomData }
}

impl Drop for Here {
    fn drop(&mut self) {
        let _ = NOW.try_with(|n| n.set(self.before));
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The name of a file of the user's own.
pub fn key_of(file: &Path) -> u64 {
    key(&Track { service: Service::Local, id: file.to_string_lossy().into(), title: "".into(), artist: "".into(), secs: 0, cover: None })
}

/// A new note in this folder, by a name that nobody has.
fn write_new(home: &Path, kind: &str) -> Option<(File, PathBuf)> {
    (0..20).find_map(|n| {
        let p = home.join(format!("reading-{}-{n}.{kind}", std::process::id()));
        Some((OpenOptions::new().write(true).create_new(true).open(&p).ok()?, p))
    })
}

impl Marks {
    fn home(&self) -> Option<PathBuf> {
        lock(&self.0.home).clone()
    }

    /// The right to change the files, among all windows.
    fn turn(home: &Path) -> Option<File> {
        energy::turn(&home.join("unreadable.lock"))
    }

    /// Change what is kept, together with what other windows wrote.
    fn change(&self, f: impl FnOnce(&mut Vec<Bad>)) {
        let Some(home) = self.home() else { return };
        let Some(_turn) = Marks::turn(&home) else { return };
        self.change_now(&home, f);
    }

    fn change_now(&self, home: &Path, f: impl FnOnce(&mut Vec<Bad>)) {
        let path = home.join(FILE);
        let Some(name) = path.to_str() else { return };
        let Ok(file) = store::current::<Vec<Bad>>(name) else { return };
        let mut all = file.unwrap_or_default();
        f(&mut all);
        let over = all.len().saturating_sub(MOST);
        all.drain(..over);
        let _ = store::save(name, &all);
        *lock(&self.0.bad) = all;
    }

    /// At the start: see what was left behind, and by whom. The note of a window that is still open is locked.
    pub fn open(&self, home: &Path) {
        *lock(&self.0.home) = Some(home.into());
        let turn = Marks::turn(home);
        let all = std::fs::read_dir(home).into_iter().flatten().flatten().map(|e| e.path()).filter(|_| turn.is_some());
        let left: Vec<(u64, u64, bool)> = all.filter(|p| p.extension().is_some_and(|e| e == "note") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("reading-"))).filter_map(|p| {
            let mut f = OpenOptions::new().read(true).write(true).open(&p).ok()?;
            f.try_lock().ok()?;
            let mut s = String::new();
            let read = (&mut f).take(64).read_to_string(&mut s);
            drop(f);
            let _ = std::fs::remove_file(&p);
            read.ok()?;
            let number = |r: std::ops::Range<usize>| u64::from_str_radix(s.get(r)?, 16).ok();
            Some((number(0..16)?, number(16..32)?, s.ends_with('p')))
        }).collect();
        if left.is_empty() {
            *lock(&self.0.bad) = home.join(FILE).to_str().and_then(|n| store::current(n).ok()).flatten().unwrap_or_default();
            return;
        }
        self.change_now(home, |bad| for (key, stamp, sure) in left {
            let old = bad.iter().position(|b| b.key == key).map(|n| bad.remove(n)).filter(|b| b.stamp == stamp);
            let (times, was, told) = old.map_or((0, false, false), |b| (b.times, b.sure, b.told));
            bad.push(Bad { key, stamp, times: times.saturating_add(1), told, sure: sure || was });
        });
    }

    fn has(&self, key: u64, stamp: u64, f: impl Fn(&Bad) -> bool) -> bool {
        lock(&self.0.bad).iter().any(|b| b.key == key && b.stamp == stamp && f(b))
    }

    /// This thread opens a file, be it for playing, for its tags or for its picture. None when it was seen to end TermiPlay.
    pub fn opens(&self, key: u64, stamp: u64) -> Option<Here> {
        (!self.has(key, stamp, |b| b.sure)).then(|| here(key, stamp))
    }

    pub fn plays(&self, t: &Track, file: &Path) -> Option<Here> {
        self.opens(key(t), Song::stamp_of(std::fs::metadata(file)))
    }

    /// The same for what isn't a file of this PC. It has a stamp of its own.
    pub fn hears(&self, t: &Track, stamp: u64) -> Option<Here> {
        self.opens(key(t), stamp)
    }

    #[cfg(test)]
    pub fn refuses(&self, t: &Track, file: &Path) -> bool {
        self.plays(t, file).is_none()
    }

    /// Songs whose reading was interrupted the last time. Whatever else there is comes before them.
    pub fn late(&self) -> HashSet<u64> {
        lock(&self.0.bad).iter().map(|b| b.key).collect()
    }

    /// A file is about to be read in the background. None when it isn't to be.
    pub fn begin(&self, key: u64, stamp: u64) -> Option<Hold> {
        if self.has(key, stamp, Bad::out) {
            return None;
        }
        // Not forced onto the disk: it outlives the program, and after a power cut it is better lost.
        let write = |n: &mut Note| { n.used = true; let _ = n.file.write_all(format!("{key:016x}{stamp:016x}").as_bytes()); };
        let free = |all: &mut Vec<Note>| all.iter_mut().find(|n| !n.used).map(|n| { write(n); n.path.clone() });
        let mut note = free(&mut lock(&self.0.notes));
        if let (None, Some(home)) = (&note, self.home()) {
            // Nobody may look at it between its making and its lock.
            let new = Marks::turn(&home).and_then(|_turn| write_new(&home, "note").filter(|n| n.0.try_lock().is_ok()));
            if let Some((file, path)) = new {
                let mut n = Note { file, path: path.clone(), used: false };
                let mut all = lock(&self.0.notes);
                // It can have been closed meanwhile.
                if lock(&self.0.home).is_some() {
                    write(&mut n);
                    all.push(n);
                    note = Some(path);
                } else {
                    drop(n);
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        Some(Hold { marks: self.clone(), key, note, _here: here(key, stamp) })
    }

    /// The program breaks down in this thread.
    pub fn fell(&self) {
        // Whatever other threads read isn't the cause. This one holds none of the locks: it was reading, or something else.
        for _ in 0..20 {
            if let Ok(mut all) = self.0.notes.try_lock() {
                all.iter_mut().for_each(Note::wipe);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (Some((key, stamp)), Some(home)) = (NOW.try_with(Cell::get).ok().flatten(), self.0.home.try_lock().ok().and_then(|h| h.clone())) else { return };
        // Whole at once: another window may look for it at this moment.
        let Some((mut f, p)) = write_new(&home, "new") else { return };
        let done = f.write_all(format!("{key:016x}{stamp:016x}p").as_bytes());
        drop(f);
        let free = (0..20).map(|n| home.join(format!("reading-{}-p{n}.note", std::process::id()))).find(|p| !p.exists());
        let _ = done.and_then(|_| std::fs::rename(&p, free.unwrap_or_else(|| p.with_extension("note"))));
    }

    /// The program ends, perhaps while a file is read.
    pub fn close(&self) {
        let mut all = lock(&self.0.notes);
        *lock(&self.0.home) = None;
        for n in all.drain(..) {
            drop(n.file);
            let _ = std::fs::remove_file(n.path);
        }
    }

    /// The broken songs the user wasn't told about yet. One that is only left alone in the background still plays, so nothing is said of it. What was told is written down aside, as that can take a moment.
    pub fn news(&self, songs: impl Iterator<Item = (Track, PathBuf)>) -> Vec<PathBuf> {
        let new: Vec<u64> = lock(&self.0.bad).iter().filter(|b| b.sure && !b.told).map(|b| b.key).collect();
        if new.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u64, PathBuf)> = songs.map(|(t, p)| (key(&t), p)).filter(|s| new.contains(&s.0)).collect();
        found.sort();
        found.dedup_by_key(|s| s.0);
        if !found.is_empty() {
            let keys: Vec<u64> = found.iter().map(|f| f.0).collect();
            let tell = move |bad: &mut Vec<Bad>| bad.iter_mut().filter(|b| keys.contains(&b.key)).for_each(|b| b.told = true);
            tell(&mut lock(&self.0.bad));
            let m = self.clone();
            std::thread::spawn(move || m.change(tell));
        }
        found.into_iter().map(|f| f.1).collect()
    }

    /// This song was read or played to its end.
    fn well(&self, key: u64) {
        if lock(&self.0.bad).iter().any(|b| b.key == key) {
            self.change(|bad| bad.retain(|b| b.key != key));
        }
    }

    /// A song that is about to be played. None when it isn't from a file.
    pub fn played(&self, t: &Track, stamp: u64) -> Option<Played> {
        let key = key(t);
        (stamp != 0).then(|| Played { key, stamp, late: lock(&self.0.bad).iter().any(|b| b.key == key).then(|| self.clone()) })
    }
}

/// What the thread that decodes a song is given along.
pub struct Played {
    key: u64,
    stamp: u64,
    /// There is something to forget about it.
    late: Option<Marks>,
}

impl Played {
    pub fn here(&self) -> Here {
        here(self.key, self.stamp)
    }

    /// It played to its end. Written down by another thread.
    pub fn well(&mut self) {
        if let Some(m) = self.late.take() {
            let key = self.key;
            std::thread::spawn(move || m.well(key));
        }
    }
}

/// As long as this is there, a file is being read.
pub struct Hold {
    marks: Marks,
    key: u64,
    note: Option<PathBuf>,
    _here: Here,
}

impl Hold {
    /// It was read to its end, or can't be read in a way that does no harm.
    pub fn fine(self) {
        self.marks.well(self.key);
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(p) = &self.note {
            lock(&self.marks.0.notes).iter_mut().filter(|n| n.path == *p).for_each(Note::wipe);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tp-mark-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn start(d: &Path) -> Marks {
        let m = Marks::default();
        m.open(d);
        m
    }

    /// The program is gone from one moment to the next: nothing is wiped, only its lock is.
    fn die(m: &Marks, h: Hold) {
        lock(&m.0.notes).clear();
        drop(h);
    }

    fn notes(d: &Path) -> usize {
        std::fs::read_dir(d).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|e| e == "note")).count()
    }

    #[test]
    fn a_crash_of_the_reader_condemns_the_file_at_once_and_is_told_once() {
        let d = home("crash");
        let t = Track { service: Service::Local, id: "C:\\x\\broken.m4a".into(), title: "".into(), artist: "".into(), secs: 9, cover: None };
        let songs = || [(t.clone(), PathBuf::from(&*t.id))].into_iter();
        let m = start(&d);
        drop(m.begin(5, 50).unwrap());
        let h = m.begin(key(&t), 7).unwrap();
        m.fell();
        die(&m, h);
        let m = start(&d);
        assert!(m.has(key(&t), 7, |b| b.sure) && m.begin(key(&t), 7).is_none() && m.begin(5, 50).is_some());
        // No name and no path is in any of the files.
        for e in std::fs::read_dir(&d).unwrap() {
            let b = std::fs::read(e.unwrap().path()).unwrap_or_default();
            assert!(!String::from_utf8_lossy(&b).contains("broken"));
        }
        assert!(m.news(std::iter::empty()).is_empty());
        assert_eq!(m.news(songs()), [PathBuf::from(&*t.id)]);
        assert!(m.news(songs()).is_empty());
        // It is written down aside.
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            if std::fs::read_to_string(d.join(FILE)).is_ok_and(|s| s.contains("\"told\":true")) { break }
        }
        m.close();
        let m = start(&d);
        assert!(m.begin(key(&t), 7).is_none() && m.news(songs()).is_empty() && notes(&d) == 0);
        // Replaced since: read again, and when that goes well, forgotten.
        m.begin(key(&t), 8).unwrap().fine();
        assert!(lock(&m.0.bad).is_empty() && start(&d).begin(key(&t), 7).is_some());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn an_orderly_end_leaves_nothing() {
        let d = home("end");
        for _ in 0..5 {
            let m = start(&d);
            let h = m.begin(1, 1).unwrap();
            m.close();
            assert_eq!(notes(&d), 0);
            // What is still read while the program ends leaves nothing either.
            drop(h);
            let h = m.begin(1, 1).unwrap();
            die(&m, h);
        }
        assert!(lock(&start(&d).0.bad).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_power_cut_or_a_crash_elsewhere_condemns_nothing() {
        let d = home("power");
        let cut = || { let m = start(&d); let h = m.begin(1, 1); let may = h.is_some(); h.into_iter().for_each(|h| die(&m, h)); may };
        assert!(cut() && cut());
        // Read well in between.
        start(&d).begin(1, 1).unwrap().fine();
        assert!(cut() && cut() && cut());
        assert!(!cut());
        let m = start(&d);
        let h = m.begin(2, 2).unwrap();
        let other = m.clone();
        std::thread::spawn(move || other.fell()).join().unwrap();
        die(&m, h);
        assert!(lock(&start(&d).0.bad).iter().all(|b| b.key == 1));
        let _ = std::fs::remove_dir_all(d);
    }

    fn local(p: &Path) -> Track {
        Track { service: Service::Local, id: p.to_str().unwrap().into(), title: "".into(), artist: "".into(), secs: 9, cover: None }
    }

    /// Does one thing in a program of its own. True when it came to its end.
    fn child(what: &str, home: &Path, file: &Path) -> bool {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        c.args(["mood::mark::tests::a_program_of_its_own", "--exact", "--ignored"]).env("MARK_WHAT", what).env("MARK_FILE", file).env("TERMI_PLAY_HOME", home);
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap().success()
    }

    /// Started by `child` alone: the panic of a real decoder ends it, as it ends TermiPlay.
    #[test]
    #[ignore]
    fn a_program_of_its_own() {
        let (Ok(what), Some(file)) = (std::env::var("MARK_WHAT"), std::env::var_os("MARK_FILE").map(PathBuf::from)) else { return };
        std::panic::set_hook(Box::new(|_| {
            all().fell();
            std::process::exit(9);
        }));
        all().open(&store::data_dir());
        match &*what {
            "play" => crate::engine::play_aside(&local(&file)),
            "mix" => crate::engine::next_aside(&local(&file)),
            "scan" => {
                let s = crate::local::scan(file.parent().unwrap(), &[], &Default::default(), &mut |_| ());
                std::fs::write(store::data_dir().join("scanned.txt"), s.iter().map(|s| format!("{}|{}|{}\n", s.title, s.artist, s.changed > 0)).collect::<String>()).unwrap();
            }
            "ahead" => {
                let (m, r) = (crate::mood::Moods::default(), energy::Energy::default());
                r.heed(all());
                let mut l = m.todo([(local(&file), file.clone())].into_iter());
                l.mains = || true;
                r.idle(l);
                for _ in 0..500 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    if m.1.now().0 == crate::mood::State::Done { break }
                }
            }
            _ => panic!(),
        }
        all().close();
    }

    #[test]
    fn a_broken_song_ends_the_program_once() {
        for what in ["ahead", "play", "mix"] {
            let d = home(what);
            let p = d.join("broken.m4a");
            std::fs::write(&p, crate::local::tests::broken()).unwrap();
            assert!(!child(what, &d, &p), "{what}: the decoder breaks down");
            assert!(start(&d).refuses(&local(&p), &p), "{what}: known from then on");
            assert!(child("play", &d, &p) && child("mix", &d, &p) && child("ahead", &d, &p), "{what}");
            assert!(child("scan", &d, &p));
            assert_eq!(std::fs::read_to_string(d.join("scanned.txt")).unwrap(), "broken||false\n", "{what}: listed by its name");
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// What it costs the thread of the sound: numbers in its own memory, no lock and no file.
    #[test]
    fn playing_waits_for_no_lock_and_forgets_when_it_went_well() {
        let d = home("well");
        let (t, stamp) = (local(&d.join("a.mp3")), 5);
        std::fs::write(d.join("reading-1-0.note"), format!("{:016x}{stamp:016x}", key(&t))).unwrap();
        let m = start(&d);
        let mut p = m.played(&t, stamp).unwrap();
        assert!(m.played(&t, 0).is_none() && m.played(&local(Path::new("C:\\b.mp3")), 5).unwrap().late.is_none());
        let (a, b, c) = (lock(&m.0.bad), lock(&m.0.notes), lock(&m.0.home));
        let here = p.here();
        assert_eq!(NOW.get(), Some((key(&t), stamp)));
        p.well();
        drop(here);
        assert_eq!(NOW.get(), None);
        drop((a, b, c));
        assert!((0..200).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); lock(&m.0.bad).is_empty() }));
        assert!(notes(&d) == 0 && lock(&start(&d).0.bad).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_breakdown_in_the_scan_happens_once() {
        let (d, music) = (home("scan"), home("scan-music"));
        let bad = music.join("Nobody - Bad.mp3");
        for p in [&bad, &music.join("good.mp3")] {
            std::fs::write(p, crate::local::tests::whole()).unwrap();
        }
        let scan = || {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            c.args(["mood::mark::tests::a_program_of_its_own", "--exact", "--ignored"]).env("MARK_WHAT", "scan").env("MARK_FILE", &bad).env("MARK_PANIC", "Nobody - Bad.mp3").env("TERMI_PLAY_HOME", &d);
            c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap().success()
        };
        assert!(!scan() && scan());
        let list = std::fs::read_to_string(d.join("scanned.txt")).unwrap();
        assert_eq!(list, "Bad|Nobody|false\nTagged|Somebody|true\n");
        let _ = (std::fs::remove_dir_all(d), std::fs::remove_dir_all(music));
    }

    #[test]
    fn interrupted_readings_dont_stop_a_song_from_playing() {
        let d = home("healthy");
        let p = d.join("a.mp3");
        std::fs::write(&p, crate::local::tests::whole()).unwrap();
        let (t, stamp) = (local(&p), Song::stamp_of(std::fs::metadata(&p)));
        for _ in 0..3 {
            std::fs::write(d.join("reading-1-0.note"), format!("{:016x}{stamp:016x}", key(&t))).unwrap();
            start(&d);
        }
        let m = start(&d);
        assert!(m.begin(key(&t), stamp).is_none(), "not read in the background");
        assert!(!m.refuses(&t, &p), "but it plays");
        assert!(m.news([(t.clone(), p.clone())].into_iter()).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn telling_waits_for_nothing() {
        let d = home("told");
        let t = local(&d.join("a.mp3"));
        std::fs::write(d.join("reading-1-0.note"), format!("{:016x}{:016x}p", key(&t), 5)).unwrap();
        let m = start(&d);
        let other = energy::turn(&d.join("unreadable.lock")).unwrap();
        let from = std::time::Instant::now();
        assert_eq!(m.news([(t.clone(), d.join("a.mp3"))].into_iter()).len(), 1);
        assert!(from.elapsed() < std::time::Duration::from_millis(300), "{:?}", from.elapsed());
        drop(other);
        let told = || start(&d).news([(t.clone(), d.join("a.mp3"))].into_iter()).is_empty();
        assert!((0..100).any(|_| { std::thread::sleep(std::time::Duration::from_millis(30)); told() }));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn another_window_is_left_alone() {
        let d = home("two");
        let a = start(&d);
        let h = a.begin(1, 1).unwrap();
        let b = start(&d);
        let g = b.begin(1, 1).unwrap();
        assert!(notes(&d) == 2 || cfg!(not(windows)));
        a.fell();
        die(&a, h);
        let c = start(&d);
        assert!(c.begin(1, 1).is_none() && notes(&d) == 1, "the one that reads is still there");
        drop(g);
        b.close();
        assert_eq!(notes(&d), 0);
        let _ = std::fs::remove_dir_all(d);
    }
}
