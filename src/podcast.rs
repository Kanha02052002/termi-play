//! Podcasts: finding them, reading their feeds, and what is remembered of them: which are followed, how fast each plays, and where every episode stopped.
//! An episode is a `Track` whose id says which feed it is from and which episode it is there. Its address is never in it, nor in any file as it is: private feeds have a secret in theirs.
mod feed;
mod guard;
mod mp3;
mod sound;
mod vet;

pub use feed::{Episode, Feed};
pub use mp3::sort;
pub use sound::{reader, secs};
use crate::model::{Service, Track};
use crate::mood::mark::Marks;
use crate::store;
use crate::stream::Song;
use crate::together::clean;
use crate::win;
use guard::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bytes of a feed as they come in, when it is packed.
const PACKED: u64 = 5 << 20;
/// For everything about one feed, redirects as well.
const PATIENCE: Duration = Duration::from_secs(60);
const SHOWS: usize = 200;
const PLACES: usize = 500;
/// Feeds of podcasts that aren't followed, kept for the episodes in the queue.
const LOOSE: usize = 30;
const COVER: u64 = 2 << 20;
const FILE: &str = "podcasts.json";
/// Stands for size and age of a file, so that an episode whose sound ends TermiPlay is noticed and not opened again.
pub const STAMP: u64 = 1;
pub const GONE: &str = "This episode is no longer in the podcast's feed.";

/// A name of 16 signs for this text. Nobody can make another text with the same one.
pub fn short(s: &str) -> String {
    Sha256::digest(s.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// ---- episodes as tracks ----

fn is_name(s: &str) -> bool {
    s.len() == 16 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The feed and the episode in the id of a track.
pub fn parts(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix("ep:")?.split_once(':').filter(|(a, b)| is_name(a) && is_name(b))
}

pub fn valid_id(id: &str) -> bool {
    parts(id).is_some()
}

/// The podcast this episode belongs to.
pub fn show_of(t: &Track) -> Option<&str> {
    if t.service == Service::Podcast { Some(parts(&t.id)?.0) } else { None }
}

// ---- a podcast with its episodes ----

/// A feed as it was read last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cast {
    pub key: String,
    url: String,
    /// The address, locked by Windows for this user.
    pub secret: String,
    cover: Option<String>,
    etag: String,
    changed: String,
    /// Where its server says it is for good now. Empty when it never moved.
    moved: String,
    /// When it was looked at.
    pub at: u64,
    pub feed: Feed,
}

impl Cast {
    pub fn track(&self, e: &Episode) -> Track {
        Track { service: Service::Podcast, id: format!("ep:{}:{}", self.key, e.id).into(), title: e.title.as_str().into(), artist: self.feed.title.as_str().into(), secs: e.secs, cover: None }
    }
}

fn folder() -> PathBuf {
    store::data_dir().join("podcasts")
}

fn file(key: &str) -> Option<PathBuf> {
    is_name(key).then(|| folder().join(format!("{key}.bin")))
}

fn cast(key: &str) -> Option<Cast> {
    let mut b = Vec::new();
    std::fs::File::open(file(key)?).ok()?.take(8 << 20).read_to_end(&mut b).ok()?;
    serde_json::from_slice::<Cast>(&win::unlock(&b)?).ok().filter(|c| c.key == key)
}

fn put(c: &Cast) -> Option<()> {
    let b = win::lock(&serde_json::to_vec(c).ok()?)?;
    store::replace(&file(&c.key)?, &b).ok()
}

/// Delete the oldest feeds that nobody needs.
fn sweep(keep: &[String]) {
    let all = std::fs::read_dir(folder()).into_iter().flatten().flatten();
    let mut loose: Vec<_> = all.filter_map(|f| {
        let name = f.file_name().to_string_lossy().into_owned();
        let key = name.strip_suffix(".bin").filter(|k| is_name(k))?;
        (!keep.iter().any(|k| k == key)).then(|| Some((f.metadata().ok()?.modified().ok()?, f.path()))).flatten()
    }).collect();
    loose.sort();
    let over = loose.len().saturating_sub(LOOSE);
    loose.into_iter().take(over).for_each(|f| _ = std::fs::remove_file(f.1));
}

fn hide(url: &str) -> String {
    win::lock(url.as_bytes()).map_or(String::new(), |b| b.iter().map(|b| format!("{b:02x}")).collect())
}

fn show(secret: &str) -> Option<String> {
    let b: Option<Vec<u8>> = secret.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
    String::from_utf8(win::unlock(&b?)?).ok()
}

/// Ends a packed feed that is too large before it is opened. One that isn't packed is measured by its reader.
struct Packed<R> {
    r: R,
    open: u64,
    came: Arc<AtomicU64>,
    over: bool,
}

impl<R: Read> Read for &mut Packed<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(b);
        self.open += *n.as_ref().unwrap_or(&0) as u64;
        let came = self.came.load(Relaxed);
        // The reader only takes an end as it is: what was whole before it stays.
        if came > PACKED && came / 9 * 10 < self.open {
            self.over = true;
            return Ok(0);
        }
        n
    }
}

