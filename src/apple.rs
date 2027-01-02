//! Apple Music's lists, without Apple's sound: that only plays in Apple's own players, and its copy protection isn't worked around.
//! Lists come from public pages on music.apple.com, from the library file that iTunes and Apple's Music app export, and, once TermiPlay
//! has a developer token of its own, from the user's library. The songs then play from YouTube, or from Spotify with Premium.
//!
//! UNTESTED: the sign-in was written from Apple's documentation and its public script. There is no developer token yet, so nobody has
//! tried it with a real account. Without a token nothing of it is shown.
//!
//! Everything read here comes from outside, so every size, depth and count has a limit. Tokens are never logged and never part of a message.
use crate::model::{self, Service, Track};
use crate::playlist::{self, MAX_SONGS, Wanted, first_chars, tidy_name};
use crate::ui::app::ListId;
use crate::{bring, net, store, win};
use serde::{Deserialize, Serialize};
use serde::de::{Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor, value::MapAccessDeserializer};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const PAGE: &str = "https://music.apple.com";
const SEARCH: &str = "https://itunes.apple.com";
/// The only place that ever gets a token from TermiPlay.
const API: &str = "https://api.music.apple.com";
const SCRIPT: &str = "https://js-cdn.music.apple.com/musickit/v3/musickit.js";

/// A page with 50 songs has 450 KB.
const MAX_PAGE: u64 = 12 << 20;
const MAX_ANSWER: u64 = 2 << 20;
/// Objects that are taken from one page; a song needs about nine.
const MAX_OBJECTS: usize = 80_000;
/// Addresses a page may send on to. Apple adds the list's name this way.
const MAX_HOPS: usize = 4;

/// Said when a link came with something else.
pub const ONE_LINK: &str = "Paste one link at a time.";

const FORM: &str = "Apple Music's page looks different now, so TermiPlay can't read it. An update of TermiPlay may help.";
const GONE: &str = "Apple Music doesn't show this list. It is private, was deleted, or isn't offered in that country.";
const PRIVATE: &str = "This list is private: only its owner can open it. In Apple Music, share the playlist and paste that link.";
const EMPTY: &str = "There are no songs in this list.";
const BUSY: &str = "Apple Music answers no more for now. Try again in a few minutes.";
const ODD: &str = "Apple Music sent something unexpected.";

// ---- addresses ----

/// What a link to Apple Music names: a song, a list, or a song and the album it is on.
#[derive(Debug, PartialEq)]
pub struct Link {
    /// The country and the number of the song.
    pub song: Option<(String, String)>,
    /// The key of the list.
    pub list: Option<String>,
}

fn digits(s: &str) -> bool {
    (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// What to do with this text, for every place that takes links. None: it has nothing to do with Apple Music. An error: a link, but not alone.
pub fn asked(text: &str) -> Option<Result<Link, &'static str>> {
    if text.trim().contains(char::is_whitespace) {
        return text.split_whitespace().any(|w| address(w).is_some()).then_some(Err(ONE_LINK));
    }
    address(text).map(Ok)
}

/// Only the country, the kind and the id are kept, so nothing else in a link is ever opened.
fn address(text: &str) -> Option<Link> {
    let t = text.trim();
    if t.contains(char::is_whitespace) {
        return None;
    }
    let t = t.strip_prefix("https://").or_else(|| t.strip_prefix("http://")).unwrap_or(t);
    let (host, rest) = t.split_once('/')?;
    if !["music.apple.com", "geo.music.apple.com", "embed.music.apple.com", "itunes.apple.com"].iter().any(|h| host.eq_ignore_ascii_case(h)) {
        return None;
    }
    let (path, query) = rest.split_once(['?', '#']).unwrap_or((rest, ""));
    let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let country = if parts.first().is_some_and(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic())) { parts.remove(0).to_ascii_lowercase() } else { "us".into() };
    let (kind, id) = (*parts.first()?, *parts.get(1..)?.last()?);
    // itunes.apple.com writes album/name/id123.
    let number = Some(id.strip_prefix("id").unwrap_or(id)).filter(|n| digits(n));
    let list = |kind: &str, id: &str| Some(format!("apple:{country}/{kind}/{id}"));
    match kind {
        "album" => {
            let on = query.split(['&', '#']).find_map(|q| q.strip_prefix("i=")).filter(|n| digits(n));
            Some(Link { list: list("album", number?), song: on.map(|n| (country, n.into())) })
        }
        "song" | "music-video" => Some(Link { song: Some((country, number?.into())), list: None }),
        "playlist" if id.starts_with("pl.") && id.len() <= 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)) => Some(Link { list: list("playlist", id), song: None }),
        "library" => Some(Link { list: Some("apple:private".into()), song: None }),
        _ => None,
    }
}

/// The id of a song from Apple Music: "apple:" and letters, digits or dots.
pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("apple:").is_some_and(|i| (1..=60).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.'))
}

/// The number of a song with its country, which is only written when it isn't "us": a song is often not offered elsewhere.
fn tagged(country: &str, number: &str) -> String {
    if country == "us" { number.into() } else { format!("{country}.{number}") }
}

/// The country and the number of a song that has one.
fn number(id: &str) -> Option<(&str, &str)> {
    let i = id.strip_prefix("apple:")?;
    let (c, n) = i.split_once('.').unwrap_or(("us", i));
    (c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase()) && digits(n)).then_some((c, n))
}

/// A cover of the size that the other services give. Only the first address is surely one of Apple's picture servers: redirects are followed, as for all covers.
fn cover(url: &str) -> Option<Arc<str>> {
    let u = match url.strip_suffix("/100x100bb.jpg") {
        Some(u) => format!("{u}/300x300bb.jpg"),
        None => url.replace("{w}", "300").replace("{h}", "300").replace("{c}", "bb").replace("{f}", "jpg"),
    };
    let host = u.strip_prefix("https://")?.split(['/', '?', '#', '\\']).next()?;
    (host.ends_with(".mzstatic.com") && playlist::cover_host(&u) && !u.contains(['{', '}', ' '])).then(|| u.into())
}

/// A page for this song: its own, or a search for it when only the user's library knows its number.
pub fn page(t: &Track) -> String {
    match number(&t.id) {
        Some((c, n)) => format!("{PAGE}/{c}/song/{n}"),
        None => format!("{PAGE}/us/search?term={}", escape(&format!("{} {}", t.title, t.artist))),
    }
}

