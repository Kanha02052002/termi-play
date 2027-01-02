//! Playlists that are kept offline: their page, their marks, and the one song after the other that is saved for them. What counts and when it may run is in `keep`.
use super::*;
use crate::keep::{self, Book, Count, Facts, MAX_LISTS, News, One, Order, Plan, RENEW, Songs, Stamp, TRIES, Wait};
use crate::save::State;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum OfflineJob {
    /// The page for the open list.
    Page,
    /// The same for the list with this number among those that are kept offline.
    Show(usize),
    Yes,
    No,
    Off,
    Retry,
    /// Delete what no list needs any more: ask first, then do it or not.
    Delete,
    Sure,
    Leave,
}

/// The song that is being saved.
struct Run {
    n: u64,
    track: Track,
    percent: Option<u64>,
    stopped: bool,
}

#[derive(Default)]
pub struct Offline {
    pub(super) book: Book,
    /// The book as the file had it last, and the one that is on its way there.
    base: Book,
    sent: Option<Book>,
    stamp: Option<Stamp>,
    changed: bool,
    /// Not written again before this moment, after it went wrong.
    write_at: f64,
    unkept: bool,
    /// Songs came or went, so everything is counted anew.
    dirty: bool,
    planned: f64,
    plan: Plan,
    counts: HashMap<String, Count>,
    /// Files that no list needs any more, and about how large they are.
    spare: Vec<Arc<str>>,
    spare_bytes: u64,
    facts: Option<Facts>,
    looking: bool,
    /// When the PC and when the files were looked at last.
    looked: f64,
    searched: Option<f64>,
    gone: HashSet<Arc<str>>,
    run: Option<Run>,
    /// Songs in a row that didn't work, and until when nothing is tried after them.
    row: u8,
    rest: u64,
    why: String,
    next_at: f64,
    /// Songs that the list of downloads on the disk doesn't have yet.
    unsaved: bool,
    saved_at: f64,
    tick_at: f64,
    /// The list on the page, its name, and its numbers while it isn't kept offline.
    page: Option<(ListId, String)>,
    offer: Count,
    sure: bool,
}

const SECOND: f64 = 1000.0;
const MINUTE: f64 = 60.0 * SECOND;
/// Files are looked for again so often.
const SEARCH: f64 = 30.0 * MINUTE;
/// Seconds without a try: after trouble with the connection or the drive, and after three songs in a row that didn't work.
const SHORT_REST: u64 = 10 * 60;
const LONG_REST: u64 = 60 * 60;
/// A list on YouTube that couldn't be reached is looked at again after this many seconds.
const AGAIN: u64 = 30 * 60;

/// Why this list can't be kept offline.
fn refusal(id: &ListId) -> Option<&'static str> {
    match id {
        ListId::Downloads | ListId::Local => Some("These songs are on this PC already."),
        ListId::Spotify(_) => Some("Spotify's songs can't be saved, so this playlist can't be kept offline. Press O to make a copy with every song from YouTube; that one can."),
        ListId::Apple(_) => Some("Apple Music's songs can't be saved, so this playlist can't be kept offline. Press O to make a copy with every song from YouTube; that one can."),
        ListId::YouTube(i) if i.starts_with("RD") && !youtube::made_by_hand(i) => Some("A mix has other songs each time, so it can't be kept offline. Press O to make your own copy; that one can."),
        _ => None,
    }
}

fn head(t: &str) -> Row<'static> {
    Row::Head(t.into(), String::new())
}

fn press(j: OfflineJob, t: impl Into<String>) -> Row<'static> {
    Row::Do(Job::Offline(j), t.into(), None)
}

impl App {
    // ---- for the rest of the program ----

    /// Take over what was kept at the last run.
    pub fn offline_start(&mut self, b: Book) {
        (self.offline.base, self.offline.book, self.offline.dirty) = (b.clone(), b, true);
        self.offline_shelve();
    }

    /// Songs came into a list or left it. Cheap: everything is counted once, a moment later.
    pub fn offline_changed(&mut self) {
        self.offline.dirty = true;
    }

