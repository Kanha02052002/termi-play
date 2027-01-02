//! Smart playlists on the screen: making one, its rules, and when its songs are looked up again. What fits is worked out in `crate::smart`.
use super::*;
use crate::smart::{Added, DAY, Facts, KINDS, Lists, Order, READY, RULES, Rule, Smart, Sorted, date, local, ready, sort_out};
use std::cell::{Cell, RefCell};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Milliseconds without a change before the rules are written, and between two looks at what is new.
const REST: f64 = 800.0;
const LOOK: f64 = 1000.0;
/// The same before a file that couldn't be written is tried again.
const LATER: f64 = 10_000.0;
/// Milliseconds between two looks at what was learned by listening.
const EAR: f64 = 10_000.0;
/// With more songs than these, looking through them takes longer than a picture may, so a thread does it.
const MANY: usize = 10_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    /// What to start from.
    New,
    Rules,
    /// Which kind of rule to add.
    Add,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SmartRow {
    Any,
    Order,
    Limit,
    Rule(u8),
    /// A rule that is typed.
    Words(u8),
}

impl SmartRow {
    pub fn rule(self) -> Option<usize> {
        if let SmartRow::Rule(i) | SmartRow::Words(i) = self { Some(i as usize) } else { None }
    }
}

/// What is typed: for a new rule, or for the one at this place.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Words {
    Name,
    Artist(Option<u8>),
    Title(Option<u8>),
}

