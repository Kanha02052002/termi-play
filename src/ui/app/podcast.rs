//! The Podcasts page, and everything that is different when an episode plays instead of a song. Feeds and sound are fetched in `crate::podcast`.
use super::*;
use crate::podcast::{Book, Cast, Found, News, Order, Typed, Which, show_of, typed};

/// Seconds after which a podcast is looked at again: when the page opens, and by itself.
const STALE: u64 = 2 * 60 * 60;
const DAILY: u64 = 24 * 60 * 60;
/// Milliseconds after the start before anything is looked for by itself, and between two such looks.
const FIRST: f64 = 60_000.0;
const NEXT: f64 = 10.0 * 60_000.0;
/// Milliseconds between two notes of where an episode is.
const MARK: f64 = 15_000.0;
/// So close to its end an episode counts as finished: only thanks and music follow. In seconds.
const END: f64 = 20.0;
/// It goes on a little before it stopped, to find the thread again.
const AGAIN: f64 = 3.0;
/// Seconds that have to be heard before an episode counts as begun.
const BEGUN: f64 = 10.0;
/// Episodes shown under "Go on listening".
const GOING: usize = 5;
const STAYS: &str = "Episodes stay on the Podcasts page. Follow the podcast to find its episodes there again.";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PodJob {
    Find,
    Back,
    /// A podcast that is followed, by its place in the list.
    Show(usize),
    /// One that was found.
    Found(usize),
    Follow,
    /// The address in the search box.
    Paste,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum View {
    #[default]
    Start,
    Found,
    Show,
}

#[derive(Default)]
pub struct Pods {
    pub book: Book,
    view: View,
    /// Where back leads from a podcast.
    from: View,
    /// Number of the newest question, and whether its answer is still to come.
    asked: u64,
    waits: bool,
    words: String,
    found: Vec<Found>,
    error: Option<String>,
    cast: Option<Box<Cast>>,
    /// Its episodes, as they are played.
    tracks: Vec<Track>,
    /// New episodes are being looked for.
    looking: bool,
    /// Podcasts that couldn't be read, and when that was tried.
    tried: Vec<(String, u64)>,
    checked: f64,
    /// Something isn't saved yet, and when it was saved last.
    changed: bool,
    /// It was said already that saving doesn't work.
    failed: bool,
    kept: f64,
    marked: f64,
    /// The place of the episode when it was noted last, or when it started. Only what this window moved is noted: another one may be further.
    left: f64,
    sounded: bool,
    /// The user's own speed and pitch, while an episode plays at the podcast's.
    own: Option<(i32, i32)>,
    /// What plays is an episode.
    on: bool,
}

fn is(t: &Track) -> bool {
    t.service == Service::Podcast
}

/// `32 min` or `1 h 5 min`.
fn long(secs: f64) -> String {
    let m = (secs / 60.0).ceil().max(1.0) as u32;
    if m < 60 { format!("{m} min") } else { format!("{} h {} min", m / 60, m % 60) }
}

/// The day of this second since 1970.
fn day(secs: i64) -> String {
    let z = secs.div_euclid(86400) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let name = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    format!("{d} {name} {}", yoe + era * 400 + (m <= 2) as i64)
}

impl App {
    fn pod(&mut self, o: Order) {
        self.cmds.push(Cmd::Pod(o));
    }

    /// An episode plays, or is the one that would.
    pub fn pod_on(&self) -> bool {
        self.now().is_some_and(is)
    }

    /// The Podcasts page is open, so the search key finds podcasts.
    pub fn pod_page(&self) -> bool {
        self.mode == Mode::Page(Page::Podcasts)
    }

    pub fn pod_deep(&self) -> bool {
        self.pod_page() && self.pods.view != View::Start
    }

    // ---- rows ----

    pub(super) fn pod_rows(&self) -> Vec<Row<'_>> {
        let p = &self.pods;
        let head = |t: &str, n: &str| Row::Head(t.into(), n.into());
        let job = |j: PodJob, t: String| Row::Do(Job::Pod(j), t, None);
        let note = |t: &str| Row::Note(t.into());
        let mut o = Vec::new();
        match p.view {
            View::Start => {
                o.extend([head("PODCASTS", ""), job(PodJob::Find, "Find a podcast, or paste its address".into()), Row::Blank]);
                let all = p.book.followed();
                let going: Vec<_> = p.book.begun().take(GOING).enumerate().map(|(i, p)| Row::Song(&p.track, From::Going(i))).collect();
                if all.is_empty() && going.is_empty() {
                    o.extend([
                        note("Podcasts are free, and need no account. Find one by its name, and follow it to keep it here."),
                        note("Every episode goes on where it stopped, and each podcast keeps its own speed."),
                        note("Names are looked up in Apple's list of podcasts. Everything else comes straight from the podcast."),
                    ]);
                    return o;
                }
                if !going.is_empty() {
                    o.push(head("GO ON LISTENING", " "));
                    o.extend(going);
                    o.push(Row::Blank);
                }
                o.push(head("YOU FOLLOW", " "));
                if all.is_empty() {
                    o.push(note("Nothing yet. Open a podcast and choose \"Follow\"."));
                }
                o.extend(all.iter().enumerate().map(|(i, s)| job(PodJob::Show(i), if s.new > 0 { format!("{}   {} new", s.name, s.new) } else { s.name.clone() })));
            }
            View::Found => {
                o.extend([head(&format!("PODCASTS FOR \"{}\"", p.words.to_uppercase()), " "), job(PodJob::Back, "Back to your podcasts".into()), job(PodJob::Find, "Find another one".into()), Row::Blank]);
                match &p.error {
                    _ if p.waits => o.push(note("Looking for podcasts...")),
                    Some(e) => o.push(Row::Warn(e.clone())),
                    None if p.found.is_empty() => o.push(note("Nothing matches. Try fewer words, or paste the address of the podcast's feed.")),
                    None => o.extend(p.found.iter().enumerate().map(|(i, f)| job(PodJob::Found(i), if f.by.is_empty() || f.by == f.title { f.title.clone() } else { format!("{}   by {}", f.title, f.by) }))),
                }
            }
            View::Show => {
                let name = p.cast.as_ref().map_or(p.words.as_str(), |c| &c.feed.title);
                let back = if p.from == View::Found { "Back to what was found" } else { "Back to your podcasts" };
                o.extend([head(&name.to_uppercase(), if p.cast.is_none() { " " } else { "" }), job(PodJob::Back, back.into())]);
                if let Some(c) = &p.cast {
                    o.extend([job(PodJob::Follow, if p.book.follows(&c.key) { "Stop following" } else { "Follow this podcast" }.into()), Row::Set(SetRow::Talk)]);
                }
                o.push(Row::Blank);
                match &p.error {
                    _ if p.waits && p.cast.is_none() => o.push(note("Getting the episodes...")),
                    Some(e) => o.push(Row::Warn(if p.cast.is_some() { format!("{e} These are the episodes from the last time.") } else { e.clone() })),
                    None => {}
                }
                let Some(c) = &p.cast else { return o };
                o.push(head("EPISODES", &match c.feed.episodes.len() { 1 => "1 episode".into(), n => format!("{n} episodes") }));
                if c.feed.episodes.is_empty() {
                    o.push(note("This podcast has no episodes that can be heard here."));
                }
                o.extend(p.tracks.iter().enumerate().map(|(i, t)| Row::Song(t, From::Episode(i))));
                if c.feed.cut || c.feed.episodes.len() >= 300 {
                    o.push(note("Older episodes are left out."));
                }
                if c.feed.silent > 0 {
                    o.push(note(&format!("{} without sound for here, such as videos, {} left out.", count(c.feed.silent as usize, "episode"), if c.feed.silent == 1 { "is" } else { "are" })));
                }
            }
        }
        o
    }

    /// What stands under an episode: a word about how far it was heard, and the rest.
    pub fn pod_line(&self, t: &Track, f: From) -> (String, String) {
        let here = self.now() == Some(t) && self.loaded && !self.ended;
        let place = self.pods.book.place(t);
        let at = if here { Some(self.at) } else { place.filter(|p| !p.done && p.at > 0.0).map(|p| p.at) };
        let word = match at {
            Some(at) if t.secs as f64 > at => format!("{} left", long(t.secs as f64 - at)),
            Some(at) => format!("stopped at {}", clock(at as u32)),
            None if place.is_some_and(|p| p.done) => "Finished".into(),
            None => String::new(),
        };
        let rest = match f {
            From::Episode(i) => {
                let e = self.pods.cast.as_ref().and_then(|c| c.feed.episodes.get(i));
                e.map_or(String::new(), |e| [if e.date > 0 { day(e.date) } else { String::new() }, e.about.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "))
            }
            _ => t.artist.to_string(),
        };
        (word, rest)
    }

    pub fn pod_done(&self, t: &Track) -> bool {
        self.pods.book.place(t).is_some_and(|p| p.done) && !(self.now() == Some(t) && self.loaded && !self.ended)
    }

    /// The speed of the podcast that is open.
    pub(super) fn pod_speed_row(&self) -> (&'static str, String, &'static str) {
        let n = self.pods.cast.as_ref().map_or(100, |c| self.pods.book.speed(&c.key));
        ("Speed", format!("{n}%"), "for this podcast only; the voices stay as they are")
    }

    pub(super) fn pod_speed(&mut self, d: i32) {
        let Some(key) = self.pods.cast.as_ref().map(|c| c.key.clone()) else { return };
        let n = (self.pods.book.speed(&key) + d.signum() * 5).clamp(*crate::practice::SPEEDS.start(), *crate::practice::SPEEDS.end());
        self.pods.book.set_speed(&key, n);
        self.pods.changed = true;
        if self.pods.own.is_some() && self.now().and_then(show_of) == Some(&key) {
            self.practice.speed = n;
            self.cmds.push(Cmd::Pace(n, self.practice.pitch));
        }
        self.say(format!("This podcast plays at {n}%."));
    }

    // ---- finding and opening ----

    fn pod_ask(&mut self, view: View, words: String) -> u64 {
        let p = &mut self.pods;
        p.asked += 1;
        if view == View::Show && p.view != View::Show {
            p.from = p.view;
        }
        (p.view, p.words, p.error, p.waits) = (view, words, None, true);
        self.turn();
        self.top();
        self.pods.asked
    }

    /// Something was typed: a name to look for, or an address.
    pub(super) fn pod_typed(&mut self, text: &str) {
        if !self.pod_page() {
            self.show_page(Page::Podcasts);
        }
        match typed(text) {
            Typed::Words(w) if w.is_empty() => {}
            Typed::Words(w) => {
                self.pods.found.clear();
                let n = self.pod_ask(View::Found, cut(&w, 40));
                self.pod(Order::Find(n, w));
            }
            Typed::Feed(u) => self.pod_open(Which::Feed(u), "Podcast".into(), 0),
            Typed::Apple(id) => self.pod_open(Which::Apple(id), "Podcast".into(), 0),
        }
        self.fix(1);
    }

    fn pod_open(&mut self, w: Which, name: String, age: u64) {
        (self.pods.cast, self.pods.tracks) = (None, Vec::new());
        let n = self.pod_ask(View::Show, name);
        self.pod(Order::Open(n, w, age));
    }

    pub(super) fn pod_job(&mut self, j: PodJob) {
        match j {
            PodJob::Find => self.ask(Ask::Podcast),
            PodJob::Back => _ = self.pod_back(),
            PodJob::Show(i) => {
                let Some((key, name)) = self.pods.book.followed().get(i).map(|s| (s.key.clone(), s.name.clone())) else { return };
                let secret = self.pods.book.secret(&key);
                self.pod_open(Which::Kept(key, secret), name, STALE);
            }
            PodJob::Found(i) => {
                let Some(f) = self.pods.found.get(i).cloned() else { return };
                let name = f.title.clone();
                self.pod_open(Which::Found(f), name, STALE);
            }
            PodJob::Follow => self.pod_follow(),
            PodJob::Paste => {
                let text = self.text.clone();
                self.pod_typed(&text);
            }
        }
    }

    fn pod_follow(&mut self) {
        let Some(c) = &self.pods.cast else { return };
        let (key, name) = (c.key.clone(), cut(&c.feed.title, 40));
        let m = if self.pods.book.follows(&key) {
            self.pods.book.leave(&key);
            format!("{name} is no longer followed.")
        } else {
            match self.pods.book.follow(c) {
                Ok(()) => format!("You follow {name}. New episodes are looked for once a day."),
                Err(e) => return self.warn(e),
            }
        };
        self.pod_keep();
        self.say(m);
    }

    /// Esc on the page: from a podcast to where it was opened, and from there to the start. False when that is where it is.
    pub(super) fn pod_back(&mut self) -> bool {
        if !self.pod_deep() {
            return false;
        }
        let p = &mut self.pods;
        // An answer that is still on its way isn't wanted any more.
        (p.asked, p.waits, p.error) = (p.asked + 1, false, None);
        p.view = if p.view == View::Show { p.from } else { View::Start };
        (p.cast, p.tracks) = (None, Vec::new());
        if p.view == View::Start {
            p.found = Vec::new();
        }
        self.turn();
        self.top();
        self.fix(1);
        true
    }

    pub(super) fn pod_can_renew(&self) -> bool {
        match self.pods.view {
            View::Start => !self.pods.book.followed().is_empty(),
            View::Found => false,
            View::Show => self.pods.cast.is_some(),
        }
    }

    pub(super) fn pod_renewing(&self) -> bool {
        if self.pods.view == View::Start { self.pods.looking } else { self.pods.waits }
    }

    /// The user wants it anew, however new it is.
    pub(super) fn pod_renew(&mut self) {
        if self.pods.view == View::Start {
            self.pods.tried.clear();
            return self.pod_look(0, false);
        }
        let Some(key) = self.pods.cast.as_ref().map(|c| c.key.clone()) else { return };
        let secret = self.pods.book.secret(&key);
        (self.pods.asked, self.pods.waits) = (self.pods.asked + 1, true);
        let n = self.pods.asked;
        self.pod(Order::Open(n, Which::Kept(key, secret), 0));
    }

    /// The page opens.
    pub(super) fn pod_shown(&mut self) {
        self.pod_look(STALE, false);
    }

    /// Look for new episodes of the podcasts that weren't looked at for so long.
    fn pod_look(&mut self, age: u64, alone: bool) {
        let now = self.clock;
        self.pods.tried.retain(|t| t.1 <= now && now - t.1 < STALE);
        let mut old = self.pods.book.old(now, age);
        old.retain(|o| !self.pods.tried.iter().any(|t| t.0 == o.0));
        if self.pods.looking || old.is_empty() {
            return;
        }
        self.pods.looking = true;
        self.pod(Order::Look(old, alone));
    }

    pub(super) fn pod_news(&mut self, n: News) {
        match n {
            News::Found(n, r) if n == self.pods.asked => {
                let p = &mut self.pods;
                p.waits = false;
                match r {
                    Ok(v) => p.found = v,
                    Err(e) => p.error = Some(e),
                }
                // On the first one, past the buttons.
                self.sel[1] = self.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Pod(PodJob::Found(_)), ..))).filter(|_| self.pod_page()).unwrap_or(self.sel[1]);
            }
            News::Opened(n, r) if n == self.pods.asked => {
                let first = self.pods.cast.is_none();
                self.held(1, |a| {
                    let p = &mut a.pods;
                    p.waits = false;
                    match r {
                        Ok((c, e)) => {
                            p.error = e;
                            p.book.looked(&c.key, &c.feed, c.at, true);
                            p.changed |= p.book.follows(&c.key);
                            p.tracks = c.feed.episodes.iter().map(|e| c.track(e)).collect();
                            p.cast = Some(c);
                        }
                        Err(e) => p.error = Some(e),
                    }
                });
                if first && self.pod_page() {
                    // On the first episode of a podcast that is known, otherwise on "Follow".
                    let known = self.pods.cast.as_ref().is_some_and(|c| self.pods.book.follows(&c.key));
                    let want = |r: &Row| if known { matches!(r, Row::Song(..)) } else { matches!(r, Row::Do(Job::Pod(PodJob::Follow), ..)) };
                    self.sel[1] = self.rows(1).iter().position(want).unwrap_or(self.sel[1]);
                }
            }
            News::Found(..) | News::Opened(..) => {}
            News::Looked(key, f) => match f {
                Some(f) => {
                    let (now, open) = (self.clock, false);
                    self.held(1, |a| a.pods.book.looked(&key, &f, now, open));
                    self.pods.changed = true;
                }
                None => self.pods.tried.push((key, self.clock)),
            },
            News::LookedAll => self.pods.looking = false,
            News::Kept(Ok(b)) => {
                self.pods.failed = false;
                self.held(1, |a| a.pods.book.join(b));
            }
            News::Kept(Err(e)) => {
                // Said once; it is tried again after a while.
                self.pods.changed = true;
                if !std::mem::replace(&mut self.pods.failed, true) {
                    self.warn(e);
                }
            }
        }
        self.fix(1);
    }

    // ---- while an episode plays ----

    /// Where an episode starts: where it stopped, a little before that.
    pub(super) fn pod_from(&self, t: &Track, at: f64) -> f64 {
        if at > 0.0 || !is(t) || self.follows() {
            return at;
        }
        self.pods.book.place(t).filter(|p| !p.done).map_or(0.0, |p| (p.at - AGAIN).max(0.0))
    }

    /// A song or an episode starts, and nothing of the one before is changed yet. True when everything about the one before is over, as when one is a song and the other an episode.
    pub(super) fn pod_starts(&mut self, t: &Track, at: f64) -> bool {
        if !self.over {
            self.pod_mark();
        }
        let was = std::mem::replace(&mut self.pods.on, is(t));
        (self.pods.sounded, self.pods.left) = (is(t), at);
        self.pod_pace(Some(t));
        if is(t) && !was && self.in_room() && !self.follows() {
            self.say("An episode isn't shared. The others hear you again with your next song.");
        }
        was || is(t)
    }

    /// The podcast's speed while an episode of it plays, and the user's own with everything else. A room hears everything as it is.
    pub(super) fn pod_pace(&mut self, t: Option<&Track>) {
        let show = t.and_then(show_of).filter(|_| !self.in_room());
        let to = match (show, self.pods.own) {
            (Some(k), own) => {
                self.pods.own = own.or(Some((self.practice.speed, self.practice.pitch)));
                (self.pods.book.speed(k), 0)
            }
            (None, Some(own)) => {
                self.pods.own = None;
                own
            }
            (None, None) => return,
        };
        if to != (self.practice.speed, self.practice.pitch) {
            (self.practice.speed, self.practice.pitch) = to;
            self.cmds.push(Cmd::Pace(to.0, to.1));
        }
    }

    /// The speed was changed where it is for everything. While an episode plays it is the podcast's.
    pub(super) fn pod_paced(&mut self) {
        let Some(key) = self.now().and_then(show_of).filter(|_| self.pods.own.is_some()).map(String::from) else { return };
        if self.pods.book.speed(&key) != self.practice.speed {
            self.pods.book.set_speed(&key, self.practice.speed);
            self.pods.changed = true;
        }
    }

    /// Note where the episode is.
    pub(super) fn pod_mark(&mut self) {
        self.pods.marked = self.t;
        if (self.at - self.pods.left).abs() < 1.0 {
            return;
        }
        let Some(t) = self.now().filter(|t| is(t)).cloned().filter(|_| self.loaded && !self.ended) else { return };
        let done = t.secs as f64 > 2.0 * END && self.at >= t.secs as f64 - END;
        let was = self.pods.book.place(&t);
        if (self.at < BEGUN && was.is_none_or(|w| !w.done && w.at == 0.0)) || was.is_some_and(|w| w.done == done && (w.at - self.at).abs() < 1.0) {
            return;
        }
        let at = self.at;
        self.pods.left = at;
        self.pod_note(&t, at, done);
    }

    /// The program starts with this. An episode goes on where the last window stopped, which needn't be the one whose session this is.
    pub(super) fn pod_restored(&mut self, t: &Track) {
        if let Some(p) = self.pods.book.place(t).filter(|_| is(t)) {
            self.at = if p.done { 0.0 } else { p.at };
        }
        self.pods.left = self.at;
    }

    fn pod_note(&mut self, t: &Track, at: f64, done: bool) {
        // The rows above may become more or fewer.
        self.held(1, |a| a.pods.book.mark(t, at, done));
        self.pods.changed = true;
    }

    /// The sound came to its end.
    pub(super) fn pod_ended(&mut self) {
        if let Some(t) = self.now().filter(|t| is(t)).cloned().filter(|_| self.loaded) {
            // Without any length it can just as well be a connection that broke. Then the place is kept.
            let (at, done) = (self.at, t.secs > 0);
            self.pods.left = at;
            self.pod_note(&t, at, done);
        }
    }

    /// With every picture.
    pub(super) fn pod_tick(&mut self) {
        if self.pods.on {
            let on = self.sounding();
            let stopped = std::mem::replace(&mut self.pods.sounded, on) && !on;
            if !self.over && (stopped || (on && self.t - self.pods.marked >= MARK)) {
                self.pod_mark();
            }
        }
        if self.pods.changed && self.t - self.pods.kept >= MARK {
            self.pod_keep();
        }
        if self.t - self.pods.checked >= if self.pods.checked == 0.0 { FIRST } else { NEXT } {
            self.pods.checked = self.t;
            self.pod_look(DAILY, true);
        }
    }

    fn pod_keep(&mut self) {
        (self.pods.changed, self.pods.kept) = (false, self.t);
        let b = self.pods.book.clone();
        self.pod(Order::Keep(b));
    }

    /// The program ends. What is left to write down, if anything.
    pub fn pod_last(&mut self) -> Option<Book> {
        if !self.over {
            self.pod_mark();
        }
        std::mem::take(&mut self.pods.changed).then(|| self.pods.book.clone())
    }

    /// Seconds that `,` and `.` go back and on.
    pub(super) fn hops(&self) -> (f64, f64) {
        if self.pod_on() { (15.0, 30.0) } else { (10.0, 10.0) }
    }

    // ---- what is for songs only ----

    /// A key that only songs have was pressed on an episode. Says so.
    pub(super) fn pod_stays(&mut self, c: char) -> bool {
        let chosen = self.song().map(|s| s.0);
        // There the key is for what the cursor is on, whatever plays.
        let other = self.mode == Mode::Best || (self.focus == 1 && matches!(self.rows(1).get(self.sel[1]), Some(Row::Save(_))));
        let t = if matches!(c, 'd' | 'B') && !other { chosen.or_else(|| self.now().cloned()) } else { chosen };
        if !t.as_ref().is_some_and(is) {
            return false;
        }
        self.say(match c {
            'd' => "Episodes can't be saved on this PC yet.",
            'B' => "An episode has no other versions.",
            _ => STAYS,
        });
        true
    }

    /// Takes the episodes out of songs that go into a playlist. True when nothing is left.
    pub(super) fn pod_out(&mut self, tracks: &mut Vec<Track>) -> bool {
        let n = tracks.len();
        tracks.retain(|t| !is(t));
        let none = tracks.is_empty() && n > 0;
        if none {
            self.say(STAYS);
        }
        none
    }

    /// `x` on an episode of the page: finished, or not.
    pub(super) fn pod_x(&mut self) -> bool {
        let Some((t, From::Episode(_) | From::Going(_))) = self.song() else { return false };
        let done = self.pods.book.place(&t).is_some_and(|p| p.done);
        if self.now() == Some(&t) && self.sounding() {
            self.say("This episode is playing. It is finished when it ends.");
            return true;
        }
        self.pod_note(&t, 0.0, !done);
        self.say(format!("{} {}.", cut(&t.title, 40), if done { "starts from the beginning again" } else { "counts as finished" }));
        true
    }

    /// The row for an address in the search box that isn't of a music service.
    pub(super) fn pod_link(&self) -> Row<'_> {
        Row::Do(Job::Pod(PodJob::Paste), "Open it as a podcast".into(), None)
    }
}

#[cfg(test)]
#[path = "podcast_tests.rs"]
mod tests;