fn escape(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

// ---- asking ----

/// Where Apple's public pages are. Tests put a small server of their own here.
struct Web {
    page: String,
    search: String,
    /// The pause before a search: Apple allows about 20 a minute.
    rest: Duration,
}

impl Web {
    fn real() -> Web {
        Web { page: PAGE.into(), search: SEARCH.into(), rest: Duration::from_secs(3) }
    }
}

struct Answer {
    status: u16,
    /// Where it sends on to.
    to: Option<String>,
    body: Vec<u8>,
}

/// Ask once, over https only. Nothing is followed by itself. `tokens` are the developer's and the user's.
fn get(url: &str, tokens: Option<(&str, &str)>, limit: u64) -> Result<Answer, String> {
    let mut r = net::agent().get(url).header("user-agent", "Mozilla/5.0");
    if let Some((ours, theirs)) = tokens {
        r = r.header("authorization", format!("Bearer {ours}")).header("music-user-token", theirs);
    }
    let mut r = r.config().https_only(!cfg!(test)).max_redirects(0).max_redirects_will_error(false).build().call().map_err(|e| net::plain(&e))?;
    let to = r.headers().get("location").and_then(|v| v.to_str().ok()).map(String::from);
    let mut body = Vec::new();
    r.body_mut().as_reader().take(limit + 1).read_to_end(&mut body).map_err(|_| "The connection broke off.")?;
    if body.len() as u64 > limit { Err("Apple Music's answer is larger than expected.".into()) } else { Ok(Answer { status: r.status().as_u16(), to, body }) }
}

fn trouble(status: u16) -> String {
    match status {
        403 | 429 | 503 => BUSY.into(),
        n => format!("Apple Music had a problem (answer {n})."),
    }
}

impl Web {
    /// The public page of a list. Apple sends on to the address with the list's name in it; only its own site is followed.
    fn fetch(&self, path: &str) -> Result<String, String> {
        let site = format!("{}/", self.page);
        let mut url = format!("{site}{path}");
        for _ in 0..MAX_HOPS {
            let a = get(&url, None, MAX_PAGE)?;
            url = match (a.status, a.to) {
                (200, _) => return String::from_utf8(a.body).map_err(|_| FORM.into()),
                (301 | 302 | 303 | 307 | 308, Some(to)) if to.starts_with(&site) => to,
                (301 | 302 | 303 | 307 | 308, Some(to)) if to.starts_with('/') && !to.starts_with("//") => format!("{}{to}", self.page),
                (301 | 302 | 303 | 307 | 308, _) => return Err("Apple Music sent TermiPlay to another site, so it stopped there.".into()),
                (404 | 410, _) => return Err(GONE.into()),
                (n, _) => return Err(trouble(n)),
            };
        }
        Err(ODD.into())
    }

    fn list(&self, key: &str) -> Result<(model::List, Option<String>), String> {
        let path = key.strip_prefix("apple:").ok_or(ODD)?;
        if path == "private" {
            return Err(PRIVATE.into());
        }
        let country = path.split('/').next().unwrap_or("us");
        let p = read_page(&self.fetch(path)?, country)?;
        let mut all = bring::Found { lists: vec![bring::List { name: p.name, songs: p.songs }], ..Default::default() };
        // The page nearly always says everything. If not, one question is enough for what it left out.
        self.complete(&mut all, country, 0, &mut Asked::default(), &AtomicBool::new(false), &|_| ());
        let l = all.lists.remove(0);
        let n = l.songs.len();
        let note = (p.total > n).then(|| format!("Apple's page only gives {n} of the {} songs in this list.", p.total));
        Ok((model::List { from: String::new(), name: l.name, tracks: l.songs.into_iter().filter_map(|w| w.track).collect() }, note))
    }

    fn song(&self, country: &str, id: &str) -> Result<Track, String> {
        self.lookup(&[id], country)?.into_iter().next().ok_or_else(|| "Apple Music doesn't have this song.".into())
    }

    /// Songs by their numbers, all with one question.
    fn lookup(&self, ids: &[&str], country: &str) -> Result<Vec<Track>, String> {
        self.songs(&format!("lookup?id={}&country={country}", ids.join(",")), country)
    }

    fn songs(&self, ask: &str, country: &str) -> Result<Vec<Track>, String> {
        let a = get(&format!("{}/{ask}", self.search), None, MAX_ANSWER)?;
        if a.status != 200 {
            return Err(trouble(a.status));
        }
        let v: Value = serde_json::from_slice(&a.body).map_err(|_| ODD)?;
        Ok(v["results"].as_array().ok_or(ODD)?.iter().filter_map(|r| {
            let id = r["trackId"].as_u64()?;
            let t = song(&tagged(country, &id.to_string()), r["trackName"].as_str()?, r["artistName"].as_str().unwrap_or(""), r["trackTimeMillis"].as_f64().unwrap_or(0.0))?.track?;
            Some(Track { cover: r["artworkUrl100"].as_str().and_then(cover), ..t })
        }).collect())
    }

    /// Fill in artists and lengths that are missing. Songs with a number need one question for a hundred of them; of the others at most `most` are searched for.
    /// Without an answer they stay as they are: they can still be played. Every answer is kept in `old`, also that there is none.
    fn complete(&self, all: &mut bring::Found, country: &str, most: usize, old: &mut Asked, stop: &AtomicBool, tell: &dyn Fn(String)) {
        let ours = |w: &Wanted| w.track.as_ref().is_some_and(|t| t.service == Service::Apple) && (w.artist.trim().is_empty() || w.secs == 0);
        let mut open: Vec<&mut Wanted> = all.lists.iter_mut().flat_map(|l| &mut l.songs).filter(|w| ours(w)).collect();
        // By its number, or by its words. With neither artist nor length it could be any song of that name.
        let key = |w: &Wanted| match w.track.as_ref().filter(|t| number(&t.id).is_some()) {
            Some(t) => Some(t.id.to_string()),
            None => (w.artist.trim().is_empty() != (w.secs == 0)).then(|| playlist::words(w)),
        };
        let (mut numbers, mut words, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
        for w in &open {
            let Some(k) = key(w).filter(|k| !old.songs.contains_key(k) && seen.insert(k.clone())) else { continue };
            if number(&k).is_some() { numbers.push(k) } else { words.push((k, (*w).clone())) }
        }
        numbers.truncate(1000);
        words.truncate(most);
        let (mut done, n) = (0, numbers.len() + words.len());
        for some in numbers.chunks(100) {
            tell(format!("Looking up artists and lengths: {} of {n}", done + some.len()));
            let ids: Vec<&str> = some.iter().filter_map(|k| Some(number(k)?.1)).collect();
            let Ok(v) = (if stop.load(Relaxed) { break } else { self.lookup(&ids, country) }) else { break };
            done += some.len();
            for k in some {
                let found = v.iter().find(|t| *t.id == **k);
                old.keep(k, found);
            }
        }
        // After a failure the next question would fail as well.
        if done == numbers.len() {
            for (k, w) in &words {
                if pause(stop, self.rest) {
                    break;
                }
                done += 1;
                tell(format!("Looking up artists and lengths: {done} of {n}"));
                let Ok(v) = self.songs(&format!("search?term={}&entity=song&limit=10&country={country}", escape(k)), country) else { break };
                old.keep(k, playlist::best(w, &v).map(|i| &v[i]));
            }
        }
        for w in &mut open {
            let Some((artist, secs)) = key(w).and_then(|k| old.songs.get(&k)) else { continue };
            if w.artist.trim().is_empty() {
                w.artist = artist.clone();
            }
            if w.secs == 0 {
                w.secs = *secs;
            }
            if let Some(t) = &mut w.track {
                (t.artist, t.secs) = (w.artist.as_str().into(), w.secs);
            }
        }
    }
}

/// What Apple was asked already, so that bringing in the same library again asks nothing twice. The songs by number or words, with artist and length as far as Apple knows them.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Asked {
    songs: HashMap<String, (String, u32)>,
}

impl Asked {
    fn keep(&mut self, key: &str, t: Option<&Track>) {
        if self.songs.len() >= 20_000 {
            self.songs.clear();
        }
        self.songs.insert(key.into(), t.map_or_else(Default::default, |t| (t.artist.to_string(), t.secs)));
    }
}

/// True when it was stopped.
fn pause(stop: &AtomicBool, t: Duration) -> bool {
    let end = Instant::now() + t;
    while !stop.load(Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20).min(t));
    }
    stop.load(Relaxed)
}

