//! Brings playlists over from Spotify without Premium: from copied song links, from Exportify's zip, and from the files that Spotify itself hands out under "Download your data".
//! Everything here comes from outside, so every size and number has a limit, and a name in a zip only ever becomes the name of a playlist.
use crate::model::{Service, Track};
use crate::playlist::{self, Playlists, Wanted, first_chars, tidy_name};
use crate::spotify;
use flate2::{Crc, read::DeflateDecoder};
use serde::Deserialize;
use serde::de::{DeserializeSeed, Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// Files in a zip. Spotify's largest package has fewer than 200.
const MAX_ENTRIES: usize = 10_000;
/// The zip's own table of its files.
const MAX_TABLE: u64 = 4 << 20;
/// One unpacked JSON file. It is read piece by piece, so this much is never in memory.
const MAX_JSON: u64 = 64 << 20;
/// Everything that is unpacked from one zip.
const MAX_UNPACKED: u64 = 200 << 20;
/// Real files have a quote every few letters; a text that goes on for longer than this is an attempt to fill the memory.
const MAX_GAP: usize = 64 << 10;
const MAX_LISTS: usize = 500;
/// Songs in all the playlists of one file together.
const MAX_ALL: usize = 30_000;

const LIKED: &str = "Liked songs (Spotify)";
const PASTED: &str = "Spotify songs";

const DAMAGED: &str = "This zip file is damaged. Get it once more.";
const TOO_BIG: &str = "This file is too big to hold playlists.";
const NOTHING: &str = "There are no Spotify playlists in this file.";

/// A playlist as it was read, before its songs were looked up.
#[derive(Debug, Default, PartialEq)]
pub struct List {
    pub name: String,
    pub songs: Vec<Wanted>,
}

#[derive(Debug, Default)]
pub struct Found {
    pub lists: Vec<List>,
    /// Songs and playlists beyond the limits, files of the user's own PC, and lines that weren't a song.
    pub skipped: usize,
    /// Files in the zip that were damaged.
    pub broken: usize,
}

/// Playlists that are ready to be kept.
#[derive(Debug, Default, PartialEq)]
pub struct Brought {
    pub lists: Vec<(String, Vec<Track>)>,
    /// From copied links, so the name says nothing about which playlist it is.
    pub pasted: bool,
    pub missing: usize,
    pub skipped: usize,
    /// Why it isn't all of it, or empty.
    pub note: String,
}

// ---- copied links ----

/// The songs in a text that is nothing but Spotify links, as the Spotify app copies them. None when it is any other text or a single song, which is a search.
pub fn links(text: &str) -> Option<Vec<String>> {
    let (mut all, mut seen) = (Vec::new(), HashSet::new());
    for w in text.split_whitespace() {
        // Podcasts and files of the user's own PC are copied along; they aren't songs of Spotify.
        if !["https://open.spotify.com/", "http://open.spotify.com/", "spotify:"].iter().any(|s| w.starts_with(s)) {
            return None;
        }
        if let Some(u) = song(w).filter(|u| all.len() < playlist::MAX_SONGS && !seen.contains(u)) {
            seen.insert(u.clone());
            all.push(u);
        }
    }
    (all.len() > 1).then_some(all)
}

fn song(link: &str) -> Option<String> {
    spotify::address(link).filter(|u| u.starts_with("spotify:track:"))
}

/// The list of these links. Songs that are in a playlist here already needn't be asked for again.
pub fn pasted<'a>(links: Vec<String>, known: impl Iterator<Item = &'a Track>) -> Vec<Track> {
    let known: HashMap<&str, &Track> = known.filter(|t| t.service == Service::Spotify && !t.title.is_empty()).map(|t| (&*t.id, t)).collect();
    links.iter().map(|u| known.get(u.as_str()).map_or_else(|| Track { service: Service::Spotify, id: u.as_str().into(), title: "".into(), artist: "".into(), secs: 0, cover: None }, |t| (*t).clone())).collect()
}

pub fn from_links(songs: Vec<Track>) -> Found {
    let songs = songs.into_iter().map(|t| Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: Some(t) }).collect();
    Found { lists: vec![List { name: PASTED.into(), songs }], ..Default::default() }
}

// ---- files ----

/// Reads a zip or one of Spotify's own files. None when it is an ordinary playlist file, which `playlist::import` reads.
pub fn read(path: &Path) -> Result<Option<Found>, String> {
    let is = |k: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(k));
    if !is("zip") && !is("json") {
        return Ok(None);
    }
    let mut f = std::fs::File::open(path).map_err(|_| "This file can't be opened. Check its path.")?;
    if is("zip") {
        return read_zip(&mut f).map(Some);
    }
    let (o, total) = (Out::default(), Cell::new(MAX_JSON));
    let mut g = Guard::new(f, MAX_JSON, &total, true);
    let r = read_json(&mut g, &o);
    if g.over {
        return Err(TOO_BIG.into());
    }
    // Anything else that is JSON may still be a playlist of our own, and the other reader has the words for what is wrong with it.
    Ok((r.is_ok() && !o.ours.get() && o.found.get()).then(|| o.done(0)).filter(|r| !r.lists.is_empty()))
}

/// Everything from one file, and what may still come.
struct Out {
    lists: RefCell<Vec<List>>,
    left: Cell<usize>,
    skipped: Cell<usize>,
    /// The file is a playlist that TermiPlay wrote.
    ours: Cell<bool>,
    found: Cell<bool>,
}

impl Default for Out {
    fn default() -> Out {
        Out { lists: RefCell::default(), left: Cell::new(MAX_ALL), skipped: Cell::new(0), ours: Cell::new(false), found: Cell::new(false) }
    }
}

impl Out {
    fn skip(&self, n: usize) {
        self.skipped.set(self.skipped.get().saturating_add(n));
    }

    fn song(&self, to: &mut Vec<Wanted>, w: Option<Wanted>) {
        match w {
            Some(w) if to.len() < playlist::MAX_SONGS && self.left.get() > 0 => {
                self.left.set(self.left.get() - 1);
                to.push(w);
            }
            _ => self.skip(1),
        }
    }

