//! The YouTube page showing all of YouTube: its start, and the searches and channels opened from it, one behind the other.
use super::*;
use crate::tube::{self, Answer, Entry, MOST, Mark, Video, What};

/// Searches and channels that esc goes back through.
const DEEP: usize = 8;
const TOPICS: usize = 6;
/// Where a list from the account's own pages says it is from.
pub(super) const MINE: &str = "tube mine";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TubeJob {
    Find,
    Later,
    Subscriptions,
    History,
    /// A channel followed here, and a topic of what was played.
    Followed(usize),
    Topic(usize),
    Follow,
    Shorts,
    More,
    Again,
    Back,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TubeRow {
    /// Music, or all of YouTube.
    Switch,
    /// A channel, a playlist or a part of a channel.
    Item(usize),
    /// A video without sound to play: live, not out yet, or for members.
    Video(usize),
}

pub struct View {
    what: What,
    name: String,
    pub entries: Vec<Entry>,
    more: Option<String>,
    failed: Option<String>,
    /// It was answered at least once.
    here: bool,
    /// The question under way, and whether it asks for what comes after.
    wait: Option<(u64, bool)>,
    spot: (usize, usize),
}

impl View {
    fn new(what: What, name: String) -> View {
        View { what, name, entries: Vec::new(), more: None, failed: None, here: false, wait: None, spot: (0, 0) }
    }
}

pub struct Tube {
    /// The start comes first, the open one last.
    views: Vec<View>,
    asked: u64,
    /// Somebody moved to the switch. Otherwise the cursor begins below it.
    pub(super) switch: bool,
    /// Playlists opened from here.
    lists: Vec<String>,
}

impl Default for Tube {
    fn default() -> Tube {
        Tube { views: vec![View::new(What::Home, "All of YouTube".into())], asked: 0, switch: false, lists: Vec::new() }
    }
}

impl Tube {
    pub fn view(&self) -> &View {
        &self.views[self.views.len() - 1]
    }
    /// The name of the open view, such as a channel's.
    pub(super) fn channel(&self) -> &str {
        &self.view().name
    }
    fn view_mut(&mut self) -> &mut View {
        let n = self.views.len() - 1;
        &mut self.views[n]
    }
}

pub fn video(r: &Entry) -> Option<&Video> {
    if let Entry::Video(v) = r { Some(v) } else { None }
}

impl App {
    /// The YouTube page is open and shows all of YouTube.
    pub fn tube_open(&self) -> bool {
        self.mode == Mode::Page(Page::YouTube) && self.set.tube.all
    }

    /// The row for the cursor: the switch only when it was meant, or when there is nothing else.
    pub(super) fn past_switch(&self, rows: &[Row], s: usize) -> usize {
        if self.tube.switch || !matches!(rows.get(s), Some(Row::Tube(TubeRow::Switch))) {
            return s;
        }
        (s + 1..rows.len()).find(|&i| rows[i].can()).unwrap_or(s)
    }

    /// For a playlist opened from here: whether its Shorts are wanted.
    pub fn tube_shorts(&self, id: &str) -> Option<bool> {
        self.tube.lists.iter().any(|l| l == id).then_some(self.set.tube.shorts)
    }

    /// Esc goes back inside the page.
    pub fn tube_deep(&self) -> bool {
        self.tube_open() && self.tube.views.len() > 1
    }

    fn tube_in(&self) -> bool {
        matches!(self.accounts[slot(Service::YouTube)], Account::In(_))
    }

    pub(super) fn tube_can_renew(&self) -> bool {
        self.tube.view().what != What::Home || self.tube_in()
    }

    pub(super) fn tube_waits(&self) -> bool {
        self.tube.view().wait.is_some()
    }

    // ---- rows ----

    pub(super) fn youtube_rows(&self) -> Vec<Row<'_>> {
        let mut o = vec![Row::Tube(TubeRow::Switch), Row::Blank];
        o.extend(if self.set.tube.all { self.tube_rows() } else { self.service_rows(Service::YouTube) });
        o
    }

    fn tube_rows(&self) -> Vec<Row<'_>> {
        let head = |t: &str| Row::Head(t.into(), String::new());
        let go = |j: TubeJob, t: &str| Row::Do(Job::Tube(j), t.into(), None);
        let v = self.tube.view();
        let start = v.what == What::Home;
        let mut o = vec![head(&v.name.to_uppercase())];
        if !start {
            o.push(go(TubeJob::Back, "Back"));
        }
        o.push(go(TubeJob::Find, "Search videos, channels and playlists"));
        if let What::Channel(id) = &v.what {
            o.push(go(TubeJob::Follow, if self.library.channels.iter().any(|c| c.0 == *id) { "Stop following it here" } else { "Follow it here: the channel, for its videos" }));
            o.push(Row::Do(Job::Follow(follow::FollowJob::Channel), "Follow the artist: new singles and albums on Home".into(), None));
        }
        let shorts = v.entries.iter().filter_map(video).filter(|v| v.mark == Mark::Short).count();
        if start || shorts > 0 {
            o.push(go(TubeJob::Shorts, if self.set.tube.shorts { "Hide Shorts" } else { "Show Shorts too" }));
        }
        if start {
            if self.tube_in() {
                o.extend([go(TubeJob::Subscriptions, "Subscriptions"), go(TubeJob::Later, "Watch later"), go(TubeJob::History, "History")]);
            } else {
                o.push(Row::Do(Job::Press('i'), "Sign in for your home page and subscriptions".into(), Some(Service::YouTube)));
                o.push(Row::Note("Without an account YouTube suggests nothing, so this page begins with a search.".into()));
            }
            o.extend([Row::Blank, head("CHANNELS YOU FOLLOW HERE")]);
            if self.library.channels.is_empty() {
                o.push(Row::Note("None yet. Open a channel and follow it. The list stays on this PC.".into()));
            }
            o.extend(self.library.channels.iter().enumerate().map(|(i, c)| go(TubeJob::Followed(i), &c.1)));
            let topics = self.topics();
            if !topics.is_empty() {
                o.extend([Row::Blank, head("TOPICS OF WHAT YOU PLAYED")]);
                o.extend(topics.iter().enumerate().map(|(i, t)| go(TubeJob::Topic(i), t)));
            }
            if !self.tube_in() {
                return o;
            }
            o.extend([Row::Blank, head("FOR YOU")]);
        } else {
            o.push(Row::Blank);
        }
        if let Some(e) = &v.failed {
            o.extend([Row::Warn(e.clone()), go(TubeJob::Again, "Try again")]);
            if v.what.mine() {
                o.push(Row::Do(Job::Press('i'), "Accounts".into(), Some(Service::YouTube)));
            }
            return o;
        }
        if !v.here {
            o.push(Row::Note("Getting this from YouTube...".into()));
            return o;
        }
        let before = o.len();
        // A heading waits until something stands under it: its Shorts may be hidden.
        let mut title = None;
        for (i, e) in v.entries.iter().enumerate() {
            let row = match e {
                Entry::Head(t) => {
                    title = Some(t);
                    continue;
                }
                Entry::Video(x) if x.mark == Mark::Short && !self.set.tube.shorts => continue,
                Entry::Tab { name: "Shorts", .. } if !self.set.tube.shorts => continue,
                Entry::Video(x) if x.plays() => Row::Song(&x.track, From::Tube(i)),
                Entry::Video(_) => Row::Tube(TubeRow::Video(i)),
                _ => Row::Tube(TubeRow::Item(i)),
            };
            if let Some(t) = title.take() {
                if o.len() > before {
                    o.push(Row::Blank);
                }
                if !t.is_empty() {
                    o.push(head(&t.to_uppercase()));
                }
            }
            o.push(row);
        }
        if o.len() == before {
            o.push(Row::Note(match &v.what {
                _ if shorts > 0 => "Only Shorts came, and they are hidden.",
                What::Home => "YouTube has no suggestions for this account yet.",
                What::Subscriptions => "Nothing new from your subscriptions.",
                What::Later => "Watch later is empty.",
                What::History => "YouTube keeps no history for this account.",
                What::Search(_) => "Nothing matches. Try fewer words.",
                What::Channel(_) | What::Tab(..) | What::List(_) => "This channel has nothing here.",
            }.into()));
        }
        if v.entries.len() >= MOST {
            o.extend([Row::Blank, Row::Note(format!("These are the first {MOST}. A search finds more."))]);
        } else if matches!(v.wait, Some((_, true))) {
            o.extend([Row::Blank, Row::Note("Getting more...".into())]);
        } else if v.more.is_some() {
            o.extend([Row::Blank, go(TubeJob::More, "Show more")]);
        }
        o
    }

    /// The artists and channels heard last. What came from this PC stays there.
    fn topics(&self) -> Vec<String> {
        let mut o: Vec<String> = Vec::new();
        for t in self.recent.iter().chain(&self.most).filter(|t| !matches!(t.service, Service::Local | Service::Podcast)) {
            let a = t.artist.split(',').next().unwrap_or("").trim();
            let a = a.strip_suffix(" - Topic").or(a.strip_suffix("VEVO")).unwrap_or(a);
            if !a.is_empty() && !o.iter().any(|x| x.eq_ignore_ascii_case(a)) {
                o.push(a.into());
            }
            if o.len() == TOPICS {
                break;
            }
        }
        o
    }

    // ---- what the rows do ----

    pub(super) fn tube_switch(&mut self, all: bool) {
        if self.set.tube.all == all {
            return;
        }
        self.tube.switch = true;
        self.set.tube.all = all;
        self.cmds.push(Cmd::Save);
        self.top();
        self.turn();
        if all {
            self.tube_show();
        } else if self.homes[slot(Service::YouTube)].is_none() {
            self.ask_front(Service::YouTube);
        }
    }

    pub(super) fn tube_enter(&mut self, r: TubeRow) {
        let i = match r {
            // The page is still coming, and nobody chose the switch: this was meant for a song.
            TubeRow::Switch if !self.tube.switch && self.homing[slot(Service::YouTube)] => return,
            TubeRow::Switch => return self.tube_switch(!self.set.tube.all),
            TubeRow::Item(i) | TubeRow::Video(i) => i,
        };
        let v = self.tube.view();
        match (v.entries.get(i), &v.what) {
            (Some(Entry::Video(x)), _) => {
                let why = match x.mark {
                    Mark::Live => "Live streams can't be played here. When it is over, YouTube may keep it as a video.",
                    Mark::Soon => "This video isn't out yet.",
                    _ => "This video is only for paying members of the channel.",
                };
                self.say(why);
            }
            (Some(Entry::Channel { id, name, .. }), _) => self.tube_go(What::Channel(id.clone()), name.clone()),
            (Some(Entry::List { id, name, .. }), _) => {
                let (id, name) = (id.clone(), name.clone());
                if !self.tube.lists.contains(&id) {
                    self.tube.lists.push(id.clone());
                }
                self.open_guest_list(Service::YouTube, ListId::YouTube(id), name);
            }
            (Some(Entry::Tab { key, name }), What::Channel(id)) => self.tube_go(What::Tab(id.clone(), key.clone()), format!("{name}: {}", v.name)),
            _ => {}
        }
    }

    pub(super) fn tube_job(&mut self, j: TubeJob) {
        match j {
            TubeJob::Find => self.ask(Ask::Tube),
            TubeJob::Later => self.tube_go(What::Later, "Watch later".into()),
            TubeJob::Subscriptions => self.tube_go(What::Subscriptions, "Subscriptions".into()),
            TubeJob::History => self.tube_go(What::History, "History".into()),
            TubeJob::Followed(i) => {
                if let Some((id, name)) = self.library.channels.get(i).cloned() {
                    self.tube_go(What::Channel(id), name);
                }
            }
            TubeJob::Topic(i) => {
                if let Some(t) = self.topics().get(i).cloned() {
                    self.tube_search(t);
                }
            }
            TubeJob::Follow => {
                let v = self.tube.view();
                let What::Channel(id) = &v.what else { return };
                let (id, name) = (id.clone(), v.name.clone());
                let was = self.library.channels.len();
                self.library.channels.retain(|c| c.0 != id);
                let new = self.library.channels.len() == was;
                if new {
                    self.library.channels.insert(0, (id, name.clone()));
                }
                self.cmds.push(Cmd::Save);
                let name = cut(&name, 40);
                self.say(if new { format!("{name} is on the first page of All of YouTube now.") } else { format!("{name} is no longer followed here.") });
            }
            TubeJob::Shorts => {
                self.held(1, |a| a.set.tube.shorts = !a.set.tube.shorts);
                self.cmds.push(Cmd::Save);
            }
            TubeJob::More => self.tube_ask(true),
            TubeJob::Again => self.tube_ask(false),
            TubeJob::Back => _ = self.tube_back(),
        }
    }

    pub(super) fn tube_search(&mut self, text: String) {
        // A link names one thing, and the other search opens those.
        if Self::linked(&text) {
            return self.paste(&text);
        }
        let name = format!("Results for {}", cut(&text, 40));
        // One search takes the place of the other.
        if self.tube.views.len() > 1 && matches!(self.tube.view().what, What::Search(_)) {
            self.tube.views.pop();
        }
        self.tube_go(What::Search(text), name);
    }

    fn tube_go(&mut self, what: What, name: String) {
        let spot = (self.sel[1], self.off[1]);
        self.tube.view_mut().spot = spot;
        if self.tube.views.len() >= DEEP {
            self.tube.views.remove(1);
        }
        self.tube.views.push(View::new(what, name));
        self.tube.switch = false;
        self.go(1);
        self.top();
        self.turn();
        self.tube_ask(false);
    }

    /// One step back inside the page. False when this is its start.
    pub(super) fn tube_back(&mut self) -> bool {
        if !self.tube_deep() {
            return false;
        }
        self.tube.views.pop();
        self.tube.switch = false;
        (self.sel[1], self.off[1]) = self.tube.view().spot;
        self.turn();
        self.fix(1);
        true
    }

    /// The page came into view.
    pub(super) fn tube_show(&mut self) {
        let v = self.tube.view();
        if !v.here && v.failed.is_none() && self.tube_can_renew() {
            self.tube_ask(false);
        }
    }

    fn tube_ask(&mut self, more: bool) {
        let n = self.tube.asked + 1;
        let v = self.tube.view_mut();
        if v.wait.is_some() || (more && v.more.is_none()) {
            return;
        }
        v.failed = None;
        v.wait = Some((n, more));
        let c = Cmd::Tube(n, v.what.clone(), v.more.clone().filter(|_| more));
        self.tube.asked = n;
        self.cmds.push(c);
    }

    /// The account goes, or another one is chosen: its lists leave the queues as well. Not when the saved login comes back at a start.
    pub(super) fn tube_forget(&mut self) {
        self.held(0, |a| {
            a.queue.forget(MINE);
            if let Some(p) = a.pending.as_mut().and_then(|p| p.pick.as_mut()) {
                a.queue.forget_pick(p, MINE);
            }
            a.focus_forget(MINE);
            a.room_forget(MINE);
        });
        (self.homes[slot(Service::YouTube)], self.homing[slot(Service::YouTube)]) = (None, false);
        self.tube_account();
    }

    /// Another account: what belonged to the one before goes, also answers still on their way.
    pub(super) fn tube_account(&mut self) {
        self.tube.views.retain(|v| !v.what.mine());
        self.tube.views.insert(0, View::new(What::Home, "All of YouTube".into()));
        if self.tube_open() {
            self.fix(1);
            self.tube_show();
        }
    }

    pub(super) fn tube_news(&mut self, n: u64, r: Result<Answer, String>) {
        // An answer for a page that was left.
        let Some(at) = self.tube.views.iter().position(|v| v.wait.is_some_and(|w| w.0 == n)) else { return };
        let more = self.tube.views[at].wait.take().is_some_and(|w| w.1);
        // The cursor goes to the first result, unless it was moved meanwhile.
        let seen = self.tube_open() && at + 1 == self.tube.views.len();
        let first = seen && at > 0 && !self.tube.views[at].here && self.rows(1).iter().skip(1).position(Row::can).is_some_and(|i| self.sel[1] == i + 1);
        let mut say = None;
        self.held(1, |a| {
            let v = &mut a.tube.views[at];
            match r {
                Err(e) if v.here => say = Some((e, true)),
                Err(e) => v.failed = Some(e),
                Ok(x) => {
                    let same = more && x.more == v.more;
                    if !more {
                        v.entries.clear();
                    }
                    let was = v.entries.len();
                    let new = tube::join(&mut v.entries, x.entries);
                    v.more = x.more.filter(|_| !same);
                    v.here = true;
                    if matches!(v.what, What::Channel(_)) && !x.name.is_empty() {
                        v.name = x.name;
                    }
                    let hidden = !a.set.tube.shorts && v.entries[was..].iter().filter_map(video).all(|v| v.mark == Mark::Short);
                    if more && new == 0 && v.more.is_none() {
                        say = Some(("That was all.".into(), false));
                    } else if more && hidden {
                        say = Some(("Nothing new came but Shorts or what is here already.".into(), false));
                    }
                }
            }
        });
        if first && let Some(i) = self.rows(1).iter().position(|r| matches!(r, Row::Song(_, From::Tube(_)) | Row::Tube(TubeRow::Item(_) | TubeRow::Video(_)))) {
            self.sel[1] = i;
            self.fix(1);
        }
        match say.filter(|_| seen) {
            Some((m, true)) => self.warn(m),
            Some((m, false)) => self.say(m),
            None => {}
        }
    }

    // ---- playing ----

    pub(super) fn tube_pick(&mut self, t: &Track, i: usize) -> Option<Pick> {
        if !std::mem::replace(&mut self.set.tube.told, true) {
            self.cmds.push(Cmd::Save);
            self.say("You hear the video's sound. TermiPlay shows no picture.");
        }
        // After a search result comes what fits to it, not the next result. And what was watched is nobody's queue:
        // it would be written down with the session.
        if matches!(self.tube.view().what, What::Search(_) | What::History | What::Later) {
            return Some(self.queue.pick_single(t));
        }
        let (l, i) = self.tube_list(i)?;
        self.queue.pick_in_list(&l, i)
    }

    /// The videos of this page that can be played, and the place of this one among them.
    pub(super) fn tube_list(&self, i: usize) -> Option<(Arc<List>, usize)> {
        let v = self.tube.view();
        let songs = |e: &[Entry]| e.iter().filter_map(video).filter(|x| x.plays() && (self.set.tube.shorts || x.mark != Mark::Short)).map(|x| x.track.clone()).collect::<Vec<_>>();
        let at = songs(v.entries.get(..i)?).len();
        Some((self.shared(List { from: if v.what.mine() { MINE } else { "tube" }.into(), name: v.name.clone(), tracks: songs(&v.entries) }), at))
    }
}