impl Words {
    pub fn hint(self) -> &'static str {
        match self {
            Words::Name => "New name of this playlist, then enter",
            Words::Artist(_) => "An artist of your songs, then enter",
            Words::Title(_) => "Words of the title, then enter",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SmartJob {
    New,
    /// Make one of the ready ones, or one without rules.
    Make(usize),
    Change,
    Name,
    Delete,
    Add,
    Kind(usize),
    Done,
}

/// What came out when a list was last worked out.
#[derive(Clone, Copy, Default)]
struct Seen {
    id: u64,
    fit: usize,
    taken: usize,
    unheard: usize,
    no_length: usize,
}

/// Everything a thread needs to look through the songs.
struct Work {
    list: Option<Smart>,
    /// The songs that are kept; those on this PC from downloads come first.
    songs: Vec<Track>,
    saved: usize,
    files: Arc<Vec<local::Song>>,
    played: Vec<Track>,
    failed: HashSet<Arc<str>>,
    plays: crate::smart::Plays,
    added: Added,
    tastes: crate::mood::Moods,
    /// Note first which songs are new.
    note: bool,
    today: u32,
}

impl Work {
    fn done(mut self) -> Option<Sorted> {
        self.songs.extend(self.files.iter().map(track_of));
        if self.note {
            self.added.note(self.songs.iter().map(crate::mood::key), self.today);
        }
        let l = self.list?;
        let here: HashSet<u64> = self.songs[..self.saved].iter().map(crate::mood::key).collect();
        // A copy, so that the screen never waits for it.
        let added = self.added.with(|a| a.clone());
        let songs = self.songs.into_iter().chain(self.played).filter(|t| !self.failed.contains(&t.id));
        Some(sort_out(&l, songs, &Facts { plays: &self.plays, added: &added, here: &|t| here.contains(&crate::mood::key(t)), mood: &|t| self.tastes.of(t), today: self.today, seed: self.today as u64 ^ l.id }))
    }
}

/// A thread that looks through the songs: for which list, if any, and what number it had.
struct Aside {
    turn: u64,
    list: Option<u64>,
    answer: Receiver<Option<Sorted>>,
}

pub struct Smarts {
    pub lists: Lists,
    /// The same as in the file.
    base: Lists,
    added: Added,
    /// Something changed that can change which songs fit.
    stale: bool,
    /// The songs of the open list have to be looked up again. Stays until that is done, whatever is in front of it.
    old: Cell<bool>,
    /// Which songs are new has to be noted.
    note: Cell<bool>,
    /// What was learned by listening when the open list was looked up, and when that was compared last.
    learned: Cell<u32>,
    ear: f64,
    /// Counts what was asked of the thread: only an answer to the last of it is good.
    turn: Cell<u64>,
    aside: RefCell<Option<Aside>>,
    looked: f64,
    /// The day on the wall.
    day: u64,
    /// When the rules were changed, until they are in the file.
    unsaved: Option<f64>,
    /// It was said that they couldn't be written.
    told: bool,
    noted: f64,
    seen: Cell<Seen>,
    /// How often songs were sorted out.
    #[cfg(test)]
    sorted: Cell<u32>,
}

impl Default for Smarts {
    fn default() -> Self {
        Smarts {
            lists: Lists::default(),
            base: Lists::default(),
            added: Added::default(),
            stale: true,
            old: Cell::default(),
            note: Cell::default(),
            learned: Cell::default(),
            ear: 0.0,
            turn: Cell::default(),
            aside: RefCell::default(),
            looked: f64::MIN,
            day: 0,
            unsaved: None,
            told: false,
            noted: f64::MIN,
            seen: Cell::default(),
            #[cfg(test)]
            sorted: Cell::default(),
        }
    }
}

impl App {
    // ---- the files ----

    pub fn smart_load(&mut self) {
        let s = &mut self.smart;
        s.lists = Lists::load();
        s.base = s.lists.clone();
        s.added.load();
    }

    /// Write what changed, once nobody has changed anything for a moment. At the end nothing may be left.
    pub fn smart_keep(&mut self, last: bool) {
        if self.smart.unsaved.is_some_and(|t| last || self.t - t > REST) {
            let s = &mut self.smart;
            s.unsaved = None;
            let was = s.lists.all.clone();
            match s.lists.save(&mut s.base) {
                Ok(over) => {
                    s.told = false;
                    if was != s.lists.all {
                        s.stale = true;
                        self.show_own();
                    }
                    if let Some(name) = over {
                        self.warn(format!("Two windows gave {} more than {RULES} rules together, so some were left out. Press O there to check them.", cut(&name, 40)));
                    }
                }
                Err(e) => {
                    s.unsaved = Some(self.t + LATER);
                    if !std::mem::replace(&mut s.told, true) {
                        self.warn(e);
                    }
                }
            }
        }
        if (last || self.t - self.smart.noted > LATER) && self.smart.added.dirty() {
            self.smart.noted = self.t;
            let a = self.smart.added.clone();
            // With many songs this is a megabyte, so it is written beside the drawing.
            if last { a.save() } else { _ = std::thread::spawn(move || a.save()) }
        }
    }

    /// This is about to be done, and can change which songs fit.
    pub fn smart_heed(&mut self, c: &Cmd) {
        self.smart.stale |= matches!(c, Cmd::Save | Cmd::SaveLists | Cmd::SaveHistory | Cmd::SaveDownloads | Cmd::Learn);
    }

    /// Once a second: when something changed, note which songs are new, and look up the songs of the list on screen again.
    pub(super) fn smart_tick(&mut self) {
        self.smart_unwait();
        self.smart_answered();
        if self.t - self.smart.looked < LOOK {
            return;
        }
        self.smart.looked = self.t;
        let day = local(self.clock) / DAY;
        self.smart.stale |= std::mem::replace(&mut self.smart.day, day) != day;
        if std::mem::take(&mut self.smart.stale) {
            self.smart.note.set(true);
            self.smart.old.set(true);
        }
        let shown = matches!(self.mode, Mode::List | Mode::Smart(_)) && self.smart_open().is_some();
        if shown && self.t - self.smart.ear >= EAR {
            self.smart.ear = self.t;
            if self.smart_open().is_some_and(|l| l.rules.iter().any(Rule::by_ear)) && self.tastes.turn() != self.smart.learned.get() {
                self.smart.old.set(true);
            }
        }
        // With a list that couldn't be read all its songs would count as new the next time.
        if crate::store::held().is_some() {
            self.smart.note.set(false);
        }
        if self.smart.note.get() && !self.smart_many() {
            self.smart.note.set(false);
            self.smart_note();
        }
        // A list that is still on its way is waited for, whatever is in front of it.
        if (shown || self.loading.is_some() || self.start_all.is_some()) && self.smart.old.get() {
            self.smart_again();
        }
        if self.smart.note.get() {
            self.smart_aside(None);
        }
    }

    /// Note which songs are new.
    fn smart_note(&self) {
        let files = self.music.iter().map(|s| crate::mood::key_of(Service::Local, &s.path.to_string_lossy()));
        self.smart.added.note(self.kept_songs().map(crate::mood::key).chain(files), self.smart_day());
    }

    /// The day on the wall.
    fn smart_day(&self) -> u32 {
        (local(self.clock) / DAY) as u32
    }

    /// More songs than can be looked through between two pictures.
    fn smart_many(&self) -> bool {
        self.downloads.len() + self.library.saved.len() + self.own.all.iter().map(|p| p.tracks.len()).sum::<usize>() + self.music.len() > MANY
    }

    /// A thread looks through the songs.
    pub(super) fn smart_busy(&self) -> bool {
        self.smart.aside.borrow().is_some()
    }

    /// The open list while its songs are being looked up: what it shows until then may be of yesterday.
    pub(super) fn smart_waits(&self) -> Option<ListId> {
        let (l, s) = (self.smart_open()?, &self.smart);
        let asked = s.aside.borrow().as_ref().is_some_and(|a| a.list.is_some() || a.turn != s.turn.get());
        (asked || (s.old.get() && self.smart_many())).then_some(ListId::Smart(l.id))
    }

    /// Nothing waits for a smart playlist that is gone or no longer open.
    fn smart_unwait(&mut self) {
        let open = self.shelves.get(self.open).map(|f| f.id.clone());
        for w in [&mut self.loading, &mut self.start_all] {
            w.take_if(|id| matches!(id, ListId::Smart(_)) && Some(&*id) != open.as_ref());
        }
    }

    /// The songs of a list on this PC. None when they come later: with many songs a thread looks up those of a smart playlist.
    pub(super) fn kept_now(&self, id: &ListId) -> Option<Vec<Track>> {
        match id {
            ListId::Smart(n) if self.smart_many() => {
                let Some(l) = self.smart.lists.get(*n) else { return Some(Vec::new()) };
                self.smart_fresh(*n);
                self.smart_aside(Some(l));
                None
            }
            _ => self.kept_list(id),
        }
    }

    /// The songs of this list are being looked up, with all that is known now.
    fn smart_fresh(&self, id: u64) {
        if self.smart_open().is_some_and(|l| l.id == id) {
            self.smart.old.set(false);
            self.smart.learned.set(self.tastes.turn());
        }
    }

    /// Look through the songs in a thread, for this list or only for what is new. There is never more than one: the next begins when it is done.
    fn smart_aside(&self, l: Option<&Smart>) {
        let s = &self.smart;
        if l.is_some() {
            s.turn.set(s.turn.get() + 1);
        }
        if self.smart_busy() {
            return;
        }
        let w = Work {
            list: l.cloned(),
            songs: self.kept_songs().cloned().collect(),
            saved: self.downloads.len(),
            files: self.music.clone(),
            played: self.history.recent(usize::MAX),
            failed: self.failed.clone(),
            plays: self.history.plays(),
            added: s.added.clone(),
            tastes: self.tastes.clone(),
            note: s.note.take() && crate::store::held().is_none(),
            today: self.smart_day(),
        };
        let (tx, answer) = channel();
        *s.aside.borrow_mut() = Some(Aside { turn: s.turn.get(), list: l.map(|l| l.id), answer });
        std::thread::spawn(move || tx.send(w.done()));
    }

    /// Take what the thread found. What was asked before the last change is thrown away, and asked again.
    fn smart_answered(&mut self) {
        let got = match self.smart.aside.borrow().as_ref().map(|a| a.answer.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(x) => x.ok().flatten(),
        };
        let Some(a) = self.smart.aside.take() else { return };
        let open = self.smart_open().map(|l| (l.id, l.name.clone()));
        if a.turn != self.smart.turn.get() {
            self.smart.old.set(true);
            self.smart.looked = f64::MIN;
            return;
        }
        let Some((id, name)) = open.filter(|o| Some(o.0) == a.list) else { return };
        let from = ListId::Smart(id).key();
        let tracks = got.map(|s| { self.smart_seen(id, &s); s.tracks }).unwrap_or_default();
        let list = self.shared(List { from, name, tracks });
        self.held(1, |a| (a.list, a.loading) = (list, None));
        if self.start_all.take_if(|s| *s == ListId::Smart(id)).is_some() {
            self.misses = 0;
            self.play_all(self.list.clone());
        }
    }

    /// Look up the songs of the open list again.
    fn smart_again(&mut self) {
        if let Some((id, name)) = self.smart_open().map(|s| (s.id, s.name.clone())) {
            // Another window or an undo may have given it another name.
            if self.list.name != name {
                self.list = self.shared(List { from: self.list.from.clone(), name, tracks: self.list.tracks.clone() });
            }
            self.refresh(ListId::Smart(id));
        }
    }

    // ---- the lists ----

    /// The smart playlist that is open.
    pub fn smart_open(&self) -> Option<&Smart> {
        match self.shelves.get(self.open)?.id {
            ListId::Smart(id) => self.smart.lists.get(id),
            _ => None,
        }
    }

    pub(super) fn smart_shelves(&self) -> Vec<Shelf> {
        self.smart.lists.all.iter().map(|s| Shelf { id: ListId::Smart(s.id), name: s.name.clone(), service: None, guest: false }).collect()
    }

    /// The songs that fit now, looked up at once.
    pub(super) fn smart_songs(&self, id: u64) -> Vec<Track> {
        let Some(l) = self.smart.lists.get(id) else { return Vec::new() };
        #[cfg(test)]
        self.smart.sorted.set(self.smart.sorted.get() + 1);
        self.smart_fresh(id);
        let here: HashSet<u64> = self.downloads.iter().map(|d| crate::mood::key(&d.0)).collect();
        let plays = self.history.plays();
        let s = self.smart.added.with(|added| sort_out(l, self.every_song(), &Facts {
            plays: &plays,
            added,
            here: &|t| here.contains(&crate::mood::key(t)),
            mood: &|t| self.tastes.of(t),
            today: self.smart_day(),
            seed: self.smart_day() as u64 ^ id,
        }));
        self.smart_seen(id, &s);
        s.tracks
    }

    fn smart_seen(&self, id: u64, s: &Sorted) {
        self.smart.seen.set(Seen { id, fit: s.fit, taken: s.tracks.len(), unheard: s.unheard, no_length: s.no_length });
    }

    fn smart_name(&self, name: &str, except: u64) -> String {
        let used = |n: &str| self.own.all.iter().map(|p| &p.name).chain(self.smart.lists.all.iter().filter(|s| s.id != except).map(|s| &s.name)).any(|x| x.to_lowercase() == n.to_lowercase());
        crate::playlist::numbered(name, used)
    }

    /// The name of a copy. That of a smart playlist says from when its songs are.
    pub(super) fn copy_name(&self, name: &str) -> String {
        if self.smart_open().is_some() { format!("{}, {}", cut(name, 40), date(self.smart_day())) } else { name.into() }
    }

    /// Change the open list. Its songs follow at once, and the file a moment later.
    fn smart_edit(&mut self, f: impl FnOnce(&mut Smart)) -> Option<(usize, Smart)> {
        let id = self.smart_open()?.id;
        let at = self.smart.lists.all.iter().position(|s| s.id == id)?;
        let was = self.smart.lists.all[at].clone();
        f(&mut self.smart.lists.all[at]);
        if self.smart.lists.all[at] != was {
            self.smart.unsaved = Some(self.t);
            self.smart_again();
        }
        Some((at, was))
    }

    /// Undo: the list that was deleted. When another one has its name now, it gets a number.
    pub(super) fn smart_back(&mut self, at: usize, mut s: Smart) {
        s.name = self.smart_name(&s.name, s.id);
        self.smart.lists.put(at, s);
        self.smart.unsaved = Some(self.t);
        self.show_own();
        self.smart_again();
        self.say("The smart playlist is back.");
    }

    /// Undo: this rule is in its list again. Whatever else was changed since stays.
    pub(super) fn rule_back(&mut self, id: u64, at: usize, r: Rule) {
        let Some(l) = self.smart.lists.all.iter_mut().find(|l| l.id == id) else { return self.say("The smart playlist this rule was in is gone.") };
        if l.rules.len() >= RULES {
            return self.say("There can be no more rules than these.");
        }
        l.rules.insert(at.min(l.rules.len()), r);
        self.smart.unsaved = Some(self.t);
        self.smart_again();
        self.say("The rule is back.");
    }

    // ---- rows ----

    pub(super) fn smart_rows(&self, v: View) -> Vec<Row<'_>> {
        let (head, note) = (|t: &str| Row::Head(t.into(), String::new()), |t: &str| Row::Note(t.into()));
        let go = |j: SmartJob, t: String| Row::Do(Job::Smart(j), t, None);
        match v {
            View::New => {
                let mut o = vec![note("A smart playlist fills itself: you give the rules, and it always holds the songs that fit."), Row::Blank, head("READY TO USE")];
                o.extend(READY.iter().enumerate().map(|(i, (name, about))| go(SmartJob::Make(i), format!("{name}: {about}"))));
                o.extend([Row::Blank, head("OR"), go(SmartJob::Make(READY.len()), "Choose the rules yourself".into()), Row::Blank]);
                o.push(note("The songs come from Saved songs, your playlists on this PC, Downloads, your own music and what you played. Rules can be changed at any time."));
                if !self.smart.lists.others.is_empty() {
                    o.push(Row::Note(format!("{} made by a newer TermiPlay can't be shown here. Nothing of it is lost.", count(self.smart.lists.others.len(), "smart playlist"))));
                }
                o
            }
            View::Add => {
                let mut o = vec![head("ADD A RULE")];
                o.extend(KINDS.iter().enumerate().map(|(i, k)| go(SmartJob::Kind(i), k.1.into())));
                o
            }
            View::Rules => {
                let Some(l) = self.smart_open() else { return vec![Row::Blank, note("This playlist is gone.")] };
                let s = self.smart.seen.get();
                let fit = if s.id != l.id { String::new() } else if s.taken < s.fit { format!("takes {} of {} that fit", s.taken, count(s.fit, "song")) } else { format!("{} now", count(s.fit, "song")) };
                let room = self.width_of(1).saturating_sub(width(&fit) + 6);
                let mut o = vec![Row::Head(cut(&l.name, room).to_uppercase(), fit), go(SmartJob::Name, "Rename it".into()), Row::Blank];
                o.extend([Row::Head("RULES".into(), format!("{} of {RULES}", l.rules.len())), Row::Set(SetRow::Smart(SmartRow::Any))]);
                o.extend(l.rules.iter().zip(0..).map(|(r, i)| Row::Set(SetRow::Smart(if r.typed() { SmartRow::Words(i) } else { SmartRow::Rule(i) }))));
                o.push(if l.rules.len() < RULES { go(SmartJob::Add, "Add a rule".into()) } else { note("There can be no more rules than these.") });
                o.extend([Row::Blank, head("SONGS"), Row::Set(SetRow::Smart(SmartRow::Order)), Row::Set(SetRow::Smart(SmartRow::Limit)), Row::Blank, go(SmartJob::Done, "Show its songs".into()), Row::Blank]);
                o.extend(self.smart_notes(l));
                o
            }
        }
    }

    /// What isn't known, and since when it is.
    fn smart_notes(&self, l: &Smart) -> Vec<Row<'_>> {
        let (s, mut o) = (self.smart.seen.get(), Vec::new());
        let mut note = |t: String| o.push(Row::Note(t));
        if l.rules.is_empty() {
            note("Without a rule every song of yours fits.".into());
        }
        if l.rules.iter().any(|r| matches!(r, Rule::Added(_))) || l.order == Order::Newest {
            if let Some(d) = self.smart.added.with(|a| a.since) {
                note(format!("When a song was added is known since {}. Songs from before count as older.", date(d)));
            }
        }
        if let Some(d) = self.history.since().filter(|_| matches!(l.order, Order::Most | Order::Longest) || l.rules.iter().any(|r| matches!(r, Rule::AtLeast(_) | Rule::AtMost(_) | Rule::Rest(_)))) {
            note(format!("TermiPlay used to remember only the last 2000 songs you played. For all others, plays count since {}.", date(d)));
        }
        if s.id == l.id && s.unheard > 0 {
            note(format!("{} left out, because TermiPlay hasn't listened to {} yet. It learns from every song you play.", if s.unheard == 1 { "1 song is".into() } else { format!("{} songs are", s.unheard) }, if s.unheard == 1 { "it" } else { "them" }));
        }
        if l.rules.iter().any(Rule::by_ear) {
            self.listening().into_iter().for_each(&mut note);
        }
        if s.id == l.id && s.no_length > 0 {
            note(format!("{} left out, because the length isn't known.", if s.no_length == 1 { "1 song is".into() } else { format!("{} songs are", s.no_length) }));
        }
        o
    }