    fn list(&self, name: &str, songs: Vec<Wanted>) {
        let mut all = self.lists.borrow_mut();
        if songs.is_empty() {
            return;
        }
        if all.len() < MAX_LISTS { all.push(List { name: Some(tidy_name(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Spotify playlist".into()), songs }) } else { self.skip(songs.len()) }
    }

    fn done(self, broken: usize) -> Found {
        Found { lists: self.lists.into_inner(), skipped: self.skipped.get(), broken }
    }
}

/// Lets through only so much, and only text that looks like a real file.
struct Guard<'a, R> {
    from: R,
    left: u64,
    total: &'a Cell<u64>,
    crc: Crc,
    /// Letters since the last quote; None for tables, which may have none.
    gap: Option<usize>,
    last: u8,
    over: bool,
}

impl<'a, R: Read> Guard<'a, R> {
    fn new(from: R, left: u64, total: &'a Cell<u64>, text: bool) -> Guard<'a, R> {
        Guard { from, left, total, crc: Crc::new(), gap: text.then_some(0), last: 0, over: false }
    }
}

impl<R: Read> Read for Guard<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(b)?;
        if let Some(gap) = &mut self.gap {
            for &c in &b[..n] {
                *gap = if c == b'"' && self.last != b'\\' { 0 } else { *gap + 1 };
                self.over |= *gap > MAX_GAP;
                self.last = c;
            }
        }
        self.over |= n as u64 > self.left.min(self.total.get());
        if self.over {
            return Err(io::Error::other("too big"));
        }
        self.left -= n as u64;
        self.total.set(self.total.get() - n as u64);
        self.crc.update(&b[..n]);
        Ok(n)
    }
}

// ---- Spotify's own files ----

/// `Playlist1.json`: {"playlists": [{"name", "items": [{"track": {"trackName", "artistName", "trackUri"}, "localTrack"}]}]}
/// `YourLibrary.json`: {"tracks": [{"artist", "track", "uri"}]}. Files from before about 2020 have no addresses.
fn read_json(r: impl Read, o: &Out) -> Result<(), serde_json::Error> {
    let mut d = serde_json::Deserializer::from_reader(BufReader::new(r));
    Step(o, Place::Top).deserialize(&mut d)?;
    d.end()
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    track: Option<Named>,
    #[serde(default, rename = "localTrack")]
    local: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct Named {
    #[serde(default, rename = "trackName", alias = "track")]
    title: Option<String>,
    #[serde(default, rename = "artistName", alias = "artist")]
    artist: Option<String>,
    #[serde(default, rename = "trackUri", alias = "uri")]
    uri: Option<String>,
}

impl Named {
    fn wanted(self) -> Option<Wanted> {
        let id = self.uri.as_deref().and_then(song).map(|u| (Service::Spotify, u));
        Wanted::new(&self.title.unwrap_or_default(), &self.artist.unwrap_or_default(), 0, id)
    }
}

enum Place {
    Top,
    Lists,
    List,
    Items,
    Liked,
}

/// One level of the file. Songs are taken one at a time, so that a long file never is in memory as a whole.
struct Step<'a>(&'a Out, Place);

impl<'de> DeserializeSeed<'de> for Step<'_> {
    type Value = Vec<Wanted>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Vec<Wanted>, D::Error> {
        if matches!(self.1, Place::Top | Place::List) { d.deserialize_map(self) } else { d.deserialize_seq(self) }
    }
}

impl<'de> Visitor<'de> for Step<'_> {
    type Value = Vec<Wanted>;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("playlists from Spotify")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Vec<Wanted>, A::Error> {
        let (o, mut name, mut songs) = (self.0, String::new(), Vec::new());
        while let Some(key) = a.next_key::<String>()? {
            match (&self.1, key.as_str()) {
                (Place::Top, "termiplay") => {
                    o.ours.set(true);
                    return Err(A::Error::custom("ours"));
                }
                (Place::Top, "playlists") => {
                    o.found.set(true);
                    a.next_value_seed(Step(o, Place::Lists))?;
                }
                (Place::Top, "tracks") => {
                    o.found.set(true);
                    let liked = a.next_value_seed(Step(o, Place::Liked))?;
                    o.list(LIKED, liked);
                }
                (Place::List, "name") => name = a.next_value::<Option<String>>()?.unwrap_or_default(),
                (Place::List, "items") if songs.is_empty() => songs = a.next_value_seed(Step(o, Place::Items))?,
                _ => drop(a.next_value::<IgnoredAny>()?),
            }
        }
        if let Place::List = self.1 {
            o.list(&name, std::mem::take(&mut songs));
        }
        Ok(songs)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Vec<Wanted>, A::Error> {
        let (o, mut songs) = (self.0, Vec::new());
        match self.1 {
            Place::Lists => while a.next_element_seed(Step(o, Place::List))?.is_some() {},
            Place::Liked => while let Some(n) = a.next_element::<Named>()? {
                o.song(&mut songs, n.wanted());
            },
            _ => while let Some(i) = a.next_element::<Item>()? {
                match i {
                    Item { track: Some(n), .. } => o.song(&mut songs, n.wanted()),
                    Item { local: Some(_), .. } => o.skip(1),
                    // A podcast or an audiobook.
                    _ => {}
                }
            },
        }
        Ok(songs)
    }
}

// ---- zip ----

struct Entry {
    name: String,
    locked: bool,
    method: u16,
    crc: u32,
    packed: u64,
    at: u64,
}

fn two(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn four(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The files in a zip, from the table at its end.
fn entries(f: &mut (impl Read + Seek)) -> Result<Vec<Entry>, String> {
    let bad = |_| DAMAGED.to_string();
    let len = f.seek(SeekFrom::End(0)).map_err(bad)?;
    // The end mark is 22 bytes and may be followed by a remark of up to 65535.
    let from = len.saturating_sub(22 + 65535);
    let mut b = Vec::new();
    f.seek(SeekFrom::Start(from)).map_err(bad)?;
    f.take(22 + 65535).read_to_end(&mut b).map_err(bad)?;
    let end = (0..b.len().saturating_sub(21)).rev().find(|&i| b[i..].starts_with(b"PK\x05\x06") && i + 22 + two(&b, i + 20) as usize <= b.len()).ok_or("This isn't a zip file, or it is damaged.")?;
    let (n, size, at) = (two(&b, end + 10) as usize, four(&b, end + 12) as u64, four(&b, end + 16) as u64);
    if n == 0xffff || at == 0xffff_ffff {
        return Err("This kind of zip file can't be read. Unpack it, then drop its files here.".into());
    }
    if n > MAX_ENTRIES || size > MAX_TABLE {
        return Err(TOO_BIG.into());
    }
    b.clear();
    f.seek(SeekFrom::Start(at)).map_err(bad)?;
    f.take(size).read_to_end(&mut b).map_err(bad)?;
    let (mut rest, mut all) = (&b[..], Vec::new());
    for _ in 0..n {
        if rest.len() < 46 || !rest.starts_with(b"PK\x01\x02") {
            return Err(DAMAGED.into());
        }
        let name = two(rest, 28) as usize;
        let next = 46 + name + two(rest, 30) as usize + two(rest, 32) as usize;
        if next > rest.len() {
            return Err(DAMAGED.into());
        }
        all.push(Entry {
            name: String::from_utf8_lossy(&rest[46..46 + name]).into_owned(),
            locked: two(rest, 8) & 1 == 1,
            method: two(rest, 10),
            crc: four(rest, 16),
            packed: four(rest, 20) as u64,
            at: four(rest, 42) as u64,
        });
        rest = &rest[next..];
    }
    Ok(all)
}

/// The bytes of one file, still to be unpacked.
fn open<'a, F: Read + Seek>(f: &'a mut F, e: &Entry) -> Option<Box<dyn Read + 'a>> {
    let mut h = [0; 30];
    f.seek(SeekFrom::Start(e.at)).ok()?;
    f.read_exact(&mut h).ok()?;
    if !h.starts_with(b"PK\x03\x04") {
        return None;
    }
    f.seek(SeekFrom::Current(two(&h, 26) as i64 + two(&h, 28) as i64)).ok()?;
    let r = f.take(e.packed);
    match e.method {
        0 => Some(Box::new(r)),
        8 => Some(Box::new(DeflateDecoder::new(r))),
        _ => None,
    }
}

fn read_zip(f: &mut (impl Read + Seek)) -> Result<Found, String> {
    let (o, total) = (Out::default(), Cell::new(MAX_UNPACKED));
    let (mut broken, mut history, mut locked) = (0, false, false);
    for e in entries(f)? {
        // Only the last part of the name is looked at, and nothing is ever written by it.
        let file = e.name.rsplit(['/', '\\']).next().unwrap_or("");
        let Some((stem, kind)) = file.rsplit_once('.').filter(|(s, _)| !s.is_empty() && !s.starts_with('.') && !e.name.starts_with("__MACOSX")) else { continue };
        let (low, csv) = (stem.to_lowercase(), kind.eq_ignore_ascii_case("csv"));
        history |= low.starts_with("streaminghistory") || low.starts_with("streaming_history") || low.starts_with("endsong");
        if !csv && !(kind.eq_ignore_ascii_case("json") && (low.starts_with("playlist") || low.starts_with("yourlibrary"))) {
            continue;
        }
        if e.locked {
            locked = true;
            continue;
        }
        let Some(r) = open(f, &e) else {
            broken += 1;
            continue;
        };
        let mut g = Guard::new(r, if csv { playlist::MAX_FILE } else { MAX_JSON }, &total, !csv);
        let (before, left, skipped) = (o.lists.borrow().len(), o.left.get(), o.skipped.get());
        let good = if csv {
            let mut b = Vec::new();
            let good = g.read_to_end(&mut b).is_ok() && g.crc.sum() == e.crc;
            if good {
                add_csv(&b, stem, &o);
            }
            good
        } else {
            read_json(&mut g, &o).is_ok() && g.crc.sum() == e.crc
        };
        if g.over {
            return Err(TOO_BIG.into());
        }
        if !good {
            // Half a file isn't worth keeping: what is missing would never be noticed.
            o.lists.borrow_mut().truncate(before);
            (o.left.set(left), o.skipped.set(skipped));
            broken += 1;
        }
    }
    let r = o.done(broken);
    if !r.lists.is_empty() {
        return Ok(r);
    }
    Err(if locked {
        "This zip file has a password. Unpack it, then drop its files here."
    } else if broken > 0 {
        DAMAGED
    } else if history {
        "This is the list of what you played. Ask Spotify for your \"Account data\" instead: it has the playlists."
    } else {
        NOTHING
    }.into())
}

fn add_csv(b: &[u8], stem: &str, o: &Out) {
    // The table of saved albums has no songs; it isn't a playlist, and no mistake either.
    let Ok(i) = playlist::import(&heading(b), &format!("{stem}.csv")) else { return };
    let name = stem.replace('_', " ");
    let name = if ["liked", "liked songs"].contains(&name.to_lowercase().as_str()) { LIKED } else { &name };
    let mut songs = Vec::new();
    i.songs.into_iter().for_each(|w| o.song(&mut songs, Some(w)));
    o.skip(i.skipped);
    o.list(name, songs);
}

/// Exportify names its columns in the language of the browser. Their order is always the same, so the English names are put there.
pub fn heading(b: &[u8]) -> Cow<'_, [u8]> {
    const ENGLISH: &[u8] = b"\"Track URI\",\"Track Name\",\"Artist URI(s)\",\"Artist Name(s)\",\"Album URI\",\"Album Name\",\"Album Artist URI(s)\",\"Album Artist Name(s)\",\"Album Release Date\",\"Album Image URL\",\"Disc Number\",\"Track Number\",\"Track Duration (ms)\"\n";
    let Some(end) = b.iter().position(|c| *c == b'\n') else { return b.into() };
    let (head, rows) = (&b[..end], &b[end + 1..]);
    let has = |w: &[u8]| head.windows(w.len()).any(|x| x == w);
    let cells = head.windows(3).filter(|w| w == b"\",\"").count() + 1;
    if cells < 13 || has(b"\"Artist Name(s)\"") || !(rows.starts_with(b"\"spotify:track:") || rows.starts_with(b"\"spotify:local:")) {
        return b.into();
    }
    [ENGLISH, rows].concat().into()
}

// ---- looking up what the files don't say ----

/// How songs are looked up. Tests put their own answers here.
pub struct Ask<'a> {
    pub stop: &'a AtomicBool,
    pub tell: &'a dyn Fn(String),
    /// The song of an address, with its title.
    pub title: &'a (dyn Fn(&Track) -> Result<Track, String> + Sync),
    pub search: &'a (dyn Fn(&str) -> Result<Vec<Track>, String> + Sync),
    /// The pause between two questions.
    pub rest: Duration,
}