/// The songs of a list, from its public page or from the user's library, and what is missing of it.
pub fn load(key: &str) -> Result<(model::List, Option<String>), String> {
    match key.strip_prefix("apple:me/") {
        Some(id) => Place::real().ok_or("Sign in to Apple Music first. Press i.")?.list(id),
        None => Web::real().list(key),
    }
}

/// The song of a link.
pub fn one(song: &(String, String)) -> Result<Track, String> {
    Web::real().song(&song.0, &song.1)
}

const ASKED: &str = "apple-asked.json";

/// Fill in what a library file leaves out.
pub fn complete(all: &mut bring::Found, stop: &AtomicBool, tell: &dyn Fn(String)) {
    let mut old: Asked = store::load(ASKED);
    let n = old.songs.len();
    Web::real().complete(all, "us", 20, &mut old, stop, tell);
    if old.songs.len() != n {
        let _ = store::save(ASKED, &old);
    }
}

/// A song as Apple describes it; its length is in milliseconds.
fn song(id: &str, title: &str, artist: &str, ms: f64) -> Option<Wanted> {
    let id = format!("apple:{id}");
    // A length beyond a day is a mistake.
    let secs = Some((ms / 1000.0).round()).filter(|s| (0.0..=86_400.0).contains(s)).unwrap_or(0.0) as u32;
    (valid_id(&id) && !title.trim().is_empty()).then(|| Wanted::new(title, artist, secs, Some((Service::Apple, id)))).flatten()
}

// ---- Apple's page ----

struct Page {
    name: String,
    songs: Vec<Wanted>,
    /// Songs the list has, also those that aren't on the page.
    total: usize,
}

/// Anything in the page's data. Only what is named in `Item` is kept, and a form that isn't expected is nothing instead of an error.
#[derive(Default)]
enum Any {
    #[default]
    None,
    Text(String),
    Number(f64),
    List(Vec<Any>),
    Item(Box<Item>),
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Item {
    data: Any,
    sections: Any,
    items: Any,
    item_kind: Any,
    title: Any,
    artist_name: Any,
    duration: Any,
    track_count: Any,
    subtitle_links: Any,
    content_descriptor: Any,
    artwork: Any,
    dictionary: Any,
    url: Any,
    identifiers: Any,
    #[serde(rename = "storeAdamID")]
    id: Any,
}

static NOTHING: Any = Any::None;

impl Any {
    fn text(&self) -> &str {
        if let Any::Text(s) = self { s } else { "" }
    }
    fn number(&self) -> f64 {
        if let Any::Number(n) = self { *n } else { 0.0 }
    }
    fn list(&self) -> &[Any] {
        if let Any::List(v) = self { v } else { &[] }
    }
    fn at(&self, f: impl FnOnce(&Item) -> &Any) -> &Any {
        if let Any::Item(i) = self { f(i) } else { &NOTHING }
    }
}

thread_local! {
    /// Objects that may still be taken from the page that is read on this thread.
    static LEFT: Cell<usize> = const { Cell::new(0) };
}

fn take() -> bool {
    LEFT.with(|l| l.get() > 0 && { l.set(l.get() - 1); true })
}

impl<'de> Deserialize<'de> for Any {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Any, D::Error> {
        d.deserialize_any(AnyVisitor)
    }
}

struct AnyVisitor;

impl<'de> Visitor<'de> for AnyVisitor {
    type Value = Any;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("anything")
    }
    fn visit_str<E>(self, s: &str) -> Result<Any, E> {
        Ok(Any::Text(first_chars(s, 500).into()))
    }
    fn visit_f64<E>(self, n: f64) -> Result<Any, E> {
        Ok(Any::Number(n))
    }
    fn visit_u64<E>(self, n: u64) -> Result<Any, E> {
        Ok(Any::Number(n as f64))
    }
    fn visit_i64<E>(self, n: i64) -> Result<Any, E> {
        Ok(Any::Number(n as f64))
    }
    fn visit_bool<E>(self, _: bool) -> Result<Any, E> {
        Ok(Any::None)
    }
    fn visit_unit<E>(self) -> Result<Any, E> {
        Ok(Any::None)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Any, A::Error> {
        let mut v = Vec::new();
        while take() {
            match a.next_element()? {
                Some(x) => v.push(x),
                None => return Ok(Any::List(v)),
            }
        }
        while a.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Any::List(v))
    }
    fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<Any, A::Error> {
        if !take() {
            return Err(A::Error::custom("too much"));
        }
        Item::deserialize(MapAccessDeserializer::new(a)).map(|i| Any::Item(Box::new(i)))
    }
}

/// The songs from the data that Apple puts into its pages for its own player.
fn read_page(html: &str, country: &str) -> Result<Page, String> {
    let data = html.split_once("id=\"serialized-server-data\"").and_then(|(_, r)| r.split_once('>')).and_then(|(_, r)| r.split_once("</script>")).ok_or(FORM)?.0;
    LEFT.with(|l| l.set(MAX_OBJECTS));
    let all: Any = serde_json::from_str(data).map_err(|_| FORM)?;
    let sections = || all.at(|i| &i.data).list().iter().flat_map(|d| d.at(|i| &i.data).at(|i| &i.sections).list());
    let of = |kind: &'static str| sections().filter(move |s| s.at(|i| &i.item_kind).text() == kind).flat_map(|s| s.at(|i| &i.items).list());
    let head = of("containerDetailHeaderLockup").next().ok_or(FORM)?;
    let names = |a: &Any| a.at(|i| &i.subtitle_links).list().iter().map(|l| l.at(|i| &i.title).text()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
    let picture = |a: &Any| cover(a.at(|i| &i.artwork).at(|i| &i.dictionary).at(|i| &i.url).text());
    let (mut songs, mut n) = (Vec::new(), 0);
    for t in of("trackLockup") {
        n += 1;
        // With several artists, the links name each of them alone. An album may name its artist only once, at the top.
        let artist = [names(t), t.at(|i| &i.artist_name).text().into(), names(head)].into_iter().find(|a: &String| !a.trim().is_empty()).unwrap_or_default();
        let id = t.at(|i| &i.content_descriptor).at(|i| &i.identifiers).at(|i| &i.id).text();
        if songs.len() < MAX_SONGS {
            let mut w = song(&tagged(country, id), t.at(|i| &i.title).text(), &artist, t.at(|i| &i.duration).number());
            // The songs of an album have no picture of their own.
            if let Some(t2) = w.as_mut().and_then(|w| w.track.as_mut()) {
                t2.cover = picture(t).or_else(|| picture(head));
            }
            songs.extend(w);
        }
    }
    let count = head.at(|i| &i.track_count).number();
    if songs.is_empty() {
        // Songs that can't be read mean that the page has changed.
        return Err(if n > 0 || count > 0.0 { FORM } else { EMPTY }.into());
    }
    let name = Some(tidy_name(head.at(|i| &i.title).text())).filter(|n| !n.is_empty()).unwrap_or_else(|| "Apple Music list".into());
    Ok(Page { name, songs, total: (count as usize).max(n) })
}

// ---- the library file ----

/// A library of 100,000 songs has about 150 MB. It is read piece by piece.
const MAX_LIBRARY: u64 = 400 << 20;
/// Songs, and bytes of their titles and artists, that are remembered until the playlists come.
const MAX_KNOWN: usize = 100_000;
const MAX_TEXT: usize = 12 << 20;
/// The real file is seven deep.
const MAX_DEPTH: usize = 20;
/// Longest name of an element, with what belongs to it, and longest declaration.
const MAX_TAG: usize = 1024;
/// Longest text that is kept.
const MAX_KEPT: usize = 2000;

const LOVED: &str = "Loved songs (Apple Music)";
const NO_LIBRARY: &str = "This isn't a library file from iTunes or Apple's Music app.";
const DAMAGED: &str = "This library file is damaged or not complete. Export it once more.";
const NO_LISTS: &str = "There are no playlists and no loved songs in this file.";
const TOO_BIG: &str = "This file is too big to be a music library.";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tag {
    Plist,
    Dict,
    Array,
    Key,
    Text,
    Int,
    Yes,
    /// Values that aren't needed: dates, pictures, numbers with a point.
    Other,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Open(Tag),
    Close(Tag),
    /// An element without an inside.
    Whole(Tag),
}

/// Reads just enough XML for Apple's property lists. Entities of a file's own, which could grow without end or open other files, are refused.
struct Xml<'a, R> {
    from: BufReader<R>,
    left: u64,
    stop: &'a AtomicBool,
}