    /// The open list when no song fits.
    pub(super) fn smart_empty(&self) -> Vec<Row<'_>> {
        let mut o = vec![Row::Blank, Row::Note("No song fits these rules now. As soon as one does, it is here.".into())];
        o.extend(self.smart_open().into_iter().flat_map(|l| self.smart_notes(l)));
        o.extend([Row::Blank, Row::Do(Job::Smart(SmartJob::Change), "Change the rules".into(), None)]);
        o
    }

    /// What can be done with the open list; nothing when it is no smart one.
    pub(super) fn smart_manage(&self) -> Vec<Row<'_>> {
        if self.smart_open().is_none() {
            return Vec::new();
        }
        let go = |j: SmartJob, t: &str| Row::Do(Job::Smart(j), t.into(), None);
        vec![Row::Blank, Row::Head("SMART PLAYLIST".into(), String::new()), go(SmartJob::Change, "Change its rules"), go(SmartJob::Name, "Rename it"), go(SmartJob::Delete, "Delete it")]
    }

    /// Name, value and explanation of a row.
    pub(super) fn smart_setting(&self, r: SmartRow) -> (&'static str, String, &'static str) {
        let none = ("", String::new(), "");
        let Some(l) = self.smart_open() else { return none };
        match r {
            SmartRow::Any => ("A song fits", if l.any { "any rule" } else { "all rules" }.into(), if l.any { "one of the rules is enough" } else { "when it keeps every rule" }),
            SmartRow::Order => ("Order", l.order.told().0.into(), l.order.told().1),
            SmartRow::Limit => ("At most", l.limit.told(), "the first ones in this order"),
            SmartRow::Rule(i) | SmartRow::Words(i) => l.rules.get(i as usize).map_or(none, Rule::told),
        }
    }

    pub fn smart_hints(&self, r: Option<&Row>) -> Vec<(&'static str, &'static str, Option<Key>, bool)> {
        let esc = ("esc", "close", Some(Key::Esc), true);
        let change = ("left/right", "change", None, true);
        let out = ("x", "take this rule out", Some(Key::Char('x')), true);
        match r {
            Some(Row::Set(SetRow::Smart(SmartRow::Words(_)))) => vec![("enter", "type it anew", Some(Key::Enter), true), out, esc],
            Some(Row::Set(SetRow::Smart(SmartRow::Rule(_)))) => vec![change, out, esc],
            Some(Row::Set(_)) => vec![change, ("up/down", "move", None, true), esc],
            _ => vec![("enter", "choose", Some(Key::Enter), true), ("up/down", "move", None, true), esc],
        }
    }

    // ---- what keys and clicks do ----

    pub(super) fn smart_change(&mut self, r: SmartRow, d: i32) {
        if let SmartRow::Words(i) = r {
            let (w, was) = match self.smart_open().and_then(|l| l.rules.get(i as usize)) {
                Some(Rule::Artist(a)) => (Words::Artist(Some(i)), a.clone()),
                Some(Rule::Title(t)) => (Words::Title(Some(i)), t.clone()),
                _ => return,
            };
            self.ask(Ask::Smart(w));
            self.path = was;
            return;
        }
        self.smart_edit(|l| match r {
            SmartRow::Any => l.any = !l.any,
            SmartRow::Order => l.order.change(d),
            SmartRow::Limit => l.limit.change(d),
            SmartRow::Rule(i) | SmartRow::Words(i) => if let Some(r) = l.rules.get_mut(i as usize) { r.change(d) },
        });
    }

    pub(super) fn smart_job(&mut self, j: SmartJob) {
        match j {
            SmartJob::New => self.overlay(Mode::Smart(View::New)),
            SmartJob::Make(i) => {
                let s = ready(i);
                let (id, name) = (self.own.new_id(), self.smart_name(&s.name, 0));
                self.smart.lists.all.push(Smart { id, name: name.clone(), ..s });
                self.smart.unsaved = Some(self.t);
                self.show_own();
                if let Some(n) = self.shelves.iter().position(|f| f.id == ListId::Smart(id)) {
                    self.open_list(n);
                    self.go(1);
                }
                if i < READY.len() {
                    self.say(format!("{name} is ready. Press O to change its rules."));
                } else {
                    self.overlay(Mode::Smart(View::Rules));
                    self.smart_select(|r| matches!(r, Row::Do(Job::Smart(SmartJob::Add), ..)));
                }
            }
            SmartJob::Change => {
                self.close_all();
                self.overlay(Mode::Smart(View::Rules));
                self.smart_again();
                self.smart_select(|r| matches!(r, Row::Set(SetRow::Smart(SmartRow::Rule(0) | SmartRow::Words(0)))));
            }
            SmartJob::Name => {
                let name = self.smart_open().map(|l| l.name.clone()).unwrap_or_default();
                self.ask(Ask::Smart(Words::Name));
                self.path = name;
            }
            SmartJob::Delete => {
                let Some(at) = self.smart_open().map(|l| l.id).and_then(|id| self.smart.lists.all.iter().position(|s| s.id == id)) else { return };
                self.close_all();
                let s = self.smart.lists.all.remove(at);
                self.smart.unsaved = Some(self.t);
                self.show_own();
                self.say(format!("Deleted {}. Press u to undo.", cut(&s.name, 40)));
                self.undo.push(Step::Smart(at, s));
            }
            SmartJob::Add => self.overlay(Mode::Smart(View::Add)),
            SmartJob::Kind(i) => match KINDS.get(i).map(|k| k.0.clone()) {
                Some(Rule::Artist(_)) => self.ask(Ask::Smart(Words::Artist(None))),
                Some(Rule::Title(_)) => self.ask(Ask::Smart(Words::Title(None))),
                Some(r) => self.smart_add(r),
                None => {}
            },
            SmartJob::Done => self.close_all(),
        }
    }

    /// Put the cursor on this row.
    fn smart_select(&mut self, f: impl Fn(&Row) -> bool) {
        if let Some(i) = self.rows(1).iter().position(f) {
            self.sel[1] = i;
            self.fix(1);
        }
    }

    /// A rule was chosen: back to the rules, with the cursor on it.
    fn smart_add(&mut self, r: Rule) {
        let by_ear = r.by_ear();
        if self.mode == Mode::Smart(View::Add) {
            self.close_overlay();
        }
        let mut at = None;
        self.smart_edit(|l| if l.rules.len() < RULES {
            at = Some(l.rules.len());
            l.rules.push(r);
        });
        if by_ear {
            // The same as on the page where songs are described: now it is worth listening to them.
            self.opened();
        }
        self.smart_select(|r| matches!(r, Row::Set(SetRow::Smart(s)) if s.rule().is_some() && s.rule() == at));
    }

    pub(super) fn smart_answer(&mut self, w: Words, text: String) {
        let text = crate::playlist::tidy_name(&text);
        if text.is_empty() {
            return;
        }
        let (r, at) = match w {
            Words::Name => {
                let Some(id) = self.smart_open().map(|l| l.id) else { return };
                let name = self.smart_name(&text, id);
                self.smart_edit(|l| l.name = name);
                return self.show_own();
            }
            Words::Artist(at) => (Rule::Artist(text), at),
            Words::Title(at) => (Rule::Title(text), at),
        };
        match at {
            None => self.smart_add(r),
            Some(i) => _ = self.smart_edit(|l| if let Some(old) = l.rules.get_mut(i as usize) { *old = r }),
        }
    }

    /// Take the selected rule out. False when none is selected.
    pub(super) fn smart_cut(&mut self) -> bool {
        let at = match self.rows(1).get(self.sel[1]) {
            Some(Row::Set(SetRow::Smart(r))) if self.focus == 1 => r.rule(),
            _ => None,
        };
        let Some(i) = at else { return false };
        if let Some((_, was)) = self.smart_edit(|l| if i < l.rules.len() { l.rules.remove(i); }) {
            self.undo.push(Step::Rule(was.id, i, was.rules[i].clone()));
            self.say("The rule is out. Press u to undo.");
        }
        self.fix(1);
        true
    }

    /// The key for taking something out, where smart playlists have a say in it.
    pub(super) fn smart_drop(&mut self) -> bool {
        if self.smart_cut() {
            return true;
        }
        let song = self.focus == 1 && self.mode == Mode::List && self.smart_open().is_some();
        if song {
            self.say("This playlist fills itself, so no song can be taken out. Press O to change its rules.");
        }
        song
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smart::Limit;
    use crate::ui::draw::draw;

    const NOW: u64 = 20_000 * DAY + 50_000;

    fn song(i: usize) -> Track {
        Track { service: [Service::Spotify, Service::YouTube][i % 2], id: format!("s{i}").into(), title: format!("Song {i}").into(), artist: if i < 10 { "Nirvana" } else { "Somebody" }.into(), secs: 200, cover: None }
    }

    fn app(n: usize) -> App {
        let mut a = App::new(Settings::default(), Library { saved: (0..n).map(song).collect(), playlists: Vec::new(), ..Library::default() }, 7);
        a.clock = NOW;
        a.resize(160, 46);
        pass(&mut a, 1.0);
        a
    }

    /// The same as the main loop does.
    fn pass(a: &mut App, ms: f64) {
        for c in std::mem::take(&mut a.cmds) {
            a.smart_heed(&c);
            if let Cmd::Start(t, _) = c {
                a.hear(Event::Started(t));
            }
        }
        a.advance(ms, &[0.0; BANDS]);
    }

    fn seen(a: &App) -> String {
        let s = draw(a, false);
        (0..s.h).map(|y| s.row(y) + "\n").collect()
    }

    fn at(a: &App, f: impl Fn(&Row) -> bool) -> usize {
        a.rows(1).iter().position(f).unwrap()
    }

    fn choose(a: &mut App, j: SmartJob) {
        a.sel[1] = at(a, |r| matches!(r, Row::Do(Job::Smart(x), ..) if *x == j));
        a.key(Key::Enter);
    }

    fn typed(a: &mut App, s: &str) {
        s.chars().for_each(|c| a.key(Key::Char(c)));
        a.key(Key::Enter);
    }

    /// From the page of playlists to the rules of a new one.
    fn fresh(n: usize) -> App {
        let mut a = app(n);
        a.show_page(Page::Playlists);
        choose(&mut a, SmartJob::New);
        assert!(seen(&a).contains("Long not heard: not in the last 60 days"), "{}", seen(&a));
        choose(&mut a, SmartJob::Make(3));
        assert_eq!(a.mode, Mode::Smart(View::Rules));
        a
    }

    fn rule(a: &mut App, f: impl Fn(&Rule) -> bool) {
        choose(a, SmartJob::Add);
        choose(a, SmartJob::Kind(KINDS.iter().position(|k| f(&k.0)).unwrap()));
    }

    #[test]
    fn a_list_is_built_by_rules_and_plays() {
        let mut a = fresh(30);
        assert!(seen(&a).contains("30 songs now") && seen(&a).contains("Without a rule"), "{}", seen(&a));
        rule(&mut a, |r| matches!(r, Rule::Artist(_)));
        typed(&mut a, "nirvana");
        assert!(a.mode == Mode::Smart(View::Rules) && seen(&a).contains("10 songs now"), "{}", seen(&a));
        rule(&mut a, |r| matches!(r, Rule::From(_)));
        assert!(seen(&a).contains("5 songs now") && seen(&a).contains("2 of 6"));
        // The cursor is on the new rule, so the arrows change it at once.
        a.key(Key::Right);
        a.key(Key::Right);
        assert!(seen(&a).contains("0 songs now") && seen(&a).contains("Apple Music"), "{}", seen(&a));
        a.key(Key::Left);
        a.sel[1] = at(&a, |r| matches!(r, Row::Set(SetRow::Smart(SmartRow::Any))));
        a.key(Key::Right);
        assert!(seen(&a).contains("any rule") && seen(&a).contains("20 songs now"), "{}", seen(&a));
        // A typed rule is typed again.
        a.sel[1] = at(&a, |r| matches!(r, Row::Set(SetRow::Smart(SmartRow::Words(0)))));
        a.key(Key::Enter);
        assert_eq!(a.path, "nirvana");
        a.key(Key::Ctrl('u'));
        typed(&mut a, "somebody");
        assert!(seen(&a).contains("25 songs now"), "{}", seen(&a));
        // Out with it, and back.
        a.key(Key::Char('x'));
        assert!(a.smart_open().unwrap().rules.len() == 1 && seen(&a).contains("15 songs now"));
        a.key(Key::Char('u'));
        assert!(a.smart_open().unwrap().rules.len() == 2 && seen(&a).contains("25 songs now"));
        choose(&mut a, SmartJob::Name);
        a.key(Key::Ctrl('u'));
        typed(&mut a, "Mine");
        choose(&mut a, SmartJob::Done);
        assert!(a.mode == Mode::List && a.list.name == "Mine" && a.list.tracks.len() == 25);
        // It plays like any other list, also from the left.
        a.key(Key::Char('P'));
        pass(&mut a, 20.0);
        assert!(a.now() == a.list.tracks.first() && a.queue.upcoming().count() == 24);
        assert_eq!(a.queue.context.as_ref().unwrap().list.from, a.shelves[a.open].id.key());
        // No song can be taken out, and that is said.
        a.key(Key::Char('x'));
        assert!(a.list.tracks.len() == 25 && a.msg.contains("fills itself"));
    }

    #[test]
    fn no_more_than_six_rules() {
        let mut a = fresh(3);
        (0..RULES).for_each(|_| rule(&mut a, |r| matches!(r, Rule::AtMost(_))));
        assert!(!a.rows(1).iter().any(|r| matches!(r, Row::Do(Job::Smart(SmartJob::Add), ..))));
        a.smart_add(Rule::Here(true));
        assert_eq!(a.smart_open().unwrap().rules.len(), RULES);
    }

    #[test]
    fn plays_and_new_songs_change_the_ready_ones() {
        let mut a = app(20);
        for i in 0..3 {
            a.smart_job(SmartJob::Make(i));
        }
        let names: Vec<_> = a.smart.lists.all.iter().map(|s| s.name.clone()).collect();
        assert_eq!(names, ["Most played", "Long not heard", "Added lately"]);
        let id = |a: &App, i: usize| a.smart.lists.all[i].id;
        let songs = |a: &App, i: usize| a.smart_songs(id(a, i)).iter().map(|t| t.id.to_string()).collect::<Vec<_>>();
        assert!((0..3).all(|i| songs(&a, i).is_empty()));
        assert!(a.mode == Mode::List && seen(&a).contains("No song fits these rules now") && seen(&a).contains("known since 4 October 2024"), "{}", seen(&a));
        a.history.heard(&song(3), NOW - 70 * DAY);
        a.history.heard(&song(4), NOW - DAY);
        a.history.heard(&song(4), NOW);
        assert_eq!((songs(&a, 0), songs(&a, 1)), (vec!["s4".to_string(), "s3".into()], vec!["s3".to_string()]));
        // A song that is kept from now on is new, and the open list shows it by itself.
        a.keep(&song(77));
        pass(&mut a, 1500.0);
        assert_eq!(a.list.tracks, [song(77)]);
        a.clock += 29 * DAY;
        pass(&mut a, 1500.0);
        assert_eq!(a.list.tracks.len(), 1);
        a.clock += DAY;
        pass(&mut a, 1500.0);
        assert!(a.list.tracks.is_empty());
        // The same name again gets a number.
        a.smart_job(SmartJob::Make(0));
        assert_eq!(a.smart.lists.all[3].name, "Most played 2");
    }

    #[test]
    fn songs_are_sorted_out_only_when_something_changed() {
        let mut a = app(50);
        a.smart_job(SmartJob::Make(0));
        pass(&mut a, 1500.0);
        let n = a.smart.sorted.get();
        for _ in 0..300 {
            pass(&mut a, 33.0);
            draw(&a, true);
        }
        assert_eq!(a.smart.sorted.get(), n);
        a.cmds.push(Cmd::SaveHistory);
        (0..90).for_each(|_| pass(&mut a, 33.0));
        assert_eq!(a.smart.sorted.get(), n + 1);
        // Not on screen, it costs nothing.
        a.show_page(Page::Home);
        a.cmds.push(Cmd::SaveHistory);
        (0..90).for_each(|_| pass(&mut a, 33.0));
        assert_eq!(a.smart.sorted.get(), n + 1);
    }

    #[test]
    fn a_list_is_frozen_exported_and_deleted() {
        let mut a = app(12);
        a.smart_job(SmartJob::Make(3));
        a.smart_edit(|l| l.limit = Limit::Songs(10));
        a.close_all();
        a.key(Key::Char('O'));
        assert!(seen(&a).contains("Change its rules") && seen(&a).contains("Freeze it"), "{}", seen(&a));
        a.sel[1] = at(&a, |r| matches!(r, Row::Do(Job::Export(Format::Json), ..)));
        a.key(Key::Enter);
        assert!(matches!(a.cmds.last(), Some(Cmd::Export(p, _)) if p.tracks.len() == 10 && p.name == "Smart playlist"));
        a.sel[1] = at(&a, |r| matches!(r, Row::Do(Job::CopyList, ..)));
        a.key(Key::Enter);
        assert!(a.own.all.len() == 1 && a.own.all[0].tracks.len() == 10 && a.own.all[0].name == "Smart playlist, 4 October 2024", "{}", a.own.all[0].name);
        // The ordinary one is open now, and stays as it is.
        assert!(a.smart_open().is_none() && a.own_open().is_some());
        let n = a.shelves.iter().position(|f| matches!(f.id, ListId::Smart(_))).unwrap();
        a.open_list(n);
        a.key(Key::Char('O'));
        choose(&mut a, SmartJob::Delete);
        assert!(a.smart.lists.all.is_empty() && !a.shelves.iter().any(|f| matches!(f.id, ListId::Smart(_))));
        a.key(Key::Char('u'));
        assert_eq!(a.smart.lists.all.len(), 1);
        assert!(a.shelves.iter().any(|f| matches!(f.id, ListId::Smart(_))) && a.own.all.len() == 1);
    }

    #[test]
    fn songs_nobody_heard_are_counted_and_listening_begins() {
        let mut a = fresh(8);
        assert_eq!(a.set.listen, None);
        rule(&mut a, |r| matches!(r, Rule::Mood(_)));
        let s = seen(&a);
        assert!(s.contains("0 songs now") && s.contains("8 songs are left out") && s.contains("soft, little going on"), "{s}");
        assert_eq!(a.set.listen, Some(true));
    }

    #[test]
    fn every_size_shows_the_rules_and_the_mouse_takes_one_out() {
        for (w, h) in [(64, 18), (84, 24), (120, 30), (209, 52)] {
            for pics in [false, true] {
                let mut a = fresh(5);
                a.resize(w, h);
                rule(&mut a, |r| matches!(r, Rule::Rest(_)));
                let s = draw(&a, pics);
                assert!((0..h).any(|y| s.row(y).contains("Not played for") && s.row(y).contains("30 days")), "{w}x{h}");
                let (row, has) = (a.sel[1], |act: Act| s.hits.iter().any(|h| h.act == act));
                assert!(has(Act::Step(row, 1)) && has(Act::Button(1, row)), "{w}x{h}");
                a.click(Act::Step(row, 1), 0.0);
                assert_eq!(a.smart_open().unwrap().rules, [Rule::Rest(60)], "{w}x{h}");
                a.click(Act::Button(1, row), 0.0);
                assert!(a.smart_open().unwrap().rules.is_empty(), "{w}x{h}");
            }
        }
    }

    #[test]
    fn a_list_behind_something_else_is_fresh_when_it_is_seen_again() {
        let mut a = app(5);
        a.smart_job(SmartJob::Make(3));
        a.close_all();
        pass(&mut a, 1500.0);
        assert_eq!(a.list.tracks.len(), 5);
        for (key, back) in [('?', Key::Esc), ('/', Key::Esc)] {
            let n = a.list.tracks.len();
            a.key(Key::Char(key));
            a.library.saved.push(song(50 + n));
            a.cmds.push(Cmd::Save);
            (0..3).for_each(|_| pass(&mut a, 1500.0));
            a.key(back);
            assert_eq!(a.mode, Mode::List);
            pass(&mut a, 1500.0);
            assert_eq!(a.list.tracks.len(), n + 1, "{key}");
        }
    }

    /// TermiPlay has listened to this song.
    fn learn(a: &App, t: &Track) {
        let sound: Vec<f32> = (0..crate::audio::RATE as usize * 6).map(|i| (i as f32 * 0.02).sin() * 0.01).collect();
        a.tastes.begin(1, t, 0.0, 0);
        a.tastes.add(1, &sound);
        a.tastes.end(1);
        assert!(a.tastes.of(t).is_some());
    }

    #[test]
    fn what_was_just_learned_shows_by_itself() {
        let mut a = fresh(4);
        rule(&mut a, |r| matches!(r, Rule::Mood(_)));
        pass(&mut a, 1500.0);
        assert!(seen(&a).contains("0 songs now") && seen(&a).contains("4 songs are left out"));
        learn(&a, &song(2));
        (0..12).for_each(|_| pass(&mut a, 1000.0));
        assert!(seen(&a).contains("1 song now") && seen(&a).contains("3 songs are left out"), "{}", seen(&a));
        // The list itself too, and nothing is worked out while nothing is learned.
        a.smart_job(SmartJob::Done);
        learn(&a, &song(3));
        (0..12).for_each(|_| pass(&mut a, 1000.0));
        assert_eq!(a.list.tracks.len(), 2);
        let n = a.smart.sorted.get();
        (0..30).for_each(|_| pass(&mut a, 1000.0));
        assert_eq!(a.smart.sorted.get(), n);
    }

    #[test]
    fn many_songs_are_sorted_out_beside_the_screen() {
        let mut a = app(5);
        a.library.saved = (0..12_000).map(song).collect();
        (a.smart.added, a.smart.stale) = (Added::default(), true);
        a.smart_job(SmartJob::Make(3));
        pass(&mut a, 1500.0);
        assert_eq!(a.smart.sorted.get(), 0);
        a.smart_edit(|l| l.limit = Limit::Songs(1000));
        arrive(&mut a);
        assert!(a.list.tracks.len() == 1000 && a.loading.is_none() && seen(&a).contains("takes 1000 of 12000 songs that fit"), "{}", seen(&a));
        // Two changes at once: what is found for the first is thrown away, and never seen.
        a.smart_edit(|l| l.rules.push(Rule::From(Service::YouTube)));
        a.smart_edit(|l| l.rules = vec![Rule::Artist("nirvana".into())]);
        for _ in 0..500 {
            pass(&mut a, 20.0);
            assert!(matches!(a.list.tracks.len(), 1000 | 10), "{}", a.list.tracks.len());
            if !a.smart_busy() && a.list.tracks.len() == 10 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(a.list.tracks.len() == 10 && seen(&a).contains("10 songs now"), "{}", seen(&a));
        // What comes later is noted and found, and playing from the left waits for the songs.
        a.smart_edit(|l| l.rules = vec![Rule::Added(1)]);
        arrive(&mut a);
        assert!(a.list.tracks.is_empty());
        a.keep(&song(20_000));
        pass(&mut a, 1500.0);
        arrive(&mut a);
        assert_eq!(a.list.tracks, [song(20_000)]);
        let n = a.open;
        a.close_all();
        a.open_list(0);
        a.play_shelf(n);
        assert!(a.loading.is_some() && a.now().is_none());
        arrive(&mut a);
        pass(&mut a, 20.0);
        assert!(a.now() == Some(&song(20_000)) && a.smart.sorted.get() == 0);
    }

    /// What the screen still does itself: hand the songs over, and take the answer.
    #[test]
    fn fifty_thousand_songs_leave_time_to_draw() {
        let mut a = app(5);
        a.library.saved = (0..10_000).map(song).collect();
        a.music = Arc::new((0..40_000).map(|i| local::Song { path: format!("D:\\Music\\Artist\\Album\\{i:05} Song.mp3").into(), title: format!("File {i}"), artist: "Me".into(), album: String::new(), number: 0, secs: 200, size: 1, changed: 1 }).collect());
        a.smart_job(SmartJob::Make(3));
        arrive(&mut a);
        let mut all: Vec<f64> = (0..9).map(|_| {
            a.cmds.push(Cmd::Save);
            let t = std::time::Instant::now();
            pass(&mut a, 1500.0);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            arrive(&mut a);
            ms
        }).collect();
        all.sort_by(f64::total_cmp);
        println!("50,000 songs, on the screen's thread: {:.1} ms, at most {:.1} ms", all[4], all[8]);
        assert!(all[4] < 33.0, "{all:?}");
    }

    #[test]
    fn play_waits_for_the_songs_of_today() {
        let mut a = app(5);
        a.library.saved = (0..12_000).map(song).collect();
        a.smart_job(SmartJob::Make(3));
        a.smart_edit(|l| (l.order, l.limit) = (Order::Chance, Limit::Songs(50)));
        a.close_all();
        arrive(&mut a);
        let (n, yesterday) = (a.open, a.list.tracks.clone());
        a.play_shelf(n);
        arrive(&mut a);
        pass(&mut a, 20.0);
        assert!(a.now() == yesterday.first() && yesterday.len() == 50);
        a.clock += DAY;
        a.open_list(0);
        a.play_shelf(n);
        // The list of before stays on the screen, and nothing of it starts.
        assert!(a.list.tracks == yesterday && !a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))), "{}", a.msg);
        assert!(a.msg.contains("as soon as its songs are here"));
        arrive(&mut a);
        pass(&mut a, 20.0);
        assert!(a.list.tracks != yesterday && a.now() == a.list.tracks.first());
        assert_eq!(a.queue.context.as_ref().unwrap().list.tracks, a.list.tracks);
        // Another list is opened, or this one is deleted: nothing starts later.
        for delete in [false, true] {
            let now = a.now().cloned();
            a.clock += DAY;
            a.play_shelf(n);
            assert!(a.start_all.is_some());
            if delete { a.smart_job(SmartJob::Delete) } else { a.open_list(0) }
            // No smart playlist is open any more, so only what was asked before still comes.
            while a.smart_busy() {
                pass(&mut a, 20.0);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            pass(&mut a, 1500.0);
            assert!(a.start_all.is_none() && a.loading.is_none() && a.now() == now.as_ref(), "{delete}");
        }
    }

    #[test]
    fn a_list_that_is_gone_is_not_waited_for_behind_a_page() {
        let mut a = app(5);
        a.library.saved = (0..12_000).map(song).collect();
        a.smart_job(SmartJob::Make(3));
        a.close_all();
        a.play_shelf(a.open);
        assert!(a.loading.is_some() && a.start_all.is_some());
        // Another window deleted it while a page is in front.
        a.show_page(Page::Home);
        a.smart.lists.all.clear();
        a.show_own();
        (0..3).for_each(|_| pass(&mut a, 1500.0));
        assert!(a.loading.is_none() && a.start_all.is_none());
    }

    #[test]
    fn no_value_is_cut_without_pictures() {
        let mut all = vec![Order::Newest.told().0.to_string(), Order::Most.told().0.into(), Order::Longest.told().0.into(), Order::Chance.told().0.into()];
        for (mut r, _) in KINDS.into_iter().filter(|k| !k.0.typed()) {
            (0..40).for_each(|_| r.change(-1));
            for _ in 0..40 {
                all.push(r.told().1);
                r.change(1);
            }
        }
        assert!(all.iter().all(|v| width(v) <= 11), "{:?}", all.iter().find(|v| width(v) > 11));
        assert!(all.iter().any(|v| v == "medium"));
    }

    #[test]
    fn rules_left_out_by_two_windows_are_told() {
        let _one = crate::smart::FILES.lock().unwrap_or_else(|e| e.into_inner());
        let p = crate::store::data_dir().join("smart.json");
        let _ = std::fs::remove_file(&p);
        let mut a = fresh(3);
        (0..3).for_each(|_| a.smart_add(Rule::AtMost(0)));
        a.smart_keep(true);
        let mut b = app(3);
        b.smart_load();
        b.show_own();
        b.open = b.shelves.iter().position(|f| matches!(f.id, ListId::Smart(_))).unwrap();
        a.smart_add(Rule::Here(true));
        a.smart_keep(true);
        // Five together are no reason for a word, eight are.
        b.smart_add(Rule::Sung(true));
        b.smart_keep(true);
        let quiet = !b.msg.contains("more than 6");
        (0..2).for_each(|_| a.smart_add(Rule::Here(true)));
        a.smart_keep(true);
        b.smart_add(Rule::Longer(360));
        b.smart_keep(true);
        let _ = std::fs::remove_file(&p);
        assert!(quiet && b.msg.contains("more than 6") && b.msg.contains("Smart playlist") && b.smart.lists.all[0].rules.len() == RULES, "{quiet} {}", b.msg);
    }

    /// Wait for the thread, ten seconds at most.
    fn arrive(a: &mut App) {
        for _ in 0..1000 {
            pass(a, 20.0);
            if !a.smart_busy() && !a.smart.old.get() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the songs never came");
    }

    #[test]
    fn days_change_at_midnight_on_the_wall() {
        // India is five and a half hours ahead: it is 23:54 there.
        crate::smart::AHEAD.set(19_800);
        let mut a = app(3);
        a.clock = 20_000 * DAY + 66_240;
        a.smart_job(SmartJob::Make(3));
        a.smart_edit(|l| l.rules = vec![Rule::Added(1)]);
        a.keep(&song(60));
        pass(&mut a, 1500.0);
        assert_eq!(a.list.tracks, [song(60)]);
        a.clock += 600;
        pass(&mut a, 1500.0);
        assert!(a.list.tracks.is_empty(), "the day is over");
        crate::smart::AHEAD.set(0);
    }

    #[test]
    fn plays_and_new_songs_belong_to_the_day_on_the_wall() {
        crate::smart::AHEAD.set(19_800);
        let mut a = app(3);
        // A few minutes after midnight in India.
        a.clock = 20_000 * DAY + 66_840;
        a.play_all(Arc::new(List { from: String::new(), name: String::new(), tracks: vec![song(1)] }));
        pass(&mut a, 1.0);
        (0..30).for_each(|_| pass(&mut a, 4000.0));
        let day = a.history.plays()[&crate::mood::key(&song(1))].1;
        let mut b = App::new(Settings::default(), Library::default(), 7);
        b.clock = a.clock;
        b.resize(160, 46);
        pass(&mut b, 1500.0);
        b.smart_job(SmartJob::Make(2));
        assert!(day == 20_001 && seen(&b).contains("5 October 2024"), "{day} {}", seen(&b));
        crate::smart::AHEAD.set(0);
    }

    #[test]
    fn undo_gives_back_only_what_was_taken() {
        let mut a = fresh(4);
        rule(&mut a, |r| matches!(r, Rule::Here(_)));
        rule(&mut a, |r| matches!(r, Rule::AtMost(_)));
        a.sel[1] = at(&a, |r| matches!(r, Row::Set(SetRow::Smart(SmartRow::Rule(0)))));
        a.key(Key::Char('x'));
        a.smart_answer(Words::Name, "Later".into());
        a.key(Key::Char('u'));
        let l = a.smart_open().unwrap();
        assert_eq!((l.name.as_str(), l.rules.len(), &l.rules[0], a.list.name.as_str()), ("Later", 2, &Rule::Here(true), "Later"));
    }

    #[test]
    fn a_deleted_list_whose_name_is_taken_comes_back_with_a_number() {
        let mut a = fresh(4);
        a.smart_answer(Words::Name, "Later".into());
        a.smart_job(SmartJob::Delete);
        let id = a.own.create("Later");
        a.show_own();
        a.key(Key::Char('u'));
        assert!(a.smart.lists.all[0].name == "Later 2" && a.shelves.iter().any(|f| f.name == "Later 2") && a.own.get(id).unwrap().name == "Later");
    }

    #[test]
    fn nothing_is_cut_off_in_a_small_window() {
        for (w, h) in [(64, 30), (84, 30)] {
            let mut a = app(3);
            a.resize(w, h);
            for m in [View::New, View::Add] {
                a.mode = Mode::Smart(m);
                let s = seen(&a);
                for r in a.rows(1) {
                    if let Row::Do(_, t, _) = r {
                        assert!(s.contains(&t), "{w}: {t}\n{s}");
                    }
                }
            }
        }
    }

    fn small(w: usize) -> App {
        let mut a = app(3);
        a.resize(w, 30);
        a.smart_job(SmartJob::Make(3));
        a.smart_add(Rule::AtMost(0));
        a
    }

    #[test]
    fn a_name_is_whole_where_there_is_room() {
        for w in [64, 84] {
            assert!(seen(&small(w)).contains("SMART PLAYLIST"), "{w}\n{}", seen(&small(w)));
        }
    }

    #[test]
    fn words_in_a_row_stand_apart() {
        for w in [84, 64] {
            assert!(!seen(&small(w)).contains("morecut") && seen(&small(w)).contains("more  "), "{w}\n{}", seen(&small(w)));
        }
    }

    #[test]
    fn what_a_job_does_is_said_in_plain_words() {
        for w in [64, 84] {
            let mut a = small(w);
            a.close_all();
            a.key(Key::Char('O'));
            assert!(seen(&a).contains("with the songs it has now"), "{w}\n{}", seen(&a));
        }
    }

    #[test]
    fn rules_are_named_in_plain_words() {
        let all: Vec<&str> = KINDS.iter().map(|k| k.1).collect();
        assert!(all.contains(&"Played at least a number of times") && all.contains(&"Added in the last few days"));
    }

    /// The whole way with 5,000 songs of every kind: cargo test --release, or with -- --nocapture to see it.
    #[test]
    fn five_thousand_songs_of_the_app_are_quick() {
        let mut a = app(4000);
        a.music = Arc::new((0..1000).map(|i| local::Song { path: format!("D:\\Music\\Artist\\Album\\{i:04} Song.mp3").into(), title: format!("File {i}"), artist: "Me".into(), album: String::new(), number: 0, secs: 200, size: 1, changed: 1 }).collect());
        (0..2000).for_each(|i| a.history.heard(&song(i), NOW - DAY));
        a.smart_job(SmartJob::Make(3));
        a.smart_edit(|l| (l.any, l.limit, l.rules) = (true, Limit::All, vec![Rule::Artist("me".into()), Rule::Title("song 1".into()), Rule::Mood(crate::smart::Feel::Calm), Rule::Longer(900), Rule::AtLeast(1), Rule::Here(true)]));
        let id = a.smart_open().unwrap().id;
        let best = (0..8).map(|_| {
            let at = std::time::Instant::now();
            assert!(a.smart_songs(id).len() == 3000);
            at.elapsed()
        }).min().unwrap();
        println!("the app, 5000 songs, 6 rules: {best:?}");
        assert!(best.as_millis() < 20, "{best:?}");
    }
}
