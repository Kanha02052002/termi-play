//! Artists that are followed: who they are on YouTube Music, and what came out since. Asked without an account.
//! The file belongs to all windows: a change is made in what it holds now, never in what this window remembers.
use crate::model::{Service, Track};
use crate::{store, tube, win, youtube};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

/// Artists that can be followed, and new things kept of each.
pub const MOST: usize = 100;
pub const NEWS: usize = 30;
pub const FILE: &str = "follow.json";
/// What was seen on an artist's page is remembered as numbers, two for each thing. A whole page always has room.
const KNOWN: usize = 400;
const SHELVES: usize = 5;
const SHELF: usize = 40;
const DAY: u64 = 24 * 60 * 60;
/// Nobody is asked about again before this much time has passed.
const PAUSE: u64 = 20 * 60 * 60;
/// New singles of one look whose song is looked up, so that it can be used like any other song.
const SONGS: usize = 5;
/// Artists shown to choose from.
const CHOICES: usize = 12;
const ARTISTS_ONLY: &str = "EgWKAQIgAWoKEAkQBRAKEAMQBA==";
const CHANGED: &str = "YouTube Music sent a page that TermiPlay can't read. It may have changed: run termi-play update.";

/// A single, an EP or an album.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    /// Opens with `youtube::playlist`.
    pub id: String,
    pub name: String,
    /// "Album", "Single" or "EP".
    pub kind: String,
    /// 0 when unknown. YouTube Music tells no day.
    pub year: u16,
    /// When it was found, in seconds since 1970.
    pub found: u64,
    pub seen: bool,
    /// The song of a single that has only one.
    pub song: Option<Track>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Artist {
    pub id: String,
    pub name: String,
    /// When their page was asked for, and when it was last read.
    pub asked: u64,
    pub looked: u64,
    known: Vec<u32>,
    /// What turned up below known things at the last look: an old thing that moved up, or a new one in an odd place.
    unsure: Vec<u32>,
    /// What came out since they are followed, newest first.
    pub news: Vec<Release>,
    /// The newest thing on their page, also from before.
    pub last: Option<Release>,
}

impl Artist {
    pub fn new(id: &str, name: &str) -> Artist {
        Artist { id: id.into(), name: name.into(), ..Artist::default() }
    }

    fn knows(&self, r: &Release) -> bool {
        // The same thing often comes back under another id.
        numbers(r).iter().any(|n| self.known.contains(n))
    }

    fn doubts(&self, r: &Release) -> bool {
        numbers(r).iter().any(|n| self.unsure.contains(n))
    }

    /// What of this page is new. The page names only the year, and shows some ten things of a kind: old ones move up into view.
    fn fresh(&self, now: u64, p: &Page) -> Vec<Release> {
        // At the first look everything is from before.
        if self.looked == 0 {
            return Vec::new();
        }
        // In January there are still things of December to come. When the clock was ahead, that look says nothing about the year.
        let year = if self.looked > now { year(now) - 1 } else { year(self.looked.saturating_sub(30 * DAY)) };
        let mut seen = HashSet::new();
        p.shelves.iter().flat_map(|s| {
            // What stands above something that was there before can't have moved up from below.
            let known = s.all.iter().rposition(|r| self.knows(r)).unwrap_or(0);
            let end = s.all.iter().rposition(|r| self.knows(r) || self.doubts(r)).filter(|_| s.more).unwrap_or(s.all.len());
            s.all[..end].iter().enumerate().filter(move |(i, r)| *i < known || !self.doubts(r)).map(|(_, r)| r)
        }).filter(|r| !self.knows(r) && (r.year == 0 || r.year >= year) && seen.insert(&r.id)).cloned().collect()
    }

    /// Nothing can be read where there was something before.
    fn bare(&self, p: &Page) -> bool {
        p.all().next().is_none() && !self.known.is_empty()
    }

    fn take(&mut self, now: u64, p: &Page) {
        self.asked = now;
        if !p.name.is_empty() {
            self.name = p.name.clone();
        }
        // Without releases it counts only when it is sure that there are none. Otherwise what was there before isn't known yet, or can't be read now.
        if p.all().next().is_none() {
            if p.none && self.known.is_empty() {
                self.looked = now;
            }
            return;
        }
        let mut new = self.fresh(now, p);
        new.iter_mut().for_each(|r| (r.found, r.seen) = (now, false));
        let single = |r: &&Release| (r.year, r.kind != "Album");
        if let Some(r) = new.first().or_else(|| if self.last.is_none() { p.all().rev().max_by_key(single) } else { None }) {
            self.last = Some(r.clone());
        }
        let unsure = |r: &&Release| self.looked > 0 && !self.knows(r) && (r.year == 0 || r.year + 1 >= year(now)) && !new.iter().any(|n| n.id == r.id);
        let (unsure, sure): (Vec<_>, Vec<_>) = p.all().partition(unsure);
        self.unsure = unsure.into_iter().flat_map(numbers).collect();
        for r in sure.into_iter().rev() {
            let n = numbers(r);
            self.known.retain(|k| !n.contains(k));
            self.known.extend(n);
        }
        new.append(&mut self.news);
        self.news = new;
        self.news.iter_mut().for_each(|r| r.found = r.found.min(now));
        self.looked = now;
        self.tidy();
    }

    fn tidy(&mut self) {
        self.news.truncate(NEWS);
        self.known.drain(..self.known.len().saturating_sub(KNOWN));
        self.unsure.truncate(KNOWN);
    }
}

/// By its id, and by its kind, name and year: another record can have the name of an old one.
fn numbers(r: &Release) -> [u32; 2] {
    let n = |s: &str| s.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    [n(&r.id), n(&format!("{}\n{}\n{}", r.kind, r.name.to_lowercase(), r.year))]
}

fn year(secs: u64) -> u16 {
    (1970.0 + secs as f64 / (365.2425 * DAY as f64)) as u16
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Follows {
    pub artists: Vec<Artist>,
    /// Look once a day without being asked.
    pub by_itself: bool,
}

impl Default for Follows {
    fn default() -> Follows {
        Follows { artists: Vec::new(), by_itself: true }
    }
}

/// Each can be made twice without harm.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Follow(Box<Artist>),
    Unfollow(String),
    /// Artist and thing.
    Seen(Vec<(String, String)>),
    Asked(String, u64),
    Looked(String, u64, Page),
    ByItself(bool),
}