/// Questions at the same time.
const AT_ONCE: usize = 3;
/// Failures in a row after which the connection counts as gone.
const IN_A_ROW: usize = 4;

/// A song that only has its address, from Spotify's public link preview: no account, and no artist either.
pub fn title(t: &Track) -> Result<Track, String> {
    spotify::title(&t.id).map(|n| Track { title: first_chars(&n, 500).into(), ..t.clone() })
}

/// The service doesn't want to be asked any more.
fn refused(e: &str) -> bool {
    ["403", "429", "503"].iter().any(|n| e.contains(&format!("answered {n}")))
}

/// It has no such song; asking again wouldn't help.
fn unknown(e: &str) -> bool {
    e.contains("answered 404") || e.contains("answered 400") || e.contains("doesn't have this song")
}

/// Turns what was read into songs. Most files say all that is needed; only the rest is asked for, a few at a time. What is known when it is stopped or refused is kept.
pub fn find(r: Found, pasted: bool, ask: &Ask) -> Result<Brought, String> {
    let key = |w: &Wanted| match &w.track {
        Some(t) if !t.title.is_empty() => None,
        Some(t) => Some(t.id.to_string()),
        None => Some(format!("{}\n{}", w.title, w.artist)),
    };
    // The same song in several playlists is asked for once.
    let (mut open, mut seen) = (Vec::new(), HashSet::new());
    for w in r.lists.iter().flat_map(|l| &l.songs) {
        if let Some(k) = key(w).filter(|k| !seen.contains(k)) {
            seen.insert(k.clone());
            open.push((k, w));
        }
    }
    let one = |w: &Wanted| match &w.track {
        Some(t) => match t.service {
            Service::Spotify => (ask.title)(t).map(Some),
            _ => Ok(None),
        },
        None => (ask.search)(&playlist::words(w)).map(|v| playlist::best(w, &v).map(|i| v[i].clone())),
    };
    let (mut known, mut note, mut row) = (HashMap::new(), String::new(), 0);
    let n = open.len();
    'all: for (i, some) in open.chunks(AT_ONCE).enumerate() {
        (ask.tell)(format!("Looking up songs: {} of {n}", (i + 1).saturating_mul(AT_ONCE).min(n)));
        let mut left: Vec<&(String, &Wanted)> = some.iter().collect();
        for again in [false, true] {
            if wait(ask, if again { ask.rest * 40 } else if i > 0 { ask.rest } else { Duration::ZERO }) {
                note = "Stopped. The rest comes when you bring them in again.".into();
                break 'all;
            }
            let answers: Vec<_> = std::thread::scope(|s| {
                let all: Vec<_> = left.iter().map(|(_, w)| s.spawn(|| one(w))).collect();
                all.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(String::new()))).collect()
            });
            let mut failed = Vec::new();
            for (x, a) in left.into_iter().zip(answers) {
                match a {
                    Ok(t) => {
                        row = 0;
                        known.insert(x.0.as_str(), t);
                    }
                    Err(e) if unknown(&e) => {
                        row = 0;
                        known.insert(x.0.as_str(), None);
                    }
                    Err(e) if again => {
                        row += 1;
                        known.insert(x.0.as_str(), None);
                        if refused(&e) || row >= IN_A_ROW {
                            let who = if x.1.track.is_some() { "Spotify" } else { "YouTube" };
                            note = if refused(&e) { format!("{who} answers no more for now. Bring them in again later for the rest.") } else { format!("{who} can't be reached. Bring them in again later for the rest.") };
                            break 'all;
                        }
                    }
                    Err(_) => failed.push(x),
                }
            }
            left = failed;
            if left.is_empty() {
                break;
            }
        }
    }
    let mut b = Brought { pasted, skipped: r.skipped, note, ..Default::default() };
    for l in &r.lists {
        let songs: Vec<Track> = l.songs.iter().filter_map(|w| match key(w) {
            None => w.track.clone(),
            Some(k) => known.get(k.as_str()).cloned().flatten(),
        }).collect();
        // Songs that weren't asked for any more aren't missing; the note is about them.
        b.missing += l.songs.iter().filter(|w| key(w).is_some_and(|k| matches!(known.get(k.as_str()), Some(None)))).count();
        if !songs.is_empty() {
            b.lists.push((l.name.clone(), songs));
        }
    }
    if r.broken > 0 && b.note.is_empty() {
        b.note = format!("{} in the zip could not be read.", if r.broken == 1 { "One file".into() } else { format!("{} files", r.broken) });
    }
    match b.lists.is_empty() {
        false => Ok(b),
        true if b.note.is_empty() => Err("None of these songs could be found.".into()),
        true if ask.stop.load(Relaxed) => Err("Stopped.".into()),
        true => Err(b.note),
    }
}