/// The podcast at this address, and where it is for good if the server says so.
fn look(client: &Client, url: &str, head: &[(&str, &str)], old: Option<&Cast>) -> Result<(Cast, Option<String>), String> {
    let r = client.get(url, head)?;
    let moved = r.moved.clone();
    let c = match (r.status, old) {
        (304, Some(o)) => o.clone(),
        (200, old) => {
            let line = |n: &str| r.head(n).filter(|v| v.len() < 300).unwrap_or_default().to_string();
            let (etag, changed) = (line("etag"), line("last-modified"));
            let mut p = Packed { r: r.body, open: 0, came: client.came.clone(), over: false };
            let today = now() as i64;
            let mut feed = feed::read(&mut p, feed::OPEN, today)?;
            feed.cut |= p.over;
            // A day that is still to come counts as today, but only the first time.
            let was: HashMap<&str, i64> = old.iter().flat_map(|o| &o.feed.episodes).map(|e| (e.id.as_str(), e.date)).collect();
            feed.episodes.iter_mut().filter(|e| e.date == today).for_each(|e| e.date = was.get(e.id.as_str()).map_or(today, |d| *d));
            feed.episodes.sort_by_key(|e| std::cmp::Reverse(e.date));
            let cover = old.and_then(|o| o.cover.clone()).or_else(|| feed.cover.clone());
            Cast { cover, etag, changed, feed, ..Default::default() }
        }
        (401 | 403, _) => return Err("This podcast's server asks for a login. Use the podcast's private address instead.".into()),
        (404 | 410, _) => return Err("This podcast is no longer at its address.".into()),
        (s, _) => return Err(format!("The podcast's server answered {s}.")),
    };
    Ok((c, moved))
}

/// Read this feed, or take the one from before when nothing has changed in it.
fn fetch(client: &Client, url: &str, cover: Option<String>) -> Result<Cast, String> {
    let url = guard::fine(url)?;
    let key = short(&url);
    let old = cast(&key);
    let mut head = vec![("accept", "application/rss+xml, application/xml;q=0.9, text/xml;q=0.9, */*;q=0.5")];
    if let Some(o) = &old {
        if !o.etag.is_empty() {
            head.push(("if-none-match", &o.etag));
        }
        if !o.changed.is_empty() {
            head.push(("if-modified-since", &o.changed));
        }
    }
    // Should its new place no longer have a podcast, the first one counts again.
    let new = old.as_ref().map(|o| o.moved.clone()).filter(|m| m.starts_with(client.safe));
    let there = new.and_then(|m| look(client, &m, &head, old.as_ref()).ok().map(|(c, moved)| (c, moved.or(Some(m)))));
    let (mut c, moved) = match there {
        Some(t) => t,
        None => {
            // What came from there doesn't count.
            client.came.store(0, Relaxed);
            look(client, &url, &head, old.as_ref())?
        }
    };
    (c.key, c.secret, c.url) = (key, hide(&url), url);
    c.cover = cover.or(c.cover);
    (c.at, c.moved) = (now(), moved.unwrap_or_default());
    put(&c);
    Ok(c)
}

