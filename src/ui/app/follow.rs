//! Followed artists on the screen: what is new from them on Home, the page with all of them, and when the next one is looked at.
use super::*;
use crate::follow::{Artist, Change, Choice, Follows, MOST, News, Order, Release, Who};
use std::collections::HashMap;

/// New things on Home, and on the page of the artists.
const FEW: usize = 5;
const MANY: usize = 60;
/// Milliseconds after the start, between two artists, between two when somebody waits for it, and after something went wrong.
const START: f64 = 30_000.0;
const REST: f64 = 20_000.0;
const SHORT: f64 = 4_000.0;
const LATER: f64 = 60.0 * 60_000.0;
/// So long until it is tried again when the PC runs on its battery, or nobody is due.
const WAIT: f64 = 5.0 * 60_000.0;
/// What was on the screen for less than this wasn't seen.
const GLANCE: f64 = 1_500.0;
const DAY: i64 = 24 * 60 * 60;
/// After so many failures one after the other there is no sense in asking for the next artist.
const ENOUGH: usize = 3;
/// Songs of which it is remembered who sings them.
const SONGS: usize = 200;

/// Somebody wants to know now what is new.
#[derive(Default)]
struct Hunt {
    found: usize,
    /// Who had their turn, and what went wrong: whose page first, and why.
    done: Vec<String>,
    wrong: usize,
    first: Option<(String, String)>,
    /// Failures since the last page that could be read.
    row: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FollowJob {
    /// The page of the followed artists.
    Open,
    /// The same, from under what is new on Home.
    All,
    /// Who sings the song in the song's menu.
    Song,
    /// What was typed into the search, and the channel that is open.
    Typed,
    Channel,
    Find,
    Now,
    ByItself,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FollowRow {
    /// An album, or a single with more than one song.
    News(usize),
    Artist(usize),
    Choice(usize),
}

pub struct Artists {
    pub all: Follows,
    /// What is new, newest first: the artist and the place in their news.
    order: Vec<(usize, usize)>,
    /// What Home shows of it. It changes only when Home is opened, so that nothing moves under the mouse.
    home: Vec<String>,
    /// What is on the screen and isn't seen yet, and since when; the last tick; and what keeps its mark until the page is left.
    shown: (Vec<String>, f64),
    then: f64,
    lit: Vec<String>,
    /// Artists with something new that nobody was told about yet.
    told: Vec<String>,
    /// Who sings a song, by their ids, as far as YouTube Music or the listener said so; and the song that is asked about.
    sings: HashMap<String, Vec<String>>,
    about: Option<String>,
    /// Changes of this window that aren't known to be in the file.
    left: Vec<Change>,
    sent: bool,
    unkept: bool,
    /// When somebody may be looked at again.
    next: f64,
    busy: bool,
    hunt: Option<Hunt>,
    waits: Option<&'static str>,
    /// Whose page couldn't be read last, and why.
    failed: Option<(String, String)>,
    /// The question who is meant, and its answer.
    asked: u32,
    pub who: Option<Result<Who, String>>,
    /// Seconds from world time to the time here.
    pub zone: i64,
}

impl Default for Artists {
    fn default() -> Artists {
        Artists { all: Follows::default(), order: Vec::new(), home: Vec::new(), shown: (Vec::new(), 0.0), then: 0.0, lit: Vec::new(), told: Vec::new(), sings: HashMap::new(), about: None, left: Vec::new(), sent: false, unkept: false, next: START, busy: false, hunt: None, waits: None, failed: None, asked: 0, who: None, zone: 0 }
    }
}

impl Artists {
    /// From the file, at the start.
    pub fn new(mut all: Follows) -> Artists {
        all.tidy();
        let mut a = Artists { all, ..Artists::default() };
        a.sort();
        a.open_home();
        a
    }

    fn open_home(&mut self) {
        self.home = (0..self.order.len().min(FEW)).filter_map(|n| Some(self.news(n)?.1.id.clone())).collect();
    }

    fn sort(&mut self) {
        self.all.artists.sort_by_cached_key(|a| a.name.to_lowercase());
        self.order = self.all.artists.iter().enumerate().flat_map(|(i, a)| (0..a.news.len()).map(move |n| (i, n))).collect();
        self.order.sort_by_key(|&(i, n)| std::cmp::Reverse(self.all.artists[i].news[n].found));
        // What two of them made together is there once.
        let mut had = HashSet::new();
        self.order.retain(|&(i, n)| had.insert(self.all.artists[i].news[n].id.as_str()));
        self.order.truncate(MANY);
    }

    pub fn news(&self, n: usize) -> Option<(&Artist, &Release)> {
        let &(i, n) = self.order.get(n)?;
        let a = self.all.artists.get(i)?;
        Some((a, a.news.get(n)?))
    }

    pub fn choice(&self, i: usize) -> Option<&Choice> {
        self.who.as_ref()?.as_ref().ok()?.all.get(i)
    }

    /// Whether something new waits until Home is opened again.
    pub fn held(&self) -> bool {
        (0..self.order.len().min(FEW)).filter_map(|n| self.news(n)).any(|(_, r)| self.unseen(&r.id) && !self.home.contains(&r.id))
    }

    /// Whether somebody to choose from is followed already.
    pub fn follows(&self, i: usize) -> bool {
        self.choice(i).is_some_and(|c| self.all.get(&c.id).is_some())
    }

    /// The same thing can be there for two artists.
    fn copies(&self, id: &str) -> impl Iterator<Item = (&Artist, &Release)> {
        self.all.artists.iter().filter_map(move |a| Some((a, a.news.iter().find(|r| r.id == id)?)))
    }

    fn unseen(&self, id: &str) -> bool {
        self.copies(id).all(|(_, r)| !r.seen)
    }

    /// Whether it is marked as new. What was seen keeps its mark until the page is left.
    pub fn is_new(&self, n: usize) -> bool {
        self.news(n).is_some_and(|(_, r)| self.unseen(&r.id) || self.lit.contains(&r.id))
    }

    /// The artists of a song that are followed, and how many sing it. Only ids count: others may have the same name.
    fn singers(&self, t: &Track) -> (Vec<&Artist>, usize) {
        if let Some(all) = self.sings.get(&*t.id) {
            return (all.iter().filter_map(|i| self.all.get(i)).collect(), all.len());
        }
        // A new single that came from their own page.
        let name = t.artist.to_lowercase();
        let one = self.all.artists.iter().find(|a| a.name.to_lowercase() == name && a.news.iter().any(|r| r.song.as_ref().is_some_and(|s| s.id == t.id)));
        (one.into_iter().collect(), 1)
    }

    fn remember(&mut self, song: String, by: Vec<String>) {
        if self.sings.len() >= SONGS {
            self.sings.clear();
        }
        self.sings.insert(song, by);
    }

    /// What must still be written when the window closes.
    pub fn left(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.left)
    }
}

/// "Single, 2026".
fn about(r: &Release) -> String {
    if r.year == 0 { r.kind.clone() } else { format!("{}, {}", r.kind, r.year) }
}

impl App {
    // ---- rows ----

    fn follow_new(&self, n: usize) -> Option<Row<'_>> {
        let r = self.artists.news(n)?.1;
        Some(r.song.as_ref().map_or(Row::Follow(FollowRow::News(n)), |t| Row::Song(t, From::News(n))))
    }