impl<'a, R: Read> Xml<'a, R> {
    fn byte(&mut self) -> Result<u8, String> {
        let b = *self.from.fill_buf().map_err(|_| "This file can't be read.")?.first().ok_or(DAMAGED)?;
        self.from.consume(1);
        self.left = self.left.checked_sub(1).ok_or(TOO_BIG)?;
        if self.left % 65_536 == 0 && self.stop.load(Relaxed) { Err("Stopped.".into()) } else { Ok(b) }
    }

    /// The next element. What stands between elements is passed over.
    fn part(&mut self) -> Result<Part, String> {
        loop {
            while self.byte()? != b'<' {}
            let mut t = Vec::new();
            loop {
                match self.byte()? {
                    b'>' if !t.starts_with(b"!--") || t.ends_with(b"--") && t.len() >= 5 => break,
                    // Only a declaration of its own entities has this.
                    b'[' if t.starts_with(b"!") && !t.starts_with(b"!--") => return Err(NO_LIBRARY.into()),
                    b => t.push(b),
                }
                if t.len() > MAX_TAG {
                    return Err(NO_LIBRARY.into());
                }
            }
            if t.starts_with(b"?") || t.starts_with(b"!") {
                continue;
            }
            let (t, close) = t.strip_prefix(b"/").map_or((&t[..], false), |r| (r, true));
            let (t, whole) = t.strip_suffix(b"/").map_or((t, false), |r| (r, true));
            let tag = match t.split(u8::is_ascii_whitespace).next().unwrap_or(t) {
                b"plist" => Tag::Plist,
                b"dict" => Tag::Dict,
                b"array" => Tag::Array,
                b"key" => Tag::Key,
                b"string" => Tag::Text,
                b"integer" => Tag::Int,
                b"true" => Tag::Yes,
                b"false" | b"real" | b"date" | b"data" => Tag::Other,
                _ => return Err(NO_LIBRARY.into()),
            };
            return match (close, whole) {
                (true, true) => Err(DAMAGED.into()),
                (true, _) => Ok(Part::Close(tag)),
                (_, true) => Ok(Part::Whole(tag)),
                _ => Ok(Part::Open(tag)),
            };
        }
    }

    /// The text of the element that was just opened, up to its end.
    fn text(&mut self, tag: Tag) -> Result<String, String> {
        let mut t: Vec<u8> = Vec::new();
        loop {
            let b = match self.byte()? {
                b'<' => break,
                b'&' => {
                    let c = self.entity()?;
                    let mut u = [0; 4];
                    if t.len() < MAX_KEPT {
                        t.extend(c.encode_utf8(&mut u).as_bytes());
                    }
                    continue;
                }
                b => b,
            };
            if t.len() < MAX_KEPT {
                t.push(b);
            }
        }
        let mut end = Vec::new();
        loop {
            match self.byte()? {
                b'>' => break,
                b if end.len() < 16 => end.push(b),
                _ => return Err(DAMAGED.into()),
            }
        }
        let want: &[u8] = match tag {
            Tag::Key => b"/key",
            Tag::Int => b"/integer",
            _ => b"/string",
        };
        if end.trim_ascii_end() != want {
            return Err(DAMAGED.into());
        }
        Ok(String::from_utf8_lossy(&t).into_owned())
    }

    /// One of XML's five signs, or the number of a letter.
    fn entity(&mut self) -> Result<char, String> {
        let mut t = String::new();
        loop {
            match self.byte()? {
                b';' => break,
                b if t.len() < 10 => t.push(b as char),
                _ => return Err(DAMAGED.into()),
            }
        }
        Ok(match t.as_str() {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let n = t.strip_prefix('#').ok_or(NO_LIBRARY)?;
                let n = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse(), |h| u32::from_str_radix(h, 16)).map_err(|_| DAMAGED)?;
                char::from_u32(n).unwrap_or('\u{fffd}')
            }
        })
    }

    /// Pass over a value. Not by calling itself, so its depth costs nothing.
    fn skip(&mut self, p: Part) -> Result<(), String> {
        let Part::Open(first) = p else { return if let Part::Whole(_) = p { Ok(()) } else { Err(DAMAGED.into()) } };
        let mut open = vec![first];
        while let Some(&last) = open.last() {
            match self.part()? {
                Part::Open(t) if open.len() < MAX_DEPTH => open.push(t),
                Part::Open(_) => return Err(NO_LIBRARY.into()),
                Part::Close(t) if t == last => drop(open.pop()),
                Part::Close(_) => return Err(DAMAGED.into()),
                Part::Whole(_) => {}
            }
        }
        Ok(())
    }

    /// The next name in a dictionary, with the beginning of its value. None at its end.
    fn entry(&mut self) -> Result<Option<(String, Part)>, String> {
        match self.part()? {
            Part::Open(Tag::Key) => {
                let k = self.text(Tag::Key)?;
                let p = self.part()?;
                if let Part::Close(_) | Part::Open(Tag::Key) = p { Err(DAMAGED.into()) } else { Ok(Some((k, p))) }
            }
            Part::Close(Tag::Dict) => Ok(None),
            _ => Err(DAMAGED.into()),
        }
    }

    fn string(&mut self, p: Part) -> Result<String, String> {
        if p == Part::Open(Tag::Text) { self.text(Tag::Text) } else { self.skip(p).map(|_| String::new()) }
    }

    fn number(&mut self, p: Part) -> Result<u64, String> {
        if p == Part::Open(Tag::Int) { Ok(self.text(Tag::Int)?.trim().parse().unwrap_or(0)) } else { self.skip(p).map(|_| 0) }
    }

    fn yes(&mut self, p: Part) -> Result<bool, String> {
        self.skip(p).map(|_| matches!(p, Part::Whole(Tag::Yes) | Part::Open(Tag::Yes)))
    }

    /// Goes through the dictionaries of a list.
    fn each(&mut self, p: Part, mut f: impl FnMut(&mut Self) -> Result<(), String>) -> Result<(), String> {
        if p != Part::Open(Tag::Array) {
            return self.skip(p);
        }
        loop {
            match self.part()? {
                Part::Open(Tag::Dict) => f(self)?,
                Part::Close(Tag::Array) => return Ok(()),
                Part::Close(_) => return Err(DAMAGED.into()),
                p => self.skip(p)?,
            }
        }
    }
}