    /// The songs of a list on YouTube, as they were last.
    pub(super) fn offline_stored(&self, key: &str) -> Option<Vec<Track>> {
        self.offline.book.list(key).filter(|l| !l.tracks.is_empty()).map(|l| l.tracks.to_vec())
    }

    pub(super) fn offline_from_web(&self, key: &str) -> bool {
        self.offline.book.list(key).is_some_and(|l| !l.tracks.is_empty())
    }

    /// Lists on YouTube that stay in the library whoever is signed in, and without a connection.
    pub(super) fn offline_shelves(&self) -> Vec<(String, String)> {
        self.offline.book.lists.iter().filter(|l| !l.tracks.is_empty()).map(|l| (l.key.clone(), l.name.clone())).collect()
    }

    fn offline_shelve(&mut self) {
        for (key, name) in self.offline_shelves() {
            let id = ListId::YouTube(key);
            match self.shelves.iter_mut().find(|f| f.id == id) {
                Some(f) => f.guest = false,
                None => self.shelves.push(Shelf { id, name, service: Some(Service::YouTube), guest: false }),
            }
        }
    }

    /// What is still to be written when the program closes.
    pub fn offline_last(&mut self) -> Option<Order> {
        let o = &mut self.offline;
        (o.changed || o.sent.is_some()).then(|| Order::Write(std::mem::take(&mut o.book), std::mem::take(&mut o.base)))
    }

    /// Done by the user's own order: such a file is never offered for deletion.
    pub(super) fn offline_mine(&mut self, t: &Track) {
        if t.service == Service::YouTube && self.offline.book.got.remove(&t.id).is_some() {
            self.offline.changed = true;
        }
    }

    /// The user took a song off Downloads. It isn't saved a second time.
    pub(super) fn offline_off(&mut self, t: &Track) {
        self.offline_mine(t);
        if self.offline.plan.wanted.contains(&t.id) {
            self.offline.book.tries.insert(t.id.clone(), keep::Try { n: TRIES, at: self.clock, why: "You took it off Downloads.".into() });
            self.offline.changed = true;
        }
    }

    // ---- what is seen ----

    /// How many of a list's songs are here, such as " 9/40". The number before the line keeps its room.
    pub fn offline_mark(&self, id: &ListId) -> Option<String> {
        if self.offline.book.lists.is_empty() {
            return None;
        }
        let c = self.offline.counts.get(&id.key())?;
        let all = c.all.to_string();
        Some(format!("{:>1$}/{all}", c.here, all.len()))
    }

    /// The switch over the songs of the open list, where there is room for it beside the name.
    pub fn offline_title(&self, w: usize) -> Option<String> {
        let f = self.shelves.get(self.open).filter(|f| self.mode == Mode::List && refusal(&f.id).is_none())?;
        let t = self.offline_mark(&f.id).map_or("keep offline".into(), |m| format!("offline {m}"));
        (w >= 30 + width(&t) + width(&self.list.name).min(30)).then_some(t)
    }