/// An answer as YouTube might give it, for the tests of the screen.
#[cfg(test)]
pub fn made_up(what: &What, more: Option<&str>) -> Result<Answer, String> {
    let from = more.map_or(0, |m| m.parse::<usize>().unwrap());
    let names = ["A talk", "केसरिया तेरा इश्क़ है पिया", "夜に駆ける", "A very long title that goes on and on, far past the end of any column in any window", "Emoji 🎵👩‍👩‍👧 video"];
    let marks = [Mark::None, Mark::Short, Mark::None, Mark::Live, Mark::None, Mark::Soon, Mark::None, Mark::Members];
    let mut entries = Vec::new();
    if let What::Channel(_) = what {
        entries.extend([Entry::Head("Playlists".into()), Entry::List { id: "PLabc".into(), name: "A list 夜".into(), about: "12 videos".into() }, Entry::Tab { key: "k".into(), name: "All playlists" }, Entry::Tab { key: "s".into(), name: "Shorts" }, Entry::Head("Videos".into())]);
    } else if from == 0 {
        entries.push(Entry::Channel { id: format!("UC{:022}", 1), name: "Someone".into(), about: "21M subscribers".into() });
    }
    entries.extend((from..from + 24).map(|i| Entry::Video(Video {
        track: Track { service: Service::YouTube, id: format!("v{i:010}").into(), title: names[i % names.len()].into(), artist: "Someone with a name".into(), secs: if i % 7 == 0 { 90_000 } else { 60 + i as u32 * 50 }, cover: None },
        age: "3 weeks ago".into(),
        views: "3.8M views".into(),
        mark: marks[i % marks.len()],
    })));
    Ok(Answer { name: "Someone".into(), entries, more: (from < 72).then(|| (from + 24).to_string()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::draw::draw;

    fn app() -> App {
        let mut a = App::new(Settings::default(), Library::default(), 7);
        a.resize(160, 42);
        a.show_page(Page::YouTube);
        a
    }
    fn all() -> App {
        let mut a = app();
        a.key(Key::Up);
        a.key(Key::Right);
        a
    }
    fn answer(a: &mut App) {
        for c in std::mem::take(&mut a.cmds) {
            if let Cmd::Tube(n, what, more) = c {
                a.hear(Event::Tube(n, made_up(&what, more.as_deref())));
            }
        }
    }
    fn asked(a: &App) -> Vec<(What, Option<String>)> {
        a.cmds.iter().filter_map(|c| if let Cmd::Tube(_, w, m) = c { Some((w.clone(), m.clone())) } else { None }).collect()
    }
    fn search(a: &mut App, t: &str) {
        a.key(Key::Char('/'));
        t.chars().for_each(|c| a.key(Key::Char(c)));
        a.key(Key::Enter);
    }
    fn choose(a: &mut App, text: &str) {
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(_, t, _) if t.starts_with(text))).unwrap_or_else(|| panic!("no row {text}"));
        a.key(Key::Enter);
    }
    fn has(a: &App, text: &str) -> bool {
        a.rows(1).iter().any(|r| matches!(r, Row::Do(_, t, _) | Row::Note(t) | Row::Warn(t) | Row::Head(t, _) if t.contains(text)))
    }
    fn screen(a: &App) -> String {
        let s = draw(a, true);
        (0..s.h).map(|y| s.row(y) + "\n").collect()
    }

    #[test]
    fn music_stays_as_it_is_and_the_choice_is_kept() {
        let mut a = app();
        assert!(!a.set.tube.all && matches!(a.rows(1)[0], Row::Tube(TubeRow::Switch)));
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Front(Service::YouTube, _))));
        let (page, old) = (a.rows(1).len(), a.service_rows(Service::YouTube).len());
        assert_eq!(page, old + 2);
        a.key(Key::Char('/'));
        assert!(a.typing == Typing::Search);
        a.key(Key::Esc);
        a.cmds.clear();
        a.key(Key::Up);
        a.key(Key::Enter);
        assert!(a.set.tube.all && a.cmds.contains(&Cmd::Save) && asked(&a).is_empty(), "a guest has no home page to ask for");
        // The mouse chooses too.
        let s = draw(&a, true);
        let at = s.hits.iter().find(|h| h.act == Act::Step(0, -1)).unwrap().act;
        a.click(at, 0.0);
        assert!(!a.set.tube.all);
        // Settings from before know nothing of this.
        let old: Settings = serde_json::from_str(r#"{"theme":"Festival"}"#).unwrap();
        assert!(!old.tube.all && !old.tube.shorts);
        let old: Library = serde_json::from_str(r#"{"saved":[],"playlists":[["PLx","Mix"]]}"#).unwrap();
        assert!(old.channels.is_empty() && old.playlists.len() == 1);
    }

    #[test]
    fn enter_on_the_music_page_does_what_it_always_did() {
        // Nothing can be chosen yet but the switch, and then the songs come.
        let mut a = App::new(Settings::default(), Library::default(), 7);
        a.resize(160, 42);
        a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
        a.show_page(Page::YouTube);
        a.key(Key::Enter);
        assert!(!a.set.tube.all);
        let t = Track { service: Service::YouTube, id: "aaaaaaaaaaa".into(), title: "T".into(), artist: "A".into(), secs: 100, cover: None };
        a.hear(Event::Front(Service::YouTube, Ok(vec![explore::Shelf { name: "Mixes".into(), items: vec![explore::Item::Song(t)] }])));
        assert!(matches!(a.rows(1)[a.sel[1]], Row::Song(..)), "row {}", a.sel[1]);
        a.key(Key::Enter);
        assert!(!a.set.tube.all && a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))));
        // Left and right go to the other panes, unless the switch has something to change.
        let mut a = app();
        assert!(a.sel[1] > 1);
        a.key(Key::Left);
        assert_eq!(a.focus, 0);
        a.key(Key::Right);
        a.key(Key::Up);
        assert!(a.focus == 1 && a.sel[1] == 0);
        a.key(Key::Left);
        assert!(a.focus == 0 && !a.set.tube.all);
        a.key(Key::Right);
        a.key(Key::Right);
        assert!(a.focus == 1 && a.set.tube.all && a.sel[1] == 0);
        a.key(Key::Right);
        assert!(a.focus == 2 && a.set.tube.all);
    }

    #[test]
    fn a_video_is_seen_whole() {
        let mut a = all();
        a.resize(120, 30);
        search(&mut a, "x");
        answer(&mut a);
        let whole = |a: &App, how: &str| {
            let rows = a.rows(1);
            let (at, s) = (a.offsets(&rows).0, a.sel[1]);
            assert!(at[s] >= a.off[1] && at[s] + a.height(&rows[s]) <= a.off[1] + a.lines(1), "{how}: row {s}");
        };
        for _ in 0..30 {
            a.key(Key::Down);
            whole(&a, "down");
        }
        for _ in 0..30 {
            a.key(Key::Up);
            whole(&a, "up");
        }
        for d in [1; 25].into_iter().chain([-1; 25]) {
            a.scroll(1, d);
            whole(&a, "wheel");
        }
    }

    /// The names of what was watched stay out of the file that is written every few seconds.
    #[test]
    fn what_was_watched_is_not_written_down() {
        let signed = || {
            let mut a = all();
            a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
            answer(&mut a);
            a
        };
        for page in ["History", "Watch later"] {
            let mut a = signed();
            choose(&mut a, page);
            answer(&mut a);
            a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
            a.key(Key::Enter);
            let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
            a.hear(Event::Started(t));
            let s = serde_json::to_string(&a.session()).unwrap();
            assert!(s.contains("v0000000000") && !s.contains("v0000000002"), "{page}: {s}");
        }
        // What the account's own pages brought goes with it, but not what was added by hand.
        let mut a = signed();
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
        a.key(Key::Enter);
        let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
        a.hear(Event::Started(t));
        assert!(a.queue.upcoming().count() > 5);
        a.key(Key::Down);
        a.key(Key::Char('a'));
        a.job(Job::YouTubeOut);
        let s = serde_json::to_string(&a.session()).unwrap();
        assert!(a.queue.upcoming().count() == 0 && a.queue.added.len() == 1 && a.now().is_some() && !s.contains("v0000000004"), "{s}");
        // A list from elsewhere stays.
        let mut a = signed();
        search(&mut a, "x");
        answer(&mut a);
        a.key(Key::Enter);
        answer(&mut a);
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
        a.key(Key::Enter);
        let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
        a.hear(Event::Started(t));
        a.job(Job::YouTubeOut);
        assert!(a.queue.upcoming().count() > 5);
    }

    /// An account whose home page plays, as far as its session goes.
    fn from_home() -> App {
        let mut a = all();
        a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
        answer(&mut a);
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
        a.key(Key::Enter);
        let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
        a.hear(Event::Started(t));
        assert!(a.queue.upcoming().count() > 5);
        a
    }

    /// Signing out is a job of this program; nothing is heard from outside after it.
    #[test]
    fn signing_out_leaves_nothing_of_the_account() {
        for page in ["History", "Watch later", ""] {
            let mut a = from_home();
            a.homes[slot(Service::YouTube)] = Some(Ok(Vec::new()));
            if !page.is_empty() {
                choose(&mut a, page);
                answer(&mut a);
            }
            assert!(a.rows(1).iter().any(|r| matches!(r, Row::Song(..))));
            a.job(Job::YouTubeOut);
            assert!(!a.rows(1).iter().any(|r| matches!(r, Row::Song(_, From::Tube(_)))) && a.tube.views.len() == 1, "{page}");
            assert!(a.queue.upcoming().count() == 0 && a.session().context.is_none() && a.homes[slot(Service::YouTube)].is_none());
        }
        // A song that is about to start brings its list no more.
        let mut a = from_home();
        a.key(Key::Down);
        a.key(Key::Enter);
        let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
        a.job(Job::YouTubeOut);
        a.hear(Event::Started(t.clone()));
        assert!(a.now() == Some(&t) && a.queue.upcoming().count() == 0 && a.session().context.is_none());
        // Nor does one that is gone back to.
        let mut a = from_home();
        a.key(Key::Char('n'));
        let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
        a.hear(Event::Started(t));
        let back = a.queue.back().unwrap();
        let t = back.track.clone();
        a.launch(Some(back), t.clone(), 0.0, false);
        a.job(Job::YouTubeOut);
        a.hear(Event::Started(t.clone()));
        assert!(a.now() == Some(&t) && a.session().context.is_none());
        // The queues that wait for the end of a break.
        let s = from_home().session();
        let mut a = all();
        a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
        a.restore(Session { work: Some(Box::new(s)), ..Session::default() });
        assert!(a.session().work.is_some_and(|w| w.context.is_some()));
        a.job(Job::YouTubeOut);
        assert!(a.session().work.is_some_and(|w| w.context.is_none() && w.now.is_some()));
    }

    /// The page is asked for anew after signing out: an answer for the account never comes, whether it was on its way already or not.
    #[test]
    fn the_music_page_comes_back_after_signing_out() {
        for under_way in [false, true] {
            let mut a = app();
            a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
            a.show_page(Page::YouTube);
            assert!(a.homing[1]);
            if !under_way {
                a.hear(Event::Front(Service::YouTube, Ok(Vec::new())));
            }
            a.cmds.clear();
            a.job(Job::YouTubeOut);
            let at = |f: fn(&Cmd) -> bool| a.cmds.iter().position(f).unwrap();
            assert!(at(|c| matches!(c, Cmd::SignOut(Service::YouTube))) < at(|c| matches!(c, Cmd::Front(Service::YouTube, _))), "{under_way}: {:?}", a.cmds);
            assert!(a.homing[1]);
            a.hear(Event::Front(Service::YouTube, Ok(Vec::new())));
            assert!(!a.homing[1]);
        }
    }

    /// At every start the program signs in again by itself.
    #[test]
    fn a_list_of_the_account_is_still_there_after_a_restart() {
        let s = serde_json::to_string(&from_home().session()).unwrap();
        let mut a = all();
        a.restore(serde_json::from_str(&s).unwrap());
        a.hear(Event::Account(Service::YouTube, Account::Busy));
        a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
        assert!(a.queue.upcoming().count() > 5);
        // Without a connection too.
        a.hear(Event::Account(Service::YouTube, Account::Failed("No connection.".into())));
        assert!(a.queue.upcoming().count() > 5);
        // Another login is somebody else, perhaps.
        a.youtube_in(Login::File(PathBuf::from("other.txt")));
        assert!(a.queue.upcoming().count() == 0);
    }

    #[test]
    fn a_search_shows_plays_and_goes_on() {
        let mut a = all();
        a.cmds.clear();
        search(&mut a, "talks");
        assert_eq!(asked(&a), [(What::Search("talks".into()), None)]);
        assert!(has(&a, "Getting this from YouTube"));
        answer(&mut a);
        assert!(matches!(a.rows(1)[a.sel[1]], Row::Tube(TubeRow::Item(0))), "the cursor is on the first result");
        let s = screen(&a);
        for t in ["RESULTS FOR TALKS", "21M subscribers", "Someone with a name · 3 weeks ago · 3.8M views", "25:00:00", "Live", "Not out yet"] {
            assert!(s.contains(t), "{t}\n{s}");
        }
        // Everything that works with songs: the queue, then playing.
        a.key(Key::Down);
        a.key(Key::Char('a'));
        assert_eq!(a.queue.added.len(), 1);
        a.key(Key::Enter);
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Start(t, _) if &*t.id == "v0000000000")) && a.msg.contains("no picture"));
        a.msg.clear();
        a.key(Key::Enter);
        assert!(!a.msg.contains("no picture"), "said once");
        // More at the end, asked once, with the selection where it was.
        let n = a.rows(1).len();
        choose(&mut a, "Show more");
        let at = a.sel[1];
        a.job(Job::Tube(TubeJob::More));
        assert_eq!(asked(&a).iter().filter(|q| q.1.as_deref() == Some("24")).count(), 1);
        answer(&mut a);
        assert!(a.rows(1).len() > n && a.sel[1] >= at);
        // Without a connection what is here stays, and it can be tried again.
        a.cmds.clear();
        choose(&mut a, "Show more");
        let Some(Cmd::Tube(id, ..)) = a.cmds.last().cloned() else { panic!() };
        let n = a.tube.view().entries.len();
        a.hear(Event::Tube(id, Err("No connection.".into())));
        assert!(a.tube.view().entries.len() == n && a.bad && has(&a, "Show more"));
        // The same key again would go round for ever.
        a.cmds.clear();
        choose(&mut a, "Show more");
        let Some(Cmd::Tube(id, _, key)) = a.cmds.last().cloned() else { panic!() };
        a.hear(Event::Tube(id, Ok(Answer { more: key, ..Answer::default() })));
        assert!(!has(&a, "Show more") && a.msg == "That was all.");
    }

    #[test]
    fn shorts_are_hidden_until_wanted() {
        let mut a = all();
        search(&mut a, "x");
        answer(&mut a);
        let shorts = |a: &App| a.rows(1).iter().filter(|r| matches!(r, Row::Song(_, From::Tube(i)) if video(&a.tube.view().entries[*i]).unwrap().mark == Mark::Short)).count();
        assert_eq!(shorts(&a), 0);
        choose(&mut a, "Show Shorts");
        assert!(shorts(&a) == 3 && a.set.tube.shorts && screen(&a).contains("Short"));
    }

    #[test]
    fn channels_open_are_followed_and_lead_back() {
        let mut a = all();
        search(&mut a, "x");
        answer(&mut a);
        let was = a.sel[1];
        a.key(Key::Enter);
        assert!(matches!(&asked(&a)[..], [(What::Channel(id), None)] if id.len() == 24));
        answer(&mut a);
        assert!(has(&a, "PLAYLISTS") && has(&a, "VIDEOS"));
        assert!(screen(&a).contains("the channel, for its videos") && screen(&a).contains("the artist: new singles and albums on Home"));
        choose(&mut a, "Follow it here");
        assert!(a.library.channels[0].1 == "Someone" && has(&a, "Stop following") && a.cmds.contains(&Cmd::Save));
        // The next video of the channel follows the one that is played.
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Song(..))).unwrap();
        a.key(Key::Enter);
        let Some(Cmd::Start(t, _)) = a.cmds.iter().rev().find(|c| matches!(c, Cmd::Start(..))).cloned() else { panic!() };
        a.hear(Event::Started(t));
        assert_eq!(&*a.next_up().unwrap().track.id, "v0000000002", "not the hidden Short");
        // A playlist opens like any other, and esc comes back here step by step.
        a.cmds.clear();
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Tube(TubeRow::Item(_)))).unwrap();
        a.key(Key::Enter);
        assert!(a.mode == Mode::List && a.cmds.contains(&Cmd::Load(ListId::YouTube("PLabc".into()))));
        assert!(a.tube_shorts("PLabc") == Some(false) && a.tube_shorts("PLother").is_none(), "only lists from here are asked about Shorts");
        a.key(Key::Esc);
        assert!(a.tube_open() && has(&a, "Stop following"));
        a.key(Key::Esc);
        assert!(has(&a, "RESULTS FOR X") && a.sel[1] == was);
        a.key(Key::Esc);
        assert!(has(&a, "CHANNELS YOU FOLLOW HERE") && has(&a, "Someone"));
        a.key(Key::Esc);
        assert_eq!(a.mode, Mode::Page(Page::Home));
    }

    #[test]
    fn what_cannot_be_played_says_why() {
        let mut a = all();
        search(&mut a, "x");
        answer(&mut a);
        for (i, why) in [(4, "Live streams"), (6, "isn't out yet"), (8, "members")] {
            a.cmds.clear();
            a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Tube(TubeRow::Video(n)) if *n == i)).unwrap();
            a.key(Key::Enter);
            assert!(a.msg.contains(why) && !a.cmds.iter().any(|c| matches!(c, Cmd::Start(..))), "{}", a.msg);
        }
    }

    #[test]
    fn a_lost_channel_and_a_late_answer() {
        let mut a = all();
        a.library.channels = vec![("UCaaaaaaaaaaaaaaaaaaaaaa".into(), "Gone".into())];
        choose(&mut a, "Gone");
        let Some(Cmd::Tube(n, ..)) = a.cmds.last().cloned() else { panic!() };
        a.hear(Event::Tube(n, Err("This channel does not exist.".into())));
        assert!(has(&a, "does not exist") && has(&a, "Try again") && has(&a, "Stop following"));
        choose(&mut a, "Try again");
        let Some(Cmd::Tube(n, ..)) = a.cmds.last().cloned() else { panic!() };
        a.key(Key::Esc);
        a.hear(Event::Tube(n, made_up(&What::Home, None)));
        assert!(a.tube.view().entries.is_empty(), "nobody waits for it any more");
    }

    #[test]
    fn an_account_brings_its_pages_and_takes_them_along() {
        let mut a = all();
        assert!(has(&a, "Sign in for your home page") && !has(&a, "Watch later"));
        a.key(Key::Char('R'));
        assert!(asked(&a).is_empty());
        a.hear(Event::Account(Service::YouTube, Account::In(String::new())));
        assert_eq!(asked(&a), [(What::Home, None)]);
        answer(&mut a);
        assert!(has(&a, "FOR YOU") && a.rows(1).iter().any(|r| matches!(r, Row::Song(_, From::Tube(_)))));
        for (row, what) in [("Subscriptions", What::Subscriptions), ("Watch later", What::Later), ("History", What::History)] {
            a.cmds.clear();
            choose(&mut a, row);
            assert_eq!(asked(&a), [(what, None)]);
            a.key(Key::Esc);
        }
        a.cmds.clear();
        choose(&mut a, "History");
        let Some(Cmd::Tube(n, ..)) = a.cmds.last().cloned() else { panic!() };
        a.job(Job::YouTubeOut);
        a.hear(Event::Tube(n, made_up(&What::History, None)));
        assert!(!has(&a, "FOR YOU") && a.tube.views.len() == 1 && a.tube.view().entries.is_empty());
    }

    #[test]
    fn topics_come_from_what_was_played_elsewhere_than_on_this_pc() {
        let mut a = all();
        let t = |s, id: &str, by: &str| Track { service: s, id: id.into(), title: "T".into(), artist: by.into(), secs: 100, cover: None };
        a.recent = vec![t(Service::Local, "C:\\a", "Private"), t(Service::YouTube, "aaaaaaaaaaa", "Nirvana - Topic"), t(Service::Spotify, "b", "nirvana, Other"), t(Service::YouTube, "ccccccccccc", "")];
        assert_eq!(a.topics(), ["Nirvana"]);
        choose(&mut a, "Nirvana");
        assert_eq!(asked(&a), [(What::Search("Nirvana".into()), None)]);
        // A link goes to the search that opens links.
        a.key(Key::Esc);
        a.tube_search("https://youtu.be/NJAv_7lHUIU".into());
        assert!(a.mode == Mode::Search && a.text.contains("youtu.be"));
    }

    #[test]
    fn it_fits_into_every_window() {
        for (w, h) in [(64, 18), (80, 24), (120, 30), (209, 52)] {
            for pics in [true, false] {
                let mut a = all();
                a.resize(w, h);
                search(&mut a, "x");
                answer(&mut a);
                for _ in 0..40 {
                    a.key(Key::Down);
                    a.advance(200.0, &[0.0; BANDS]);
                    let s = draw(&a, pics);
                    let last = s.row(a.player_top() - 1);
                    assert!(!last.contains("3 weeks ago") || w >= 84, "{w}x{h}: {last}");
                }
                assert!((0..h).any(|y| draw(&a, pics).row(y).contains("3 weeks ago")), "{w}x{h}");
            }
        }
    }
}