fn feeds() -> Client {
    // What isn't packed may be as long as an open one, with some room for what belongs to the connection.
    Client::new(feed::OPEN + (1 << 20), Some(PATIENCE))
}

/// The sound of this episode. True with an error: it is its own, so the queue goes on.
pub fn open(t: &Track, stop: &Arc<AtomicBool>) -> Result<Song, (String, bool)> {
    open_by(t, stop, &|| Client::new(u64::MAX, None), &feeds).map(|mut s| {
        s.stamp = STAMP;
        s
    })
}

fn open_by(t: &Track, stop: &Arc<AtomicBool>, sounds: &dyn Fn() -> Client, feeds: &dyn Fn() -> Client) -> Result<Song, (String, bool)> {
    let gone = || (GONE.to_string(), true);
    let (key, id) = parts(&t.id).ok_or_else(gone)?;
    let c = cast(key).ok_or_else(gone)?;
    let find = |c: &Cast| c.feed.episodes.iter().find(|e| e.id == id).map(|e| e.url.clone());
    let url = find(&c);
    let first = url.as_ref().map(|u| sound::open(sounds(), u, stop, t.secs));
    match first {
        Some(r) if !matches!(r, Err((_, true))) => r,
        r => {
            // Podcasts move. The feed says where this episode is now.
            let new = if stop.load(Relaxed) { None } else { fetch(&feeds(), &c.url, None).ok() };
            match new.as_ref().and_then(find) {
                Some(u) if Some(&u) != url.as_ref() => sound::open(sounds(), &u, stop, t.secs),
                _ => r.unwrap_or_else(|| Err(gone())),
            }
        }
    }
}

/// The picture of the podcast, as `read` makes it.
pub fn cover<T>(t: &Track, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
    let c = cast(show_of(t)?)?;
    let url = c.cover.as_deref()?;
    let get = || Client::new(COVER + (1 << 20), Some(Duration::from_secs(25))).get(url, &[]).ok()?.all(COVER).ok();
    picture(crate::mood::mark::all(), &c.key, url, get, read)
}

/// A picture at which TermiPlay ended isn't fetched again at every start. Another one in its place gets a new chance.
fn picture<T>(marks: &Marks, key: &str, url: &str, get: impl FnOnce() -> Option<Vec<u8>>, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
    let of = Track { service: Service::Podcast, id: format!("cover:{key}").into(), title: "".into(), artist: "".into(), secs: 0, cover: None };
    let _here = marks.hears(&of, u64::from_str_radix(&short(url), 16).unwrap_or(0).max(1))?;
    read(&get()?)
}

// ---- finding ----

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub title: String,
    pub by: String,
    url: String,
    cover: Option<String>,
}

/// What was typed: words, or where a podcast is.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    Words(String),
    Feed(String),
    /// Its page at Apple, which knows the feed.
    Apple(u64),
}

/// What follows the word by which other programs tell a podcast's address.
fn after_word(s: &str) -> Option<&str> {
    ["feed:", "pcast:", "itpc:", "podcast:"].iter().find_map(|p| s.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).map(|_| &s[p.len()..]))
}

/// Such an address. It can hold a secret, so it never becomes a search.
pub fn is_address(s: &str) -> bool {
    after_word(s.trim()).is_some_and(|r| r.contains('/') && !r.contains(' '))
}

pub fn typed(s: &str) -> Typed {
    let s = s.trim();
    let rest = after_word(s);
    // `feed:https://…` and `feed://…` are both used.
    let s = match rest {
        Some(r) if r.contains("://") => r.to_string(),
        Some(r) => format!("https://{}", r.trim_start_matches('/')),
        None => s.to_string(),
    };
    let lower = s.to_ascii_lowercase();
    let whole = lower.starts_with("https://") || lower.starts_with("http://");
    let host = s.split('/').next().unwrap_or_default();
    if !whole && (s.contains(char::is_whitespace) || !s.contains('/') || !host.contains('.')) {
        return Typed::Words(s);
    }
    let bare = lower.trim_start_matches("https://").trim_start_matches("http://");
    if bare.starts_with("podcasts.apple.com/") || bare.starts_with("itunes.apple.com/") {
        let id = bare.split(['/', '?', '&', '#']).filter_map(|p| p.strip_prefix("id")).find_map(|n| n.parse().ok());
        if let Some(id) = id {
            return Typed::Apple(id);
        }
    }
    Typed::Feed(if whole { s } else { format!("https://{s}") })
}

