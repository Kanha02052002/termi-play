//! Two views: the songs of a playlist that no longer play, and the best copy of a song. What is found out is in `repair`.
use super::*;
use crate::repair::{Change, Copies, Found as Broken, restore, swap};

/// Where a song stands that another copy can take the place of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Home {
    Saved,
    Own(u64),
}

struct Best {
    song: Track,
    home: Option<Home>,
    found: Option<Result<Copies, String>>,
}

#[derive(Default)]
pub struct Mend {
    broken: Option<Broken>,
    best: Option<Best>,
    /// Number of the newest check, the one that runs, and one that was stopped and has yet to tell what it found.
    number: u64,
    runs: Option<u64>,
    stopped: Option<u64>,
    /// When rows last came or went by themselves.
    moved: Option<f64>,
}

/// Milliseconds in which an enter or a click was still meant for the rows before.
const SETTLE: f64 = 500.0;

impl App {
    /// Rows came or went: for a moment, enter and clicks do nothing, so that the second of two doesn't hit another row.
    pub(super) fn rows_moved(&mut self) {
        self.mend.moved = Some(self.t);
    }

    pub(super) fn settling(&self) -> bool {
        self.mend.moved.is_some_and(|m| self.t - m < SETTLE)
    }

    /// Lines for the page of an own playlist.
    pub(super) fn repair_rows(&self, id: u64) -> Vec<Row<'_>> {
        let mut o = vec![Row::Do(Job::Repair, "Find songs that no longer play".into(), None)];
        if let Some(b) = self.mend.broken.as_ref().filter(|b| b.id == id) {
            if b.open() > 0 {
                o.push(Row::Do(Job::GoOn, format!("Go on with the check: {} left", count(b.open(), "song")), None));
            }
            if !b.swaps.is_empty() {
                o.push(Row::Do(Job::ShowBroken, format!("Show the {} that no longer {}", count(b.swaps.len(), "song"), if b.swaps.len() == 1 { "plays" } else { "play" }), None));
            }
        }
        o
    }

    pub(super) fn broken_rows(&self) -> Vec<Row<'_>> {
        let Some(b) = &self.mend.broken else { return vec![Row::Blank, Row::Note("Nothing to replace.".into())] };
        let mut o = vec![Row::Blank];
        o.extend(b.end.map(|e| Row::Warn(e.into())));
        o.push(Row::Note(format!("{} of {} no longer {}. Nothing is changed without a yes.", b.swaps.len(), count(b.checked, "YouTube song"), if b.swaps.len() == 1 { "plays" } else { "play" })));
        if b.unsure > 0 {
            o.push(Row::Note(format!("{} couldn't be checked and {} as {}.", count(b.unsure, "song"), if b.unsure == 1 { "stays" } else { "stay" }, if b.unsure == 1 { "it is" } else { "they are" })));
        }
        let of = |s: &crate::repair::Swap| format!("{} by {}: {}.", cut(&s.was.title, 50), cut(&s.was.artist, 30), s.why);
        let sure = b.swaps.iter().filter(|s| s.sure && s.now.is_some()).count();
        for (yes, head) in [(true, "THESE CAN BE REPLACED"), (false, "LENGTH NOT KNOWN, LISTEN FIRST")] {
            let some = b.swaps.iter().enumerate().filter_map(|(i, s)| Some((i, s, s.now.as_ref().filter(|_| s.sure == yes)?)));
            for (n, (i, s, now)) in some.enumerate() {
                if n == 0 {
                    o.extend([Row::Blank, Row::Head(head.into(), "enter plays the new one, x leaves it out".into())]);
                }
                o.extend([Row::Note(format!("{} Instead:", of(s))), Row::Song(now, From::Found)]);
                if !yes {
                    o.push(Row::Do(Job::SwapOne(i), "Replace this one".into(), None));
                }
            }
        }
        for (searched, head) in [(true, "THESE STAY AS THEY ARE"), (false, "COPIES STILL TO BE LOOKED FOR")] {
            let some: Vec<_> = b.swaps.iter().filter(|s| s.now.is_none() && s.searched == searched).collect();
            if !some.is_empty() {
                o.extend([Row::Blank, Row::Head(head.into(), String::new())]);
                o.extend(some.into_iter().map(|s| Row::Note(of(s))));
            }
        }
        o.push(Row::Blank);
        // Last, so that an enter meant for something else never lands on it.
        if sure > 0 {
            o.push(Row::Do(Job::SwapAll, format!("Yes, replace {}", if sure == 1 { "this song".into() } else { format!("these {sure} songs") }), None));
        }
        o.push(Row::Do(Job::KeepAll, "Change nothing".into(), None));
        o
    }

    pub(super) fn best_rows(&self) -> Vec<Row<'_>> {
        let Some(b) = &self.mend.best else { return vec![Row::Blank, Row::Note("Select a song and press B.".into())] };
        let mut o = vec![Row::Blank, Row::Note(format!("{} by {}", cut(&b.song.title, 50), cut(&b.song.artist, 30))), Row::Blank];
        let all = match &b.found {
            None => {
                o.push(Row::Note("Looking for other copies...".into()));
                return o;
            }
            Some(Err(e)) => {
                o.extend([Row::Warn(e.clone()), Row::Do(Job::Press('B'), "Try again".into(), None)]);
                return o;
            }
            Some(Ok(v)) => v,
        };
        let (all, note) = (&all.all, &all.note);
        o.extend(note.iter().map(|n| Row::Warn(n.clone())));
        o.push(Row::Note(if all.len() < 2 && note.is_some() { "No other copy was found in the rest." } else if all.len() < 2 { "No other copy of this recording was found." } else if all[0].yours { "You already have the best one that was found." } else { "Best first: official audio, then the closest length, then the sound." }.into()));
        for (i, c) in all.iter().enumerate() {
            o.extend([Row::Blank, Row::Song(&c.track, From::Found), Row::Note(format!("{}{}", if c.yours { "Yours: " } else { "" }, c.why))]);
            if let (false, Some(name)) = (c.yours, b.home.and_then(|h| self.home_name(h))) {
                o.push(Row::Do(Job::UseCopy(i), format!("Use this one in {}", cut(&name, 40)), None));
            }
        }
        o
    }

    fn home_name(&self, h: Home) -> Option<String> {
        match h {
            Home::Saved => Some("Saved songs".into()),
            Home::Own(id) => self.own.get(id).map(|p| p.name.clone()),
        }
    }

    /// The songs of a place, to change them.
    fn songs_of(&mut self, h: Home) -> Option<&mut Vec<Track>> {
        match h {
            Home::Saved => Some(&mut self.library.saved),
            Home::Own(id) => self.own.all.iter_mut().find(|p| p.id == id).map(|p| &mut p.tracks),
        }
    }

    /// A playlist that was brought in remembers which songs gave way.
    fn note_replaced(&mut self, h: Home, done: &[Change]) {
        if let Home::Own(id) = h {
            self.own.replaced(id, &done.iter().map(|c| c.was.clone()).collect::<Vec<_>>());
        }
    }

    fn songs_changed(&mut self, h: Home) {
        match h {
            Home::Saved => {
                self.refresh(ListId::Saved);
                self.cmds.push(Cmd::Save);
            }
            Home::Own(_) => self.own_changed(),
        }
    }

    /// Change songs for other copies where they stand.
    fn swap_in(&mut self, h: Home, pairs: &[(Track, Track)]) {
        let done = self.songs_of(h).map_or(Vec::new(), |t| swap(t, pairs));
        if done.is_empty() {
            return self.say("Nothing was changed: the song is no longer there, or this copy already is.");
        }
        self.note_replaced(h, &done);
        self.songs_changed(h);
        self.say(format!("Replaced {}. Press u to undo.", if done.len() == 1 { cut(&done[0].was.title, 40) } else { count(done.len(), "song") }));
        self.undo.push(Step::Swap(h, done));
    }

    pub(super) fn swap_back(&mut self, h: Home, done: Vec<Change>) {
        let Some(songs) = self.songs_of(h) else { return self.say("The playlist these songs were in is gone.") };
        let (back, there) = restore(songs, &done);
        if back > 0 {
            self.note_replaced(h, &done);
            self.songs_changed(h);
        }
        let title = cut(&done[0].was.title, 40);
        let many = |n: usize| if n == 1 && done.len() == 1 { title.clone() } else { count(n, "song") };
        let are = |n: usize| if n == 1 { "is" } else { "are" };
        let by_hand = format!("{} {} in the list again already, so the new copy stays too.", many(there), are(there));
        self.say(match (back, there) {
            (0, 0) => "The new copy is no longer in the list, so nothing was changed.".into(),
            (0, _) => by_hand,
            (_, 0) => format!("{} {} back as before.", many(back), are(back)),
            _ => format!("{} {} back as before. {by_hand}", many(back), are(back)),
        });
    }

    /// Put the selection on a song near the one that went, or else on "Change nothing", never on a yes.
    fn select_safe(&mut self, was: usize) {
        let rows = self.rows(1);
        let song = |r: &Row| matches!(r, Row::Song(..));
        let at = rows.iter().take(was + 1).rposition(song).or_else(|| rows.iter().position(song)).or_else(|| rows.iter().position(|r| matches!(r, Row::Do(Job::KeepAll, ..))));
        self.sel[1] = at.unwrap_or(0);
        self.fix(1);
    }

    fn select_job(&mut self, j: Job) {
        if let Some(i) = self.rows(1).iter().position(|r| matches!(r, Row::Do(k, ..) if *k == j)) {
            self.sel[1] = i;
            self.fix(1);
        }
    }

    /// Look for the best copy of the chosen song.
    pub(super) fn find_best(&mut self) {
        let of = match self.mode {
            Mode::Best => self.mend.best.as_ref().filter(|b| matches!(b.found, Some(Err(_)))).map(|b| (b.song.clone(), b.home)),
            _ => self.song().map(|(t, f)| {
                let home = match (f, &self.shelves[self.open].id) {
                    (From::List(_), ListId::Saved) => Some(Home::Saved),
                    (From::List(_), ListId::Own(id)) => Some(Home::Own(*id)),
                    _ => None,
                };
                (t, home)
            }).or_else(|| self.now().map(|t| (t.clone(), None))),
        };
        let Some((song, home)) = of else {
            return if self.mode == Mode::Best { self.close_overlay() } else { self.say("Select a song first.") };
        };
        // The same song again: its answer is here, or on its way.
        match self.mend.best.as_mut().filter(|b| b.song == song && !matches!(b.found, Some(Err(_)))) {
            Some(b) => b.home = home,
            None => {
                self.mend.best = Some(Best { song: song.clone(), home, found: None });
                self.cmds.push(Cmd::Best(song));
            }
        }
        if self.mode == Mode::Best { self.top() } else { self.overlay(Mode::Best) }
    }

    /// Leave the chosen song out of the repair. False when that isn't what is on screen.
    pub(super) fn leave_out(&mut self) -> bool {
        let Some((t, _)) = self.song().filter(|_| self.focus == 1 && self.mode == Mode::Broken) else { return false };
        if let Some(s) = self.mend.broken.as_mut().and_then(|b| b.swaps.iter_mut().find(|s| s.now.as_ref() == Some(&t))) {
            s.now = None;
            let m = format!("{} stays as it is.", cut(&s.was.title, 40));
            self.say(m);
        }
        self.select_safe(self.sel[1]);
        self.rows_moved();
        true
    }

    /// The check that runs shall stop. It still tells what it found.
    pub(super) fn stop_check(&mut self) {
        let Some(n) = self.mend.runs.take() else { return };
        self.mend.stopped = Some(n);
        if self.mode == Mode::Manage {
            self.rows_moved();
        }
    }

    /// Start a check, or go on with one that ended early.
    fn start_check(&mut self, go_on: bool) {
        if self.work.is_some() {
            return self.say("Another playlist is still being worked on.");
        }
        let Some(p) = self.own_open().cloned() else { return };
        if !p.tracks.iter().any(|t| t.service == Service::YouTube) {
            return self.say("This playlist has no songs from YouTube.");
        }
        let before = self.mend.broken.clone().filter(|b| go_on && b.id == p.id);
        self.mend.number += 1;
        (self.mend.runs, self.mend.stopped) = (Some(self.mend.number), None);
        self.cmds.push(Cmd::Repair(self.mend.number, p, before));
        self.held(1, |a| {
            // What was found stays until there is more, in case the next answers don't come.
            if !go_on {
                a.mend.broken = None;
            }
            a.work = Some("Checking songs...".into());
        });
        self.rows_moved();
    }

    pub(super) fn mend_job(&mut self, j: Job) {
        match j {
            Job::Repair => self.start_check(false),
            Job::GoOn => self.start_check(true),
            Job::ShowBroken => {
                self.overlay(Mode::Broken);
                self.rows_moved();
            }
            Job::KeepAll => {
                self.close_overlay();
                self.rows_moved();
            }
            Job::SwapAll | Job::SwapOne(_) => {
                let Some(b) = self.mend.broken.as_mut() else { return };
                let (id, mut pairs, mut n) = (b.id, Vec::new(), 0);
                b.swaps.retain(|s| {
                    let yes = if let Job::SwapOne(i) = j { i == n } else { s.sure };
                    n += 1;
                    match &s.now {
                        Some(now) if yes => {
                            pairs.push((s.was.clone(), now.clone()));
                            false
                        }
                        _ => true,
                    }
                });
                let more = b.swaps.iter().any(|s| s.now.is_some());
                if !more && b.open() == 0 {
                    self.mend.broken = None;
                }
                if j == Job::SwapAll || !more {
                    self.close_overlay();
                    self.swap_in(Home::Own(id), &pairs);
                    self.select_job(Job::Repair);
                } else {
                    self.swap_in(Home::Own(id), &pairs);
                    self.select_safe(self.sel[1]);
                }
                self.rows_moved();
            }
            Job::UseCopy(i) => {
                let Some((was, h, now)) = self.mend.best.as_ref().and_then(|b| Some((b.song.clone(), b.home?, b.found.as_ref()?.as_ref().ok()?.all.get(i)?.track.clone()))) else { return };
                self.close_overlay();
                self.swap_in(h, &[(was, now)]);
                self.rows_moved();
            }
            _ => {}
        }
    }

    /// What was chosen while the check ran stays chosen: songs that were left out, and songs that are no longer in the list.
    fn keep_choices(&self, b: &mut Broken) {
        let Some(p) = self.own.get(b.id) else { return };
        b.left.retain(|t| p.tracks.contains(t));
        b.swaps.retain(|s| p.tracks.contains(&s.was));
        let out = self.mend.broken.iter().filter(|o| o.id == b.id).flat_map(|o| &o.swaps).filter(|s| s.now.is_none() && s.searched);
        for o in out {
            b.swaps.iter_mut().filter(|s| s.was == o.was).for_each(|s| *s = o.clone());
        }
    }

    pub(super) fn broken_news(&mut self, number: u64, mut b: Broken) {
        self.keep_choices(&mut b);
        let here = matches!(self.mode, Mode::Manage | Mode::Broken);
        if self.mend.stopped.take_if(|n| *n == number).is_some() {
            // Only kept, so that it can go on. Something else may be going on by now.
            let some = self.own.get(b.id).is_some() && (!b.swaps.is_empty() || b.open() > 0);
            if let (true, "Stopped.", Some(e)) = (some, self.msg.as_str(), b.end) {
                self.say(e);
            }
            self.held(1, |a| a.mend.broken = some.then_some(b));
            if here {
                self.rows_moved();
            }
            return;
        }
        if self.mend.runs.take_if(|n| *n == number).is_none() {
            return; // a newer check runs
        }
        let (id, end) = (b.id, b.end);
        let name = self.own.get(id).map(|p| cut(&p.name, 30));
        let unsure = if b.unsure > 0 { format!(" {} couldn't be checked.", count(b.unsure, "song")) } else { String::new() };
        let gone = b.swaps.len();
        self.held(1, |a| {
            a.work = None;
            a.mend.broken = (name.is_some() && (gone > 0 || b.open() > 0)).then_some(b);
        });
        // On another page nothing moved.
        if here {
            self.rows_moved();
        }
        let Some(name) = name else { return };
        let n = format!("{} in {name} no longer {}.", count(gone, "song"), if gone == 1 { "plays" } else { "play" });
        // It opens by itself only for somebody who waits for it.
        let waits = gone > 0 && self.mode == Mode::Manage && self.focus == 1 && self.typing == Typing::No && self.own_open().is_some_and(|p| p.id == id);
        if waits {
            self.overlay(Mode::Broken);
        }
        if let Some(e) = end {
            return self.warn(if gone > 0 { format!("{n} {e}") } else { e.into() });
        }
        self.say(match (gone, unsure.is_empty()) {
            (0, true) => format!("Every YouTube song that was checked in {name} still plays."),
            (0, false) => format!("No song in {name} is known to be gone.{unsure}"),
            _ if waits => format!("{n}{unsure}"),
            _ => format!("{n} Open it and press O to see more."),
        });
    }

    pub(super) fn best_news(&mut self, t: Track, r: Result<Copies, String>) {
        let Some(b) = self.mend.best.as_mut().filter(|b| b.song == t) else { return };
        b.found = Some(r);
        if self.mode == Mode::Best {
            self.top();
            self.rows_moved();
        }
    }
}
