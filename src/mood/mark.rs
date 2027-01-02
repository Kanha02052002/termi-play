//! Files at which TermiPlay ended while it read them in the background. The reader of some kinds of files can break down over a damaged one, and the whole program with it, at every start anew.
//! So the song that is being read is noted in a small file of this process, by numbers only, and the note is wiped when its reading is over. A note that is still there when its process isn't was left by a crash.
//! When the reader itself broke down, the hook for that says so in the note, and once is enough. A note without that can come from a power cut or a closed window: only the third in a row counts, and reading the file well in between clears it.
use super::key;
use crate::model::Track;
use crate::stream::Song;
use crate::{energy, store};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::thread::ThreadId;

const FILE: &str = "unreadable.json";
/// So often a note without a reason may be left before the file is taken for the cause.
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
}

#[derive(Default)]
struct Inner {
    /// Where the files are; None does nothing, so that tests keep away from the user's.
    home: Option<PathBuf>,
    note: Option<(File, PathBuf)>,
    /// The thread that reads now.
    by: Option<ThreadId>,
    bad: Vec<Bad>,
}

#[derive(Clone, Default)]
pub struct Marks(Arc<Mutex<Inner>>);

/// Those of this program. Tests make their own.
pub fn all() -> &'static Marks {
    static ALL: LazyLock<Marks> = LazyLock::new(Marks::default);
    &ALL
}

impl Inner {
    fn wipe(&mut self) {
        self.by = None;
        if let Some((f, _)) = &mut self.note {
            let _ = f.set_len(0).and_then(|_| f.seek(SeekFrom::Start(0)));
        }
    }

    /// Change what is kept, together with what other windows wrote.
    fn change(&mut self, f: impl FnOnce(&mut Vec<Bad>)) {
        let Some(home) = &self.home else { return };
        let (path, Some(_turn)) = (home.join(FILE), energy::turn(&home.join("unreadable.lock"))) else { return };
        let Some(name) = path.to_str() else { return };
        let Ok(file) = store::current::<Vec<Bad>>(name) else { return };
        self.bad = file.unwrap_or_default();
        f(&mut self.bad);
        let over = self.bad.len().saturating_sub(MOST);
        self.bad.drain(..over);
        let _ = store::save(name, &self.bad);
    }
}