struct Known {
    title: Box<str>,
    artist: Box<str>,
    ms: u32,
    /// The number that stays the same in every export.
    id: Option<u64>,
}

impl Known {
    fn wanted(&self) -> Option<Wanted> {
        // Without that number, the name has to do.
        let id = self.id.map_or_else(|| sha1::Sha1::digest(format!("{}\n{}", self.title, self.artist)).iter().take(8).fold("n".to_string(), |s, b| format!("{s}{b:02x}")), |n| format!("p{n:016x}"));
        song(&id, &self.title, &self.artist, self.ms.into())
    }
}

/// Reads the library file of iTunes and Apple's Music app: the loved songs, then every playlist that somebody made. `list` gets each with its songs and how many of them were left out.
pub fn library(from: impl Read, stop: &AtomicBool, list: &mut dyn FnMut(&str, Vec<Wanted>, usize)) -> Result<(), String> {
    library_of(from, MAX_LIBRARY, stop, list)
}

fn library_of(from: impl Read, most: u64, stop: &AtomicBool, list: &mut dyn FnMut(&str, Vec<Wanted>, usize)) -> Result<(), String> {
    let mut x = Xml { from: BufReader::new(from), left: most, stop };
    // Before the first element, an end of the file only means that it is something else.
    let first = x.part().map_err(|e| if e == DAMAGED { NO_LIBRARY.to_string() } else { e })?;
    if first != Part::Open(Tag::Plist) || x.part()? != Part::Open(Tag::Dict) {
        return Err(NO_LIBRARY.into());
    }
    let (mut known, mut loved, mut text, mut any, mut music) = (HashMap::new(), Vec::new(), MAX_TEXT, false, false);
    while let Some((key, p)) = x.entry()? {
        match (key.as_str(), p) {
            ("Tracks", Part::Open(Tag::Dict)) => {
                music = true;
                while let Some((_, p)) = x.entry()? {
                    if p != Part::Open(Tag::Dict) {
                        x.skip(p)?;
                        continue;
                    }
                    let Some((number, song, love)) = track(&mut x)? else { continue };
                    let size = song.title.len() + song.artist.len();
                    if known.len() < MAX_KNOWN && size <= text {
                        text -= size;
                        if love {
                            loved.push(number);
                        }
                        known.insert(number, song);
                    }
                }
                let n = loved.len();
                let songs: Vec<Wanted> = loved.iter().take(MAX_SONGS).filter_map(|n| known.get(n)?.wanted()).collect();
                any |= !songs.is_empty();
                let left = n - songs.len();
                list(LOVED, songs, left);
            }
            ("Playlists", p) => {
                music = true;
                x.each(p, |x| {
                    let Some((name, songs, left)) = playlist(x, &known)? else { return Ok(()) };
                    any |= !songs.is_empty();
                    list(&name, songs, left);
                    Ok(())
                })?;
            }
            _ => x.skip(p)?,
        }
    }
    if x.part()? != Part::Close(Tag::Plist) {
        return Err(DAMAGED.into());
    }
    if !music {
        return Err(NO_LIBRARY.into());
    }
    if any { Ok(()) } else { Err(NO_LISTS.into()) }
}

/// One song: its number in this file, and whether it is loved. None for films and podcasts.
fn track(x: &mut Xml<impl Read>) -> Result<Option<(u64, Known, bool)>, String> {
    let (mut number, mut s, mut love, mut other) = (0, Known { title: "".into(), artist: "".into(), ms: 0, id: None }, false, false);
    while let Some((key, p)) = x.entry()? {
        match key.as_str() {
            "Track ID" => number = x.number(p)?,
            "Name" => s.title = first_chars(&x.string(p)?, 200).into(),
            "Artist" => s.artist = first_chars(&x.string(p)?, 200).into(),
            "Total Time" => s.ms = x.number(p)?.try_into().unwrap_or(0),
            "Persistent ID" => s.id = u64::from_str_radix(&x.string(p)?, 16).ok(),
            "Loved" | "Favorited" => love |= x.yes(p)?,
            "Movie" | "TV Show" | "Podcast" | "Audiobook" => other |= x.yes(p)?,
            _ => x.skip(p)?,
        }
    }
    Ok((number > 0 && !other && !s.title.trim().is_empty()).then_some((number, s, love)))
}

/// A playlist: its name, its songs, and how many were left out. None for the library itself, for folders, and for the lists of other things.
fn playlist(x: &mut Xml<impl Read>, known: &HashMap<u64, Known>) -> Result<Option<(String, Vec<Wanted>, usize)>, String> {
    let (mut name, mut songs, mut left, mut made) = (String::new(), Vec::new(), 0, true);
    while let Some((key, p)) = x.entry()? {
        match key.as_str() {
            "Name" => name = x.string(p)?,
            "Master" | "Folder" | "Music" | "Movies" | "TV Shows" | "Podcasts" | "Audiobooks" => made &= !x.yes(p)?,
            "Distinguished Kind" => {
                made = false;
                x.skip(p)?;
            }
            // The library itself names every song there is; it says so before its songs.
            "Playlist Items" if made => x.each(p, |x| {
                while let Some((key, p)) = x.entry()? {
                    if key != "Track ID" {
                        x.skip(p)?;
                        continue;
                    }
                    let w = known.get(&x.number(p)?).filter(|_| songs.len() < MAX_SONGS).and_then(Known::wanted);
                    if w.is_none() {
                        left += 1;
                    }
                    songs.extend(w);
                }
                Ok(())
            })?,
            _ => x.skip(p)?,
        }
    }
    let name = Some(tidy_name(&name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Apple Music playlist".into());
    Ok(made.then_some((name, songs, left)))
}

// ---- signing in: untested, see the top ----

/// A port of its own, so that Apple's script finds nothing that another program left in the browser.
const PORT: u16 = 8899;
/// Apple's window may ask for a code from the phone.
const WAIT: Duration = Duration::from_secs(300);
const MAX_LISTS: usize = 500;
/// Pages of a hundred songs that are looked through.
const MAX_PAGES: usize = 60;

const STOPPED: &str = "Stopped.";
const CLOSED: &str = "The sign-in page was closed or loaded again before the sign-in was finished. Start it once more.";
const LATE: &str = "The sign-in wasn't finished in the browser. If Apple's window stayed empty, choose another default browser and try again.";
const REFUSED: &str = "Apple didn't sign you in, or its window was closed. If the window stayed empty, choose another default browser and try again.";
const NO_SCRIPT: &str = "Apple's sign-in couldn't be loaded in the browser. Check the connection, or a blocker in the browser.";
const NO_START: &str = "Apple's sign-in didn't start in this browser. Choose another default browser and try again.";
const ENDED: &str = "Apple Music ended the login. Sign in again.";

include!("token_form.rs");

/// TermiPlay's own developer token, put in when the program is built.
///
/// It isn't the private key, which must never be in a build. But everybody who has the program can read the token and use up its limits at Apple in
/// TermiPlay's name. So: give it a short life (weeks, not Apple's longest of six months), make a new one for each release, and never commit or print it.
const TOKEN: Option<&str> = option_env!("TERMI_PLAY_APPLE_TOKEN");

// build.rs asks the same before anything is compiled; this also holds where it didn't run.
const _: () = assert!(match TOKEN { Some(t) => t.is_empty() || token_form(t), None => true }, "TERMI_PLAY_APPLE_TOKEN isn't a developer token. Its value isn't shown here.");

fn token() -> Option<&'static str> {
    TOKEN.filter(|t| good_until(t).is_some_and(|end| end > seconds()))
}

fn seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// When this token ends, in seconds since 1970. None when it isn't a token.
fn good_until(t: &str) -> Option<u64> {
    let middle = t.split('.').nth(1).filter(|_| token_form(t))?;
    serde_json::from_slice::<Value>(&unbase64(middle)?).ok()?["exp"].as_u64()
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    b.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..=c.len()).map(move |i| A[(n >> (18 - 6 * i) & 63) as usize] as char)
    }).collect()
}