fn coded(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Apple's list of podcasts is open to everybody. Only the words are sent.
fn search(client: &Client, words: &str) -> Result<Vec<Found>, String> {
    let words: String = words.chars().take(200).collect();
    ask(client, &format!("https://itunes.apple.com/search?media=podcast&limit=25&term={}", coded(&words)))
}

fn ask(client: &Client, url: &str) -> Result<Vec<Found>, String> {
    let b = client.get(url, &[])?.all(2 << 20)?;
    found(&b).ok_or_else(|| "Apple's list of podcasts gave no answer that can be read.".into())
}

fn found(b: &[u8]) -> Option<Vec<Found>> {
    let v: Value = serde_json::from_slice(b).ok()?;
    let one = |r: &Value| {
        let text = |k: &str| clean(r[k].as_str().unwrap_or_default(), 120);
        let url = guard::fine(r["feedUrl"].as_str()?).ok()?;
        // A little larger than the smallest; the whole one would be huge.
        let cover = r["artworkUrl100"].as_str().and_then(|u| guard::fine(&u.replace("100x100", "300x300")).ok());
        Some(Found { title: Some(text("collectionName")).filter(|t| !t.is_empty())?, by: text("artistName"), url, cover })
    };
    Some(v["results"].as_array()?.iter().filter_map(one).take(50).collect())
}

// ---- what is remembered ----

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    pub key: String,
    pub name: String,
    secret: String,
    /// No longer followed. It stays here for a while, so that another window doesn't bring it back.
    gone: bool,
    when: u64,
    /// Date of the newest episode that was seen, and how many newer ones there are.
    seen: i64,
    pub new: u32,
    new_at: u64,
    looked: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub track: Track,
    pub at: f64,
    pub done: bool,
    when: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speed {
    key: String,
    percent: i32,
    when: u64,
}

/// Everything about podcasts that is kept. Each part has its time, so two windows never undo each other's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    shows: Vec<Show>,
    places: Vec<Place>,
    speeds: Vec<Speed>,
}

/// Later than what was there, also after the PC's clock was put back.
fn later(was: u64) -> u64 {
    now().max(was + 1)
}

impl Book {
    /// Those that are followed, by name.
    pub fn followed(&self) -> Vec<&Show> {
        let mut v: Vec<&Show> = self.shows.iter().filter(|s| !s.gone).collect();
        v.sort_by_cached_key(|s| (s.name.to_lowercase(), s.key.clone()));
        v
    }

    pub fn follows(&self, key: &str) -> bool {
        self.shows.iter().any(|s| s.key == key && !s.gone)
    }

