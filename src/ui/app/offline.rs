//! Playlists that are kept offline: their page, their marks, and the one song after the other that is saved for them. What counts and when it may run is in `keep`.
use super::*;
use crate::keep::{self, Book, Count, Facts, Fault, MAX_LISTS, News, One, Order, Place, Plan, RENEW, Saved, Songs, Stamp, TRIES, Twins, Wait};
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
    /// Every title that would be saved, or that would go to the Recycle Bin.
    Titles,
    Doomed,
    /// Delete what no list needs any more: ask first, then do it or not.
    Delete,
    Sure,
    Leave,
    /// The playlists are right although a file with them was damaged.
    Trust,
}

/// The song that is being saved.
struct Run {
    n: u64,
    track: Track,
    percent: Option<u64>,
    stopped: bool,
    /// What its file is like.
    saved: Option<Saved>,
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
    spare: Vec<(Arc<str>, Saved)>,
    /// There are such files, but nobody knows whether a playlist needs them.
    held: bool,
    /// Why the last ones stayed.
    left: String,
    /// What is unfinished of these songs isn't needed any more.
    trash: Vec<(Arc<str>, Arc<Path>)>,
    clean_at: f64,
    /// Lists on YouTube that came without all their songs, and playlists made here that were there in this run.
    cut: HashMap<String, (u64, u64)>,
    long: HashSet<String>,
    /// The list that nobody knows all songs of, when that holds up the offer.
    unsure: String,
    /// Files with the same name as another one: those that still have to be looked at, and those that are really others.
    twins: Vec<Twins>,
    asked: Vec<Twins>,
    apart: HashMap<Arc<str>, Vec<Arc<str>>>,
    seen: HashSet<String>,
    /// Songs that go behind the others until this second, and how often it was the song or YouTube.
    later: HashMap<Arc<str>, (u8, u64)>,
    slow: bool,
    /// Where the playing song was with the last look, and until when Spotify is left alone after it stood still.
    place: f64,
    stood: f64,
    facts: Option<Facts>,
    looking: bool,
    /// When the PC and when the files were looked at last.
    looked: f64,
    searched: Option<f64>,
    gone: HashSet<Arc<str>>,
    away: HashSet<Arc<str>>,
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
    offer_titles: Vec<String>,
    folder: String,
    /// The files that the question is about. A yes means these and no others.
    sure: Option<Vec<(Arc<str>, Saved)>>,
    titles: Vec<String>,
}

const SECOND: f64 = 1000.0;
const MINUTE: f64 = 60.0 * SECOND;
/// Files are looked for again so often.
const SEARCH: f64 = 30.0 * MINUTE;
/// Seconds without a try: after trouble with the connection or the drive, and after three songs in a row that didn't work.
const SHORT_REST: u64 = 10 * 60;
const LONG_REST: u64 = 60 * 60;
/// So often a song may be slow before it counts as a try.
const SLOW: u8 = 3;
/// Seconds at the start and at the end of a song on Spotify that are left alone: it loads the next one early.
const START: f64 = 20.0;
const END: f64 = 45.0;
/// A list on YouTube that couldn't be reached is looked at again after this many seconds.
const AGAIN: u64 = 30 * 60;
/// When a list still has fewer songs than YouTube names after this many seconds, that is all there is.
const LATER: u64 = 3 * 60 * 60;

/// Why this list can't be kept offline.
fn refusal(id: &ListId) -> Option<&'static str> {
    match id {
        ListId::Downloads | ListId::Local => Some("These songs are on this PC already."),
        ListId::Spotify(_) => Some("Spotify's songs can't be saved, so this playlist can't be kept offline. Press O to make a copy with every song from YouTube; that one can."),
        ListId::Apple(_) => Some("Apple Music's songs can't be saved, so this playlist can't be kept offline. Press O to make a copy with every song from YouTube; that one can."),
        ListId::YouTube(i) if i.starts_with("RD") && !youtube::made_by_hand(i) => Some("A mix has other songs each time, so it can't be kept offline. Press O to make your own copy; that one can."),
        ListId::Smart(_) => Some("A smart playlist changes by itself, so it can't be kept offline. Press O to freeze it; the playlist you get that way can."),
        _ => None,
    }
}