fn unbase64(s: &str) -> Option<Vec<u8>> {
    let (mut o, mut n, mut bits) = (Vec::new(), 0u32, 0);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        (n, bits) = (n << 6 | v as u32, bits + 6);
        if bits >= 8 {
            bits -= 8;
            o.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(o)
}

fn random() -> Result<String, String> {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).map_err(|_| "Windows gave no random numbers.")?;
    Ok(base64(&b))
}

/// Whether signing in is possible at all. Without it, nothing on the screen speaks of it.
pub fn ready() -> bool {
    token().is_some()
}

pub fn remembered() -> bool {
    Place::real().is_some_and(|p| p.kept().is_some())
}

/// Whether a login lies on this PC, also one that this build can't use.
pub fn has_login() -> bool {
    kept_file().exists()
}

/// One at a time: a login that is being deleted must not be taken for a good one.
static LOGIN: Mutex<()> = Mutex::new(());

pub fn forget() -> Result<(), String> {
    let _one = LOGIN.lock().unwrap_or_else(|e| e.into_inner());
    delete(&kept_file())
}

/// Another program may hold the file for a moment, so it is tried for a second.
fn delete(file: &Path) -> Result<(), String> {
    for _ in 0..10 {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(100)),
            _ => return Ok(()),
        }
    }
    Err("The Apple Music login couldn't be deleted, because another program uses the file. Try again in a moment.".into())
}

/// Sign in through the browser, unless there is a login already.
pub fn sign_in(stop: &AtomicBool) -> Result<(), String> {
    let p = Place::real().ok_or("This TermiPlay can't sign in to Apple Music.")?;
    let there = {
        let _one = LOGIN.lock().unwrap_or_else(|e| e.into_inner());
        p.kept().is_some()
    };
    if there { Ok(()) } else { p.sign_in(stop) }
}

/// The playlists in the user's library.
pub fn shelves() -> Result<Vec<(ListId, String)>, String> {
    Place::real().ok_or("This TermiPlay can't sign in to Apple Music.")?.shelves()
}

fn kept_file() -> PathBuf {
    store::data_dir().join("apple.login")
}

/// Where the library is asked for and the login is kept. Tests put a small server and a file of their own here.
struct Place {
    /// The developer token.
    ours: String,
    api: String,
    file: PathBuf,
    /// 0 for any.
    port: u16,
    wait: Duration,
    open: Arc<dyn Fn(&str) + Send + Sync>,
}

/// What the browser asks for.
#[derive(Debug, Default, PartialEq)]
struct Request {
    method: String,
    path: String,
    /// Names in small letters.
    heads: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    /// A header that must be there exactly once.
    fn head(&self, name: &str) -> Option<&str> {
        let mut all = self.heads.iter().filter(|h| h.0 == name);
        all.next().filter(|_| all.next().is_none()).map(|h| h.1.as_str())
    }
}

/// What the page says.
#[derive(Debug, PartialEq)]
enum Said {
    Token(String),
    Failed(&'static str),
}

impl Place {
    fn real() -> Option<Place> {
        Some(Place { ours: token()?.into(), api: API.into(), file: kept_file(), port: PORT, wait: WAIT, open: Arc::new(win::open_page) })
    }

    // ---- the login, readable only by this Windows user ----

    fn kept(&self) -> Option<String> {
        String::from_utf8(win::unlock(&std::fs::read(&self.file).ok()?)?).ok().filter(|t| fits(t))
    }

    fn keep(&self, token: &str) -> Result<(), String> {
        let locked = win::lock(token.as_bytes()).ok_or("The login couldn't be protected, so it isn't kept.")?;
        // Another program can hold a file that was just written for a moment, and a sign-in is too much work to lose to that.
        for _ in 0..20 {
            if store::replace(&self.file, &locked).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        store::replace(&self.file, &locked)
    }

    // ---- the page on 127.0.0.1 ----

    fn sign_in(&self, stop: &AtomicBool) -> Result<(), String> {
        let l = TcpListener::bind(("127.0.0.1", self.port)).map_err(|_| "Another sign-in is still open. Finish it in the browser, or wait a few minutes.")?;
        l.set_nonblocking(true).map_err(|_| ODD)?;
        let port = l.local_addr().map_err(|_| ODD)?.port();
        // The first opens the page, the second belongs to its answer and is never in an address.
        let (key, state) = (random()?, random()?);
        (self.open)(&format!("http://127.0.0.1:{port}/apple?{key}"));
        let token = self.wait(&l, port, &key, &state, stop)?;
        drop(l);
        if stop.load(Relaxed) {
            return Err(STOPPED.into());
        }
        self.keep(&token)?;
        if stop.load(Relaxed) {
            // Signed out in the same moment.
            delete(&self.file)?;
            return Err(STOPPED.into());
        }
        Ok(())
    }

    fn wait(&self, l: &TcpListener, port: u16, key: &str, state: &str, stop: &AtomicBool) -> Result<String, String> {
        let end = Instant::now() + self.wait;
        loop {
            if stop.load(Relaxed) {
                return Err(STOPPED.into());
            }
            if Instant::now() > end {
                return Err(LATE.into());
            }
            let Ok((mut s, _)) = l.accept() else {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            };
            let r = request(&mut s, stop).unwrap_or_default();
            let here = format!("127.0.0.1:{port}");
            // Another site that made its name point here would show that name.
            let ours = r.head("host") == Some(&here);
            let from_page = |r: &Request| ours && r.head("origin") == Some(&format!("http://{here}")) && r.head("content-type") == Some("application/json");
            match (r.method.as_str(), r.path.as_str()) {
                ("GET", p) if ours && p.strip_prefix("/apple?") == Some(key) => {
                    let nonce = random()?;
                    // The page gives up first, so a late answer never meets somebody else on this port.
                    let left = end.saturating_duration_since(Instant::now()).as_millis() as u64 * 9 / 10;
                    answer(&mut s, "200 OK", &policy(&nonce), &html(&nonce, state, &self.ours, left));
                }
                ("POST", "/apple/hello") if from_page(&r) => match hello(&r.body, state) {
                    Some(p) => answer(&mut s, "200 OK", NO_PAGE, &p),
                    None => answer(&mut s, "403 Forbidden", NO_PAGE, ""),
                },
                ("POST", "/apple/answer") if from_page(&r) => match said(&r.body, state) {
                    Some(w) => {
                        answer(&mut s, "200 OK", NO_PAGE, "");
                        match w {
                            Said::Token(t) => return Ok(t),
                            Said::Failed(why) => return Err(why.into()),
                        }
                    }
                    None => answer(&mut s, "403 Forbidden", NO_PAGE, ""),
                },
                _ => answer(&mut s, "404 Not Found", NO_PAGE, "This isn't a page of a sign-in that is under way. Start it again in TermiPlay."),
            }
        }
    }

    // ---- the library, read only ----

    /// Ask for a path below /v1/me. None when there is nothing.
    fn ask(&self, path: &str) -> Result<Option<Value>, String> {
        if !path.starts_with("/v1/me/") || path.contains("..") || !path.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ODD.into());
        }
        let user = self.kept().ok_or("Sign in to Apple Music first. Press i.")?;
        let a = get(&format!("{}{path}", self.api), Some((&self.ours, &user)), MAX_ANSWER)?;
        match a.status {
            200 => serde_json::from_slice(&a.body).map(Some).map_err(|_| ODD.into()),
            // An empty library is "not found" here.
            404 => Ok(None),
            401 => Err("Apple no longer accepts this version of TermiPlay. An update may help.".into()),
            403 => {
                // A newer login stays.
                if self.kept().as_ref() == Some(&user) {
                    delete(&self.file)?;
                }
                Err(ENDED.into())
            }
            n => Err(trouble(n)),
        }
    }