impl Follows {
    pub fn get(&self, id: &str) -> Option<&Artist> {
        self.artists.iter().find(|a| a.id == id)
    }

    fn of(&mut self, id: &str) -> Option<&mut Artist> {
        self.artists.iter_mut().find(|a| a.id == id)
    }

    pub fn make(&mut self, c: &Change) {
        match c {
            Change::Follow(a) => {
                if self.get(&a.id).is_none() && self.artists.len() < MOST {
                    self.artists.push((**a).clone());
                }
            }
            Change::Unfollow(id) => self.artists.retain(|a| a.id != *id),
            Change::Seen(all) => {
                for (a, r) in all {
                    if let Some(r) = self.of(a).and_then(|a| a.news.iter_mut().find(|x| x.id == *r)) {
                        r.seen = true;
                    }
                }
            }
            Change::Asked(id, now) => _ = self.of(id).map(|a| a.asked = *now),
            Change::Looked(id, now, p) => _ = self.of(id).map(|a| a.take(*now, p)),
            Change::ByItself(on) => self.by_itself = *on,
        }
    }

    /// A file may hold anything.
    pub fn tidy(&mut self) {
        let mut seen = HashSet::new();
        self.artists.retain(|a| tube::channel_id(&a.id) && seen.insert(a.id.clone()));
        self.artists.truncate(MOST);
        for a in &mut self.artists {
            a.news.retain(|r| list_id(&r.id));
            a.tidy();
        }
    }

    /// Whose page to ask for next. Each is asked at most once a day; only someone whose last look failed can be tried again by hand.
    pub fn next(&self, now: u64, by_hand: bool) -> Option<&Artist> {
        self.next_of(now, by_hand, &|_| true)
    }

    pub fn next_of(&self, now: u64, by_hand: bool, may: &dyn Fn(&str) -> bool) -> Option<&Artist> {
        self.artists.iter().filter(|a| due(a, now, by_hand) && may(&a.id)).min_by_key(|a| (a.looked > 0, a.asked))
    }
}

fn due(a: &Artist, now: u64, by_hand: bool) -> bool {
    // A clock that was wrong doesn't hold it up.
    a.asked == 0 || a.asked.abs_diff(now) >= PAUSE || (by_hand && a.asked != a.looked)
}

// ---- reading ----

/// Things of one kind, as the page shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub all: Vec<Release>,
    /// There are others that aren't shown.
    pub more: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub name: String,
    pub shelves: Vec<Shelf>,
    /// Everything on it could be read, and there is no release.
    pub none: bool,
}

impl Page {
    fn all(&self) -> impl DoubleEndedIterator<Item = &Release> {
        self.shelves.iter().flat_map(|s| &s.all)
    }
}