    /// The line in the list's menu.
    pub(super) fn offline_row(&self) -> Row<'_> {
        let c = self.shelves.get(self.open).and_then(|f| self.offline.counts.get(&f.id.key()));
        press(OfflineJob::Page, c.map_or("Keep it offline, also the songs that come later".into(), |c| format!("Offline: {} of {} here", c.here, count(c.all, "song"))))
    }

    /// Everything that is kept offline, for the page of this PC.
    pub(super) fn offline_lists(&self) -> Vec<Row<'_>> {
        let o = &self.offline;
        let there = |l: &One| self.shelves.iter().any(|f| f.id.key() == l.key);
        let mut v: Vec<Row> = o.book.lists.iter().enumerate().filter(|(_, l)| there(l)).map(|(i, l)| {
            let c = o.counts.get(&l.key).copied().unwrap_or_default();
            press(OfflineJob::Show(i), format!("{}: {} of {} here", cut(&l.name, 40), c.here, count(c.all, "song")))
        }).collect();
        if v.is_empty() {
            return v;
        }
        v.insert(0, head("KEPT OFFLINE"));
        v.extend([self.offline_doing(), Row::Blank]);
        v
    }

    /// What happens now, or why nothing does.
    fn offline_doing(&self) -> Row<'_> {
        let o = &self.offline;
        if let Some(r) = o.run.as_ref().filter(|r| !r.stopped) {
            return Row::Note(format!("Saving {}: {}", cut(&r.track.title, 40), r.percent.map_or("starting".into(), |p| format!("{p}%"))));
        }
        let Some((t, _)) = &o.plan.next else {
            let waits = o.plan.wanted.iter().any(|id| o.book.tries.get(id).is_some_and(|t| t.n < TRIES));
            return Row::Note(if waits { "Songs that didn't work are tried again tomorrow." } else { "Nothing is left to save." }.into());
        };
        if o.facts.is_none() {
            return Row::Note("It starts in a moment.".into());
        }
        match self.offline_wait(keep::size(t)) {
            Some(w @ Wait::Rest(_)) => Row::Warn(format!("{} {}", o.why, w.say(self.clock))),
            Some(w @ Wait::Room) => Row::Warn(w.say(self.clock)),
            Some(w) => Row::Note(w.say(self.clock)),
            None => Row::Note("The next song starts in a moment.".into()),
        }
    }

    pub(super) fn offline_rows(&self) -> Vec<Row<'_>> {
        let o = &self.offline;
        let Some((id, name)) = &o.page else { return vec![Row::Blank, Row::Note("Open a playlist first.".into())] };
        let name = cut(name, 40);
        let mut v = vec![Row::Blank];
        if let Some(why) = refusal(id) {
            v.push(Row::Note(why.into()));
            return v;
        }
        let online = |c: &Count| match c.online {
            0 => String::new(),
            n => format!(" {} from Spotify or Apple Music can't be saved and {} online.", count(n, "song"), if n == 1 { "stays" } else { "stay" }),
        };
        let Some(c) = o.counts.get(&id.key()) else {
            let c = &o.offer;
            v.push(Row::Note(format!("{name} has {}. {} here already.{}", count(c.all, "song"), if c.here == 1 { "1 is".into() } else { format!("{} are", c.here) }, online(c))));
            let free = o.facts.as_ref().and_then(|f| f.free);
            v.push(Row::Note(format!("{} to save: about {}. Free on that drive: {}.", count(c.left, "song"), keep::amount(c.bytes), free.map_or("...".into(), keep::amount))));
            if free.is_some_and(|f| f < keep::ROOM + c.bytes) {
                v.push(Row::Warn("That is too much for this drive. Saving stops when less than 2 GB are free.".into()));
            }
            v.extend([
                Row::Note("Songs that come into it later are saved too, one after the other.".into()),
                Row::Blank,
                press(OfflineJob::Yes, "Yes, keep it offline"),
                press(OfflineJob::No, "No, leave it as it is"),
                Row::Blank,
            ]);
            v.extend(self.offline_rules());
            return v;
        };
        v.extend([Row::Note(format!("{name}: {} of {} here.{}", c.here, count(c.all, "song"), online(c))), self.offline_doing()]);
        if !self.set.saving.play_saved {
            v.push(Row::Warn("\"Play the file\" is off in Settings, so saved songs still need the internet.".into()));
        }
        // Nearly always there are none, and a long list isn't copied for nothing.
        let songs = if o.book.tries.is_empty() { Vec::new() } else { self.offline_songs(&id.key()) };
        let mut seen = HashSet::new();
        let bad: Vec<_> = songs.iter().filter_map(|t| Some((t, o.book.tries.get(&t.id).filter(|_| t.service == Service::YouTube && seen.insert(t.id.clone()))?))).collect();
        v.extend([Row::Blank, press(OfflineJob::Off, "Don't keep it offline any more")]);
        if !bad.is_empty() {
            v.extend([Row::Blank, Row::Head("THESE DIDN'T WORK".into(), count(bad.len(), "song"))]);
            v.extend(bad.iter().take(5).map(|(t, why)| Row::Note(format!("{}: {}", cut(&t.title, 40), why.why))));
            if bad.len() > 5 {
                v.push(Row::Note(format!("And {} more.", bad.len() - 5)));
            }
            v.push(press(OfflineJob::Retry, "Try them again now"));
        }
        v.push(Row::Blank);
        v.extend(self.offline_rules());
        if !o.spare.is_empty() {
            let n = o.spare.len();
            v.extend([Row::Blank, Row::Head("NO LONGER NEEDED".into(), format!("about {}", keep::amount(o.spare_bytes)))]);
            v.push(Row::Note("Saved for a playlist that was offline or had the song. None needs it now.".into()));
            let titles = o.spare.iter().take(5).filter_map(|id| self.downloads.iter().find(|d| d.0.service == Service::YouTube && d.0.id == *id)).map(|d| cut(&d.0.title, 50));
            v.extend(titles.map(Row::Note));
            if n > 5 {
                v.push(Row::Note(format!("And {} more.", n - 5)));
            }
            if o.sure {
                v.extend([Row::Warn("The files are deleted for good.".into()), press(OfflineJob::Leave, "Leave them"), press(OfflineJob::Sure, format!("Yes, delete {}", count(n, "file")))]);
            } else {
                v.push(press(OfflineJob::Delete, format!("Delete {}", count(n, "file"))));
            }
        }
        v
    }

    fn offline_rules(&self) -> [Row<'_>; 3] {
        [head("WHEN SONGS ARE SAVED"), Row::Set(SetRow::Battery), Row::Set(SetRow::Metered)]
    }

    pub(super) fn offline_setting(&self, r: SetRow) -> (&'static str, String, &'static str) {
        let on = |b: bool| if b { "on" } else { "off" }.to_string();
        match r {
            SetRow::Battery => ("On battery", on(self.set.offline.battery), "save offline playlists also without mains power"),
            _ => ("Limited data", on(self.set.offline.metered), "save offline playlists also over a network with a data limit"),
        }
    }

    // ---- what the user does ----

    fn offline_page(&mut self, id: ListId, name: String) {
        (self.offline.page, self.offline.sure) = (Some((id, name)), false);
        self.offline_count();
        if self.mode != Mode::Offline {
            self.overlay(Mode::Offline);
        }
        self.sel[1] = self.rows(1).iter().position(Row::can).unwrap_or(0);
        self.offline_look();
    }

    pub(super) fn offline_job(&mut self, j: OfflineJob) {
        match j {
            OfflineJob::Page => {
                let Some((id, name)) = self.shelves.get(self.open).map(|f| (f.id.clone(), f.name.clone())) else { return };
                if self.loading.is_some() || self.load_error.is_some() {
                    return self.say("The songs of this playlist aren't here yet.");
                }
                self.offline_page(id, name);
            }
            OfflineJob::Show(i) => {
                let Some(l) = self.offline.book.lists.get(i) else { return };
                if let Some(f) = self.shelves.iter().find(|f| f.id.key() == l.key) {
                    let (id, name) = (f.id.clone(), f.name.clone());
                    self.offline_page(id, name);
                }
            }
            OfflineJob::No => self.close_overlay(),
            OfflineJob::Yes => self.offline_on(),
            OfflineJob::Off => {
                let Some((id, name)) = self.offline.page.clone() else { return };
                self.offline.book.lists.retain(|l| l.key != id.key());
                self.offline_edited();
                self.say(format!("{} is no longer kept offline. Its saved songs stay on this PC.", cut(&name, 40)));
            }
            OfflineJob::Retry => {
                let Some(key) = self.offline.page.as_ref().map(|p| p.0.key()) else { return };
                for t in self.offline_songs(&key) {
                    self.offline.book.tries.remove(&t.id);
                }
                (self.offline.rest, self.offline.row) = (0, 0);
                self.offline_edited();
                self.say("They are tried again, one after the other.");
            }
            OfflineJob::Delete | OfflineJob::Leave => {
                self.offline.sure = j == OfflineJob::Delete;
                self.rows_moved();
                self.fix(1);
                let at = self.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Offline(OfflineJob::Leave | OfflineJob::Delete), ..)));
                self.sel[1] = at.unwrap_or(0);
                self.fix(1);
            }
            OfflineJob::Sure => {
                self.offline_count();
                let o = &mut self.offline;
                o.sure = false;
                let files: Vec<_> = o.spare.iter().filter_map(|id| Some((id.clone(), o.book.got.get(id)?.clone()))).collect();
                if !files.is_empty() {
                    self.cmds.push(Cmd::Offline(Order::Delete(files)));
                }
                self.rows_moved();
                self.fix(1);
            }
        }
    }

    fn offline_on(&mut self) {
        let Some((id, name)) = self.offline.page.clone() else { return };
        let key = id.key();
        if refusal(&id).is_some() || self.offline.book.list(&key).is_some() {
            return;
        }
        if self.offline.book.lists.len() >= MAX_LISTS {
            return self.warn(format!("{MAX_LISTS} playlists are kept offline already. Take one of them out first."));
        }
        let mut one = One { key: key.clone(), name: name.clone(), ..One::default() };
        if matches!(id, ListId::YouTube(_)) {
            (one.tracks, one.looked) = (Arc::new(self.offline_songs(&key)), self.clock);
            if one.tracks.is_empty() {
                return self.say("This playlist has no songs yet.");
            }
            // One from Explore would be gone the next time.
            if self.shelves.get(self.open).is_some_and(|f| f.guest && f.id == id) {
                self.page_job(Job::KeepList);
            }
        }
        self.offline.book.lists.push(one);
        self.offline_edited();
        let left = self.offline.counts.get(&key).map_or(0, |c| c.left);
        self.say(if left == 0 { format!("{} is kept offline from now on.", cut(&name, 40)) } else { format!("{} to save. That goes on by itself.", count(left, "song")) });
    }

    /// The user changed something: it counts at once and is written at once.
    fn offline_edited(&mut self) {
        self.offline.changed = true;
        self.offline.next_at = self.t;
        // Whether this window does the saving is asked with the next second.
        self.offline.looked = f64::MIN;
        self.offline_count();
        self.rows_moved();
        self.sel[1] = self.rows(1).iter().position(Row::can).unwrap_or(0);
        self.fix(1);
        self.offline_write();
    }

    // ---- counting ----

    /// The songs that are in this list now.
    fn offline_songs(&self, key: &str) -> Vec<Track> {
        if let Some(v) = self.offline_stored(key) {
            return v;
        }
        let kept = self.shelves.iter().find(|f| f.id.key() == key).and_then(|f| self.kept_list(&f.id));
        kept.unwrap_or_else(|| if self.list.from == key { self.list.tracks.clone() } else { Vec::new() })
    }

    fn offline_count(&mut self) {
        let keys: Vec<String> = self.offline.book.lists.iter().map(|l| l.key.clone()).collect();
        for l in &mut self.offline.book.lists {
            if let Some(f) = self.shelves.iter().find(|f| f.id.key() == l.key).filter(|f| f.name != l.name) {
                l.name = f.name.clone();
                self.offline.changed = true;
            }
        }
        let songs = |k: &str, name: &str| Songs { name: name.into(), tracks: self.offline_songs(k) };
        let lists: Vec<Songs> = self.offline.book.lists.iter().map(|l| songs(&l.key, &l.name)).collect();
        let o = &self.offline;
        let files: HashMap<&str, &(Track, PathBuf)> = self.downloads.iter().filter(|d| d.0.service == Service::YouTube && !o.gone.contains(&d.0.id)).map(|d| (&*d.0.id, d)).collect();
        let here = |id: &str| files.contains_key(id);
        let plan = keep::plan(&lists, here, &o.book.tries, self.clock);
        let offer = o.page.as_ref().filter(|p| !keys.contains(&p.0.key())).map(|(id, name)| keep::plan(&[songs(&id.key(), name)], here, &Default::default(), self.clock).counts[0]);
        let spare: Vec<(Arc<str>, u64)> = o.book.got.iter().filter(|(id, _)| !plan.wanted.contains(*id)).filter_map(|(id, p)| files.get(&**id).filter(|d| *d.1 == **p).map(|d| (id.clone(), keep::size(&d.0)))).collect();
        let o = &mut self.offline;
        let tries = o.book.tries.len();
        o.book.tries.retain(|id, _| plan.wanted.contains(id));
        o.changed |= o.book.tries.len() != tries;
        o.counts = keys.into_iter().zip(plan.counts.iter().copied()).collect();
        o.spare_bytes = spare.iter().map(|s| s.1).sum();
        o.spare = spare.into_iter().map(|s| s.0).collect();
        (o.plan, o.offer, o.dirty, o.planned) = (plan, offer.unwrap_or_default(), false, self.t);
    }

    // ---- saving, one song after the other ----

    fn offline_wait(&self, size: u64) -> Option<Wait> {
        let o = &self.offline;
        // Spotify's own player doesn't say when it needs the connection. Songs from YouTube do, and the saver waits for them.
        let spotify = self.sounding() && !self.borrowed && self.spotify_in() && self.now().is_some_and(|t| matches!(t.service, Service::Spotify | Service::Apple));
        if let Some(w) = keep::against(o.facts.as_ref()?, &self.set.offline, size) {
            Some(w)
        } else if self.clock < o.rest && o.rest - self.clock <= LONG_REST {
            Some(Wait::Rest(o.rest))
        } else if self.items.iter().any(|i| busy(&i.state)) {
            Some(Wait::Yours)
        } else if self.pending.is_some() || spotify {
            Some(Wait::Player)
        } else {
            None
        }
    }

    fn offline_halt(&mut self) {
        if let Some(r) = self.offline.run.as_mut().filter(|r| !r.stopped) {
            r.stopped = true;
            self.cmds.push(Cmd::StopDownload(r.n));
        }
    }

    /// Called with each picture. Nearly always there is nothing to do.
    pub(super) fn offline_step(&mut self) {
        // The song that somebody waits for is looked up first.
        if self.pending.is_some() {
            self.offline_halt();
        }
        if self.t < self.offline.tick_at {
            return;
        }
        self.offline.tick_at = self.t + SECOND;
        let open = self.mode == Mode::Offline;
        let none = self.offline.book.lists.is_empty();
        if none && !open && self.offline.run.is_none() && !self.offline.changed && !self.offline.unsaved {
            // Another window may do it now.
            if self.offline.facts.as_ref().is_some_and(|f| f.turn) && !self.offline.looking {
                self.offline_look();
            }
            return;
        }
        if self.offline.dirty || self.t - self.offline.planned > MINUTE {
            self.held(1, |a| a.offline_count());
        }
        let active = self.offline.run.is_some() || self.offline.plan.next.is_some() || open;
        if self.offline.facts.is_none() || self.t - self.offline.looked > if active { 10.0 * SECOND } else { MINUTE } {
            self.offline_look();
        }
        self.offline_write();
        let size = self.offline.plan.next.as_ref().map_or(0, |n| keep::size(&n.0));
        if let Some(r) = self.offline.run.as_ref() {
            if !self.offline.plan.wanted.contains(&r.track.id) || self.offline_wait(0).is_some() {
                self.offline_halt();
            }
        } else if self.offline.facts.is_some() && self.offline.searched.is_some() && self.t >= self.offline.next_at && self.offline_wait(size).is_none() {
            if let Some((track, list)) = self.offline.plan.next.clone() {
                self.items_n += 1;
                let n = self.items_n;
                self.offline.run = Some(Run { n, track: track.clone(), percent: None, stopped: false });
                self.cmds.push(Cmd::Offline(Order::Save(n, track, list)));
            }
        }
        // The whole list of downloads is written each time, so not after every song. Until then the book knows them.
        if self.offline.unsaved && (self.offline.plan.next.is_none() || self.t - self.offline.saved_at > 5.0 * MINUTE) {
            (self.offline.unsaved, self.offline.saved_at) = (false, self.t);
            self.cmds.push(Cmd::SaveDownloads);
        }
        self.offline_renew();
    }

    /// Ask YouTube whether one of its lists has other songs now.
    fn offline_renew(&mut self) {
        let Some(f) = &self.offline.facts else { return };
        let busy = matches!(self.accounts[slot(Service::YouTube)], Account::Busy) || self.loading.is_some() || self.pending.is_some();
        if busy || !matches!(keep::against(f, &self.set.offline, 0), None | Some(Wait::Room)) {
            return;
        }
        let now = self.clock;
        if let Some(l) = self.offline.book.lists.iter_mut().find(|l| !l.tracks.is_empty() && (l.looked > now || now - l.looked >= RENEW)) {
            l.looked = now;
            self.offline.changed = true;
            self.cmds.push(Cmd::Load(ListId::YouTube(l.key.clone())));
        }
    }

    /// The songs of a list on YouTube came, whoever asked for them.
    pub(super) fn offline_loaded(&mut self, id: &ListId, r: &Result<List, String>) {
        let ListId::YouTube(key) = id else { return };
        let l = match r {
            Ok(l) => l,
            Err(e) => {
                // Without a connection nothing was learned, so it doesn't wait the whole time again.
                if let Some(one) = self.offline.book.lists.iter_mut().find(|o| o.key == *key && !keep::song_fault(e)) {
                    one.looked = self.clock.saturating_sub(RENEW - AGAIN);
                }
                return;
            }
        };
        let Some(one) = self.offline.book.lists.iter_mut().find(|o| o.key == *key && !o.tracks.is_empty() && !l.tracks.is_empty()) else { return };
        one.looked = self.clock;
        self.offline.changed = true;
        if *one.tracks != l.tracks {
            one.tracks = Arc::new(l.tracks.clone());
            self.offline.dirty = true;
            if self.loading.as_ref() != Some(id) {
                self.refresh(id.clone());
            }
        }
    }

    /// Ask the PC how things are. One question at a time, and never while the book is being written.
    fn offline_look(&mut self) {
        let o = &self.offline;
        if o.looking || o.sent.is_some() {
            return;
        }
        let turn = !o.book.lists.is_empty();
        let search = turn && o.searched.is_none_or(|s| self.t - s > SEARCH);
        let files = search.then(|| {
            let known = self.downloads.iter().filter(|d| d.0.service == Service::YouTube && o.plan.wanted.contains(&d.0.id) && !o.book.got.contains_key(&d.0.id)).map(|d| (d.0.id.clone(), Arc::from(d.1.as_path())));
            known.chain(o.book.got.iter().map(|(k, p)| (k.clone(), p.clone()))).collect()
        });
        let order = Order::Look { turn, files, stamp: o.stamp };
        (self.offline.looking, self.offline.looked) = (true, self.t);
        self.cmds.push(Cmd::Offline(order));
    }

    fn offline_write(&mut self) {
        let o = &mut self.offline;
        if o.changed && !o.looking && o.sent.is_none() && self.t >= o.write_at {
            (o.sent, o.changed) = (Some(o.book.clone()), false);
            self.cmds.push(Cmd::Offline(Order::Write(o.book.clone(), o.base.clone())));
        }
    }

    pub(super) fn offline_news(&mut self, n: News) {
        self.held(1, |a| match n {
            News::Facts(f) => a.offline_facts(f),
            News::Written(Ok((b, stamp))) => {
                let sent = a.offline.sent.take().unwrap_or_default();
                a.offline_joined(&sent, b);
                (a.offline.stamp, a.offline.unkept) = (stamp, false);
            }
            News::Written(Err(e)) => {
                (a.offline.sent, a.offline.changed, a.offline.write_at) = (None, true, a.t + MINUTE);
                if !std::mem::replace(&mut a.offline.unkept, true) {
                    a.warn(e);
                }
            }
            News::Deleted(ids, left) => {
                let ids: HashSet<Arc<str>> = ids.into_iter().collect();
                a.downloads.retain(|d| d.0.service != Service::YouTube || !ids.contains(&d.0.id));
                a.offline.book.got.retain(|id, _| !ids.contains(id));
                a.offline.changed = true;
                a.refresh(ListId::Downloads);
                a.cmds.push(Cmd::SaveDownloads);
                a.offline_count();
                let done = format!("Deleted {}.", count(ids.len(), "file"));
                if left == 0 { a.say(done) } else { a.warn(format!("{done} {left} couldn't be deleted. Another program may be using them.")) }
            }
        });
    }

    fn offline_facts(&mut self, mut f: Facts) {
        self.offline.looking = false;
        let (book, gone) = (f.book.take(), f.gone.take());
        self.offline.stamp = f.stamp.or(self.offline.stamp);
        self.offline.facts = Some(f);
        if let Some(b) = book {
            let base = self.offline.base.clone();
            self.offline_joined(&base, b);
        }
        let Some(gone) = gone else { return };
        self.offline.searched = Some(self.t);
        // Files that were saved shortly before the program ended, or by another window.
        let has: HashSet<&str> = self.downloads.iter().filter(|d| d.0.service == Service::YouTube).map(|d| &*d.0.id).collect();
        let lost: HashMap<Arc<str>, Arc<Path>> = self.offline.book.got.iter().filter(|(id, _)| !has.contains(&***id) && !gone.contains(*id)).map(|(id, p)| (id.clone(), p.clone())).collect();
        if !lost.is_empty() {
            let keys: Vec<String> = self.offline.book.lists.iter().map(|l| l.key.clone()).collect();
            let mut new: HashMap<Arc<str>, Track> = HashMap::new();
            for t in keys.iter().flat_map(|k| self.offline_songs(k)).filter(|t| t.service == Service::YouTube && lost.contains_key(&t.id)) {
                new.entry(t.id.clone()).or_insert(t);
            }
            for (id, t) in new {
                let p = lost[&id].clone();
                self.downloads.insert(0, (t, p.to_path_buf()));
                self.cmds.push(Cmd::Offline(Order::Here(id, p)));
                self.offline.unsaved = true;
            }
            self.refresh(ListId::Downloads);
        }
        let n = self.offline.book.got.len();
        self.offline.book.got.retain(|id, _| !gone.contains(id));
        self.offline.changed |= self.offline.book.got.len() != n;
        (self.offline.gone, self.offline.dirty) = (gone, true);
    }

    /// Take in the book as the file has it now.
    fn offline_joined(&mut self, base: &Book, theirs: Book) {
        let got = self.offline.book.got.len();
        self.offline.book.join(base, &theirs);
        if self.offline.book.got.len() != got {
            self.offline.searched = None;
        }
        (self.offline.base, self.offline.dirty) = (theirs, true);
        self.offline_shelve();
    }

    /// How the song of ours is doing. False when it isn't ours.
    pub(super) fn offline_saved(&mut self, n: u64, s: &State) -> bool {
        let Some(r) = self.offline.run.as_mut().filter(|r| r.n == n) else { return false };
        if let State::Running { done, all } = s {
            r.percent = (*all > 0).then(|| done.saturating_mul(100) / all);
            return true;
        }
        let Some(r) = self.offline.run.take() else { return true };
        let (o, id) = (&mut self.offline, r.track.id.clone());
        // A little air between two songs.
        (o.next_at, o.dirty) = (self.t + 2.0 * SECOND, true);
        match s {
            State::Done(path) => {
                let file: Arc<Path> = path.as_path().into();
                o.gone.remove(&id);
                o.book.tries.remove(&id);
                o.book.got.insert(id.clone(), file.clone());
                (o.row, o.unsaved, o.changed) = (0, true, true);
                self.downloads.retain(|d| d.0 != r.track);
                self.downloads.insert(0, (r.track, path.clone()));
                self.refresh(ListId::Downloads);
                self.cmds.push(Cmd::Offline(Order::Here(id, file)));
            }
            State::Failed(why) => {
                o.why = why.clone();
                if keep::song_fault(why) {
                    o.book.missed(&id, why, self.clock);
                    (o.row, o.changed) = (o.row + 1, true);
                    if o.row >= 3 {
                        (o.row, o.rest) = (0, self.clock + LONG_REST);
                        o.why = "Three songs in a row didn't work.".into();
                    }
                } else {
                    o.rest = self.clock + if why.contains("this network") { LONG_REST } else { SHORT_REST };
                }
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
#[path = "offline_tests.rs"]
mod tests;