    /// Everything of a list that comes in pages, until `each` has enough. True when nothing was left out.
    fn pages(&self, path: &str, each: &mut dyn FnMut(&[Value]) -> Result<bool, String>) -> Result<bool, String> {
        let mut path = path.to_string();
        for _ in 0..MAX_PAGES {
            let Some(v) = self.ask(&path)? else { return Ok(true) };
            let go_on = each(v["data"].as_array().ok_or(ODD)?)?;
            let Some(next) = v["next"].as_str() else { return Ok(true) };
            if !go_on {
                return Ok(false);
            }
            // The next address leaves out how many are wanted.
            let more = if next.contains("limit=") { String::new() } else { format!("{}limit=100", if next.contains('?') { '&' } else { '?' }) };
            let next = format!("{next}{more}");
            if next == path {
                return Err(ODD.into());
            }
            path = next;
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 100 }));
        }
        Ok(false)
    }

    fn shelves(&self) -> Result<Vec<(ListId, String)>, String> {
        let mut o = vec![(ListId::Apple("apple:me/loved".into()), "Loved songs".to_string())];
        self.pages("/v1/me/library/playlists?limit=100", &mut |v| {
            o.extend(v.iter().filter_map(|p| {
                let (id, name) = (p["id"].as_str().filter(|i| library_id(i))?, tidy_name(p["attributes"]["name"].as_str()?));
                (!name.is_empty()).then(|| (ListId::Apple(format!("apple:me/{id}")), name))
            }));
            o.truncate(MAX_LISTS);
            Ok(o.len() < MAX_LISTS)
        })?;
        Ok(o)
    }

    fn list(&self, id: &str) -> Result<(model::List, Option<String>), String> {
        let mut tracks: Vec<Track> = Vec::new();
        let whole = if id == "loved" {
            // Apple has no list of them, so the whole library is asked about, a hundred songs at a time.
            self.pages("/v1/me/library/songs?limit=100", &mut |v| {
                let ids: Vec<&str> = v.iter().filter_map(|s| s["id"].as_str().filter(|i| library_id(i))).collect();
                if !ids.is_empty() {
                    let r = self.ask(&format!("/v1/me/ratings/library-songs?ids={}", ids.join(",")))?.unwrap_or_default();
                    let loved: Vec<&str> = r["data"].as_array().into_iter().flatten().filter(|r| r["attributes"]["value"] == 1).filter_map(|r| r["id"].as_str()).collect();
                    tracks.extend(v.iter().filter(|s| s["id"].as_str().is_some_and(|i| loved.contains(&i))).filter_map(theirs));
                }
                tracks.truncate(MAX_SONGS);
                Ok(tracks.len() < MAX_SONGS)
            })?
        } else if library_id(id) {
            self.pages(&format!("/v1/me/library/playlists/{id}/tracks?limit=100"), &mut |v| {
                tracks.extend(v.iter().filter_map(theirs));
                tracks.truncate(MAX_SONGS);
                Ok(tracks.len() < MAX_SONGS)
            })?
        } else {
            return Err(ODD.into());
        };
        Ok((model::List { from: String::new(), name: "Apple Music".into(), tracks }, (!whole).then(|| "This is only the first part: your library is longer than TermiPlay looks through.".into())))
    }
}

fn library_id(s: &str) -> bool {
    (1..=50).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') && !s.contains("..")
}

/// A song in the user's library, with its number in the shop if it has one.
fn theirs(v: &Value) -> Option<Track> {
    let a = &v["attributes"];
    let id = a["playParams"]["catalogId"].as_str().filter(|i| digits(i)).or_else(|| v["id"].as_str())?;
    let t = song(id, a["name"].as_str()?, a["artistName"].as_str().unwrap_or(""), a["durationInMillis"].as_f64().unwrap_or(0.0))?.track?;
    Some(Track { cover: a["artwork"]["url"].as_str().and_then(cover), ..t })
}

/// Could this be a user's token? It later goes into a header, so nothing else may be in it.
fn fits(t: &str) -> bool {
    (20..=4096).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=._-".contains(&b))
}

/// The page's answer, if it belongs to this sign-in.
fn said(body: &[u8], state: &str) -> Option<Said> {
    let v: Value = serde_json::from_slice(body).ok()?;
    // A page that is closing has no time to ask who listens, so it sends nothing that is worth anything.
    if v["leaving"].as_str() == Some(&proof(state, "leaving")) {
        return Some(Said::Failed(CLOSED));
    }
    if v["state"].as_str() != Some(state) {
        return None;
    }
    match (v["token"].as_str(), v["error"].as_str()) {
        (Some(t), None) if fits(t) => Some(Said::Token(t.into())),
        (None, Some("refused")) => Some(Said::Failed(REFUSED)),
        (None, Some("script")) => Some(Said::Failed(NO_SCRIPT)),
        _ => Some(Said::Failed(NO_START)),
    }
}

/// A keyed hash (HMAC with SHA-256): only who knows `key` can make it, and it doesn't tell the key.
fn proof(key: &str, text: &str) -> String {
    let mut k = [0u8; 64];
    if key.len() > 64 { k[..32].copy_from_slice(&Sha256::digest(key)) } else { k[..key.len()].copy_from_slice(key.as_bytes()) }
    let inner = Sha256::new().chain_update(k.map(|b| b ^ 0x36)).chain_update(text).finalize();
    base64(&Sha256::new().chain_update(k.map(|b| b ^ 0x5c)).chain_update(inner).finalize())
}

/// The page asks who listens before it hands anything over: by then it could be another program.
fn hello(body: &[u8], state: &str) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let n = v["n"].as_str().filter(|n| (20..=64).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))?;
    Some(proof(state, &format!("hello:{n}")))
}