    /// Its part of Home; nothing while nothing is new. What comes while Home is open waits until it is opened again.
    pub(super) fn follow_home(&self) -> Vec<Row<'_>> {
        let a = &self.artists;
        let at = |id: &String| (0..a.order.len()).find(|n| a.news(*n).is_some_and(|(_, r)| r.id == *id));
        let new: Vec<_> = a.home.iter().filter_map(at).filter_map(|n| self.follow_new(n)).collect();
        if new.is_empty() {
            return new;
        }
        let mut o = vec![Row::Head("NEW FROM YOUR ARTISTS".into(), String::new())];
        o.extend(new);
        o.extend([Row::Do(Job::Follow(FollowJob::All), "Everything new from them".into(), None), Row::Blank]);
        o
    }

    /// The way to the page, at the end of Home.
    pub(super) fn follow_link(&self) -> Row<'_> {
        Row::Do(Job::Follow(FollowJob::Open), "Artists you follow".into(), None)
    }

    pub(super) fn follow_rows(&self) -> Vec<Row<'_>> {
        let go = |j, t: String| Row::Do(Job::Follow(j), t, None);
        let a = &self.artists;
        let n = a.all.artists.len();
        let mut o = Vec::new();
        if !a.order.is_empty() {
            o.push(Row::Head("NEW FROM YOUR ARTISTS".into(), String::new()));
            o.extend((0..a.order.len()).filter_map(|n| self.follow_new(n)));
            o.push(Row::Blank);
        }
        o.push(Row::Head("ARTISTS YOU FOLLOW".into(), if n > 0 { format!("{n} of {MOST}") } else { String::new() }));
        o.extend((0..n).map(|i| Row::Follow(FollowRow::Artist(i))));
        if n == 0 {
            o.push(Row::Note("None yet. Find one here, or press o on a song and choose to follow its artist. New singles, EPs and albums are then shown on Home.".into()));
        } else {
            o.push(Row::Note("Enter opens their newest. x stops following.".into()));
        }
        o.extend([Row::Blank, go(FollowJob::Find, "Find an artist to follow".into())]);
        if n > 0 {
            o.push(go(FollowJob::Now, "Look for new music now".into()));
            o.push(go(FollowJob::ByItself, format!("Look by itself once a day: {}", if a.all.by_itself { "on" } else { "off" })));
            o.push(if a.hunt.is_some() {
                Row::Note("Looking, one artist after the other...".into())
            } else if let Some((who, e)) = &a.failed {
                Row::Warn(format!("The page of {who} couldn't be read: {e}"))
            } else if let Some(w) = a.waits.filter(|_| a.all.by_itself) {
                Row::Note(format!("It waits, because {w}."))
            } else {
                Row::Note("YouTube Music is asked, without an account.".into())
            });
        }
        o
    }

    pub(super) fn which_rows(&self) -> Vec<Row<'_>> {
        match &self.artists.who {
            None => vec![Row::Blank, Row::Note("Looking for the artist on YouTube Music...".into())],
            Some(Err(e)) => vec![Row::Blank, Row::Warn(e.clone()), Row::Do(Job::Follow(FollowJob::Find), "Try another name".into(), None)],
            Some(Ok(w)) => {
                let mut o = vec![Row::Blank, Row::Note(if w.all.len() == 1 && self.artists.follows(0) { "You follow this artist already." } else if w.exact { "Choose who to follow:" } else { "Nobody has exactly this name. Is it one of these?" }.into()), Row::Blank];
                o.extend((0..w.all.len()).map(|i| Row::Follow(FollowRow::Choice(i))));
                o
            }
        }
    }

    /// The line in the menu of a song.
    pub(super) fn follow_song_row(&self, t: &Track) -> Option<Row<'_>> {
        // That is nobody.
        if matches!(t.artist.trim().to_lowercase().as_str(), "various artists" | "various") {
            return None;
        }
        let who = if t.artist.trim().is_empty() { "the artist of this song".into() } else { cut(&t.artist, 40) };
        let (all, of) = self.artists.singers(t);
        let text = match &all[..] {
            [] => format!("Follow {who}"),
            [a] if of == 1 => format!("Stop following {}", cut(&a.name, 40)),
            _ => format!("Follow or stop following {who}"),
        };
        Some(Row::Do(Job::Follow(FollowJob::Song), text, None))
    }

    /// The line under the results of a search. It waits for them, so that enter can't mean it by mistake.
    pub(super) fn follow_typed_row(&self) -> Option<Row<'_>> {
        let f = &self.found[slot(Service::YouTube)];
        (matches!(f.songs, Some(Ok(_))) && !f.hint).then(|| Row::Do(Job::Follow(FollowJob::Typed), format!("Follow an artist called {}", cut(self.text.trim(), 40)), None))
    }

    /// While typing, enter means this line only when there were songs to choose instead.
    pub(super) fn follow_typed(&self) -> bool {
        let rows = self.rows(1);
        matches!(rows.get(self.sel[1]), Some(Row::Do(Job::Follow(_), ..))) && rows.iter().any(|r| matches!(r, Row::Song(..)))
    }

    /// What a row is about, for the cursor to stay on it.
    pub(super) fn follow_same(&self, r: FollowRow, i: usize) -> Same {
        match r {
            FollowRow::News(n) => self.artists.news(n).map_or(Same::Other(i), |(_, r)| Same::Shelf(format!("new {}", r.id))),
            FollowRow::Artist(n) => self.artists.all.artists.get(n).map_or(Same::Other(i), |a| Same::Shelf(format!("artist {}", a.id))),
            FollowRow::Choice(_) => Same::Other(i),
        }
    }

    // ---- what enter does ----

    pub(super) fn follow_enter(&mut self, r: FollowRow) {
        match r {
            FollowRow::News(n) => {
                if let Some((_, r)) = self.artists.news(n) {
                    let (id, name) = (r.id.clone(), r.name.clone());
                    self.follow_used(n);
                    self.open_guest_list(Service::YouTube, ListId::YouTube(id), name);
                }
            }
            FollowRow::Artist(i) => match self.artists.all.artists.get(i).map(|a| (cut(&a.name, 40), a.last.clone())) {
                Some((_, Some(r))) => self.open_guest_list(Service::YouTube, ListId::YouTube(r.id), r.name),
                Some((name, None)) => self.say(format!("Nothing by {name} is known yet.")),
                None => {}
            },
            FollowRow::Choice(i) => {
                if let Some(c) = self.artists.choice(i).cloned() {
                    self.close_overlay();
                    // Of several with one name, this one sings the song. Those with other names sing it too, unless they only came close.
                    if let Some(song) = self.artists.about.take() {
                        let with = match &self.artists.who {
                            Some(Ok(w)) if w.exact => w.all.iter().filter(|o| o.id == c.id || o.name.to_lowercase() != c.name.to_lowercase()).map(|o| o.id.clone()).collect(),
                            _ => vec![c.id.clone()],
                        };
                        self.artists.remember(song, with);
                    }
                    if self.artists.all.get(&c.id).is_some() { self.unfollow(&c.id) } else { self.follow_start(&c) }
                }
            }
        }
    }

    pub(super) fn follow_job(&mut self, j: FollowJob) {
        match j {
            FollowJob::Open | FollowJob::All => self.overlay(Mode::Artists),
            FollowJob::Song => {
                let Some(t) = self.adding.first().cloned() else { return };
                self.close_overlay();
                let one = match self.artists.singers(&t) {
                    (all, 1) => all.first().map(|a| a.id.clone()),
                    _ => None,
                };
                match one {
                    Some(id) => self.unfollow(&id),
                    None => {
                        let song = t.id.to_string();
                        self.follow_ask(|n| Order::Who(n, t));
                        self.artists.about = Some(song);
                    }
                }
            }
            FollowJob::Typed => {
                let name = self.text.trim().to_string();
                self.follow_ask(|n| Order::Named(n, name));
            }
            FollowJob::Channel => {
                let name = self.tube.channel().trim_end_matches(" - Topic").to_string();
                self.follow_ask(|n| Order::Named(n, name));
            }
            FollowJob::Find => self.ask(Ask::Artist),
            FollowJob::Now => {
                if self.artists.hunt.is_some() {
                    return;
                }
                if self.artists.all.next(self.clock, true).is_none() {
                    return self.say("Everybody was looked at in the last 20 hours. New music rarely comes twice a day.");
                }
                let a = &mut self.artists;
                (a.hunt, a.failed, a.next) = (Some(Hunt::default()), None, self.t);
                self.say("Looking for new music...");
            }
            FollowJob::ByItself => {
                let on = !self.artists.all.by_itself;
                self.follow_change(Change::ByItself(on));
                self.artists.next = self.t + SHORT;
                self.say(if on { "New music is looked for once a day." } else { "It only looks when you ask for it." });
            }
        }
    }

    pub(super) fn follow_named(&mut self, name: String) {
        self.follow_ask(|n| Order::Named(n, name));
    }

    fn follow_ask(&mut self, o: impl FnOnce(u32) -> Order) {
        self.artists.asked += 1;
        (self.artists.who, self.artists.about) = (None, None);
        if self.mode != Mode::Which {
            self.overlay(Mode::Which);
        }
        self.top();
        let n = self.artists.asked;
        self.cmds.push(Cmd::Follow(o(n)));
    }

    fn follow_start(&mut self, c: &Choice) {
        let name = cut(&c.name, 40);
        if self.artists.all.get(&c.id).is_some() {
            return self.say(format!("You follow {name} already."));
        }
        if self.artists.all.artists.len() >= MOST {
            return self.warn(format!("You follow {MOST} artists, and that is the most. Stop following one first."));
        }
        self.follow_change(Change::Follow(Box::new(Artist::new(&c.id, &c.name))));
        self.undo.push(Step::Followed(c.id.clone()));
        // What is there today has to be known before something can be new.
        self.artists.next = self.t;
        let who = if c.about.is_empty() { name } else { format!("{name} ({})", c.about) };
        self.say(format!("You follow {who} now. New music is shown on Home. Press u to undo."));
    }

    fn unfollow(&mut self, id: &str) {
        let Some(a) = self.artists.all.get(id).cloned() else { return };
        self.follow_change(Change::Unfollow(id.into()));
        self.say(format!("You no longer follow {}. Press u to undo.", cut(&a.name, 40)));
        self.undo.push(Step::Unfollowed(Box::new(a)));
    }

    pub(super) fn follow_back(&mut self, a: Box<Artist>) {
        let name = cut(&a.name, 40);
        if self.artists.all.get(&a.id).is_none() && self.artists.all.artists.len() >= MOST {
            return self.warn(format!("You follow {MOST} artists, and that is the most."));
        }
        self.follow_change(Change::Follow(a));
        self.say(format!("You follow {name} again."));
    }

    pub(super) fn follow_undone(&mut self, id: String) {
        self.follow_change(Change::Unfollow(id));
        self.say("You don't follow them any more.");
    }

    /// x, or the cross, on an artist.
    pub(super) fn follow_drop(&mut self) -> bool {
        let id = match self.rows(1).get(self.sel[1]) {
            Some(&Row::Follow(FollowRow::Artist(i))) if self.focus == 1 => self.artists.all.artists.get(i).map(|a| a.id.clone()),
            _ => return false,
        };
        id.into_iter().for_each(|id| self.unfollow(&id));
        true
    }

    // ---- seen ----

    fn follow_saw(&mut self, which: &[String]) {
        let a = &self.artists;
        let all: Vec<_> = which.iter().flat_map(|id| a.copies(id)).filter(|(_, r)| !r.seen).map(|(a, r)| (a.id.clone(), r.id.clone())).collect();
        if !all.is_empty() {
            self.follow_change(Change::Seen(all));
        }
    }

    /// Opened or played: it isn't new any more.
    fn follow_used(&mut self, n: usize) {
        let Some(id) = self.artists.news(n).map(|(_, r)| r.id.clone()) else { return };
        self.artists.lit.retain(|l| *l != id);
        self.follow_saw(&[id]);
    }

    fn follow_here(&self) -> bool {
        matches!(self.mode, Mode::Page(Page::Home) | Mode::Artists)
    }

    /// What is new and really on the screen, not yet seen. In a narrow window the lyrics or the queue can be there instead.
    fn follow_shown(&self) -> Vec<String> {
        let drawn = self.follow_here() && !self.wide && !self.small() && self.slots().iter().any(|s| s.0 == 1);
        if !drawn || !(0..self.artists.order.len()).any(|n| self.artists.news(n).is_some_and(|(_, r)| self.artists.unseen(&r.id))) {
            return Vec::new();
        }
        let rows = self.rows(1);
        let at = self.offsets(&rows).0;
        let view = self.off[1]..self.off[1] + self.lines(1);
        rows.iter().zip(at).filter(|(_, at)| view.contains(at)).filter_map(|(r, _)| match r {
            Row::Song(_, From::News(n)) | Row::Follow(FollowRow::News(n)) => Some(&self.artists.news(*n)?.1.id),
            _ => None,
        }).filter(|id| self.artists.unseen(id)).cloned().collect()
    }

    /// What stays on the screen for a moment has been seen. Something else on it starts that moment again.
    fn follow_glance(&mut self, before: f64) {
        let ids = self.follow_shown();
        if ids != self.artists.shown.0 {
            self.artists.shown = (ids, before);
        }
        if !self.artists.shown.0.is_empty() && self.t - self.artists.shown.1 >= GLANCE {
            let ids = std::mem::take(&mut self.artists.shown.0);
            self.artists.lit.extend(ids.iter().cloned());
            self.follow_saw(&ids);
        }
    }

    /// Home or the page of the artists is left.
    pub(super) fn follow_seen(&mut self) {
        self.follow_glance(self.t);
        self.artists.shown = (Vec::new(), self.t);
        if self.follow_here() {
            self.artists.lit.clear();
        }
    }

    /// A page was opened, or something over it was closed. Home then shows what came in the meantime.
    pub(super) fn follow_open(&mut self) {
        if self.mode == Mode::Page(Page::Home) {
            self.follow_hold(Artists::open_home);
        }
    }

    /// Tell who has something new, as soon as no other message is there.
    fn follow_tell(&mut self) {
        if self.mode == Mode::Page(Page::Home) && !self.artists.held() {
            // It is there already.
            self.artists.told.clear();
        }
        if self.artists.told.is_empty() || !self.msg.is_empty() {
            return;
        }
        let all = std::mem::take(&mut self.artists.told);
        let who = match &all[..] {
            [a] => a.clone(),
            [a, b] => format!("{a} and {b}"),
            [a, rest @ ..] => format!("{a} and {} others", rest.len()),
            [] => return,
        };
        self.say(format!("New from {who}. {}", if self.mode == Mode::Page(Page::Home) { "Press H to show it." } else { "It is on Home." }));
    }

    /// A song of them is chosen to play; the other new songs follow it.
    pub(super) fn follow_list(&self, n: usize) -> Option<(Arc<List>, usize)> {
        let songs = |to: usize| (0..to).filter_map(|n| self.artists.news(n)?.1.song.clone());
        self.artists.news(n)?.1.song.as_ref()?;
        Some((self.shared(List { from: "new from artists".into(), name: "New from your artists".into(), tracks: songs(self.artists.order.len()).collect() }), songs(n).count()))
    }

    pub(super) fn follow_pick(&mut self, n: usize) -> Option<Pick> {
        let (l, i) = self.follow_list(n)?;
        self.follow_used(n);
        self.queue.pick_in_list(&l, i)
    }

    /// The program closes: what still has to be written.
    pub fn follow_close(&mut self) -> Vec<Change> {
        self.follow_seen();
        self.artists.left()
    }

    // ---- the file, and looking ----

    fn follow_change(&mut self, c: Change) {
        self.follow_hold(|a| a.all.make(&c));
        self.artists.left.push(c);
        self.follow_send();
    }

    /// One after the other, so that they come into the file in this order.
    fn follow_send(&mut self) {
        if !self.artists.left.is_empty() && !std::mem::replace(&mut self.artists.sent, true) {
            self.cmds.push(Cmd::Follow(Order::Keep(self.artists.left.clone())));
        }
    }

    /// Something changed that nobody did here. When that moves rows, a click that was meant for the rows before does nothing.
    fn follow_kept(&mut self, f: impl FnOnce(&mut Artists)) {
        let rows = |a: &App| if a.follow_here() { a.rows(1).iter().enumerate().map(|(i, r)| a.same_of(r, i)).collect() } else { Vec::new() };
        let was = rows(self);
        self.follow_hold(f);
        if rows(self) != was {
            self.rows_moved();
        }
    }

    /// Rows come and go; the cursor stays on its row, and that row on its line.
    fn follow_hold(&mut self, f: impl FnOnce(&mut Artists)) {
        let here = self.follow_here();
        let line = |a: &App| a.offsets(&a.rows(1)).0.get(a.sel[1]).copied().unwrap_or(0) as isize;
        let was = if here { line(self) - self.off[1] as isize } else { 0 };
        self.held(1, |a| {
            f(&mut a.artists);
            a.artists.sort();
        });
        if here && self.off[1] > 0 {
            self.off[1] = (line(self) - was).max(0) as usize;
            self.fix(1);
        }
    }

    pub(super) fn follow_news_in(&mut self, n: News) {
        match n {
            News::Kept(f, n) => {
                let a = &mut self.artists;
                a.left.drain(..n.min(a.left.len()));
                if n > 0 {
                    (a.sent, a.unkept) = (false, false);
                }
                let left = a.left.clone();
                self.follow_kept(|a| {
                    a.all = *f;
                    left.iter().for_each(|c| a.all.make(c));
                });
                self.follow_send();
            }
            News::Unkept(e) => {
                self.artists.sent = false;
                // It is tried again, but told only once.
                if !std::mem::replace(&mut self.artists.unkept, true) {
                    self.warn(e);
                }
            }
            News::Waits(why) => {
                let a = &mut self.artists;
                (a.busy, a.waits, a.next) = (false, Some(why), self.t + WAIT);
            }
            News::Looked(id, r) => self.follow_looked(&id, r),
            News::Who(n, r) => {
                // Somebody who closed the question doesn't want it any more.
                if n != self.artists.asked || self.mode != Mode::Which || self.artists.who.is_some() {
                    return;
                }
                // The page closes, or its rows come, without anybody having done it.
                self.rows_moved();
                if let Ok(Who { all, exact: true }) = &r {
                    if let Some(song) = self.artists.about.clone() {
                        self.artists.remember(song, all.iter().map(|c| c.id.clone()).collect());
                    }
                    if let [one] = &all[..] && self.artists.all.get(&one.id).is_none() {
                        let one = one.clone();
                        self.close_overlay();
                        return self.follow_start(&one);
                    }
                }
                self.artists.who = Some(r);
                self.top();
            }
        }
    }

    fn follow_looked(&mut self, id: &str, r: Result<Option<usize>, String>) {
        let name = self.artists.all.get(id).map_or("somebody".into(), |a| if a.name.is_empty() { "somebody".into() } else { cut(&a.name, 40) });
        let t = self.t;
        let a = &mut self.artists;
        (a.busy, a.waits) = (false, None);
        if let Some(h) = &mut a.hunt {
            h.done.push(id.into());
            a.next = t + SHORT;
            match &r {
                Ok(n) => (h.found, h.row) = (h.found + n.unwrap_or(0), 0),
                Err(e) => {
                    (h.wrong, h.row) = (h.wrong + 1, h.row + 1);
                    h.first.get_or_insert((name.clone(), e.clone()));
                }
            }
        } else {
            (a.failed, a.next) = (None, t + if r.is_ok() { REST } else { LATER });
        }
        match r {
            Ok(Some(1..)) => {
                if a.hunt.is_some() {
                    self.msg.clear();
                }
                self.artists.told.retain(|n| *n != name);
                self.artists.told.push(name);
                self.follow_tell();
            }
            Ok(_) => {}
            Err(e) => a.failed = Some((name, e)),
        }
        if self.artists.hunt.as_ref().is_some_and(|h| h.row >= ENOUGH) {
            self.follow_hunted();
        }
    }

    /// Everybody had their turn, or it makes no sense to go on.
    fn follow_hunted(&mut self) {
        let Some(h) = self.artists.hunt.take() else { return };
        match h.first {
            Some((who, e)) => {
                let all = if h.wrong > 1 { format!("{} pages couldn't be read, the first is that of {who}: {e}", h.wrong) } else { format!("The page of {who} couldn't be read: {e}") };
                self.artists.failed = Some((who, e));
                self.warn(all);
            }
            None if h.found == 0 => self.say("Nothing new from your artists."),
            None => {}
        }
    }

    /// Asked with every picture: the time first.
    pub(super) fn follow_tick(&mut self) {
        let before = std::mem::replace(&mut self.artists.then, self.t);
        self.follow_glance(before);
        self.follow_tell();
        if self.t < self.artists.next || self.artists.busy {
            return;
        }
        self.follow_send();
        let a = &mut self.artists;
        let who = match &a.hunt {
            // One that fails doesn't hold up the others.
            Some(h) => a.all.next_of(self.clock, true, &|id| !h.done.iter().any(|d| d == id)).map(|w| (w.id.clone(), true)),
            None => a.all.next(self.clock, false).map(|w| (w.id.clone(), w.asked == 0)).filter(|w| w.1 || a.all.by_itself),
        };
        let Some((id, by_hand)) = who else {
            a.next = self.t + WAIT;
            return self.follow_hunted();
        };
        a.busy = true;
        self.cmds.push(Cmd::Follow(Order::Look(id, by_hand)));
    }

    /// When an artist was last looked at, for their row, in days as they are here.
    pub fn follow_when(&self, a: &Artist) -> String {
        let day = |secs: u64| (secs as i64).saturating_add(self.artists.zone).div_euclid(DAY);
        match day(self.clock) - day(a.looked) {
            _ if a.looked == 0 => "not yet".into(),
            ..=0 => "today".into(),
            1 => "yesterday".into(),
            n => format!("{n} days ago"),
        }
    }

    pub fn follow_last(a: &Artist) -> String {
        a.last.as_ref().map_or(String::new(), |r| format!("{} ({})", r.name, about(r)))
    }

    pub fn follow_by(a: &Artist, r: &Release) -> String {
        format!("{} · {}", a.name, about(r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::follow::{Page as Seen, tests::{NOW, followed, id, page, song}};
    use crate::ui::draw::draw;

    const DAY: u64 = super::DAY as u64;

    fn app() -> App {
        let mut a = App::new(Settings::default(), Library { saved: vec![Track { artist: "Nirvana".into(), ..song("flSkZ95XJ3E") }], ..Library::default() }, 7);
        a.resize(160, 42);
        a.clock = NOW;
        a.hear(Event::Explore(None, Err("No connection.".into())));
        a.show_page(Page::Home);
        a.cmds.clear();
        a
    }
    fn pass(a: &mut App, ms: f64) {
        a.advance(ms, &[0.0; BANDS]);
    }
    /// What was asked of the rest of the program about artists.
    fn orders(a: &mut App) -> Vec<Order> {
        std::mem::take(&mut a.cmds).into_iter().filter_map(|c| if let Cmd::Follow(o) = c { Some(o) } else { None }).collect()
    }
    /// The file, as the worker would keep it.
    fn write(a: &mut App, file: &mut Follows) {
        for o in orders(a) {
            if let Order::Keep(all) = o {
                all.iter().for_each(|c| file.make(c));
                a.hear(Event::Follow(News::Kept(Box::new(file.clone()), all.len())));
            }
        }
    }
    fn choose(a: &mut App, text: &str) {
        pass(a, 600.0);
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(_, t, _) if t.contains(text))).unwrap_or_else(|| panic!("no row {text}"));
        a.key(Key::Enter);
    }
    fn screen(a: &App) -> String {
        let s = draw(a, false);
        (0..a.h).map(|y| s.row(y) + "\n").collect()
    }
    fn who(all: &[(u32, &str)]) -> Result<Who, String> {
        Ok(Who { all: all.iter().map(|(n, name)| Choice { id: id(*n), name: name.to_string(), about: "5 subscribers".into() }).collect(), exact: true })
    }
    fn look(f: &mut Follows, n: u32, at: u64, p: Seen) {
        f.make(&Change::Looked(id(n), at, p));
    }
    /// Two are followed, and one of them has two new singles: the newer one is a song.
    fn with_news(a: &mut App) -> Follows {
        let f = arrive(a);
        if a.mode == Mode::Page(Page::Home) {
            a.show_page(Page::Home);
        }
        f
    }
    fn arrive(a: &mut App) -> Follows {
        let mut f = Follows { artists: vec![followed(1, &page(true, &[("A", 2026)])), followed(2, &page(true, &[("X", 1979)]))], by_itself: true };
        f.artists[1].name = "Abba".into();
        let mut p = page(true, &[("New song", 2027), ("New single", 2027), ("A", 2026)]);
        p.shelves[0].all[0].song = Some(song("dQw4w9WgXcQ"));
        look(&mut f, 1, NOW, p);
        a.hear(Event::Follow(News::Kept(Box::new(f.clone()), 0)));
        f
    }

    #[test]
    fn from_a_song_to_home() {
        let mut a = app();
        let mut file = Follows::default();
        assert!(screen(&a).contains("Artists you follow") && !screen(&a).contains("NEW FROM"));
        a.open_list(0);
        a.key(Key::Char('o'));
        choose(&mut a, "Follow Nirvana");
        assert!(a.mode == Mode::Which && matches!(&orders(&mut a)[..], [Order::Who(1, t)] if &*t.id == "flSkZ95XJ3E") && screen(&a).contains("Looking for the artist"));
        a.hear(Event::Follow(News::Who(1, who(&[(1, "Nirvana")]))));
        assert!(a.mode == Mode::List && a.msg.contains("You follow Nirvana (5 subscribers) now") && a.adding.is_empty(), "{}", a.msg);
        write(&mut a, &mut file);
        assert!(file.artists.len() == 1 && a.artists.left.is_empty());
        // The page is read at once, to know what was there before.
        pass(&mut a, 30.0);
        assert_eq!(orders(&mut a), [Order::Look(id(1), true)]);
        look(&mut file, 1, NOW, page(true, &[("A", 2026)]));
        a.hear(Event::Follow(News::Kept(Box::new(file.clone()), 0)));
        a.hear(Event::Follow(News::Looked(id(1), Ok(Some(0)))));
        a.show_page(Page::Home);
        assert!(!screen(&a).contains("NEW FROM"));
        look(&mut file, 1, NOW + DAY, page(true, &[("B", 2027), ("A", 2026)]));
        a.hear(Event::Follow(News::Kept(Box::new(file.clone()), 0)));
        a.show_page(Page::Home);
        let s = screen(&a);
        assert!(s.contains("NEW FROM YOUR ARTISTS") && s.contains("Nirvana · Single, 2027"), "{s}");
        // The same song's menu takes it back, and u brings back everything.
        a.open_list(0);
        a.key(Key::Char('o'));
        choose(&mut a, "Stop following Nirvana");
        write(&mut a, &mut file);
        assert!(file.artists.is_empty());
        a.key(Key::Char('u'));
        write(&mut a, &mut file);
        assert!(file.artists[0].news.len() == 1 && file.artists[0].looked == NOW + DAY);
        a.key(Key::Char('u'));
        write(&mut a, &mut file);
        assert!(file.artists.is_empty(), "following itself is undone too");
    }

    #[test]
    fn several_of_the_same_name_are_asked_about() {
        let mut a = app();
        a.follow_job(FollowJob::Open);
        assert!(a.mode == Mode::Artists && screen(&a).contains("None yet."));
        choose(&mut a, "Find an artist");
        "nirvana".chars().for_each(|c| a.key(Key::Char(c)));
        a.key(Key::Enter);
        assert!(a.mode == Mode::Which && orders(&mut a) == [Order::Named(1, "nirvana".into())]);
        a.hear(Event::Follow(News::Who(1, who(&[(1, "Nirvana"), (2, "Nirvana")]))));
        assert!(a.mode == Mode::Which && a.artists.all.artists.is_empty() && screen(&a).contains("Choose who to follow"));
        pass(&mut a, 600.0);
        a.key(Key::Down);
        a.key(Key::Enter);
        assert!(a.mode == Mode::Artists && a.artists.all.artists[0].id == id(2));
        // Somebody with nearly this name is never taken without asking.
        a.follow_named("Nirvan".into());
        a.hear(Event::Follow(News::Who(2, Ok(Who { exact: false, ..who(&[(3, "Nirvana")]).unwrap() }))));
        assert!(a.artists.all.artists.len() == 1 && screen(&a).contains("Is it one of these?"));
        // Closed: the answer comes too late.
        a.follow_named("Abba".into());
        a.key(Key::Esc);
        a.hear(Event::Follow(News::Who(3, who(&[(4, "Abba")]))));
        assert!(a.mode == Mode::Artists && a.artists.all.artists.len() == 1);
        a.follow_named("xyz".into());
        a.hear(Event::Follow(News::Who(4, Err("YouTube Music has no artist with this name.".into()))));
        assert!(screen(&a).contains("no artist with this name") && screen(&a).contains("Try another name"));
    }

    #[test]
    fn from_a_search() {
        let mut a = app();
        a.key(Key::Char('/'));
        "nirvana".chars().for_each(|c| a.key(Key::Char(c)));
        pass(&mut a, 400.0);
        let row = |a: &App| a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Follow(FollowJob::Typed), ..)));
        assert!(row(&a).is_none(), "not before the songs");
        let seq = a.seq;
        a.hear(Event::Found(seq, Service::YouTube, Ok(vec![song("dQw4w9WgXcQ")])));
        a.key(Key::End);
        a.key(Key::PageDown);
        assert_eq!(Some(a.sel[1]), row(&a));
        a.key(Key::Enter);
        assert!(a.mode == Mode::Which && orders(&mut a) == [Order::Named(1, "nirvana".into())]);
        a.key(Key::Esc);
        assert_eq!(a.mode, Mode::Search);
    }

    #[test]
    fn the_mark_stays_until_it_was_seen() {
        let mut a = app();
        let mut file = with_news(&mut a);
        let marks = |a: &App| screen(a).lines().filter(|l| l.contains("new") && l.contains("202")).count() + screen(a).lines().filter(|l| l.contains("new") && l.contains("A song")).count();
        assert_eq!(marks(&a), 2);
        // A glance isn't enough.
        a.turn();
        pass(&mut a, 500.0);
        a.show_page(Page::Played);
        assert!(orders(&mut a).is_empty());
        a.show_page(Page::Home);
        pass(&mut a, 2000.0);
        assert_eq!(marks(&a), 2, "they stay while the page is open");
        a.show_page(Page::Played);
        write(&mut a, &mut file);
        assert!(file.artists.iter().flat_map(|x| &x.news).all(|r| r.seen));
        a.show_page(Page::Home);
        assert!(marks(&a) == 0 && screen(&a).contains("New single"));
        // In a low window the page is longer than the screen: what is below wasn't seen.
        let mut a = app();
        a.resize(84, 20);
        with_news(&mut a);
        a.top();
        pass(&mut a, 2000.0);
        let seen = (0..a.h).any(|y| draw(&a, false).row(y).contains("NEW FROM"));
        a.show_page(Page::Played);
        assert_eq!(orders(&mut a).is_empty(), !seen);
    }

    #[test]
    fn what_is_new_opens_and_plays() {
        let mut a = app();
        with_news(&mut a);
        pass(&mut a, 600.0);
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(_, From::News(0)))).unwrap();
        a.key(Key::Char('a'));
        assert!(a.msg.contains("Added to the queue"));
        a.key(Key::Enter);
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(t, _) if &*t.id == "dQw4w9WgXcQ")));
        assert!(a.artists.news(0).unwrap().1.seen && !a.artists.news(1).unwrap().1.seen);
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Follow(FollowRow::News(1)))).unwrap();
        a.key(Key::Enter);
        assert!(a.mode == Mode::List && a.list.name == "New single" && a.cmds.contains(&Cmd::Load(ListId::YouTube("OLAK5uy_New_single".into()))));
    }

    #[test]
    fn the_page_of_the_artists() {
        let mut a = app();
        let mut file = with_news(&mut a);
        a.clock = NOW + DAY;
        a.follow_job(FollowJob::Open);
        let s = screen(&a);
        assert!(s.contains("2 of 100") && s.contains("X (Single, 1979)") && s.contains("New song (Single, 2027)") && s.contains("yesterday") && s.contains("2 days ago"), "{s}");
        let at = |a: &App, n: usize| a.rows(1).iter().position(|r| matches!(r, Row::Follow(FollowRow::Artist(i)) if *i == n)).unwrap();
        a.sel[1] = at(&a, 0);
        a.key(Key::Char('x'));
        assert!(a.msg.contains("You no longer follow Abba") && a.artists.all.artists.len() == 1);
        a.key(Key::Char('u'));
        // The cross does the same.
        let n = at(&a, 1);
        a.click(Act::Button(1, n), 0.0);
        assert!(a.artists.all.artists.len() == 1 && a.artists.all.artists[0].name == "Abba");
        write(&mut a, &mut file);
        assert_eq!(file.artists.len(), 1);
        a.sel[1] = at(&a, 0);
        a.key(Key::Enter);
        assert!(a.mode == Mode::List && a.list.name == "X");
    }

    #[test]
    fn changes_come_into_the_file_in_their_order() {
        let mut a = app();
        let c = Choice { id: id(1), name: "N".into(), about: String::new() };
        a.follow_start(&c);
        a.unfollow(&id(1));
        a.follow_start(&c);
        // Only the first is on its way; an older state of the file doesn't take the others back.
        let first = orders(&mut a);
        assert!(matches!(&first[..], [Order::Keep(all)] if all.len() == 1));
        let other = Follows { artists: vec![followed(2, &page(true, &[]))], by_itself: true };
        a.hear(Event::Follow(News::Kept(Box::new(other.clone()), 0)));
        assert!(a.artists.all.artists.len() == 2 && orders(&mut a).is_empty());
        a.hear(Event::Follow(News::Kept(Box::new(other), 1)));
        assert!(matches!(&orders(&mut a)[..], [Order::Keep(all)] if all.len() == 2));
        // It can't be written: told once, tried again, and not lost at the end.
        for told in [true, false] {
            a.hush();
            a.hear(Event::Follow(News::Unkept("follow.json is in use.".into())));
            assert_eq!(!a.msg.is_empty(), told);
            a.artists.next = a.t;
            pass(&mut a, 30.0);
            assert!(orders(&mut a).iter().any(|o| matches!(o, Order::Keep(all) if all.len() == 2)));
            a.artists.busy = false;
        }
        assert_eq!(a.artists.left().len(), 2);
    }

    #[test]
    fn it_looks_by_itself_with_pauses() {
        let mut a = app();
        pass(&mut a, 120_000.0);
        assert!(orders(&mut a).is_empty(), "nobody is followed");
        let f = Follows { artists: (1..=3).map(|n| followed(n, &page(true, &[("A", 2026)]))).collect(), by_itself: true };
        let mut file = f.clone();
        a = app();
        a.artists = Artists::new(f.clone());
        pass(&mut a, 20_000.0);
        assert!(orders(&mut a).is_empty(), "not while the program starts");
        let mut looked = Vec::new();
        for _ in 0..200 {
            pass(&mut a, 1000.0);
            for o in orders(&mut a) {
                let Order::Look(i, false) = o else { panic!("{o:?}") };
                looked.push((i.clone(), a.t));
                file.make(&Change::Looked(i.clone(), NOW, page(true, &[("A", 2026)])));
                a.hear(Event::Follow(News::Kept(Box::new(file.clone()), 0)));
                a.hear(Event::Follow(News::Looked(i, Ok(Some(0)))));
            }
        }
        assert!(looked.len() == 3 && looked.windows(2).all(|w| w[1].1 - w[0].1 >= REST) && a.msg.is_empty(), "{looked:?}");
        // By hand there is nobody left today.
        a.follow_job(FollowJob::Now);
        assert!(a.msg.contains("looked at in the last 20 hours") && a.artists.hunt.is_none());
        // Switched off, on its battery, and after something went wrong.
        let start = || {
            let mut a = app();
            a.artists = Artists::new(f.clone());
            a.artists.next = 0.0;
            a
        };
        let mut a = start();
        a.artists.all.by_itself = false;
        pass(&mut a, 600_000.0);
        assert!(orders(&mut a).is_empty());
        a.follow_job(FollowJob::Now);
        for n in 1..=3 {
            assert!(a.artists.hunt.is_some());
            pass(&mut a, SHORT);
            assert!(matches!(&orders(&mut a)[..], [Order::Look(i, true)] if *i == id(n)));
            a.hear(Event::Follow(News::Looked(id(n), Err("No connection.".into()))));
        }
        assert!(a.bad && a.artists.hunt.is_none());
        let mut a = start();
        pass(&mut a, 30.0);
        assert_eq!(orders(&mut a).len(), 1);
        a.hear(Event::Follow(News::Waits("this PC runs on its battery")));
        pass(&mut a, 60_000.0);
        a.follow_job(FollowJob::Open);
        assert!(orders(&mut a).is_empty() && screen(&a).contains("It waits, because this PC runs on its battery."));
        pass(&mut a, WAIT);
        assert_eq!(orders(&mut a).len(), 1);
        a.hear(Event::Follow(News::Looked(id(1), Err("No connection.".into()))));
        pass(&mut a, 30.0 * 60_000.0);
        assert!(orders(&mut a).is_empty() && !a.bad && screen(&a).contains("The page of Nirvana couldn't be read: No connection."));
    }

    #[test]
    fn the_cursor_stays_when_something_new_comes() {
        // On Home when it is opened again, and on the page of the artists at once.
        for m in [Mode::Page(Page::Home), Mode::Artists] {
            let mut a = app();
            a.resize(100, 20);
            if m == Mode::Artists {
                a.artists = Artists::new(Follows { artists: (1..=20).map(|n| followed(n, &page(true, &[("A", 2026)]))).collect(), by_itself: true });
                a.follow_job(FollowJob::Open);
            }
            a.key(Key::End);
            // Not on the lowest line: there it would stay anyway.
            (0..4).for_each(|_| a.key(Key::Up));
            let line = |a: &App| a.offsets(&a.rows(1)).0[a.sel[1]] - a.off[1];
            let (was, row, n) = (line(&a), format!("{:?}", a.same(1)), a.rows(1).len());
            assert!(a.off[1] > 0);
            if m == Mode::Artists {
                let mut f = a.artists.all.clone();
                look(&mut f, 1, NOW, page(true, &[("B", 2027), ("A", 2026)]));
                a.hear(Event::Follow(News::Kept(Box::new(f), 0)));
            } else {
                with_news(&mut a);
            }
            assert!(a.rows(1).len() > n);
            assert_eq!((line(&a), format!("{:?}", a.same(1))), (was, row), "{m:?}");
        }
    }

    #[test]
    fn it_fits_into_every_window() {
        for (w, h) in [(64, 18), (80, 24), (120, 30), (209, 52)] {
            for pics in [true, false] {
                let mut a = app();
                a.resize(w, h);
                let mut f = with_news(&mut a);
                f.artists[0].name = "A very long name of a band that goes on and on, 夜に駆ける केसरिया".repeat(2);
                a.hear(Event::Follow(News::Kept(Box::new(f), 0)));
                let tall = |a: &App| (0..h).all(|y| crate::ui::paint::width(&draw(a, pics).row(y)) <= w);
                assert!(tall(&a));
                a.follow_job(FollowJob::Open);
                for _ in 0..12 {
                    a.key(Key::Down);
                    assert!(tall(&a), "{w}x{h}");
                }
                a.follow_named("x".into());
                a.hear(Event::Follow(News::Who(1, who(&[(1, "夜に駆ける"), (2, "Nirvana")]))));
                assert!(tall(&a) && screen(&a).contains("you follow them"), "{w}x{h}");
            }
        }
    }

    /// The program runs on for this long, with a picture ten times a second.
    fn watch(a: &mut App, ms: f64) {
        (0..(ms / 100.0) as usize).for_each(|_| pass(a, 100.0));
    }
    fn saw(a: &mut App) -> bool {
        orders(a).iter().any(|o| matches!(o, Order::Keep(all) if all.iter().any(|c| matches!(c, Change::Seen(_)))))
    }
    fn line_of(a: &App, text: &str) -> Option<usize> {
        let s = draw(a, false);
        (0..a.h).find(|y| s.row(*y).contains(text))
    }

    #[test]
    fn only_what_was_drawn_is_seen() {
        // Narrow, with the lyrics open: Home isn't there.
        let mut a = app();
        a.resize(80, 40);
        arrive(&mut a);
        a.show_page(Page::Home);
        a.go(2);
        watch(&mut a, 3000.0);
        assert!(line_of(&a, "NEW FROM").is_none());
        a.show_page(Page::Played);
        assert!(!saw(&mut a));
        // It was read before the lyrics were opened.
        a.show_page(Page::Home);
        watch(&mut a, 3000.0);
        a.go(2);
        watch(&mut a, 500.0);
        a.show_page(Page::Played);
        assert!(saw(&mut a));
        // It arrives after a long time, and the page is left at once.
        for m in [Mode::Page(Page::Home), Mode::Artists] {
            let mut a = app();
            if m == Mode::Artists {
                a.follow_job(FollowJob::Open);
            }
            watch(&mut a, 60_000.0);
            arrive(&mut a);
            pass(&mut a, 30.0);
            a.show_page(Page::Played);
            assert!(!saw(&mut a), "{m:?}");
        }
    }

    #[test]
    fn the_selected_row_is_marked_too() {
        for pics in [true, false] {
            let mut a = app();
            with_news(&mut a);
            a.show_page(Page::Home);
            for n in 0..2 {
                a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(_, From::News(i)) | Row::Follow(FollowRow::News(i)) if *i == n)).unwrap();
                let y = line_of(&a, ["A song", "New single"][n]).unwrap();
                let (from, _) = a.slots().iter().take_while(|s| s.0 != 1).fold((0, 0), |(x, _), s| (x + s.1 + 1, 0));
                let s = draw(&a, pics).row(y);
                assert!(s.chars().skip(from).take(4).collect::<String>().contains("new"), "{pics} {n}: {s}");
            }
        }
    }

    #[test]
    fn home_stands_still_while_it_is_open() {
        let mut a = app();
        watch(&mut a, 1000.0);
        let was = line_of(&a, "New playlist");
        let mut file = arrive(&mut a);
        a.hear(Event::Follow(News::Looked(id(1), Ok(Some(2)))));
        assert!(line_of(&a, "New playlist") == was && line_of(&a, "NEW FROM").is_none());
        assert!(a.msg.contains("New from Nirvana") && a.msg.contains('H'), "{}", a.msg);
        // Opened again, the cursor is still on its row.
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::NewList, ..))).unwrap();
        a.key(Key::Char('H'));
        assert!(line_of(&a, "NEW FROM").is_some() && matches!(a.rows(1)[a.sel[1]], Row::Do(Job::NewList, ..)));
        // The message waits for the one that is there.
        watch(&mut a, 7000.0);
        a.say("Something else.");
        look(&mut file, 2, NOW + DAY, page(true, &[("Y", 2027), ("X", 1979)]));
        a.hear(Event::Follow(News::Kept(Box::new(file.clone()), 0)));
        a.hear(Event::Follow(News::Looked(id(2), Ok(Some(1)))));
        assert!(a.msg == "Something else." && line_of(&a, "NEW FROM").is_some() && !screen(&a).contains("Y  "));
        watch(&mut a, 7000.0);
        assert!(a.msg.contains("New from"), "{}", a.msg);
    }

    #[test]
    fn every_way_back_to_home_shows_what_is_new() {
        for k in ['/', '?', 't', 'L'] {
            let mut a = app();
            watch(&mut a, 1000.0);
            a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::NewList, ..))).unwrap();
            a.key(Key::Char(k));
            assert!(a.mode != Mode::Page(Page::Home), "{k}");
            arrive(&mut a);
            a.hear(Event::Follow(News::Looked(id(1), Ok(Some(2)))));
            assert!(a.msg.contains("It is on Home."), "{}", a.msg);
            a.key(Key::Esc);
            assert!(a.mode == Mode::Page(Page::Home) && line_of(&a, "NEW FROM").is_some(), "{k}");
            assert!(matches!(a.rows(1)[a.sel[1]], Row::Do(Job::NewList, ..)), "the cursor stays on its row");
        }
    }

    #[test]
    fn what_waits_is_hinted_at_for_as_long_as_it_waits() {
        for (w, h) in [(64, 18), (80, 24), (120, 30), (160, 42)] {
            let mut a = app();
            a.resize(w, h);
            let all = |a: &App| { let s = draw(a, false); (0..h).map(|y| s.row(y)).collect::<Vec<_>>() };
            let was = all(&a);
            arrive(&mut a);
            watch(&mut a, 60_000.0);
            let now = all(&a);
            assert!(a.msg.is_empty() && now[h - 1].contains("H new music"), "{w}: {}", now[h - 1]);
            // Nothing else moved: what is still there of the lowest line is where it was.
            assert_eq!(was[..h - 1], now[..h - 1]);
            assert!(was[h - 1].chars().zip(now[h - 1].chars()).take(20).all(|(a, b)| a == b) && now[h - 1].contains("? all keys"));
            a.key(Key::Char('H'));
            assert!(!all(&a)[h - 1].contains("new music") && line_of(&a, "NEW FROM").is_some() || h < 24);
        }
    }

    #[test]
    fn both_singers_of_a_song_can_be_reached() {
        let menu = |a: &mut App| {
            a.open_list(0);
            a.key(Key::Char('o'));
            a.rows(1).iter().find_map(|r| if let Row::Do(Job::Follow(FollowJob::Song), t, _) = r { Some(t.clone()) } else { None }).unwrap()
        };
        let pick = |a: &mut App, n: u32| {
            pass(a, 600.0);
            a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Follow(FollowRow::Choice(i)) if a.artists.choice(*i).unwrap().id == id(n))).unwrap();
            a.key(Key::Enter);
        };
        let mut a = app();
        let two = || who(&[(1, "Nirvana"), (3, "Abba")]);
        menu(&mut a);
        choose(&mut a, "Follow Nirvana");
        a.hear(Event::Follow(News::Who(1, two())));
        pick(&mut a, 1);
        assert!(a.artists.all.get(&id(1)).is_some());
        assert_eq!(menu(&mut a), "Follow or stop following Nirvana");
        choose(&mut a, "Follow or stop");
        a.hear(Event::Follow(News::Who(2, two())));
        pick(&mut a, 3);
        assert_eq!(a.artists.all.artists.len(), 2);
        // Several who share one name: it is the chosen one.
        let mut a = app();
        menu(&mut a);
        choose(&mut a, "Follow Nirvana");
        a.hear(Event::Follow(News::Who(1, who(&[(1, "Nirvana"), (2, "nirvana")]))));
        pick(&mut a, 2);
        assert_eq!(menu(&mut a), "Stop following nirvana");
    }

    #[test]
    fn a_click_does_nothing_just_after_rows_moved() {
        let mut a = app();
        let mut file = arrive(&mut a);
        a.follow_job(FollowJob::Open);
        watch(&mut a, 1000.0);
        let n = a.rows(1).iter().position(|r| matches!(r, Row::Follow(FollowRow::Artist(0)))).unwrap();
        look(&mut file, 2, NOW + DAY, page(true, &[("Y", 2027), ("X", 1979)]));
        a.hear(Event::Follow(News::Kept(Box::new(file.clone()), 0)));
        assert!(a.settling());
        a.click(Act::Button(1, n + 1), 0.0);
        assert_eq!(a.artists.all.artists.len(), 2);
        // Nothing moved: nothing is held up.
        watch(&mut a, 1000.0);
        a.hear(Event::Follow(News::Kept(Box::new(file), 0)));
        assert!(!a.settling());
    }

    #[test]
    fn another_artist_of_the_same_name_is_somebody_else() {
        let mut a = app();
        a.artists = Artists::new(Follows { artists: vec![followed(1, &page(true, &[("A", 2026)]))], by_itself: true });
        let menu = |a: &mut App| {
            a.open_list(0);
            a.key(Key::Char('o'));
            a.rows(1).iter().find_map(|r| if let Row::Do(Job::Follow(FollowJob::Song), t, _) = r { Some(t.clone()) } else { None }).unwrap()
        };
        assert_eq!(menu(&mut a), "Follow Nirvana", "only the name is the same");
        choose(&mut a, "Follow Nirvana");
        a.hear(Event::Follow(News::Who(1, who(&[(2, "Nirvana")]))));
        assert!(a.artists.all.get(&id(1)).is_some() && a.artists.all.get(&id(2)).is_some());
        // Now it is known who sings it.
        assert_eq!(menu(&mut a), "Stop following Nirvana");
        choose(&mut a, "Stop following");
        assert!(a.artists.all.get(&id(1)).is_some() && a.artists.all.get(&id(2)).is_none());
        assert_eq!(menu(&mut a), "Follow Nirvana");
        // A song by two: both can be reached.
        choose(&mut a, "Follow Nirvana");
        a.hear(Event::Follow(News::Who(2, who(&[(1, "Nirvana"), (3, "Abba")]))));
        a.key(Key::Esc);
        assert_eq!(menu(&mut a), "Follow or stop following Nirvana");
        a.key(Key::Esc);
        // Somebody who is followed already is not followed twice, but can be let go.
        a.follow_named("Nirvana".into());
        let n = a.artists.asked;
        a.hear(Event::Follow(News::Who(n, who(&[(1, "Nirvana")]))));
        assert!(a.mode == Mode::Which && a.artists.all.artists.len() == 1);
        pass(&mut a, 600.0);
        a.key(Key::Enter);
        assert!(a.artists.all.artists.is_empty() && a.msg.contains("no longer follow"));
    }

    #[test]
    fn one_that_cannot_be_read_does_not_hold_up_the_others() {
        let mut a = app();
        a.artists = Artists::new(Follows { artists: (1..=3).map(|n| { let mut a = crate::follow::tests::failed(n); a.name = format!("Artist {n}"); a }).collect(), by_itself: false });
        a.follow_job(FollowJob::Now);
        assert!(!a.msg.contains("looked at"), "that would be untrue: {}", a.msg);
        let mut looked = Vec::new();
        for _ in 0..60 {
            pass(&mut a, 1000.0);
            for o in orders(&mut a) {
                let Order::Look(i, true) = o else { panic!("{o:?}") };
                let r = if i == id(1) { Err("YouTube answered 404.".into()) } else { Ok(Some(0)) };
                looked.push(i.clone());
                a.hear(Event::Follow(News::Looked(i, r)));
            }
        }
        assert_eq!(looked, [id(1), id(2), id(3)], "each once");
        assert!(a.msg.contains("Artist 1") && a.msg.contains("404"), "{}", a.msg);
        // Without a connection it doesn't go through all of them.
        let mut a = app();
        a.artists = Artists::new(Follows { artists: (1..=9).map(crate::follow::tests::failed).collect(), by_itself: false });
        a.follow_job(FollowJob::Now);
        let mut n = 0;
        for _ in 0..90 {
            pass(&mut a, 1000.0);
            for o in orders(&mut a) {
                let Order::Look(i, _) = o else { panic!("{o:?}") };
                n += 1;
                a.hear(Event::Follow(News::Looked(i, Err("No connection.".into()))));
            }
        }
        assert_eq!(n, 3);
    }

    #[test]
    fn what_was_seen_is_kept_when_the_program_closes() {
        let mut a = app();
        with_news(&mut a);
        a.show_page(Page::Home);
        watch(&mut a, 3000.0);
        assert!(a.follow_close().iter().any(|c| matches!(c, Change::Seen(v) if v.len() == 2)));
    }

    #[test]
    fn days_are_those_of_the_place() {
        let mut a = app();
        // 1:30 in the night in India, looked at two hours before: there that was yesterday.
        a.artists.zone = 5 * 3600 + 1800;
        a.clock = NOW + 20 * 3600;
        let at = |h: u64| { let mut a = Artist::new(&id(1), ""); a.looked = NOW + h * 3600; a };
        assert_eq!((a.follow_when(&at(18)), a.follow_when(&at(19))), ("yesterday".into(), "today".into()));
        a.artists.zone = -8 * 3600;
        a.clock = NOW + 9 * 3600;
        assert_eq!((a.follow_when(&at(7)), a.follow_when(&at(8))), ("yesterday".into(), "today".into()));
    }

    #[test]
    fn words_say_what_happens() {
        let mut a = app();
        let hint = |a: &App| draw(a, false).row(a.h - 1);
        with_news(&mut a);
        a.follow_job(FollowJob::Open);
        for (row, yes, no) in [(FollowRow::News(1), "enter open", "add"), (FollowRow::Artist(0), "x stop following", "add")] {
            a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Follow(f) if *f == row)).unwrap();
            let h = hint(&a);
            assert!(h.contains(yes) && !h.contains(no) && !h.contains("play"), "{h}");
        }
        a.close_all();
        // Nobody is called that.
        a.library.saved[0].artist = "Various Artists".into();
        a.open_list(0);
        a.key(Key::Char('o'));
        assert!(!a.rows(1).iter().any(|r| matches!(r, Row::Do(Job::Follow(_), ..))));
    }

    #[test]
    fn a_single_by_two_of_them_is_there_once() {
        let mut f = Follows { artists: vec![followed(1, &page(true, &[("A", 2026)])), followed(2, &page(true, &[("A", 2026)]))], by_itself: true };
        for n in 1..=2 {
            look(&mut f, n, NOW, page(true, &[("B", 2027), ("A", 2026)]));
        }
        let mut a = app();
        a.artists = Artists::new(f);
        a.show_page(Page::Home);
        assert_eq!(a.rows(1).iter().filter(|r| matches!(r, Row::Follow(FollowRow::News(_)))).count(), 1);
        watch(&mut a, 3000.0);
        a.show_page(Page::Played);
        assert!(a.artists.all.artists.iter().all(|x| x.news[0].seen));
    }
}