/// True when it was stopped.
fn wait(ask: &Ask, mut t: Duration) -> bool {
    while !ask.stop.load(Relaxed) && !t.is_zero() {
        let d = t.min(Duration::from_millis(50));
        std::thread::sleep(d);
        t -= d;
    }
    ask.stop.load(Relaxed)
}

// ---- keeping them ----

/// What changed in the playlists, for the message and for undo.
#[derive(Debug, Default, PartialEq)]
pub struct Kept {
    pub made: Vec<u64>,
    pub added: Vec<(u64, Vec<Track>)>,
    pub songs: usize,
}

/// The name without the number that `Playlists::create` may have put behind it.
fn base(name: &str) -> String {
    let n = name.trim_end_matches(|c: char| c.is_ascii_digit());
    (if n.len() < name.len() && n.ends_with(' ') { n.trim_end() } else { name }).to_lowercase()
}

fn id_of(t: &Track) -> (Service, &str) {
    (t.service, &t.id)
}

/// Puts the songs into the playlists they came into last time, or into new ones. Songs that are there already stay as they are.
pub fn keep(own: &mut Playlists, lists: Vec<(String, Vec<Track>)>, pasted: bool) -> Kept {
    let (mut k, mut taken) = (Kept::default(), HashSet::new());
    for (name, tracks) in lists {
        let ids: HashSet<_> = tracks.iter().map(id_of).collect();
        let low = tidy_name(&name).to_lowercase();
        // A playlist with this name but with other songs is the user's own, so it needs a song in common.
        let same = own.all.iter().filter(|p| !taken.contains(&p.id)).filter_map(|p| {
            let (exact, named) = (p.name.to_lowercase() == low, base(&p.name) == low);
            if !(exact || named || pasted) {
                return None;
            }
            let n = p.tracks.iter().filter(|t| ids.contains(&id_of(t))).count();
            // Links have no name, and the user may have given one since: most of the playlist must be among them.
            let fits = !pasted || (n * 2 >= p.tracks.len() && (exact || named || n >= 3));
            (n > 0 && fits).then_some((n, exact, std::cmp::Reverse(p.id)))
        }).max().map(|(_, _, id)| id.0);
        let id = same.unwrap_or_else(|| own.create(&name));
        taken.insert(id);
        let Some(p) = own.all.iter_mut().find(|p| p.id == id) else { continue };
        let mut there: HashSet<(Service, String)> = p.tracks.iter().map(|t| (t.service, t.id.to_string())).collect();
        let new: Vec<Track> = tracks.into_iter().filter(|t| there.insert((t.service, t.id.to_string()))).collect();
        p.tracks.extend(new.iter().cloned());
        k.songs += new.len();
        if same.is_none() {
            k.made.push(id);
        } else if !new.is_empty() {
            k.added.push((id, new));
        }
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    fn id(n: usize) -> String {
        format!("spotify:track:{n:022}")
    }

    fn link(n: usize) -> String {
        format!("https://open.spotify.com/track/{n:022}")
    }

    fn track(n: usize) -> Track {
        Track { service: Service::Spotify, id: id(n).into(), title: format!("Title {n}").into(), artist: "Band".into(), secs: 0, cover: None }
    }

    /// A zip as JSZip and Java write them. `method` 8 is packed, 0 isn't.
    fn zip(files: &[(&str, &[u8])], method: u16) -> Vec<u8> {
        let (mut o, mut table) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let mut crc = Crc::new();
            crc.update(data);
            let packed = if method == 8 {
                let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let at = o.len() as u32;
            let mut about = Vec::new();
            for v in [20u16, 0x800, method, 0, 0] {
                about.extend(v.to_le_bytes());
            }
            for v in [crc.sum(), packed.len() as u32, data.len() as u32] {
                about.extend(v.to_le_bytes());
            }
            about.extend((name.len() as u16).to_le_bytes());
            about.extend(0u16.to_le_bytes());
            o.extend(b"PK\x03\x04");
            o.extend(&about);
            o.extend(name.as_bytes());
            o.extend(packed);
            table.extend(b"PK\x01\x02\x14\x00");
            table.extend(&about);
            table.extend([0; 10]);
            table.extend(at.to_le_bytes());
            table.extend(name.as_bytes());
        }
        let (at, n) = (o.len() as u32, files.len() as u16);
        o.extend(&table);
        o.extend(b"PK\x05\x06\0\0\0\0");
        o.extend(n.to_le_bytes());
        o.extend(n.to_le_bytes());
        o.extend((table.len() as u32).to_le_bytes());
        o.extend(at.to_le_bytes());
        o.extend([0, 0]);
        o
    }

    fn unzip(b: Vec<u8>) -> Result<Found, String> {
        read_zip(&mut Cursor::new(b))
    }

    /// As in a package of 2025.
    fn playlists() -> String {
        format!(r#"{{ "playlists" : [ {{ "name" : "RR", "lastModifiedDate" : "2025-07-31", "collaborators" : [ ], "items" : [
            {{ "track" : {{ "trackName" : "Neon Pill", "artistName" : "Cage The Elephant", "albumName" : "Neon Pill", "trackUri" : "{}" }}, "episode" : null, "audiobook" : null, "localTrack" : null, "addedDate" : "2024-08-17" }},
            {{ "track" : null, "episode" : {{ "episodeName" : "Talk" }}, "audiobook" : null, "localTrack" : null }},
            {{ "track" : null, "episode" : null, "localTrack" : {{ "uri" : "spotify:local:x" }} }} ],
            "description" : null, "numberOfFollowers" : 0 }}, {{ "name" : "Empty", "items" : [ ] }} ] }}"#, id(1))
    }

    fn library() -> String {
        format!(r#"{{ "tracks" : [ {{ "artist" : "The Cranberries", "album" : "No Need To Argue", "track" : "Zombie", "uri" : "{}" }} ], "albums" : [ {{ "artist" : "a", "album" : "b" }} ], "shows" : [ ], "bannedTracks" : [ {{ "track" : "Bad" }} ] }}"#, id(2))
    }

    fn json(s: &str) -> Result<Found, serde_json::Error> {
        let o = Out::default();
        read_json(s.as_bytes(), &o).map(|_| o.done(0))
    }

    const EXPORTIFY: &str = "\"Track URI\",\"Track Name\",\"Artist URI(s)\",\"Artist Name(s)\",\"Album URI\",\"Album Name\",\"Album Artist URI(s)\",\"Album Artist Name(s)\",\"Album Release Date\",\"Album Image URL\",\"Disc Number\",\"Track Number\",\"Track Duration (ms)\",\"Track Preview URL\"\n";

    fn row(n: usize) -> String {
        format!("\"{}\",\"Title {n}\",\"spotify:artist:1\",\"Tyler\\, The Creator\",\"spotify:album:1\",\"Album\",\"spotify:artist:1\",\"Tyler\",\"2020\",\"\",\"1\",\"1\",\"217000\",\"\"\n", id(n))
    }

    #[test]
    fn links_from_the_spotify_app() {
        assert_eq!(links(&format!("{}\r\n{}?si=ab\n{}\n", link(1), link(2), link(1))), Some(vec![id(1), id(2)]));
        assert_eq!(links(&format!("{} {} https://open.spotify.com/local/a/b/c/200 https://open.spotify.com/episode/{:022}", id(3), link(4), 5)), Some(vec![id(3), id(4)]));
        for other in ["", "two words", &link(1), &format!("{} {}", link(1), link(1)), &format!("listen {} {}", link(1), link(2)), &format!("{} {} https://evil.example/x", link(1), link(2))] {
            assert_eq!(links(other), None, "{other}");
        }
        let many: String = (0..6000).map(|n| link(n) + "\n").collect();
        assert_eq!(links(&many).unwrap().len(), playlist::MAX_SONGS);
    }

    #[test]
    fn known_songs_are_not_asked_for() {
        let v = pasted(vec![id(1), id(2)], [track(2)].iter());
        assert_eq!((&*v[0].title, &*v[1].title, &*v[1].artist), ("", "Title 2", "Band"));
    }

    #[test]
    fn spotifys_own_files() {
        let r = json(&playlists()).unwrap();
        assert_eq!((r.lists.len(), r.lists[0].name.as_str(), r.lists[0].songs.len(), r.skipped), (1, "RR", 1, 1));
        let w = &r.lists[0].songs[0];
        assert_eq!((w.title.as_str(), w.artist.as_str(), &*w.track.as_ref().unwrap().id), ("Neon Pill", "Cage The Elephant", id(1).as_str()));
        let r = json(&library()).unwrap();
        assert_eq!((r.lists.len(), r.lists[0].name.as_str(), r.lists[0].songs.len()), (1, LIKED, 1), "no albums, and nothing that was banned");
        // Before 2020 there were no addresses.
        let r = json(r#"{"tracks":[{"artist":"Maroon 5","album":"x","track":"Payphone"},{"artist":"only"}]}"#).unwrap();
        assert!(r.lists[0].songs.len() == 1 && r.lists[0].songs[0].track.is_none() && r.skipped == 1);
        // The name may come last, and may steer nothing.
        let r = json(r#"{"playlists":[{"items":[{"track":{"trackName":"\u001b[2Ja"}}],"name":"\u001b[2J../../x"}]}"#).unwrap();
        assert!(!r.lists[0].name.contains('\u{1b}') && !r.lists[0].songs[0].title.contains('\u{1b}'));
    }

    #[test]
    fn a_zip_from_spotify() {
        let (p, l) = (playlists(), library());
        for method in [0, 8] {
            let r = unzip(zip(&[("Spotify Account Data/Userdata.json", b"{}"), ("Spotify Account Data/Playlist1.json", p.as_bytes()), ("Spotify Account Data/YourLibrary.json", l.as_bytes()), ("Spotify Account Data/Read_Me_First.pdf", b"%PDF")], method)).unwrap();
            assert_eq!(r.lists.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["RR", LIKED]);
        }
        let e = unzip(zip(&[("x/Streaming_History_Audio_2020_1.json", b"[]")], 8)).unwrap_err();
        assert!(e.contains("Account data"), "{e}");
        assert_eq!(unzip(zip(&[("a.txt", b"x")], 0)).unwrap_err(), NOTHING);
    }

    #[test]
    fn a_zip_from_exportify() {
        let (a, b) = (format!("{EXPORTIFY}{}{}", row(1), row(2)), format!("{EXPORTIFY}{}", row(3)));
        let german = format!("{}{}", EXPORTIFY.replace("Artist Name(s)", "K\u{fc}nstlername(n)").replace("Track Name", "Titel").replace("Duration", "Dauer"), row(4));
        // The other Exportify, with semicolons between the artists.
        let other = format!("Track URI,ISRC,Track Name,Album Name,Artist Name(s),Release Date,Duration (ms),Popularity\n{},X,\"Song\",\"Al\",\"A;B\",2020,200000,5\n", id(5));
        let albums = "\"Album URI\",\"Album Name\",\"Album Artist Name(s)\"\n\"spotify:album:1\",\"x\",\"y\"\n";
        let r = unzip(zip(&[("liked.csv", a.as_bytes()), ("saved_albums.csv", albums.as_bytes()), ("road_trip.csv", b.as_bytes()), ("deutsch.csv", german.as_bytes()), ("Other_One.csv", other.as_bytes()), ("__MACOSX/._liked.csv", b"\0\x01")], 0)).unwrap();
        assert_eq!(r.lists.iter().map(|l| (l.name.as_str(), l.songs.len())).collect::<Vec<_>>(), [(LIKED, 2), ("road trip", 1), ("deutsch", 1), ("Other One", 1)]);
        for (l, title) in [(0, "Title 1"), (2, "Title 4")] {
            let w = &r.lists[l].songs[0];
            assert_eq!((w.title.as_str(), w.artist.as_str(), w.secs), (title, "Tyler, The Creator", 217));
        }
        assert_eq!((r.lists[3].songs[0].secs, r.broken), (200, 0));
    }

    #[test]
    fn hostile_zips() {
        let (p, l) = (playlists(), library());
        let good = zip(&[("Playlist1.json", p.as_bytes()), ("YourLibrary.json", l.as_bytes())], 8);
        // Cut off or changed anywhere: an error or fewer playlists, never a crash.
        for n in 0..good.len() {
            let _ = unzip(good[..n].to_vec());
            for x in [0xff, 0x01] {
                let mut b = good.clone();
                b[n] ^= x;
                let _ = unzip(b);
            }
        }
        assert!(unzip(b"PK".to_vec()).is_err() && unzip(Vec::new()).is_err());
        // One damaged file leaves the other.
        let mut b = good.clone();
        b[30 + "Playlist1.json".len() + 20] ^= 0x55;
        let r = unzip(b).unwrap();
        assert_eq!((r.lists.len(), r.broken), (1, 1));
        // A changed letter still reads well, but the checksum tells.
        let mut b = zip(&[("Playlist1.json", p.as_bytes())], 0);
        let at = b.windows(4).position(|w| w == b"Neon").unwrap();
        b[at] = b'X';
        assert_eq!(unzip(b).unwrap_err(), DAMAGED);
        // Paths are names, no more.
        let r = unzip(zip(&[("../../../Windows/evil/..\\Playlist1.json", p.as_bytes())], 8)).unwrap();
        assert_eq!(r.lists[0].name, "RR");
        // A small file that unpacks to a huge one, as one endless text or as endless space.
        let huge = [b"{\"x\":\"".to_vec(), vec![b'a'; 70 << 20]].concat();
        let bomb = zip(&[("Playlist1.json", &huge)], 8);
        assert!(bomb.len() < 1 << 20);
        assert_eq!(unzip(bomb).unwrap_err(), TOO_BIG);
        assert_eq!(unzip(zip(&[("Playlist1.json", &huge[..200_000])], 8)).unwrap_err(), TOO_BIG, "long before the size does it");
        assert_eq!(unzip(zip(&[("a.csv", &vec![b'a'; 21 << 20])], 8)).unwrap_err(), TOO_BIG);
        // Too deep.
        assert_eq!(unzip(zip(&[("Playlist1.json", "[{\"a\":".repeat(50_000).as_bytes())], 8)).unwrap_err(), DAMAGED);
        // A password, and a table that promises more files than there are.
        let mut b = zip(&[("Playlist1.json", p.as_bytes())], 8);
        let at = b.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        b[at + 8] |= 1;
        assert!(unzip(b.clone()).unwrap_err().contains("password"));
        let end = b.len() - 22;
        b[end + 10..end + 12].copy_from_slice(&[0xf0, 0xff]);
        assert_eq!(unzip(b).unwrap_err(), TOO_BIG);
    }

    #[test]
    fn limits_hold() {
        let item = |n: usize| format!(r#"{{"track":{{"trackName":"T{n}","artistName":"A","trackUri":"{}"}}}}"#, id(n));
        let list = |n: usize| format!(r#"{{"name":"L","items":[{}]}}"#, (0..n).map(item).collect::<Vec<_>>().join(","));
        let r = json(&format!(r#"{{"playlists":[{}]}}"#, vec![list(6000); 8].join(","))).unwrap();
        assert_eq!((r.lists[0].songs.len(), r.lists.iter().map(|l| l.songs.len()).sum::<usize>(), r.skipped), (playlist::MAX_SONGS, MAX_ALL, 48_000 - MAX_ALL));
        let r = json(&format!(r#"{{"playlists":[{}]}}"#, vec![list(1); 600].join(","))).unwrap();
        assert_eq!((r.lists.len(), r.skipped), (MAX_LISTS, 100));
    }

    #[test]
    fn files_on_the_disk() {
        let d = std::env::temp_dir().join(format!("tp-bring-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let put = |n: &str, b: &[u8]| {
            let p = d.join(n);
            std::fs::write(&p, b).unwrap();
            read(&p)
        };
        assert_eq!(put("Playlist1 (2).json", playlists().as_bytes()).unwrap().unwrap().lists.len(), 1);
        assert_eq!(put("a.ZIP", &zip(&[("YourLibrary.json", library().as_bytes())], 8)).unwrap().unwrap().lists[0].name, LIKED);
        for (n, b) in [("own.json", &br#"{"termiplay":1,"name":"x","tracks":[{"service":"YouTube","id":"a"}]}"#[..]), ("odd.json", b"[1]"), ("cut.json", b"{\"playlists\":[{"), ("x.csv", b"Title\na")] {
            assert!(put(n, b).unwrap().is_none(), "{n} is for the other reader");
        }
        assert!(put("b.zip", b"no").is_err() && read(&d.join("gone.zip")).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Ask without waiting.
    fn look(r: Found, stop: &AtomicBool, title: &(dyn Fn(&Track) -> Result<Track, String> + Sync), search: &(dyn Fn(&str) -> Result<Vec<Track>, String> + Sync)) -> Result<Brought, String> {
        find(r, true, &Ask { stop, tell: &|_| (), title, search, rest: Duration::ZERO })
    }

    fn named(t: &Track) -> Result<Track, String> {
        Ok(Track { title: "Found".into(), ..t.clone() })
    }

    #[test]
    fn only_unknown_songs_are_asked_for_and_only_once() {
        let asked = Mutex::new(Vec::new());
        let mut r = from_links(pasted(vec![id(1), id(2), id(3)], [track(2)].iter()));
        let again = r.lists[0].songs.clone();
        r.lists.push(List { name: "B".into(), songs: again });
        r.lists[1].songs.push(Wanted { title: "Payphone".into(), artist: "Maroon 5".into(), secs: 0, track: None });
        let hit = Track { service: Service::YouTube, id: "aaaaaaaaaaa".into(), title: "Payphone".into(), artist: "Maroon 5".into(), secs: 200, cover: None };
        let b = look(r, &AtomicBool::new(false), &|t| {
            asked.lock().unwrap().push(t.id.to_string());
            named(t)
        }, &|_| Ok(vec![hit.clone()])).unwrap();
        let mut asked = asked.into_inner().unwrap();
        asked.sort();
        assert_eq!(asked, [id(1), id(3)]);
        assert_eq!((b.lists[0].1.len(), b.lists[1].1.len(), b.missing, b.note.as_str()), (3, 4, 0, ""));
        assert_eq!(b.lists[1].1[3].service, Service::YouTube);
    }

    #[test]
    fn a_refusal_ends_it_and_keeps_what_is_there() {
        let asked = AtomicUsize::new(0);
        let many = || from_links(pasted((0..30).map(id).collect(), [].iter()));
        let b = look(many(), &AtomicBool::new(false), &|t| if asked.fetch_add(1, Relaxed) < 9 { named(t) } else { Err("The server answered 429.".into()) }, &|_| Ok(vec![])).unwrap();
        assert_eq!((b.lists[0].1.len(), b.missing), (9, 1));
        assert!(b.note.contains("Spotify answers no more"), "{}", b.note);
        assert!(asked.load(Relaxed) <= 15, "it doesn't go on asking");
        let e = look(many(), &AtomicBool::new(false), &|_| Err("No connection.".into()), &|_| Ok(vec![])).unwrap_err();
        assert!(e.contains("can't be reached"), "{e}");
        // One failure is tried once more, and a song that is gone isn't a failure.
        let first = AtomicBool::new(true);
        let b = look(many(), &AtomicBool::new(false), &|t| match &*t.id {
            i if i == id(4) && first.swap(false, Relaxed) => Err("The connection timed out.".into()),
            i if i == id(5) => Err("The server answered 404.".into()),
            _ => named(t),
        }, &|_| Ok(vec![])).unwrap();
        assert_eq!((b.lists[0].1.len(), b.missing, b.note.as_str()), (29, 1, ""));
    }

    #[test]
    fn a_stop_keeps_what_is_there() {
        let stop = AtomicBool::new(false);
        let b = look(from_links(pasted((0..30).map(id).collect(), [].iter())), &stop, &|t| {
            stop.store(true, Relaxed);
            named(t)
        }, &|_| Ok(vec![])).unwrap();
        assert!(b.lists[0].1.len() == AT_ONCE && b.missing == 0 && b.note.starts_with("Stopped."));
    }

    #[test]
    fn once_more_adds_only_what_is_new() {
        let mut own = Playlists::default();
        let list = |name: &str, v: std::ops::Range<usize>| (name.to_string(), v.map(track).collect::<Vec<_>>());
        let mine = own.create("Rock");
        own.add(mine, &track(99));
        let k = keep(&mut own, vec![list("Rock", 0..3), list("Rock", 10..12), list("Jazz", 20..22)], false);
        assert_eq!((k.made.len(), k.songs, own.get(mine).unwrap().tracks.len()), (3, 7, 1), "a playlist of the same name with other songs stays alone");
        assert_eq!(own.all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Rock", "Rock 2", "Rock 3", "Jazz"]);
        assert_eq!(keep(&mut own, vec![list("Rock", 0..3), list("Rock", 10..12), list("Jazz", 20..22)], false), Kept::default());
        let k = keep(&mut own, vec![list("Rock", 10..14), list("Rock", 0..4)], false);
        assert_eq!((k.made.len(), k.songs, own.all.len()), (0, 3, 4));
        assert_eq!(own.all.iter().map(|p| p.tracks.len()).collect::<Vec<_>>(), [1, 4, 4, 2]);
    }

    #[test]
    fn pasted_links_find_their_playlist_again() {
        let mut own = Playlists::default();
        let songs = |v: std::ops::Range<usize>| vec![(PASTED.to_string(), v.map(track).collect::<Vec<_>>())];
        let id = keep(&mut own, songs(0..20), true).made[0];
        own.rename(id, "Summer");
        assert_eq!(keep(&mut own, songs(0..25), true).added[0].1.len(), 5, "under its new name too");
        assert_eq!(keep(&mut own, songs(0..4), true).made.len(), 1, "a few songs of a long playlist are a playlist of their own");
        assert_eq!(keep(&mut own, songs(50..60), true).made.len(), 1);
    }

    /// The largest package that is let in. Alone, and with its output: cargo test largest -- --ignored --nocapture
    #[test]
    #[ignore]
    fn largest_package() {
        let item = |n: usize| format!(r#"{{"track":{{"trackName":"Title {n}","artistName":"Somebody {n}","albumName":"An album with a name","trackUri":"{}"}},"episode":null,"audiobook":null,"localTrack":null,"addedDate":"2024-08-17"}}"#, id(n));
        let list = |l: usize| format!(r#"{{"name":"L{l}","items":[{}]}}"#, (0..600).map(|n| item(l * 600 + n)).collect::<Vec<_>>().join(","));
        let b = zip(&[("Playlist1.json", format!(r#"{{"playlists":[{}]}}"#, (0..450).map(list).collect::<Vec<_>>().join(",")).as_bytes())], 8);
        let (t, before) = (std::time::Instant::now(), crate::win::memory_mb());
        let r = unzip(b).unwrap();
        println!("read: {:?}, {before} to {} MB", t.elapsed(), crate::win::memory_mb());
        let b = look(r, &AtomicBool::new(false), &named, &|_| Ok(vec![])).unwrap();
        let (t, mut own) = (std::time::Instant::now(), Playlists::default());
        assert_eq!(keep(&mut own, b.lists.clone(), false).songs, MAX_ALL);
        println!("kept: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        assert_eq!(keep(&mut own, b.lists, false), Kept::default());
        println!("once more: {:?}, {} MB", t.elapsed(), crate::win::memory_mb());
    }

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_titles() {
        let songs = ["2IZZqH4K02UIYg5EohpNHF", "0eEgMbSzOHmkOeVuNC3E0k", "0cgyeBU54kjmI54TflMANg"].map(|i| format!("spotify:track:{i}")).to_vec();
        let t = std::time::Instant::now();
        let b = find(from_links(pasted(songs, [].iter())), true, &Ask { stop: &AtomicBool::new(false), tell: &|_| (), title: &title, search: &|_| Ok(vec![]), rest: Duration::from_millis(150) }).unwrap();
        println!("{:?} in {:?}", b.lists[0].1.iter().map(|t| &*t.title).collect::<Vec<_>>(), t.elapsed());
        assert_eq!(b.lists[0].1.len(), 3);
        // What plays without Premium, known by the title alone.
        for t in &b.lists[0].1 {
            let w = Wanted { title: t.title.to_string(), artist: String::new(), secs: 0, track: None };
            let v = crate::youtube::search(&playlist::words(&w)).unwrap();
            println!("{} -> {:?}", t.title, playlist::best(&w, &v).map(|i| (&v[i].title, &v[i].artist)));
        }
    }
}