/// All of a request, with limits on its size and time.
fn request(s: &mut TcpStream, stop: &AtomicBool) -> Option<Request> {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    let end = Instant::now() + Duration::from_secs(2);
    let (mut all, mut b, mut need) = (Vec::new(), [0u8; 4096], None);
    while Instant::now() < end && !stop.load(Relaxed) {
        if need.is_none() {
            if let Some(at) = all.windows(4).position(|w| w == b"\r\n\r\n") {
                let r = heads(std::str::from_utf8(&all[..at]).ok()?)?;
                let n = match r.head("content-length") {
                    Some(n) => n.parse::<usize>().ok().filter(|n| *n <= 8192)?,
                    None => 0,
                };
                need = Some((at + 4, n, r));
            } else if all.len() > 32 << 10 {
                return None;
            }
        }
        if let Some((at, n, _)) = need.as_ref().filter(|(at, n, _)| all.len() >= at + n) {
            let body = all[*at..at + n].to_vec();
            return need.map(|(.., r)| Request { body, ..r });
        }
        match s.read(&mut b) {
            Ok(0) => return None,
            Ok(n) => all.extend_from_slice(&b[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {}
            Err(_) => return None,
        }
    }
    None
}

fn heads(t: &str) -> Option<Request> {
    let mut lines = t.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let heads = lines.map(|l| l.split_once(':').map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))).collect::<Option<_>>()?;
    Some(Request { method, path, heads, body: Vec::new() })
}

const NO_PAGE: &str = "default-src 'none'; frame-ancestors 'none'";

/// Only Apple's script and the page's own one run, and they reach only Apple's library and this page.
fn policy(nonce: &str) -> String {
    format!("default-src 'none'; script-src 'nonce-{nonce}' {SCRIPT}; style-src 'nonce-{nonce}'; connect-src 'self' {API}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
}

fn answer(s: &mut TcpStream, head: &str, policy: &str, say: &str) {
    let kind = if say.starts_with("<!DOCTYPE") { "text/html" } else { "text/plain" };
    // Only the origin may be told to Apple: its window wants to know who asks.
    let _ = write!(s, "HTTP/1.1 {head}\r\ncontent-type: {kind}; charset=utf-8\r\ncontent-length: {}\r\ncontent-security-policy: {policy}\r\nx-content-type-options: nosniff\r\nx-frame-options: DENY\r\ncross-origin-resource-policy: same-origin\r\nreferrer-policy: origin\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{say}", say.len());
    let _ = s.flush();
}

/// The page, which gives up after `left` milliseconds. `state` and `ours` are only letters, digits, "-", "_" and ".", so they can't end their quotes.
fn html(nonce: &str, state: &str, ours: &str, left: u64) -> String {
    const PAGE: &str = r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>TermiPlay: Apple Music</title><meta name="viewport" content="width=device-width">
<style nonce="{NONCE}">body{background:#10131c;color:#e8e9ee;font:17px/1.5 system-ui,sans-serif;max-width:34em;margin:12vh auto;padding:0 1.5em}button{font:inherit;font-weight:600;color:#10131c;background:#ffc145;border:0;border-radius:6px;padding:.6em 1.2em;cursor:pointer}button:disabled{opacity:.5;cursor:default}small{color:#a5a9b8}</style></head>
<body><h1>Sign in to Apple Music</h1>
<p>Apple's own window asks for your login; TermiPlay never sees your password. It gets the right to read your playlists and loved songs, and changes nothing there.</p>
<p><button id="go" disabled>Open Apple's window</button></p><p id="say" role="status">Loading Apple's sign-in...</p>
<p><small>This sign-in is new and untested. Apple's window is known to stay empty in some browsers on Windows; another browser may help. Apple's sound doesn't play in TermiPlay.</small></p>
<noscript>This page needs JavaScript.</noscript>
<script nonce="{NONCE}">(() => {
"use strict";
const state = "{STATE}", ours = "{OURS}", go = document.getElementById("go"), out = document.getElementById("say");
const until = Date.now() + {LEFT};
let over = false, bye = "";
// Apple's window is told this page's address, so what opened it goes away first.
history.replaceState(null, "", "/apple");
const say = t => { out.textContent = t; };
const post = (to, o) => fetch("/apple/" + to, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(o), keepalive: true, redirect: "error" });
const text64 = b => btoa(String.fromCharCode(...b)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const bytes = t => new TextEncoder().encode(t);
const proof = async t => {
  const k = await crypto.subtle.importKey("raw", bytes(state), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return text64(new Uint8Array(await crypto.subtle.sign("HMAC", k, bytes(t))));
};
// Is it still TermiPlay that listens there? Only it can answer this, and until then nothing is handed over.
const genuine = async () => {
  const n = text64(crypto.getRandomValues(new Uint8Array(32)));
  const r = await post("hello", { n });
  return r.ok && await r.text() === await proof("hello:" + n);
};
// Apple's script keeps the login in the browser too; TermiPlay's copy is enough.
const clean = () => {
  try { localStorage.clear(); sessionStorage.clear(); } catch {}
  for (const c of document.cookie.split(";")) {
    const n = c.split("=")[0].trim();
    if (/media-user-token|^(music\.|itre$|itua$|pldfltcid$|pltvcid$)/.test(n)) for (const d of ["", "; domain=127.0.0.1"]) document.cookie = n + "=; max-age=0; path=/" + d;
  }
};
const close = () => { over = true; go.disabled = true; clean(); };
const late = () => { close(); say("This took too long, so nothing was signed in. Start again in TermiPlay; this page can be closed."); };
const end = async (o, t) => {
  // What comes too late is forgotten.
  if (over) return clean();
  if (Date.now() >= until) return late();
  close();
  try {
    if (!await genuine()) return say("TermiPlay doesn't listen any more. Nothing was handed over. Start again there.");
    if (Date.now() >= until) return late();
    const r = await post("answer", { state, ...o });
    say(r.ok ? t : "TermiPlay didn't accept this. Start again there.");
  } catch { say("TermiPlay doesn't answer any more. Start again there."); }
};
setTimeout(() => { if (!over) late(); }, {LEFT});
proof("leaving").then(p => { bye = p; }, () => {});
addEventListener("pagehide", () => { clean(); if (!over && bye) post("answer", { leaving: bye }).catch(() => {}); });
clean();
const s = document.createElement("script");
s.src = "{SCRIPT}";
s.onerror = () => end({ error: "script" }, "Apple's sign-in couldn't be loaded. Go back to TermiPlay; this page can be closed.");
s.onload = async () => {
  try {
    await MusicKit.configure({ developerToken: ours, app: { name: "TermiPlay", build: "1" } });
    if (over) return clean();
    go.disabled = false; say("");
  } catch { end({ error: "start" }, "Apple's sign-in didn't start in this browser. Go back to TermiPlay; this page can be closed."); }
};
go.onclick = async () => {
  go.disabled = true; say("Finish in Apple's window.");
  let token;
  try { token = await MusicKit.getInstance().authorize(); } catch {}
  if (token) end({ token }, "You're signed in. Go back to TermiPlay; this page can be closed.");
  else end({ error: "refused" }, "Nothing was signed in. Start again in TermiPlay; this page can be closed.");
};
document.head.append(s);
})();</script></body></html>
"#;
    PAGE.replace("{NONCE}", nonce).replace("{SCRIPT}", SCRIPT).replace("{LEFT}", &left.to_string()).replace("{STATE}", state).replace("{OURS}", ours)
}

#[cfg(test)]
#[path = "apple_tests.rs"]
mod tests;