/// A number for these songs, in whatever order they come.
fn which(t: &[Track]) -> u64 {
    let mut ids: Vec<&str> = t.iter().map(|t| &*t.id).collect();
    ids.sort_unstable();
    ids.iter().flat_map(|i| i.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The number of a playlist made here.
fn own_id(key: &str) -> Option<u64> {
    key.strip_prefix("own:")?.parse().ok()
}

/// "12 of 12 songs here, 28 online".
fn here(c: &Count) -> String {
    if c.unknown {
        return "its songs can't be read now".into();
    }
    let online = if c.online > 0 { format!(", {} online", c.online) } else { String::new() };
    format!("{} of {} here{online}", c.here, count(c.all - c.online, "song"))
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
        let own = &self.own;
        self.offline.book.lists.retain(|l| !l.gone || own_id(&l.key).is_none_or(|n| own.get(n).is_some()));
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

    /// The user ordered this song: its file is never offered for deletion, whoever saved it.
    pub(super) fn offline_mine(&mut self, t: &Track) {
        if t.service == Service::YouTube && self.offline.book.yours.insert(t.id.clone()) {
            self.offline_marked();
        }
    }

    /// The same for the file that an order ended with. It may have been saved for a song with the same name.
    pub(super) fn offline_my_file(&mut self, p: &Path) {
        if self.offline.book.yours.insert(keep::path_key(p)) {
            self.offline_marked();
        }
    }

    fn offline_marked(&mut self) {
        let o = &mut self.offline;
        o.book.leave_yours();
        let book = &o.book;
        o.spare.retain(|(id, _)| book.got.contains_key(id));
        (o.changed, o.dirty) = (true, true);
    }

    /// The user deleted this playlist, so its songs aren't needed by it.
    pub(super) fn offline_removed(&mut self, id: u64) {
        let key = ListId::Own(id).key();
        if let Some(l) = self.offline.book.lists.iter_mut().find(|l| l.key == key) {
            l.gone = true;
            (self.offline.changed, self.offline.dirty) = (true, true);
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
        let n = c.all - c.online;
        let all = n.to_string();
        (n > 0 && !c.unknown).then(|| format!("{:>1$}/{all}", c.here, all.len()))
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
        press(OfflineJob::Page, c.map_or("Keep it offline, also the songs that come later".into(), |c| format!("Offline: {}", here(c))))
    }

    /// Everything that is kept offline, for the page of this PC.
    pub(super) fn offline_lists(&self) -> Vec<Row<'_>> {
        let o = &self.offline;
        let mut v: Vec<Row> = o.book.lists.iter().enumerate().filter(|(_, l)| !l.gone).map(|(i, l)| {
            let c = o.counts.get(&l.key).copied().unwrap_or_default();
            press(OfflineJob::Show(i), format!("{}: {}", cut(&l.name, 40), here(&c)))
        }).collect();
        if !v.is_empty() {
            v.insert(0, head("KEPT OFFLINE"));
            v.extend([self.offline_doing(), Row::Blank]);
        }
        let spare = self.offline_spare();
        if !spare.is_empty() {
            v.extend(spare);
            v.push(Row::Blank);
        }
        v
    }

    /// What happens now, or why nothing does.
    fn offline_doing(&self) -> Row<'_> {
        let o = &self.offline;
        if let Some(r) = o.run.as_ref().filter(|r| !r.stopped) {
            return Row::Note(format!("Saving {}: {}", cut(&r.track.title, 40), r.percent.map_or("starting".into(), |p| format!("{p}%"))));
        }
        let Some((t, _)) = &o.plan.next else {
            if self.clock < o.rest && !o.why.is_empty() {
                return Row::Warn(format!("{} {}", o.why, Wait::Rest(o.rest).say(self.clock)));
            }
            let waits = o.plan.counts.iter().any(|c| c.left > c.given_up);
            return Row::Note(if waits { "Songs that didn't work are tried again later." } else { "Nothing is left to save." }.into());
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
        let away = |c: &Count| (c.away > 0).then(|| Row::Warn(format!("{} on a drive that isn't connected.", if c.away == 1 { "1 song is".into() } else { format!("{} songs are", c.away) })));
        let Some(c) = o.counts.get(&id.key()) else {
            let c = &o.offer;
            v.push(Row::Note(format!("{name} has {}. {} here already.{}", count(c.all, "song"), if c.here == 1 { "1 is".into() } else { format!("{} are", c.here) }, online(c))));
            let free = o.facts.as_ref().and_then(|f| f.free);
            v.push(Row::Note(format!("{} to save: about {}. Free on that drive: {}.", count(c.left, "song"), keep::amount(c.bytes), free.map_or("...".into(), keep::amount))));
            v.push(Row::Note(format!("They go to {}.", o.folder)));
            v.extend(away(c));
            if free.is_some_and(|f| f < keep::ROOM + c.bytes) {
                v.push(Row::Warn("That is too much for this drive. Saving stops when less than 2 GB are free.".into()));
            }
            v.extend([
                Row::Note("Songs that come into it later are saved too, one after the other.".into()),
                Row::Blank,
                press(OfflineJob::No, "No, leave it as it is"),
                press(OfflineJob::Yes, "Yes, keep it offline"),
            ]);
            if c.left > 0 {
                v.push(press(OfflineJob::Titles, "Look through the titles first"));
            }
            v.push(Row::Blank);
            v.extend(self.offline_rules());
            return v;
        };
        v.push(Row::Note(format!("{name}: {}.", here(c))));
        v.extend(away(c));
        if let Some(l) = o.book.list(&id.key()) {
            if l.long {
                v.push(Row::Note("This playlist has more than 5,000 songs. TermiPlay only reads the first 5,000, so the others aren't saved.".into()));
            } else if l.cut {
                v.push(Row::Note("YouTube sent fewer songs than it names. Until it says the same again some hours later, nothing counts as taken out.".into()));
            }
        }
        v.push(self.offline_doing());
        if !self.set.saving.play_saved {
            v.push(Row::Warn("\"Play the file\" is off in Settings, so saved songs still need the internet.".into()));
        }
        // Nearly always there are none, and a long list isn't copied for nothing.
        let songs = if o.book.tries.is_empty() { Vec::new() } else { self.offline_songs(&id.key()).unwrap_or_default() };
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
        let spare = self.offline_spare();
        if !spare.is_empty() {
            v.push(Row::Blank);
            v.extend(spare);
        }
        v
    }

    /// What no playlist needs any more, and the question about it.
    fn offline_spare(&self) -> Vec<Row<'_>> {
        let o = &self.offline;
        let files = o.sure.as_ref().unwrap_or(&o.spare);
        let mut v = Vec::new();
        if !files.is_empty() {
            let n = files.len();
            v.push(Row::Head("NO LONGER NEEDED".into(), keep::amount(files.iter().map(|f| f.1.len).sum())));
            v.push(Row::Note("Saved for a playlist that was offline or had the song. None needs it now.".into()));
            v.extend(files.iter().take(5).map(|f| Row::Note(cut(&self.offline_name(f), 50))));
            if n > 5 {
                v.push(Row::Note(format!("And {} more.", n - 5)));
            }
            if o.sure.is_some() {
                v.extend([Row::Warn("They go to the Recycle Bin. Where a drive has none, they stay.".into()), press(OfflineJob::Leave, "No, leave them"), press(OfflineJob::Sure, format!("Yes, move {} to the Recycle Bin", count(n, "file")))]);
            } else {
                v.push(press(OfflineJob::Delete, format!("Move {} to the Recycle Bin", count(n, "file"))));
            }
            if n > 5 {
                v.push(press(OfflineJob::Doomed, "Look through the titles first"));
            }
        } else if o.held {
            v.push(head("NO LONGER NEEDED"));
            if let Some(f) = o.facts.as_ref().and_then(|f| f.unread.as_ref()) {
                v.push(Row::Note(format!("{f} couldn't be read at the start, so nothing is offered for deletion. Start TermiPlay again.")));
            } else if let Some(d) = self.offline_damage() {
                let (name, folder) = (d.path.file_name().unwrap_or_default().to_string_lossy(), d.path.parent().unwrap_or(&d.path).display());
                v.push(Row::Note(format!("A file with your playlists was damaged and set aside as {name} in {folder}. A song in it may be missing in your playlists now, so nothing is offered for deletion.")));
                v.push(press(OfflineJob::Trust, "My playlists are right, go on"));
            } else {
                v.push(Row::Note(format!("Nobody knows every song of {} now, so nothing is offered for deletion.", cut(&o.unsure, 40))));
            }
        }
        if !o.left.is_empty() && !v.is_empty() {
            v.push(Row::Warn(o.left.clone()));
        }
        v
    }

    /// A damaged file that may have had songs which were saved here.
    fn offline_damage(&self) -> Option<&keep::Damage> {
        let b = &self.offline.book;
        let oldest = b.got.values().map(|s| s.time).min().unwrap_or(0);
        self.offline.facts.as_ref()?.damage.as_ref().filter(|d| d.counts(oldest, b.trusted))
    }

    fn offline_name(&self, f: &(Arc<str>, Saved)) -> String {
        let known = self.downloads.iter().find(|d| d.0.service == Service::YouTube && d.0.id == f.0);
        known.map_or_else(|| f.1.path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), |d| d.0.title.to_string())
    }

    /// The titles one under the other. They are looked through, and esc goes back.
    pub(super) fn offline_titles(&self) -> Vec<Row<'_>> {
        let o = &self.offline;
        let mut v = vec![Row::Blank, Row::Note(o.folder.clone()), Row::Blank];
        v.extend(o.titles.iter().map(|t| Row::Note(cut(t, 50))));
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
        (self.offline.page, self.offline.sure) = (Some((id, name)), None);
        self.offline.folder = crate::save::folder(&self.set.saving).display().to_string();
        if !self.offline.away.is_empty() {
            // The drive may be there again.
            self.offline.searched = None;
        }
        self.offline_count();
        if self.mode != Mode::Offline {
            self.overlay(Mode::Offline);
        }
        self.sel[1] = self.rows(1).iter().position(Row::can).unwrap_or(0);
        self.fix(1);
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
                // One that can't be read has no shelf, and can still be taken out here.
                let id = self.shelves.iter().find(|f| f.id.key() == l.key).map(|f| f.id.clone());
                let id = id.or_else(|| own_id(&l.key).map(ListId::Own)).unwrap_or_else(|| ListId::YouTube(l.key.clone()));
                let name = l.name.clone();
                self.offline_page(id, name);
            }
            OfflineJob::Titles | OfflineJob::Doomed => {
                let o = &self.offline;
                let all = if j == OfflineJob::Titles { o.offer_titles.clone() } else { o.sure.as_ref().unwrap_or(&o.spare).iter().map(|f| self.offline_name(f)).collect() };
                self.offline.titles = all;
                self.offline.folder = crate::save::folder(&self.set.saving).display().to_string();
                self.overlay(Mode::OfflineTitles);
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
                for t in self.offline_songs(&key).unwrap_or_default() {
                    self.offline.book.tries.remove(&t.id);
                    self.offline.later.remove(&t.id);
                }
                (self.offline.rest, self.offline.row) = (0, 0);
                self.offline_edited();
                self.say("They are tried again, one after the other.");
            }
            OfflineJob::Trust => {
                let Some(time) = self.offline_damage().map(|d| d.time) else { return };
                self.offline.book.trusted = time;
                self.offline_edited();
            }
            OfflineJob::Delete | OfflineJob::Leave => {
                self.offline_count();
                let o = &mut self.offline;
                o.left.clear();
                o.sure = (j == OfflineJob::Delete && !o.spare.is_empty()).then(|| o.spare.clone());
                self.rows_moved();
                self.fix(1);
                let at = self.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Offline(OfflineJob::Leave | OfflineJob::Delete), ..)));
                self.sel[1] = at.unwrap_or(0);
                self.fix(1);
            }
            OfflineJob::Sure => {
                self.offline_count();
                // Those that were named, without what is needed again since.
                let mut files = self.offline.sure.take().unwrap_or_default();
                files.retain(|f| self.offline.spare.contains(f));
                if !files.is_empty() {
                    let needed = self.offline_needed();
                    let known = self.offline.book.lists.iter().filter(|l| !self.offline.counts.get(&l.key).is_none_or(|c| c.unknown)).map(|l| l.key.clone()).collect();
                    self.cmds.push(Cmd::Offline(Order::Delete(keep::Ask { files, needed, known, trusted: self.offline.book.trusted })));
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
            (one.tracks, one.looked) = (Arc::new(self.offline_songs(&key).unwrap_or_default()), self.clock);
            one.short = self.offline.cut.get(&key).copied();
            (one.cut, one.long) = (one.short.is_some(), self.offline.long.contains(&key));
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

    /// The songs that are in this list now. None when nobody knows, which isn't the same as none.
    fn offline_songs(&self, key: &str) -> Option<Vec<Track>> {
        if let Some(v) = self.offline_stored(key) {
            return Some(v);
        }
        let kept = self.offline.book.list(key);
        if let Some(n) = own_id(key) {
            return self.own.get(n).map(|p| p.tracks.clone()).or_else(|| kept.filter(|l| l.gone).map(|_| Vec::new()));
        }
        let list = self.shelves.iter().find(|f| f.id.key() == key).and_then(|f| self.kept_list(&f.id));
        list.or_else(|| (kept.is_none() && self.list.from == key && self.loading.is_none() && self.load_error.is_none()).then(|| self.list.tracks.clone()))
    }

    /// Every song that is needed here: by a list, by what the user keeps, and by what plays now or later.
    fn offline_needed(&self) -> HashSet<Arc<str>> {
        let s = self.session();
        let mut all = self.offline.plan.wanted.clone();
        let mut add = |t: &Track| if t.service == Service::YouTube { all.insert(t.id.clone()); };
        self.library.saved.iter().chain(self.own.all.iter().flat_map(|p| &p.tracks)).for_each(&mut add);
        // A list whose first song is still on its way counts too.
        let coming = self.pending.as_ref().and_then(|p| p.pick.as_ref()?.list());
        coming.into_iter().flat_map(|l| &l.tracks).for_each(&mut add);
        self.queue.returning().chain(self.now()).chain(self.pending.as_ref().map(|p| &p.track)).for_each(&mut add);
        let mut s = Some(&s);
        while let Some(part) = s {
            part.tracks().for_each(&mut add);
            s = part.work.as_deref();
        }
        all
    }

    /// Playlists made here that were there and are gone, such as by another window, were deleted; one that is back wasn't.
    fn offline_lists_seen(&mut self) {
        let o = &mut self.offline;
        for l in &mut o.book.lists {
            let Some(n) = own_id(&l.key) else { continue };
            let there = self.own.get(n).is_some();
            if there {
                o.seen.insert(l.key.clone());
            }
            let gone = !there && (l.gone || o.seen.contains(&l.key));
            o.changed |= gone != l.gone;
            l.gone = gone;
        }
    }

    fn offline_count(&mut self) {
        self.offline_lists_seen();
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
        let place = |id: &str| if o.away.contains(id) { Place::Away } else if files.contains_key(id) { Place::Here } else { Place::Missing };
        let ready = |id: &str| o.later.get(id).is_none_or(|l| l.1 <= self.clock || l.1 - self.clock > 2 * LONG_REST);
        let plan = keep::plan(&lists, place, ready, &o.book.tries, self.clock);
        let offer = o.page.as_ref().filter(|p| !keys.contains(&p.0.key())).map(|(id, name)| {
            let l = [songs(&id.key(), name)];
            let c = keep::plan(&l, place, |_| true, &Default::default(), self.clock).counts[0];
            let mut once = HashSet::new();
            let new = l[0].tracks.iter().flatten().filter(|t| t.service == Service::YouTube && place(&t.id) == Place::Missing && once.insert(&*t.id));
            (c, new.map(|t| if t.artist.is_empty() { t.title.to_string() } else { format!("{} - {}", t.title, t.artist) }).collect())
        });
        let whole = !plan.counts.iter().any(|c| c.unknown);
        // Files that only this feature saved and that no list needs. What else may need them is only asked when there are some.
        let mut spare: Vec<(Arc<str>, Saved)> = o.book.got.iter().filter(|(id, _)| !plan.wanted.contains(*id) && !o.away.contains(*id)).filter(|(id, s)| files.get(&***id).is_some_and(|d| *d.1 == *s.path)).map(|(id, s)| (id.clone(), s.clone())).collect();
        let trash: Vec<_> = o.book.began.iter().filter(|(id, _)| whole && !plan.wanted.contains(*id) && !o.book.yours.contains(*id) && o.run.as_ref().is_none_or(|r| r.track.id != **id)).map(|(id, f)| (id.clone(), f.clone())).collect();
        self.offline.plan = plan;
        self.offline.twins.clear();
        if !spare.is_empty() {
            let needed = self.offline_needed();
            spare.retain(|(id, _)| !needed.contains(id));
            // Other files by their name, each with its song if it is a download. Two ways can lead to one file, which only the drive knows.
            let mut names: HashMap<Arc<str>, Vec<(Arc<str>, Option<&Arc<str>>)>> = spare.iter().map(|(_, s)| (keep::file_name(&keep::path_key(&s.path)).into(), Vec::new())).collect();
            let mut add = |k: Arc<str>, id| if let Some(v) = names.get_mut(keep::file_name(&k)) { v.push((k, id)) };
            self.own.all.iter().flat_map(|p| &p.tracks).chain(&self.library.saved).filter(|t| t.service == Service::Local).for_each(|t| add(keep::path_key(Path::new(&*t.id)), None));
            self.downloads.iter().for_each(|d| add(keep::path_key(&d.1), Some(&d.0.id)));
            self.offline.book.yours.iter().filter(|y| y.contains('\\')).for_each(|y| add(y.clone(), None));
            let (apart, mut ask) = (&self.offline.apart, Vec::new());
            spare.retain(|(id, s)| {
                let k = keep::path_key(&s.path);
                let mut others: Vec<Arc<str>> = names[keep::file_name(&k)].iter().filter(|o| o.1 != Some(id)).map(|o| o.0.clone()).collect();
                others.sort();
                others.dedup();
                if others.is_empty() || apart.get(id) == Some(&others) {
                    return true;
                }
                if !others.contains(&k) {
                    ask.push((id.clone(), s.path.clone(), others));
                }
                false
            });
            self.offline.twins = ask;
        }
        let damaged = self.offline_damage().is_some();
        let o = &mut self.offline;
        let hole = o.plan.counts.iter().zip(&o.book.lists).find(|(c, l)| c.unknown || l.cut).map(|(_, l)| l.name.clone());
        let sure = hole.is_none() && !damaged && o.facts.as_ref().is_some_and(|f| f.unread.is_none());
        o.unsure = hole.unwrap_or_default();
        o.held = !sure && o.facts.is_some() && !spare.is_empty();
        if !sure {
            spare.clear();
            o.sure = None;
        }
        if whole {
            let tries = o.book.tries.len();
            o.book.tries.retain(|id, _| o.plan.wanted.contains(id));
            o.changed |= o.book.tries.len() != tries;
        }
        o.counts = keys.into_iter().zip(o.plan.counts.iter().copied()).collect();
        (o.offer, o.offer_titles) = offer.unwrap_or_default();
        (o.spare, o.trash, o.dirty, o.planned) = (spare, trash, false, self.t);
    }

    // ---- saving, one song after the other ----

    fn offline_wait(&self, size: u64) -> Option<Wait> {
        let o = &self.offline;
        // Songs from YouTube say when they need the connection, and the saver waits for them. Spotify's own player doesn't: it gets most of it, and all of it where it loads a song.
        let spotify = self.offline_spotify() && !(self.at >= START && self.now().is_some_and(|t| t.secs as f64 - self.at > END) && self.t >= o.stood);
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

    /// Spotify's own player has the connection.
    fn offline_spotify(&self) -> bool {
        self.sounding() && !self.borrowed && self.spotify_in() && self.now().is_some_and(|t| matches!(t.service, Service::Spotify | Service::Apple))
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
        let none = self.offline.book.lists.is_empty() && self.offline.book.got.is_empty() && self.offline.book.began.is_empty();
        let spotify = self.offline_spotify();
        if spotify && self.at >= START && self.at == self.offline.place {
            // It stands still although it plays: it needs all of the connection.
            self.offline.stood = self.t + MINUTE;
        }
        self.offline.place = self.at;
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
        if !self.offline.twins.is_empty() && self.offline.twins != self.offline.asked {
            self.offline_look();
        }
        self.offline_write();
        if self.offline.slow != spotify {
            self.offline.slow = spotify;
            self.cmds.push(Cmd::Offline(Order::Slow(spotify)));
        }
        if !self.offline.trash.is_empty() && self.t >= self.offline.clean_at {
            self.offline.clean_at = self.t + MINUTE;
            self.cmds.push(Cmd::Offline(Order::Clean(self.offline.trash.clone())));
        }
        let size = self.offline.plan.next.as_ref().map_or(0, |n| keep::size(&n.0));
        if let Some(r) = self.offline.run.as_ref() {
            if !self.offline.plan.wanted.contains(&r.track.id) || self.offline_wait(0).is_some() {
                self.offline_halt();
            }
        } else if self.offline.facts.is_some() && self.offline.searched.is_some() && self.t >= self.offline.next_at && self.offline_wait(size).is_none() {
            if let Some((track, list)) = self.offline.plan.next.clone() {
                self.items_n += 1;
                let n = self.items_n;
                let folder: Arc<Path> = crate::save::folder(&self.set.saving).into();
                if self.offline.book.began.insert(track.id.clone(), folder.clone()) != Some(folder) {
                    self.offline.changed = true;
                }
                self.offline.run = Some(Run { n, track: track.clone(), percent: None, stopped: false, saved: None });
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
                if let Some(one) = self.offline.book.lists.iter_mut().find(|o| o.key == *key && keep::fault(e) != Fault::Song) {
                    one.looked = self.clock.saturating_sub(RENEW - AGAIN);
                }
                return;
            }
        };
        let (now, long) = (self.clock, l.from == youtube::LONG);
        let was = self.offline.book.list(key).and_then(|l| l.short).or(self.offline.cut.get(key).copied());
        // The same answer some hours later: the songs that are missing can't be played, or are gone.
        let what = which(&l.tracks);
        let short = (l.from == youtube::CUT).then(|| was.filter(|w| w.0 == what && w.1 <= now).unwrap_or((what, now)));
        let cut = short.is_some_and(|s| now - s.1 < LATER);
        if let Some(s) = short { _ = self.offline.cut.insert(key.clone(), s) } else { _ = self.offline.cut.remove(key) }
        if long { _ = self.offline.long.insert(key.clone()) } else { _ = self.offline.long.remove(key) }
        let Some(one) = self.offline.book.lists.iter_mut().find(|o| o.key == *key && !o.tracks.is_empty() && !l.tracks.is_empty()) else { return };
        one.looked = self.clock;
        self.offline.changed = true;
        self.offline.dirty |= one.cut != cut;
        (one.cut, one.short, one.long) = (cut, short, long);
        let mut tracks = l.tracks.clone();
        if cut || long {
            // What didn't come isn't out of the list.
            let new: HashSet<&Arc<str>> = l.tracks.iter().map(|t| &t.id).collect();
            tracks.extend(one.tracks.iter().filter(|t| !new.contains(&t.id)).cloned());
        }
        if *one.tracks != tracks {
            one.tracks = Arc::new(tracks);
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
        let search = (turn || !o.book.got.is_empty()) && o.searched.is_none_or(|s| self.t - s > SEARCH);
        let files = search.then(|| {
            let known = self.downloads.iter().filter(|d| d.0.service == Service::YouTube && o.plan.wanted.contains(&d.0.id) && !o.book.got.contains_key(&d.0.id)).map(|d| (d.0.id.clone(), Arc::from(d.1.as_path()), None));
            known.chain(o.book.got.iter().map(|(k, s)| (k.clone(), s.path.clone(), Some(s.clone())))).collect()
        });
        let order = Order::Look { turn, files, stamp: o.stamp, twins: o.twins.clone() };
        self.offline.asked = self.offline.twins.clone();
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
            News::Saved(n, saved) => {
                if let Some(r) = a.offline.run.as_mut().filter(|r| r.n == n) {
                    r.saved = saved;
                }
            }
            News::Cleaned(ids) => {
                ids.iter().for_each(|id| _ = a.offline.book.began.remove(id));
                (a.offline.changed, a.offline.dirty) = (true, true);
            }
            News::Deleted(ids, left, why) => {
                let ids: HashSet<Arc<str>> = ids.into_iter().collect();
                a.downloads.retain(|d| d.0.service != Service::YouTube || !ids.contains(&d.0.id));
                a.offline.book.got.retain(|id, _| !ids.contains(id));
                a.offline.changed = true;
                a.refresh(ListId::Downloads);
                a.cmds.push(Cmd::SaveDownloads);
                a.offline_count();
                let done = format!("Moved {} to the Recycle Bin.", count(ids.len(), "file"));
                if left == 0 {
                    a.say(done);
                } else {
                    a.offline.left = format!("{} stayed. {why}", count(left, "file"));
                    a.warn(a.offline.left.clone());
                }
            }
        });
    }

    fn offline_facts(&mut self, mut f: Facts) {
        self.offline.looking = false;
        let (book, gone) = (f.book.take(), f.gone.take());
        let (away, other) = (std::mem::take(&mut f.away), std::mem::take(&mut f.other));
        self.offline.dirty |= self.offline.facts.as_ref().is_none_or(|was| was.damage != f.damage || was.unread != f.unread) || !f.apart.is_empty();
        self.offline.apart.extend(std::mem::take(&mut f.apart));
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
        let lost: HashMap<Arc<str>, Arc<Path>> = self.offline.book.got.iter().filter(|(id, _)| ![&gone, &away, &other].iter().any(|s| s.contains(*id)) && !has.contains(&***id)).map(|(id, s)| (id.clone(), s.path.clone())).collect();
        if !lost.is_empty() {
            let keys: Vec<String> = self.offline.book.lists.iter().map(|l| l.key.clone()).collect();
            let mut new: HashMap<Arc<str>, Track> = HashMap::new();
            for t in keys.iter().filter_map(|k| self.offline_songs(k)).flatten().filter(|t| t.service == Service::YouTube && lost.contains_key(&t.id)) {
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
        // Another file in its place is the user's.
        self.offline.book.got.retain(|id, _| !gone.contains(id) && !other.contains(id));
        self.offline.changed |= self.offline.book.got.len() != n;
        (self.offline.gone, self.offline.away, self.offline.dirty) = (gone, away, true);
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
                o.book.began.remove(&id);
                o.later.remove(&id);
                // A file that nobody looked at isn't offered later.
                if let Some(s) = r.saved.filter(|s| s.path == file && !o.book.is_yours(&id, &file)) {
                    o.book.got.insert(id.clone(), s);
                }
                (o.row, o.unsaved, o.changed) = (0, true, true);
                self.downloads.retain(|d| d.0 != r.track);
                self.downloads.insert(0, (r.track, path.clone()));
                self.refresh(ListId::Downloads);
                self.cmds.push(Cmd::Offline(Order::Here(id, file)));
            }
            State::Failed(why) => {
                o.why = why.clone();
                let fault = keep::fault(why);
                // The others come first, whatever it was.
                let l = o.later.entry(id.clone()).or_default();
                l.1 = self.clock + if fault == Fault::Slow { SHORT_REST } else { 2 * SHORT_REST };
                if fault == Fault::Slow {
                    l.0 += 1;
                }
                if fault == Fault::Song || l.0 >= SLOW {
                    o.later.remove(&id);
                    o.book.missed(&id, why, self.clock);
                    o.changed = true;
                }
                if fault == Fault::Else {
                    o.rest = self.clock + if why.contains("this network") { LONG_REST } else { SHORT_REST };
                } else {
                    o.row += 1;
                    if o.row >= 3 {
                        (o.row, o.rest) = (0, self.clock + LONG_REST);
                        o.why = "Three songs in a row didn't work.".into();
                    }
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
