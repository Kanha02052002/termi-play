//! Two views: the songs of a playlist that no longer play, and the best copy of a song. What is found out is in `repair`.
use super::*;
use crate::repair::{Copy, Found as Broken, swap};

/// Where a song stands that another copy can take the place of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Home {
    Saved,
    Own(u64),
}

struct Best {
    song: Track,
    home: Option<Home>,
    found: Option<Result<Vec<Copy>, String>>,
}

#[derive(Default)]
pub struct Mend {
    broken: Option<Broken>,
    best: Option<Best>,
}

impl App {
    /// Lines for the page of an own playlist.
    pub(super) fn repair_rows(&self, id: u64) -> Vec<Row<'_>> {
        let mut o = vec![Row::Do(Job::Repair, "Find songs that no longer play".into(), None)];
        if let Some(b) = self.mend.broken.as_ref().filter(|b| b.id == id) {
            o.push(Row::Do(Job::ShowBroken, format!("Show the {} that no longer {}", count(b.swaps.len(), "song"), if b.swaps.len() == 1 { "plays" } else { "play" }), None));
        }
        o
    }

    pub(super) fn broken_rows(&self) -> Vec<Row<'_>> {
        let Some(b) = &self.mend.broken else { return vec![Row::Blank, Row::Note("Nothing to replace.".into())] };
        let ready = b.swaps.iter().filter(|s| s.now.is_some()).count();
        let mut o = vec![Row::Blank, Row::Note(format!("{} of {} no longer {}. Nothing is changed yet.", b.swaps.len(), count(b.checked, "YouTube song"), if b.swaps.len() == 1 { "plays" } else { "play" }))];
        if b.unsure > 0 {
            o.push(Row::Note(format!("{} couldn't be checked and {} as {}.", count(b.unsure, "song"), if b.unsure == 1 { "stays" } else { "stay" }, if b.unsure == 1 { "it is" } else { "they are" })));
        }
        if ready > 0 {
            o.extend([Row::Blank, Row::Head("THESE CAN BE REPLACED".into(), "enter plays the new one, x leaves it out".into())]);
            for s in &b.swaps {
                if let Some(now) = &s.now {
                    o.extend([Row::Note(format!("{} by {}: {}. Instead:", cut(&s.was.title, 50), cut(&s.was.artist, 30), s.why)), Row::Song(now, From::Found)]);
                }
            }
        }
        if ready < b.swaps.len() {
            o.extend([Row::Blank, Row::Head("THESE STAY AS THEY ARE".into(), String::new())]);
            o.extend(b.swaps.iter().filter(|s| s.now.is_none()).map(|s| Row::Note(format!("{} by {}: {}.", cut(&s.was.title, 50), cut(&s.was.artist, 30), s.why))));
        }
        o.push(Row::Blank);
        // Last, so that an enter meant for something else never lands on it.
        if ready > 0 {
            o.push(Row::Do(Job::SwapAll, format!("Yes, replace {}", if ready == 1 { "this song".into() } else { format!("these {ready} songs") }), None));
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
        o.push(Row::Note(if all.len() < 2 { "No other copy of this recording was found." } else if all[0].yours { "You already have the best one that was found." } else { "Best first: official audio, then the closest length, then the sound." }.into()));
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

    /// Change songs for other copies where they stand. Gives back what changed.
    fn swap_in(&mut self, h: Home, pairs: &[(Track, Track)]) -> Vec<(Track, Track)> {
        let done = match h {
            Home::Saved => swap(&mut self.library.saved, pairs),
            Home::Own(id) => self.own.all.iter_mut().find(|p| p.id == id).map_or(Vec::new(), |p| swap(&mut p.tracks, pairs)),
        };
        if !done.is_empty() {
            match h {
                Home::Saved => {
                    self.refresh(ListId::Saved);
                    self.cmds.push(Cmd::Save);
                }
                Home::Own(_) => self.own_changed(),
            }
        }
        done
    }

    pub(super) fn swap_back(&mut self, h: Home, done: Vec<(Track, Track)>) {
        let back: Vec<_> = done.into_iter().map(|(was, now)| (now, was)).collect();
        let n = self.swap_in(h, &back).len();
        self.say(if n == 0 { "Those songs are no longer there.".into() } else { format!("{} back as before.", if n == 1 { "The song is".into() } else { format!("{n} songs are") }) });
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
        self.fix(1);
        true
    }

    pub(super) fn mend_job(&mut self, j: Job) {
        match j {
            Job::Repair if self.work.is_some() => self.say("Another playlist is still being worked on."),
            Job::Repair => {
                let Some(p) = self.own_open().cloned() else { return };
                if !p.tracks.iter().any(|t| t.service == Service::YouTube) {
                    return self.say("This playlist has no songs from YouTube.");
                }
                self.mend.broken = None;
                self.work = Some("Checking songs...".into());
                self.cmds.push(Cmd::Repair(p));
            }
            Job::ShowBroken => self.overlay(Mode::Broken),
            Job::KeepAll => self.close_overlay(),
            Job::SwapAll => {
                let Some(b) = self.mend.broken.take() else { return };
                let pairs: Vec<_> = b.swaps.into_iter().filter_map(|s| Some((s.was, s.now?))).collect();
                self.close_overlay();
                let done = self.swap_in(Home::Own(b.id), &pairs);
                self.swapped(Home::Own(b.id), done);
            }
            Job::UseCopy(i) => {
                let Some((was, h, now)) = self.mend.best.as_ref().and_then(|b| Some((b.song.clone(), b.home?, b.found.as_ref()?.as_ref().ok()?.get(i)?.track.clone()))) else { return };
                self.close_overlay();
                let done = self.swap_in(h, &[(was, now)]);
                self.swapped(h, done);
            }
            _ => {}
        }
    }

    fn swapped(&mut self, h: Home, done: Vec<(Track, Track)>) {
        if done.is_empty() {
            return self.say("Nothing was changed: the song is no longer there, or this copy already is.");
        }
        self.say(format!("Replaced {}. Press u to undo.", if done.len() == 1 { cut(&done[0].0.title, 40) } else { count(done.len(), "song") }));
        self.undo.push(Step::Swap(h, done));
    }

    pub(super) fn broken_news(&mut self, b: Broken) {
        self.work = None;
        let Some(name) = self.own.get(b.id).map(|p| cut(&p.name, 30)) else { return };
        let unsure = if b.unsure > 0 { format!(" {} couldn't be checked.", count(b.unsure, "song")) } else { String::new() };
        if b.swaps.is_empty() {
            self.fix(1);
            return self.say(if b.unsure == 0 { format!("Every YouTube song in {name} still plays.") } else { format!("No song in {name} is known to be gone.{unsure}") });
        }
        let (n, id) = (format!("{} in {name} no longer {}.", count(b.swaps.len(), "song"), if b.swaps.len() == 1 { "plays" } else { "play" }), b.id);
        self.mend.broken = Some(b);
        // It opens by itself only for somebody who waits for it.
        if self.mode == Mode::Manage && self.typing == Typing::No && self.own_open().is_some_and(|p| p.id == id) {
            self.overlay(Mode::Broken);
            self.say(format!("{n}{unsure}"));
        } else {
            self.fix(1);
            self.say(format!("{n} Open it and press O to see more."));
        }
    }

    pub(super) fn best_news(&mut self, t: Track, r: Result<Vec<Copy>, String>) {
        let Some(b) = self.mend.best.as_mut().filter(|b| b.song == t) else { return };
        b.found = Some(r);
        if self.mode == Mode::Best {
            self.top();
        }
    }
}