fn list_id(s: &str) -> bool {
    (2..80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// An artist's page: the shelves with albums, EPs and singles. Videos and playlists of others are left out.
fn read(v: &Value) -> Result<Page, String> {
    let name = ["musicImmersiveHeaderRenderer", "musicVisualHeaderRenderer", "musicHeaderRenderer"].iter().find_map(|k| youtube::all(v, k).first().map(|h| tube::text(&h["title"]))).unwrap_or_default();
    let shelves: Vec<Shelf> = youtube::all(v, "musicCarouselShelfRenderer").into_iter().take(20).filter_map(|s| {
        let all: Vec<Release> = s["contents"].as_array()?.iter().take(SHELF).filter_map(|c| release(&c["musicTwoRowItemRenderer"])).collect();
        (!all.is_empty()).then(|| Shelf { all, more: !youtube::all(&s["header"], "moreContentButton").is_empty() })
    }).take(SHELVES).collect();
    if name.is_empty() && shelves.is_empty() { Err(CHANGED.into()) } else {
        let none = shelves.is_empty() && !name.is_empty() && plain(v);
        Ok(Page { name, shelves, none })
    }
}

/// Whether a page has only parts and cards that are known, and no record among them that couldn't be read.
fn plain(v: &Value) -> bool {
    let only = |v: &Value, known: &[&str]| v.as_array().is_some_and(|all| all.iter().all(|x| x.as_object().is_some_and(|o| !o.is_empty() && o.keys().all(|k| known.contains(&k.as_str())))));
    let lists = youtube::all(v, "sectionListRenderer");
    !lists.is_empty()
        && lists.iter().all(|l| only(&l["contents"], &["musicShelfRenderer", "musicCarouselShelfRenderer", "musicDescriptionShelfRenderer"]))
        && youtube::all(v, "musicCarouselShelfRenderer").iter().all(|s| only(&s["contents"], &["musicTwoRowItemRenderer", "musicResponsiveListItemRenderer"]))
        && !youtube::all(v, "musicTwoRowItemRenderer").iter().any(|c| c["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().is_some_and(|b| b.starts_with("MPRE")))
}

fn release(r: &Value) -> Option<Release> {
    r["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().filter(|b| b.starts_with("MPRE"))?;
    // The page of an album has another id; its play button names the list with the songs.
    let id = youtube::all(&r["thumbnailOverlay"], "watchPlaylistEndpoint").first()?["playlistId"].as_str().filter(|i| list_id(i))?;
    let (name, about) = (tube::text(&r["title"]), tube::text(&r["subtitle"]));
    let parts: Vec<&str> = about.split(" • ").collect();
    let kind = parts.iter().find(|p| matches!(**p, "Single" | "EP")).unwrap_or(&"Album");
    let year = parts.iter().rev().find_map(|p| p.parse().ok().filter(|y| (1000..3000).contains(y))).unwrap_or(0);
    (!name.is_empty()).then(|| Release { id: id.into(), name, kind: kind.to_string(), year, ..Release::default() })
}

/// Somebody who could be meant.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    /// How many people listen, in YouTube's words.
    pub about: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    pub all: Vec<Choice>,
    /// It is this one, or each of them has exactly the name that was asked for.
    pub exact: bool,
}

fn artist_at(go: &Value) -> Option<&str> {
    let b = &go["browseEndpoint"];
    let artist = b["browseEndpointContextSupportedConfigs"]["browseEndpointContextMusicConfig"]["pageType"] == "MUSIC_PAGE_TYPE_ARTIST";
    b["browseId"].as_str().filter(|i| artist && tube::channel_id(i))
}

fn add(all: &mut Vec<Choice>, c: Choice) {
    if !c.name.is_empty() && all.len() < CHOICES && !all.iter().any(|a| a.id == c.id) {
        all.push(c);
    }
}

/// The artists that the player page names for this song, with their ids.
fn of_song(v: &Value, id: &str) -> Vec<Choice> {
    let mut o = Vec::new();
    let all = youtube::all(v, "playlistPanelVideoRenderer");
    for r in all.iter().find(|r| r["videoId"] == id).and_then(|r| r["longBylineText"]["runs"].as_array()).into_iter().flatten() {
        if let Some(i) = artist_at(&r["navigationEndpoint"]) {
            add(&mut o, Choice { id: i.into(), name: tube::clean(r["text"].as_str().unwrap_or("")), about: String::new() });
        }
    }
    o
}

fn found(v: &Value) -> Vec<Choice> {
    let mut o = Vec::new();
    for r in youtube::all(v, "musicResponsiveListItemRenderer") {
        let column = |i: usize| tube::text(&r["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
        if let Some(i) = artist_at(&r["navigationEndpoint"]) {
            let about = column(1);
            add(&mut o, Choice { id: i.into(), name: column(0), about: about.split_once(" • ").map_or("", |a| a.1).into() });
        }
    }
    o
}

/// The single names in "A, B & C".
fn names(s: &str) -> Vec<String> {
    let mut s = s.to_string();
    for by in [" & ", " feat. ", " ft. ", " x ", " and ", "; ", " / ", " • "] {
        s = s.replace(by, ", ");
    }
    s.split(", ").map(str::trim).filter(|n| !n.is_empty()).take(4).map(String::from).collect()
}

/// Everybody with this name. When it is the name of several together, everybody in it; and when nobody has it, or not all of them are there, who comes close.
fn named(name: &str, search: &dyn Fn(&str) -> Result<Vec<Choice>, String>) -> Result<Who, String> {
    let of = |all: &[Choice], n: &str| all.iter().filter(|c| c.name.to_lowercase() == n.trim().to_lowercase()).cloned().collect::<Vec<_>>();
    let near = search(name)?;
    let mut all = of(&near, name);
    let parts = names(name);
    let mut exact = !all.is_empty();
    if !exact && parts.len() > 1 {
        exact = true;
        for n in &parts {
            let one = of(&search(n)?, n);
            exact &= !one.is_empty();
            one.into_iter().for_each(|c| add(&mut all, c));
        }
    }
    if !exact {
        near.into_iter().for_each(|c| add(&mut all, c));
    }
    if all.is_empty() { Err("YouTube Music has no artist with this name.".into()) } else { Ok(Who { all, exact }) }
}

// ---- the file, and asking ----

/// Change what the file holds now, one window after the other. `tell` hears the result before anybody else can change it again.
fn change(make: impl FnOnce(&Follows) -> Vec<Change>, tell: impl FnOnce(&Follows)) -> Result<(), String> {
    static TURN: Mutex<()> = Mutex::new(());
    let _mine = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = store::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    // The other windows wait as well. Without the lock it still works, only not at the very same moment.
    let lock = std::fs::File::create(dir.join("follow.lock"));
    let _turn = lock.as_ref().map(|f| f.lock());
    let mut f = store::current::<Follows>(FILE)?.unwrap_or_default();
    f.tidy();
    let all = make(&f);
    if !all.is_empty() {
        all.iter().for_each(|c| f.make(c));
        store::save(FILE, &f)?;
    }
    tell(&f);
    Ok(())
}

/// What this window still had to write when it closes.
pub fn keep(all: Vec<Change>) {
    if !all.is_empty() {
        let _ = change(|_| all, |_| {});
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Keep(Vec<Change>),
    /// Look at this artist's page; whether somebody asked for it.
    Look(String, bool),
    /// Who sings this song. The number comes back.
    Who(u32, Track),
    Named(u32, String),
}

pub enum News {
    /// What the file holds now, and how many changes of this window came into it.
    Kept(Box<Follows>, usize),
    Unkept(String),
    /// This artist was looked at: how much is new. None when it isn't the time.
    Looked(String, Result<Option<usize>, String>),
    /// It doesn't look by itself now, and why.
    Waits(&'static str),
    Who(u32, Result<Who, String>),
}

/// How the answers are got, so that tests can make them up.
pub struct Web<'a> {
    pub page: &'a dyn Fn(&str) -> Result<Page, String>,
    pub songs: &'a dyn Fn(&str) -> Result<Vec<Track>, String>,
    pub rest: Duration,
}

/// Why it is better not to ask anything now unless somebody wants it.
fn hinders() -> Option<&'static str> {
    if !win::online() {
        Some("there is no connection")
    } else if !win::mains() {
        Some("this PC runs on its battery")
    } else if win::metered() {
        Some("this connection is metered")
    } else {
        None
    }
}

pub fn order(o: Order, now: u64, tell: &dyn Fn(News)) {
    match o {
        Order::Keep(all) => {
            let n = all.len();
            if let Err(e) = change(|_| all, |f| tell(News::Kept(Box::new(f.clone()), n))) {
                tell(News::Unkept(e));
            }
        }
        Order::Look(_, false) if let Some(why) = hinders() => tell(News::Waits(why)),
        Order::Look(id, by_hand) => {
            let web = Web { page: &|id| read(&youtube::lean("browse", json!({"browseId": id}))?), songs: &|id| Ok(youtube::playlist(id, None)?.tracks), rest: Duration::from_secs(1) };
            let r = look(&id, by_hand, now, &web, tell);
            tell(News::Looked(id, r));
        }
        Order::Who(n, t) => tell(News::Who(n, who(&t))),
        Order::Named(n, name) => tell(News::Who(n, named(&name, &search))),
    }
}

fn search(name: &str) -> Result<Vec<Choice>, String> {
    Ok(found(&youtube::lean("search", json!({"query": name, "params": ARTISTS_ONLY}))?))
}

fn who(t: &Track) -> Result<Who, String> {
    if t.service == Service::YouTube && youtube::valid_id(&t.id) {
        let all = of_song(&youtube::lean("next", json!({"videoId": &*t.id}))?, &t.id);
        if !all.is_empty() {
            return Ok(Who { all, exact: true });
        }
    }
    // A video from somebody's own channel, or a song from elsewhere: only the name is known.
    if t.artist.trim().is_empty() { Err("This song doesn't say who it is by.".into()) } else { named(&t.artist, &search) }
}

fn look(id: &str, by_hand: bool, now: u64, web: &Web, tell: &dyn Fn(News)) -> Result<Option<usize>, String> {
    let kept = |f: &Follows| tell(News::Kept(Box::new(f.clone()), 0));
    // First it is written down that this window asks, so that no other one does.
    let mut was = None;
    change(|f| {
        was = f.get(id).filter(|a| due(a, now, by_hand)).cloned();
        was.iter().map(|a| Change::Asked(a.id.clone(), now)).collect()
    }, kept)?;
    let Some(was) = was else { return Ok(None) };
    let mut page = (web.page)(id)?;
    if was.bare(&page) {
        return Err(CHANGED.into());
    }
    let singles: Vec<String> = was.fresh(now, &page).into_iter().filter(|r| r.kind == "Single").take(SONGS).map(|r| r.id).collect();
    for s in singles {
        std::thread::sleep(web.rest);
        // Without it the single still opens as a list.
        let Some(song) = (web.songs)(&s).ok().filter(|v| v.len() == 1).and_then(|mut v| v.pop()) else { continue };
        let (title, by) = (tube::clean(&song.title), tube::clean(&song.artist));
        if title.is_empty() {
            continue;
        }
        let song = Track { title: title.into(), artist: if by.is_empty() { was.name.as_str().into() } else { by.into() }, ..song };
        page.shelves.iter_mut().flat_map(|p| &mut p.all).filter(|r| r.id == s).for_each(|r| r.song = Some(song.clone()));
    }
    let mut new = 0;
    change(|f| {
        new = f.get(id).map_or(0, |a| a.fresh(now, &page).len());
        vec![Change::Looked(id.into(), now, page)]
    }, kept)?;
    Ok(Some(new))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    // Cut down from real answers of January 2027.
    const SINGLE: &str = r#"{"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Patient Zero"}]},"subtitle":{"runs":[{"text":"Single"},{"text":" • "},{"text":"2026"}]},
        "navigationEndpoint":{"browseEndpoint":{"browseId":"MPREb_FBl7fyYLoov"}},
        "thumbnailOverlay":{"musicItemThumbnailOverlayRenderer":{"content":{"musicPlayButtonRenderer":{"playNavigationEndpoint":{"watchPlaylistEndpoint":{"playlistId":"OLAK5uy_nABgFYn2FvJA4EH88SECx8xhTtMRxGc34"}}}}}}}}"#;
    const VIDEO: &str = r#"{"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Blank Space"}]},"subtitle":{"runs":[{"text":"Taylor Swift • 3.9B views"}]},"navigationEndpoint":{"watchEndpoint":{"videoId":"flSkZ95XJ3E"}}}}"#;
    const LIST: &str = r#"{"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"Presenting"}]},"subtitle":{"runs":[{"text":"Playlist • YouTube Music"}]},"navigationEndpoint":{"browseEndpoint":{"browseId":"VLRDCLAK5uy_kGLDDW42"}}}}"#;
    const ROW: &str = r#"{"musicResponsiveListItemRenderer":{"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Nirvana"}]}}},
        {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Artist"},{"text":" • "},{"text":"69.7M monthly audience"}]}}}],
        "navigationEndpoint":{"browseEndpoint":{"browseId":"UCrPe3hLA51968GwxHSZ1llw","browseEndpointContextSupportedConfigs":{"browseEndpointContextMusicConfig":{"pageType":"MUSIC_PAGE_TYPE_ARTIST"}}}}}}"#;

    /// 2 January 2027.
    pub const NOW: u64 = 1_798_848_000;

    fn json_of(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn shelf(name: &str, more: bool, cards: &[Value]) -> Value {
        let mut h = json!({"title": {"runs": [{"text": name}]}});
        if more {
            h["moreContentButton"] = json!({"buttonRenderer": {}});
        }
        json!({"musicCarouselShelfRenderer": {"header": {"musicCarouselShelfBasicHeaderRenderer": h}, "contents": cards}})
    }

    fn single(f: impl Fn(&mut Value)) -> Value {
        let mut v = json_of(SINGLE);
        f(&mut v["musicTwoRowItemRenderer"]);
        v
    }

    pub fn id(n: u32) -> String {
        format!("UC{n:022}")
    }
    pub fn rel(name: &str, kind: &str, year: u16) -> Release {
        Release { id: format!("OLAK5uy_{}", name.replace(' ', "_")), name: name.into(), kind: kind.into(), year, ..Release::default() }
    }
    pub fn page(more: bool, all: &[(&str, u16)]) -> Page {
        Page { name: "Nirvana".into(), shelves: vec![Shelf { all: all.iter().map(|(n, y)| rel(n, "Single", *y)).collect(), more }], none: false }
    }
    pub fn song(id: &str) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: "A song".into(), artist: "".into(), secs: 200, cover: None }
    }
    /// Looked at yesterday, when the page was like this.
    pub fn followed(n: u32, p: &Page) -> Artist {
        let mut a = Artist::new(&id(n), "Nirvana");
        a.take(NOW - DAY, p);
        a
    }
    /// Asked for a minute ago, and nothing came of it.
    pub fn failed(n: u32) -> Artist {
        Artist { asked: NOW - 60, ..followed(n, &page(true, &[("A", 2026)])) }
    }
    fn news(a: &Artist) -> Vec<&str> {
        a.news.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn an_artists_page_is_read() {
        let album = single(|r| r["subtitle"] = json!({"runs": [{"text": "1991"}]}));
        let ep = single(|r| r["subtitle"] = json!({"runs": [{"text": "EP • 2026"}]}));
        let v = json!({"header": {"musicImmersiveHeaderRenderer": {"title": {"runs": [{"text": "Taylor\u{202e} Swift\n"}]}}},
            "contents": [shelf("Albums", true, &[album]), shelf("Singles & EPs", false, &[single(|_| {}), ep, json!({}), json!(3)]), shelf("Videos", true, &[json_of(VIDEO)]), shelf("Featured on", false, &[json_of(LIST)])]});
        let p = read(&v).unwrap();
        assert_eq!((p.name.as_str(), p.shelves.len(), p.shelves[0].more, p.shelves[1].more), ("Taylor Swift", 2, true, false));
        let all: Vec<_> = p.all().map(|r| (r.kind.as_str(), r.year)).collect();
        assert_eq!(all, [("Album", 1991), ("Single", 2026), ("EP", 2026)]);
        let r = &p.shelves[1].all[0];
        assert_eq!((r.id.as_str(), r.name.as_str()), ("OLAK5uy_nABgFYn2FvJA4EH88SECx8xhTtMRxGc34", "Patient Zero"));
    }

    #[test]
    fn odd_answers_are_errors_and_never_panic() {
        for v in ["null", "{}", "[]", "3", r#"{"musicCarouselShelfRenderer":[1,{"contents":{}}],"musicResponsiveListItemRenderer":7}"#, r#"{"musicCarouselShelfRenderer":{"contents":[null,{"musicTwoRowItemRenderer":{"title":1}}]}}"#].map(json_of) {
            assert!(read(&v).is_err() && found(&v).is_empty() && of_song(&v, "x").is_empty());
        }
        // An id that would lead elsewhere, and a page without end.
        let bad = single(|r| r["thumbnailOverlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchPlaylistEndpoint"]["playlistId"] = json!("../../x?y=1"));
        assert!(read(&json!([shelf("Albums", false, &[bad])])).is_err());
        let long = read(&json!(vec![shelf("Albums", false, &vec![single(|_| {}); 900]); 90])).unwrap();
        assert!(long.all().count() <= 800);
    }

    #[test]
    fn only_what_came_after_following_is_new() {
        let mut a = Artist::new(&id(1), "Nirvana");
        a.take(NOW, &page(true, &[("B", 2026), ("A", 1991)]));
        assert!(a.news.is_empty() && a.last.as_ref().unwrap().name == "B" && a.looked == NOW);
        let p = page(true, &[("D", 2027), ("C", 2027), ("B", 2026), ("A", 1991)]);
        a.take(NOW + DAY, &p);
        assert_eq!(news(&a), ["D", "C"]);
        assert!(a.news.iter().all(|r| !r.seen && r.found == NOW + DAY) && a.last.as_ref().unwrap().name == "D");
        a.news[0].seen = true;
        a.take(NOW + 2 * DAY, &p);
        assert!(news(&a) == ["D", "C"] && a.news[0].seen);
        a.take(NOW + 3 * DAY, &page(true, &[("E", 2027), ("D", 2027), ("C", 2027)]));
        assert_eq!(news(&a), ["E", "D", "C"]);
    }

    #[test]
    fn old_things_that_come_into_view_are_not_new() {
        let was = page(true, &[("C", 2026), ("B", 2026)]);
        // One was taken down, and one from below moved up.
        let mut a = followed(1, &was);
        a.take(NOW, &page(true, &[("C", 2026), ("A", 2026)]));
        assert!(a.news.is_empty());
        // Where everything is shown, nothing can move up.
        let mut a = followed(1, &was);
        a.take(NOW, &page(false, &[("C", 2026), ("X", 2026)]));
        assert_eq!(news(&a), ["X"]);
        // After a long time there may be nothing left of what was there.
        let mut a = followed(1, &was);
        a.take(NOW, &page(true, &[("Z", 2027), ("Y", 2027)]));
        assert_eq!(news(&a), ["Z", "Y"]);
        // An old record that only now came to YouTube, and December's single in January.
        let mut a = followed(1, &was);
        a.take(NOW, &page(true, &[("Live in 1991", 1991), ("December", 2026), ("C", 2026)]));
        assert_eq!(news(&a), ["December"]);
        // The same single under another id. An album with its name is something else.
        let mut a = followed(1, &was);
        let mut p = page(true, &[("c", 2026), ("B", 2026)]);
        p.shelves[0].all[0].id = "OLAK5uy_other".into();
        p.shelves.push(Shelf { all: vec![rel("C2", "Album", 2026), Release { name: "C".into(), ..rel("C3", "Album", 2026) }], more: true });
        a.take(NOW, &p);
        assert_eq!(news(&a), ["C2", "C"]);
    }

    #[test]
    fn little_is_kept() {
        let mut f = Follows::default();
        for n in 0..MOST as u32 + 20 {
            f.make(&Change::Follow(Box::new(Artist::new(&id(n), "Somebody with a name"))));
        }
        assert_eq!(f.artists.len(), MOST);
        for a in &mut f.artists {
            for d in 0..60 {
                let names: Vec<String> = (0..10).map(|k| format!("A song with a longer title {d} {k}")).collect();
                a.take(NOW + d * DAY, &page(true, &names.iter().map(|n| (n.as_str(), 2027)).collect::<Vec<_>>()));
            }
            assert!(a.news.len() == NEWS && a.known.len() == KNOWN);
        }
        let b = serde_json::to_vec(&f).unwrap();
        println!("{} KB with {MOST} artists and everything full", b.len() / 1024);
        assert!(b.len() < 1 << 20);
        // A file with nonsense in it is made small again.
        let mut odd: Follows = serde_json::from_str(r#"{"later":1,"artists":[{"id":"../x","name":"a"},{"id":"UC0000000000000000000001","new":{},"news":[{"id":"a/b"},{"id":"ok","kind":"Opera"}]},{"id":"UC0000000000000000000001"}]}"#).unwrap();
        odd.tidy();
        assert!(odd.by_itself && odd.artists.len() == 1 && odd.artists[0].news.len() == 1);
        odd.artists = vec![Artist { news: vec![rel("x", "EP", 1), Release { id: "a/b".into(), ..Release::default() }], ..Artist::new(&id(1), "") }, Artist::new(&id(1), "")];
        odd.tidy();
        assert!(odd.artists.len() == 1 && odd.artists[0].news.len() == 1);
    }

    #[test]
    fn everybody_is_looked_at_once_a_day() {
        let mut f = Follows { artists: vec![followed(1, &page(true, &[("A", 2026)])), followed(2, &page(true, &[("A", 2026)])), Artist::new(&id(3), "")], by_itself: true };
        let mut order = Vec::new();
        for k in 0..5 {
            let now = NOW + k * 100;
            let Some(a) = f.next(now, false).map(|a| a.id.clone()) else { break };
            f.make(&Change::Asked(a.clone(), now));
            order.push(a);
        }
        assert_eq!(order, [id(3), id(1), id(2)]);
        // What wasn't read can be tried again by hand, first the one that never was.
        assert_eq!(f.next(NOW + 900, true).map(|a| a.id.clone()), Some(id(3)));
        (1..=3).for_each(|n| f.make(&Change::Looked(id(n), NOW + 900, page(true, &[("A", 2026)]))));
        assert!(f.next(NOW + 901, true).is_none() && f.next(NOW + DAY, false).is_some());
        // The clock was wrong, and is set back.
        assert!(f.next(NOW - 40 * DAY, false).is_some());
    }

    #[test]
    fn the_artist_is_found() {
        let c = |n: u32, name: &str| Choice { id: id(n), name: name.into(), about: "1 subscriber".into() };
        let asked = RefCell::new(Vec::new());
        let search = |n: &str| {
            asked.borrow_mut().push(n.to_string());
            Ok(match n {
                "nirvana" => vec![c(1, "Nirvana"), c(2, "Nirvana Tribe"), c(3, "Nirvana")],
                "Simon & Garfunkel" => vec![c(4, "Simon & Garfunkel"), c(5, "Simon")],
                "Arijit Singh" => vec![c(7, "Arijit Singh")],
                "Shilpa Rao" => vec![c(8, "Shilpa Rao"), c(7, "Arijit Singh")],
                "Nobody" => vec![c(9, "Nobody Else")],
                _ => vec![],
            })
        };
        let ids = |r: Result<Who, String>| r.map(|w| (w.all.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), w.exact));
        assert_eq!(ids(named("nirvana", &search)), Ok((vec![id(1), id(3)], true)), "two with the same name");
        assert_eq!(ids(named("Simon & Garfunkel", &search)), Ok((vec![id(4)], true)));
        asked.borrow_mut().clear();
        assert_eq!(ids(named("Arijit Singh & Shilpa Rao", &search)), Ok((vec![id(7), id(8)], true)));
        assert_eq!(asked.borrow().len(), 3);
        assert_eq!(ids(named("Nobody", &search)), Ok((vec![id(9)], false)));
        assert!(named("xyz", &search).is_err());
        asked.borrow_mut().clear();
        assert!(named("a, b, c, d, e, f, g, h", &search).is_err() && asked.borrow().len() == 5, "not endlessly");
        // From an answer, and from the player page of a song by two and a channel that is no artist.
        let v = json!([json_of(ROW), json_of(ROW)]);
        assert_eq!(found(&v), [Choice { id: "UCrPe3hLA51968GwxHSZ1llw".into(), name: "Nirvana".into(), about: "69.7M monthly audience".into() }]);
        let by = |name: &str, n: u32, kind: &str| json!({"text": name, "navigationEndpoint": {"browseEndpoint": {"browseId": id(n), "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": kind}}}}});
        let artist = "MUSIC_PAGE_TYPE_ARTIST";
        let v = json!({"playlistPanelVideoRenderer": {"videoId": "i1o1p_DD6TU", "longBylineText": {"runs": [by("A", 1, artist), {"text": " & "}, by("B", 2, artist), by("C", 3, "MUSIC_PAGE_TYPE_USER_CHANNEL"), by("Album", 4, "MUSIC_PAGE_TYPE_ALBUM")]}}});
        assert_eq!(of_song(&v, "i1o1p_DD6TU").iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert!(of_song(&v, "another").is_empty());
    }

    const HOUR: u64 = 60 * 60;

    #[test]
    fn a_page_that_cannot_be_read_is_no_look() {
        // Only the name is readable: YouTube writes the rest in another way.
        let bare = || read(&json!({"header": {"musicImmersiveHeaderRenderer": {"title": {"runs": [{"text": "Nirvana"}]}}}, "contents": [{"newShelfRenderer": {}}]}));
        let _one = file(&Follows { artists: vec![followed(1, &page(true, &[("A", 2026)])), Artist::new(&id(2), "New")], by_itself: true });
        let web = Web { page: &|_| bare(), songs: &|_| unreachable!(), rest: Duration::ZERO };
        let r = look(&id(1), false, NOW, &web, &|_| {});
        assert!(r.as_ref().is_err_and(|e| e.contains("changed")), "{r:?}");
        let was = now_in_it().artists[0].clone();
        assert!(was.looked == NOW - DAY && was.last.is_some());
        // Nothing at the first look: the next one is the first.
        look(&id(2), true, NOW, &web, &|_| {}).unwrap();
        let full = Web { page: &|_| Ok(page(true, &[("B", 2027), ("A", 1991)])), ..web };
        assert_eq!(look(&id(2), true, NOW + DAY, &full, &|_| {}), Ok(Some(0)));
        let f = now_in_it();
        assert!(f.artists[1].news.is_empty() && f.artists[1].looked == NOW + DAY);
        let _ = std::fs::remove_file(store::data_dir().join(FILE));
    }

    #[test]
    fn the_first_record_of_all_is_new() {
        // Cut down from a real page: songs on the records of others, a playlist of others, and a text.
        let form = |more: &[Value]| {
            let mut all = vec![json!({"musicShelfRenderer": {"contents": [{"musicResponsiveListItemRenderer": {"flexColumns": [{"browseId": "MPREb_x"}]}}]}}), shelf("Featured on", false, &[json_of(LIST)]), json!({"musicDescriptionShelfRenderer": {}})];
            all.extend_from_slice(more);
            read(&json!({"header": {"musicImmersiveHeaderRenderer": {"title": {"runs": [{"text": "Nirvana"}]}}}, "contents": {"singleColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": all}}}}]}}}))
        };
        let first = || Ok(page(true, &[("B", 2027)]));
        let run = |empty: &dyn Fn() -> Result<Page, String>| {
            keep(vec![Change::Unfollow(id(1)), Change::Follow(Box::new(Artist::new(&id(1), "New")))]);
            let none = Web { page: &|_| empty(), songs: &|_| Ok(vec![]), rest: Duration::ZERO };
            assert_eq!(look(&id(1), true, NOW, &none, &|_| {}), Ok(Some(0)));
            assert_eq!(look(&id(1), false, NOW + DAY, &none, &|_| {}), Ok(Some(0)), "still nothing");
            look(&id(1), false, NOW + 2 * DAY, &Web { page: &|_| first(), ..none }, &|_| {})
        };
        let _one = file(&Follows::default());
        assert_eq!(run(&|| form(&[])), Ok(Some(1)));
        assert_eq!(now_in_it().artists[0].news[0].name, "B");
        // A part, a card or a record that can't be read: then nobody knows what was there before.
        let odd = single(|r| r["thumbnailOverlay"] = json!({}));
        for odd in [json!({"newShelfRenderer": {}}), shelf("Albums", false, &[json!({"newCard": {}})]), shelf("Albums", false, &[odd])] {
            assert_eq!(run(&|| form(&[odd.clone()])), Ok(Some(0)), "{odd}");
        }
        let _ = std::fs::remove_file(store::data_dir().join(FILE));
    }

    #[test]
    fn another_record_with_an_old_name_is_new() {
        let mut a = followed(1, &page(true, &[("Weezer", 1994), ("Green", 2001)]));
        let mut p = page(true, &[("Weezer", 2027), ("Green", 2001), ("Weezer", 1994)]);
        p.shelves[0].all[0].id = "OLAK5uy_another".into();
        a.take(NOW, &p);
        assert_eq!(a.news.iter().map(|r| (r.name.as_str(), r.year)).collect::<Vec<_>>(), [("Weezer", 2027)]);
    }

    #[test]
    fn the_song_of_a_single_is_cleaned() {
        let _one = file(&Follows { artists: vec![followed(1, &page(true, &[("A", 2026)]))], by_itself: true });
        let odd = Track { title: format!("B\u{202e}\n{}", "x".repeat(5000)).into(), artist: format!("N\u{1b}[2J{}", "y".repeat(5000)).into(), ..song("dQw4w9WgXcQ") };
        let web = Web { page: &|_| Ok(page(true, &[("B", 2027), ("A", 2026)])), songs: &|_| Ok(vec![odd.clone()]), rest: Duration::ZERO };
        assert_eq!(look(&id(1), false, NOW, &web, &|_| {}), Ok(Some(1)));
        let t = now_in_it().artists[0].news[0].song.clone().unwrap();
        for s in [&t.title, &t.artist] {
            assert!(s.chars().count() <= 200 && !s.chars().any(|c| c.is_control() || c == '\u{202e}'), "{} signs", s.len());
        }
        let _ = std::fs::remove_file(store::data_dir().join(FILE));
    }

    #[test]
    fn a_new_thing_below_known_ones_is_not_lost() {
        let mut a = followed(1, &page(true, &[("C", 2026), ("B", 2026)]));
        a.take(NOW, &page(true, &[("C", 2026), ("N", 2027)]));
        assert!(a.news.is_empty(), "it can also be an old one that moved up");
        a.take(NOW + DAY, &page(true, &[("N", 2027), ("C", 2026)]));
        assert_eq!(news(&a), ["N"]);
        // Nothing known is left, and it was there before: still nobody knows.
        let mut a = followed(1, &page(true, &[("C", 2026), ("B", 2026)]));
        a.take(NOW, &page(true, &[("C", 2026), ("N", 2027)]));
        a.take(NOW + DAY, &page(true, &[("M", 2027), ("N", 2027)]));
        assert_eq!(news(&a), ["M"]);
    }

    #[test]
    fn a_day_is_twenty_hours_and_a_wrong_clock_loses_nothing() {
        let p = page(true, &[("A", 2026)]);
        let mut f = Follows { artists: vec![followed(1, &p)], by_itself: true };
        f.artists[0].take(NOW - 60, &p);
        assert!(f.next(NOW + 60, false).is_none(), "two minutes later, on another day of the world");
        assert!(f.next(NOW - 60 + 20 * HOUR - 1, false).is_none() && f.next(NOW - 60 + 20 * HOUR, false).is_some());
        // The clock was a year ahead during one look.
        let a = &mut f.artists[0];
        a.take(NOW + 400 * DAY, &page(true, &[("B", 2027), ("A", 2026)]));
        assert!(f.next(NOW + DAY, false).is_some());
        let a = &mut f.artists[0];
        a.take(NOW + DAY, &page(true, &[("C", 2027), ("B", 2027), ("A", 2026)]));
        assert_eq!(news(a), ["C", "B"]);
        assert!(a.news.iter().all(|r| r.found <= NOW + DAY));
    }

    #[test]
    fn a_failed_look_can_be_tried_again_by_hand() {
        let mut f = Follows { artists: vec![followed(1, &page(true, &[("A", 2026)]))], by_itself: true };
        f.make(&Change::Asked(id(1), NOW));
        assert!(f.next(NOW + 60, false).is_none() && f.next(NOW + 60, true).is_some());
        f.make(&Change::Looked(id(1), NOW + 60, page(true, &[("A", 2026)])));
        assert!(f.next(NOW + 120, true).is_none());
    }

    #[test]
    fn half_a_name_is_asked_about() {
        let search = |n: &str| Ok(if n == "Florence" { vec![Choice { id: id(1), name: "Florence".into(), about: String::new() }] } else { vec![] });
        let w = named("Florence and the Nobodies", &search).unwrap();
        assert!(w.all.len() == 1 && !w.exact);
    }

    #[test]
    fn a_very_long_page_is_remembered_whole() {
        let names: Vec<String> = (0..120).map(|n| format!("S{n}")).collect();
        let all: Vec<(&str, u16)> = names.iter().map(|n| (n.as_str(), 2027)).collect();
        let mut a = followed(1, &page(false, &all));
        a.take(NOW, &page(false, &all));
        assert!(a.news.is_empty(), "{} are new", a.news.len());
    }

    /// The file in the folder of the tests, which is nobody else's while this is held.
    fn file(f: &Follows) -> std::sync::MutexGuard<'static, ()> {
        let one = store::KEPT.lock().unwrap_or_else(|e| e.into_inner());
        store::save(FILE, f).unwrap();
        one
    }
    fn now_in_it() -> Follows {
        store::current(FILE).unwrap().unwrap()
    }

    #[test]
    fn a_look_is_written_down_and_no_other_window_does_it_again() {
        let _one = file(&Follows { artists: vec![followed(1, &page(true, &[("A", 2026)]))], by_itself: true });
        let (asked, told) = (Cell::new(0), RefCell::new(Vec::new()));
        let mut two = page(true, &[("D", 2027), ("C", 2027), ("B", 2027), ("A", 2026)]);
        two.shelves[0].all[1].kind = "EP".into();
        let get = |_: &str| {
            asked.set(asked.get() + 1);
            assert_eq!(now_in_it().artists[0].asked, NOW, "before anything is asked");
            Ok(two.clone())
        };
        let songs = |l: &str| match l { "OLAK5uy_D" => Ok(vec![song("dQw4w9WgXcQ")]), "OLAK5uy_B" => Ok(vec![song("dQw4w9WgXcQ"), song("flSkZ95XJ3E")]), _ => panic!("{l}") };
        let web = Web { page: &get, songs: &songs, rest: Duration::ZERO };
        let tell = |n: News| if let News::Kept(f, n) = n { told.borrow_mut().push((f.artists.first().map_or(0, |a| a.news.len()), n)) };
        assert_eq!(look(&id(1), false, NOW, &web, &tell), Ok(Some(3)));
        assert_eq!(*told.borrow(), [(0, 0), (3, 0)]);
        let f = now_in_it();
        let songs: Vec<_> = f.artists[0].news.iter().map(|r| r.song.as_ref().map(|s| s.artist.to_string())).collect();
        assert_eq!(songs, [Some("Nirvana".into()), None, None]);
        for by_hand in [false, true] {
            assert_eq!(look(&id(1), by_hand, NOW + 60, &web, &tell), Ok(None));
        }
        assert_eq!((look(&id(9), true, NOW, &web, &tell), asked.get()), (Ok(None), 1), "nobody that is followed");
        // Without a connection: nothing is lost, and it isn't tried again today.
        let none = Web { page: &|_| Err("No connection.".into()), songs: &|_| unreachable!(), rest: Duration::ZERO };
        assert!(look(&id(1), false, NOW + DAY, &none, &tell).is_err());
        let g = now_in_it();
        assert!(g.artists[0].news == f.artists[0].news && g.artists[0].looked == NOW && g.next(NOW + DAY + 60, false).is_none());
        // Somebody stops following while the page is on its way.
        let gone = Web { page: &|_| { keep(vec![Change::Unfollow(id(1))]); Ok(two.clone()) }, ..none };
        assert_eq!(look(&id(1), false, NOW + 2 * DAY, &gone, &tell), Ok(Some(0)));
        assert!(now_in_it().artists.is_empty());
        let _ = std::fs::remove_file(store::data_dir().join(FILE));
    }

    #[test]
    fn two_windows_lose_nothing() {
        let _one = file(&Follows::default());
        std::thread::scope(|s| {
            for w in 0..4 {
                s.spawn(move || (0..8).for_each(|n| keep(vec![Change::Follow(Box::new(Artist::new(&id(w * 10 + n), "x")))])));
            }
        });
        assert_eq!(now_in_it().artists.len(), 32);
        // One sees what is new while the other one looks.
        keep(vec![Change::Looked(id(0), NOW, page(true, &[("A", 2026)])), Change::Looked(id(0), NOW + DAY, page(true, &[("B", 2027), ("A", 2026)]))]);
        keep(vec![Change::Seen(vec![(id(0), "OLAK5uy_B".into())])]);
        keep(vec![Change::Looked(id(0), NOW + 2 * DAY, page(true, &[("C", 2027), ("B", 2027)]))]);
        let f = now_in_it();
        assert_eq!(f.get(&id(0)).unwrap().news.iter().map(|r| (r.name.as_str(), r.seen)).collect::<Vec<_>>(), [("C", false), ("B", true)]);
        let _ = std::fs::remove_file(store::data_dir().join(FILE));
    }

    /// Asks YouTube Music four times: cargo test real_artist -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_artist() {
        let w = named("Nirvana", &search).unwrap();
        println!("{w:?}");
        let was = win::memory_mb();
        let t = std::time::Instant::now();
        let p = read(&youtube::lean("browse", json!({"browseId": w.all[0].id})).unwrap()).unwrap();
        println!("{} with {:?} in {:?}, {} MB before and {} after; metered: {}", p.name, p.shelves.iter().map(|s| (s.all.len(), s.more)).collect::<Vec<_>>(), t.elapsed(), was, win::memory_mb(), win::metered());
        let l = youtube::playlist(&p.shelves[1].all[0].id, None).unwrap();
        println!("{:?}", l.tracks);
        println!("{:?}", who(&l.tracks[0]));
    }
}