impl Marks {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// At the start: see what was left behind, and by whom. The note of a window that is still open is locked.
    pub fn open(&self, home: &Path) {
        let mut i = self.lock();
        i.home = Some(home.into());
        let left = |turn: Option<File>| -> Vec<(u64, u64, bool)> {
            if turn.is_none() {
                return Vec::new();
            }
            let all = std::fs::read_dir(home).into_iter().flatten().flatten().map(|e| e.path());
            all.filter(|p| p.extension().is_some_and(|e| e == "note") && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("reading-"))).filter_map(|p| {
                let mut f = OpenOptions::new().read(true).write(true).open(&p).ok()?;
                f.try_lock().ok()?;
                let mut s = String::new();
                let read = (&mut f).take(64).read_to_string(&mut s);
                drop(f);
                let _ = std::fs::remove_file(&p);
                read.ok()?;
                let number = |r: std::ops::Range<usize>| u64::from_str_radix(s.get(r)?, 16).ok();
                Some((number(0..16)?, number(16..32)?, s.ends_with('p')))
            }).collect()
        };
        let left = left(energy::turn(&home.join("unreadable.lock")));
        if left.is_empty() {
            i.bad = home.join(FILE).to_str().and_then(|n| store::current(n).ok()).flatten().unwrap_or_default();
            return;
        }
        i.change(|bad| for (key, stamp, sure) in left {
            let times = bad.iter().position(|b| b.key == key).map(|n| bad.remove(n)).filter(|b| b.stamp == stamp).map_or(0, |b| b.times);
            bad.push(Bad { key, stamp, times: if sure { TIMES } else { times.saturating_add(1) }, told: false });
        });
    }

    fn bad(&self, key: u64, stamp: u64) -> bool {
        self.lock().bad.iter().any(|b| b.key == key && b.stamp == stamp && b.times >= TIMES)
    }

    /// Whether this file of a song ended TermiPlay before.
    pub fn refuses(&self, t: &Track, file: &Path) -> bool {
        !self.lock().bad.is_empty() && self.bad(key(t), Song::stamp_of(std::fs::metadata(file)))
    }

    /// A file is about to be read in the background. None when it isn't to be.
    pub fn begin(&self, key: u64, stamp: u64) -> Option<Hold> {
        if self.bad(key, stamp) {
            return None;
        }
        let mut i = self.lock();
        if let (Some(home), None) = (&i.home, &i.note) {
            // Nobody may look at it between its making and its lock.
            let turn = energy::turn(&home.join("unreadable.lock"));
            i.note = turn.and_then(|_turn| (0..9).find_map(|n| {
                let p = home.join(format!("reading-{}-{n}.note", std::process::id()));
                let f = OpenOptions::new().write(true).create_new(true).open(&p).ok()?;
                f.try_lock().ok().map(|_| (f, p))
            }));
        }
        i.by = Some(std::thread::current().id());
        if let Some((f, _)) = &mut i.note {
            // Not forced onto the disk: it outlives the program, and after a power cut it is better lost.
            let _ = f.write_all(format!("{key:016x}{stamp:016x}").as_bytes());
        }
        Some(Hold { marks: self.clone(), key })
    }

    /// The program breaks down in this thread. Never waits.
    pub fn fell(&self) {
        let Ok(mut i) = self.0.try_lock() else { return };
        if i.by != Some(std::thread::current().id()) {
            // Something else was the cause.
            i.wipe();
        } else if let Some((f, _)) = &mut i.note {
            let _ = f.write_all(b"p");
        }
    }

    /// The program ends, perhaps while a file is read.
    pub fn close(&self) {
        let mut i = self.lock();
        i.wipe();
        i.home = None;
        if let Some((f, p)) = i.note.take() {
            drop(f);
            let _ = std::fs::remove_file(p);
        }
    }

    /// The songs the user wasn't told about yet.
    pub fn news(&self, songs: impl Iterator<Item = (Track, PathBuf)>) -> Vec<PathBuf> {
        let new: Vec<u64> = self.lock().bad.iter().filter(|b| b.times >= TIMES && !b.told).map(|b| b.key).collect();
        if new.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u64, PathBuf)> = songs.map(|(t, p)| (key(&t), p)).filter(|s| new.contains(&s.0)).collect();
        found.sort();
        found.dedup_by_key(|s| s.0);
        if !found.is_empty() {
            self.lock().change(|bad| bad.iter_mut().filter(|b| found.iter().any(|f| f.0 == b.key)).for_each(|b| b.told = true));
        }
        found.into_iter().map(|f| f.1).collect()
    }
}

/// As long as this is there, a file is being read.
pub struct Hold {
    marks: Marks,
    key: u64,
}

impl Hold {
    /// It was read to its end, or can't be read in a way that does no harm.
    pub fn fine(self) {
        let mut i = self.marks.lock();
        if i.bad.iter().any(|b| b.key == self.key) {
            i.change(|bad| bad.retain(|b| b.key != self.key));
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.marks.lock().wipe();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Service;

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
        m.lock().note = None;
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
        assert!(m.begin(key(&t), 7).is_none() && m.begin(5, 50).is_some());
        // No name and no path is in any of the files.
        for e in std::fs::read_dir(&d).unwrap() {
            let b = std::fs::read(e.unwrap().path()).unwrap_or_default();
            assert!(!String::from_utf8_lossy(&b).contains("broken"));
        }
        assert!(m.news(std::iter::empty()).is_empty());
        assert_eq!(m.news(songs()), [PathBuf::from(&*t.id)]);
        assert!(m.news(songs()).is_empty());
        m.close();
        let m = start(&d);
        assert!(m.begin(key(&t), 7).is_none() && m.news(songs()).is_empty() && notes(&d) == 0);
        // Replaced since: read again, and when that goes well, forgotten.
        m.begin(key(&t), 8).unwrap().fine();
        assert!(m.lock().bad.is_empty() && start(&d).begin(key(&t), 7).is_some());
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
        assert!(start(&d).lock().bad.is_empty());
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
        assert!(start(&d).lock().bad.iter().all(|b| b.key == 1));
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