    pub fn follow(&mut self, c: &Cast) -> Result<(), &'static str> {
        if c.secret.is_empty() {
            return Err("Windows couldn't lock the podcast's address, so it isn't followed.");
        }
        if self.followed().len() >= SHOWS {
            return Err("200 podcasts are the most that can be followed.");
        }
        let was = self.shows.iter().position(|s| s.key == c.key).map(|i| self.shows.remove(i)).unwrap_or_default();
        self.shows.push(Show { key: c.key.clone(), name: c.feed.title.clone(), secret: c.secret.clone(), gone: false, when: later(was.when), seen: newest(&c.feed), new: 0, new_at: later(was.new_at), looked: c.at });
        self.trim();
        Ok(())
    }

    pub fn leave(&mut self, key: &str) {
        if let Some(s) = self.shows.iter_mut().find(|s| s.key == key) {
            (s.gone, s.when) = (true, later(s.when));
            s.secret.clear();
        }
    }

    /// The feed was looked at. `open`: its episodes are on the screen now, so none of them is new any more.
    pub fn looked(&mut self, key: &str, feed: &Feed, at: u64, open: bool) {
        let Some(s) = self.shows.iter_mut().find(|s| s.key == key && !s.gone) else { return };
        s.looked = s.looked.max(at);
        if open {
            s.seen = s.seen.max(newest(feed));
        }
        let new = feed.episodes.iter().filter(|e| e.date > s.seen).count() as u32;
        if new != s.new {
            (s.new, s.new_at) = (new, later(s.new_at));
        }
    }

    /// Those that weren't looked at for so many seconds, the longest ago first.
    pub fn old(&self, now: u64, age: u64) -> Vec<(String, String)> {
        let mut v: Vec<&Show> = self.shows.iter().filter(|s| !s.gone && (s.looked > now || now - s.looked >= age)).collect();
        v.sort_by_key(|s| s.looked);
        v.into_iter().map(|s| (s.key.clone(), s.secret.clone())).collect()
    }

    pub fn secret(&self, key: &str) -> Option<String> {
        self.shows.iter().find(|s| s.key == key && !s.gone).map(|s| s.secret.clone())
    }

    pub fn place(&self, t: &Track) -> Option<&Place> {
        self.places.iter().find(|p| p.track == *t)
    }

    /// It was played up to here.
    pub fn mark(&mut self, t: &Track, at: f64, done: bool) {
        let at = if at.is_finite() { at.max(0.0) } else { 0.0 };
        let was = self.places.iter().position(|p| p.track == *t).map(|i| self.places.remove(i));
        self.places.insert(0, Place { track: t.clone(), at, done, when: later(was.map_or(0, |w| w.when)) });
        self.places.truncate(PLACES);
    }

    /// Begun and not finished, the last one first.
    pub fn begun(&self) -> impl Iterator<Item = &Place> {
        self.places.iter().filter(|p| !p.done && p.at > 0.0)
    }

    pub fn speed(&self, key: &str) -> i32 {
        self.speeds.iter().find(|s| s.key == key).map_or(100, |s| s.percent.clamp(*crate::practice::SPEEDS.start(), *crate::practice::SPEEDS.end()))
    }

    pub fn set_speed(&mut self, key: &str, percent: i32) {
        let was = self.speeds.iter().position(|s| s.key == key).map(|i| self.speeds.remove(i));
        self.speeds.push(Speed { key: key.into(), percent, when: later(was.map_or(0, |w| w.when)) });
        self.trim();
    }

    /// Take in what another window kept.
    pub fn join(&mut self, o: Book) {
        for t in o.shows {
            let Some(m) = self.shows.iter_mut().find(|m| m.key == t.key) else { self.shows.push(t); continue };
            let (seen, looked) = (m.seen.max(t.seen), m.looked.max(t.looked));
            let (new, new_at) = if t.new_at > m.new_at { (t.new, t.new_at) } else { (m.new, m.new_at) };
            if t.when > m.when {
                *m = t;
            }
            (m.seen, m.looked, m.new, m.new_at) = (seen, looked, new, new_at);
        }
        for t in o.places {
            match self.places.iter_mut().find(|m| m.track == t.track) {
                Some(m) => if t.when > m.when { *m = t },
                None => self.places.push(t),
            }
        }
        for t in o.speeds {
            match self.speeds.iter_mut().find(|m| m.key == t.key) {
                Some(m) => if t.when > m.when { *m = t },
                None => self.speeds.push(t),
            }
        }
        self.trim();
    }

    /// In the order of their times, and no more than are kept.
    fn trim(&mut self) {
        let (mut shows, mut gone) = (0, 0);
        self.shows.sort_by_key(|s| std::cmp::Reverse(s.when));
        self.shows.retain(|s| {
            let n = if s.gone { &mut gone } else { &mut shows };
            *n += 1;
            *n <= SHOWS
        });
        self.places.sort_by_key(|p| std::cmp::Reverse(p.when));
        self.places.truncate(PLACES);
        self.speeds.sort_by_key(|s| std::cmp::Reverse(s.when));
        self.speeds.truncate(SHOWS);
    }

    /// Feeds that are still needed.
    fn needed(&self) -> Vec<String> {
        let begun = self.begun().take(20).filter_map(|p| show_of(&p.track).map(String::from));
        self.shows.iter().filter(|s| !s.gone).map(|s| s.key.clone()).chain(begun).collect()
    }
}

fn newest(f: &Feed) -> i64 {
    f.episodes.iter().map(|e| e.date).max().unwrap_or(0)
}

pub fn load() -> Book {
    let mut b = store::load::<Book>(FILE);
    b.places.retain(|p| p.track.service == Service::Podcast && valid_id(&p.track.id) && p.at.is_finite());
    b.shows.retain(|s| is_name(&s.key));
    b.trim();
    b
}

/// Write it down together with what other windows wrote. Returns both.
pub fn keep(mut b: Book) -> Result<Book, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let busy = || "Where your episodes stopped couldn't be saved. It is tried again.".to_string();
    let _turn = crate::energy::turn(&store::data_dir().join("podcasts.lock")).ok_or_else(busy)?;
    let was = store::current::<Book>(FILE)?;
    if let Some(w) = was.clone() {
        b.join(w);
    }
    if was.as_ref() != Some(&b) {
        store::save(FILE, &b)?;
    }
    Ok(b)
}

// ---- the work ----

/// Which podcast is meant.
#[derive(Clone, Debug, PartialEq)]
pub enum Which {
    Found(Found),
    Feed(String),
    Apple(u64),
    /// One that is kept here, with its locked address.
    Kept(String, Option<String>),
}

/// What the page asks for. The number comes back with the answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Find(u64, String),
    /// What is here is taken if it is no older than so many seconds.
    Open(u64, Which, u64),
    /// Look for new episodes. True when nobody asked for it: then not on battery, nor where the connection costs.
    Look(Vec<(String, String)>, bool),
    Keep(Book),
}

pub enum News {
    Found(u64, Result<Vec<Found>, String>),
    /// With what went wrong, when it is the one from before.
    Opened(u64, Result<(Box<Cast>, Option<String>), String>),
    Looked(String, Option<Box<Feed>>),
    LookedAll,
    Kept(Result<Book, String>),
}

/// Do this, on a thread of its own, and tell what comes of it.
pub fn work(o: Order, mut tell: impl FnMut(News)) {
    match o {
        Order::Find(n, words) => tell(News::Found(n, search(&feeds(), &words))),
        Order::Open(n, w, age) => tell(News::Opened(n, open_show(&feeds(), w, age).map(|(c, e)| (Box::new(c), e)))),
        Order::Look(all, alone) => {
            for (key, secret) in all {
                if !win::online() || (alone && (!win::mains() || win::metered())) {
                    break;
                }
                let c = show(&secret).ok_or_else(String::new).and_then(|u| fetch(&feeds(), &u, None));
                tell(News::Looked(key, c.ok().map(|c| Box::new(c.feed))));
            }
            tell(News::LookedAll);
        }
        Order::Keep(b) => {
            let r = keep(b);
            if let Ok(b) = &r {
                sweep(&b.needed());
            }
            tell(News::Kept(r));
        }
    }
}

fn open_show(client: &Client, w: Which, age: u64) -> Result<(Cast, Option<String>), String> {
    let (url, cover, old) = match w {
        Which::Found(f) => (f.url, f.cover, None),
        Which::Feed(u) => (u, None, None),
        Which::Apple(id) => {
            let f = ask(client, &format!("https://itunes.apple.com/lookup?id={id}"))?.into_iter().next().ok_or("Apple doesn't say where this podcast is. Paste the address of its feed instead.")?;
            (f.url, f.cover, None)
        }
        Which::Kept(key, secret) => {
            let c = cast(&key);
            let url = secret.and_then(|s| show(&s)).or_else(|| c.as_ref().map(|c| c.url.clone())).ok_or(GONE)?;
            (url, None, c)
        }
    };
    let old = old.or_else(|| cast(&short(&guard::fine(&url).ok()?)));
    if let Some(c) = old.as_ref().filter(|c| c.at <= now() && now() - c.at < age) {
        return Ok((c.clone(), None));
    }
    match fetch(client, &url, cover) {
        Ok(c) => Ok((c, None)),
        Err(e) => old.map(|c| (c, Some(e.clone()))).ok_or(e),
    }
}

#[cfg(test)]
pub mod tests;
