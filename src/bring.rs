//! Brings playlists over from Spotify without Premium: from copied song links, from Exportify's zip, and from the files that Spotify itself hands out under "Download your data".
//! Everything here comes from outside, so every size and number has a limit, and a name in a zip only ever becomes the name of a playlist.
use crate::model::{Service, Track};
use crate::playlist::{self, Mark, Playlists, Wanted, first_chars, tidy_name};
use crate::spotify;
use flate2::{Crc, read::DeflateDecoder};
use serde::Deserialize;
use serde::de::{DeserializeSeed, Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// Files in a zip. Spotify's largest package has fewer than 200.
const MAX_ENTRIES: usize = 10_000;
/// The zip's own table of its files.
const MAX_TABLE: u64 = 4 << 20;
/// One unpacked JSON file. It is read piece by piece, so this much is never in memory.
const MAX_JSON: u64 = 64 << 20;
/// Everything that is unpacked in one import.
const MAX_UNPACKED: u64 = 200 << 20;
/// Real files have a quote every few letters; a text that goes on for longer than this is an attempt to fill the memory.
const MAX_GAP: usize = 64 << 10;
const MAX_LISTS: usize = 500;
/// Songs in all the playlists of one import together.
const MAX_ALL: usize = 30_000;
/// Bytes of all their titles, artists and addresses. 30,000 ordinary songs have about 2 MB.
const MAX_TEXT: usize = 8 << 20;
/// Files that are read when many are dropped at once.
const MAX_FILES: usize = 300;
/// Links remembered of a paste that was stopped.
const MAX_OPEN: usize = 50;

const LIKED: &str = "Liked songs (Spotify)";
const PASTED: &str = "Spotify songs";

const DAMAGED: &str = "This zip file is damaged. Get it once more.";
const TOO_BIG: &str = "This file is too big to hold playlists.";
const NOTHING: &str = "There are no Spotify playlists in this file.";
const STOPPED: &str = "Stopped.";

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
    /// Files in a zip that were damaged.
    pub broken: usize,
    /// Dropped files that couldn't be read or hold no playlist.
    pub files: usize,
    /// An ordinary playlist file is among them.
    pub ordinary: bool,
}

/// Playlists that are ready to be kept.
#[derive(Debug, Default, PartialEq)]
pub struct Brought {
    pub lists: Vec<(String, Vec<Track>)>,
    /// From copied links, so the name says nothing about which playlist it is.
    pub pasted: bool,
    pub missing: usize,
    pub skipped: usize,
    pub files: usize,
    /// Links that weren't looked up, a few of them.
    pub open: Vec<String>,
    /// Why it isn't all of it, or empty.
    pub note: String,
}

// ---- copied links ----

/// The songs in a text that is nothing but several Spotify links, as the Spotify app copies them, and how many links were left out. None when it is any other text or a single link, which is a search.
pub fn links(text: &str) -> Option<(Vec<String>, usize)> {
    let (mut all, mut seen, mut left, mut n) = (Vec::new(), HashSet::new(), 0, 0);
    for w in text.split_whitespace() {
        if !["https://open.spotify.com/", "http://open.spotify.com/", "spotify:"].iter().any(|s| w.starts_with(s)) {
            return None;
        }
        n += 1;
        match song(w) {
            Some(u) if seen.contains(&u) => {}
            Some(u) if all.len() < playlist::MAX_SONGS => {
                seen.insert(u.clone());
                all.push(u);
            }
            // Too many, or no song: albums, podcasts, files of the user's own PC.
            _ => left += 1,
        }
    }
    (n > 1).then_some((all, left))
}

fn song(link: &str) -> Option<String> {
    spotify::address(link).filter(|u| u.starts_with("spotify:track:"))
}

/// The list of these links. Songs that are in a playlist here already needn't be asked for again.
pub fn pasted<'a>(links: Vec<String>, known: impl Iterator<Item = &'a Track>) -> Vec<Track> {
    let known: HashMap<&str, &Track> = known.filter(|t| t.service == Service::Spotify && !t.title.is_empty()).map(|t| (&*t.id, t)).collect();
    links.iter().map(|u| known.get(u.as_str()).map_or_else(|| Track { service: Service::Spotify, id: u.as_str().into(), title: "".into(), artist: "".into(), secs: 0, cover: None }, |t| (*t).clone())).collect()
}

pub fn from_links(songs: Vec<Track>, left: usize) -> Found {
    let songs = songs.into_iter().map(|t| Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: Some(t) }).collect();
    Found { lists: vec![List { name: PASTED.into(), songs }], skipped: left, ..Default::default() }
}

// ---- files ----

/// Reads all these files as one import. `other` reads the ordinary playlist files.
/// Among many files, those that hold no playlist are only counted: Spotify's unpacked package has a dozen of them.
pub fn read_all(paths: &[PathBuf], stop: &AtomicBool, other: &dyn Fn(&Path) -> Result<playlist::Import, String>) -> Result<Found, String> {
    let o = Out::new(stop);
    let (mut files, mut ordinary) = (paths.len().saturating_sub(MAX_FILES), false);
    for p in paths.iter().take(MAX_FILES) {
        let r = o.read(p).and_then(|done| {
            if !done {
                let i = other(p)?;
                let mut songs = Vec::new();
                i.songs.into_iter().for_each(|w| o.song(&mut songs, Some(w)));
                if songs.is_empty() {
                    return Err("There are no songs in this file.".to_string());
                }
                ordinary = true;
                o.skip(i.skipped);
                o.list(&i.name, songs);
            }
            Ok(())
        });
        o.go_on()?;
        match r {
            Ok(()) => {}
            Err(e) if paths.len() == 1 => return Err(e),
            Err(_) => files += 1,
        }
    }
    let f = Found { files, ordinary, ..o.done() };
    if f.lists.is_empty() { Err("There are no playlists in these files.".into()) } else { Ok(f) }
}

/// Everything from one import, and what may still come.
struct Out<'a> {
    stop: &'a AtomicBool,
    lists: RefCell<Vec<List>>,
    /// Songs and bytes of text that may still come.
    left: Cell<usize>,
    text: Cell<usize>,
    /// Bytes that may still be unpacked, and read from the zip that is open.
    unpacked: Cell<u64>,
    packed: Cell<u64>,
    skipped: Cell<usize>,
    broken: Cell<usize>,
    /// A limit was reached in the file that is open.
    over: Cell<bool>,
    /// The file is one of Spotify's.
    found: Cell<bool>,
}

impl<'a> Out<'a> {
    fn new(stop: &'a AtomicBool) -> Out<'a> {
        Out { stop, lists: RefCell::default(), left: Cell::new(MAX_ALL), text: Cell::new(MAX_TEXT), unpacked: Cell::new(MAX_UNPACKED), packed: Cell::new(0), skipped: Cell::new(0), broken: Cell::new(0), over: Cell::new(false), found: Cell::new(false) }
    }

    fn go_on(&self) -> Result<(), String> {
        if self.stop.load(Relaxed) { Err(STOPPED.into()) } else { Ok(()) }
    }

    fn skip(&self, n: usize) {
        self.skipped.set(self.skipped.get().saturating_add(n));
    }

    fn song(&self, to: &mut Vec<Wanted>, w: Option<Wanted>) {
        let size = |w: &Wanted| w.title.len() + w.artist.len() + w.track.as_ref().map_or(0, |t| t.id.len());
        match w {
            Some(w) if to.len() < playlist::MAX_SONGS && self.left.get() > 0 && size(&w) <= self.text.get() => {
                self.left.set(self.left.get() - 1);
                self.text.set(self.text.get() - size(&w));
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

    /// Do this, and take everything back when it fails: half a file isn't worth keeping, since what is missing would never be noticed.
    fn whole(&self, f: impl FnOnce() -> bool) -> bool {
        let was = (self.lists.borrow().len(), self.left.get(), self.text.get(), self.skipped.get());
        let good = f();
        if !good {
            self.lists.borrow_mut().truncate(was.0);
            (self.left.set(was.1), self.text.set(was.2), self.skipped.set(was.3));
        }
        good
    }

    fn done(self) -> Found {
        Found { lists: self.lists.into_inner(), skipped: self.skipped.get(), broken: self.broken.get(), ..Default::default() }
    }

    /// Reads a zip, a table from Exportify or one of Spotify's own files. False when it is an ordinary playlist file.
    fn read(&self, path: &Path) -> Result<bool, String> {
        let is = |k: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(k));
        if !is("zip") && !is("json") && !is("csv") && !is("xml") {
            return Ok(false);
        }
        (self.over.set(false), self.found.set(false));
        let mut f = std::fs::File::open(path).map_err(|_| "This file can't be opened. Check its path.")?;
        if is("zip") {
            return read_zip(&mut f, self).map(|_| true);
        }
        if is("xml") {
            let mut r = Ok(());
            self.whole(|| {
                r = crate::apple::library(f, self.stop, &mut |name, all, left| {
                    let mut songs = Vec::new();
                    all.into_iter().for_each(|w| self.song(&mut songs, Some(w)));
                    self.skip(left);
                    self.list(name, songs);
                });
                r.is_ok()
            });
            return r.map(|_| true);
        }
        if is("csv") {
            let mut b = Vec::new();
            f.take(playlist::MAX_FILE + 1).read_to_end(&mut b).map_err(|_| "This file can't be read.")?;
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            return Ok(b.len() as u64 <= playlist::MAX_FILE && exportify(&b) && add_csv(b, &stem, self));
        }
        let before = self.lists.borrow().len();
        let good = self.whole(|| read_json(&mut Guard::new(f, MAX_JSON, self, true), self).is_ok());
        self.go_on()?;
        if self.over.get() {
            return Err(TOO_BIG.into());
        }
        // Anything else that is JSON may still be a playlist of our own, and the other reader has the words for what is wrong with it.
        match good && self.found.get() {
            true if self.lists.borrow().len() == before => Err(NOTHING.into()),
            known => Ok(known),
        }
    }
}

/// Lets through only so much, and only text that looks like a real file.
struct Guard<'a, R> {
    from: R,
    left: u64,
    o: &'a Out<'a>,
    crc: Crc,
    /// Letters since the last quote; None for tables, which may have none.
    gap: Option<usize>,
    last: u8,
}

impl<'a, R: Read> Guard<'a, R> {
    fn new(from: R, left: u64, o: &'a Out<'a>, text: bool) -> Guard<'a, R> {
        Guard { from, left, o, crc: Crc::new(), gap: text.then_some(0), last: 0 }
    }
}

impl<R: Read> Read for Guard<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(b)?;
        let mut over = n as u64 > self.left.min(self.o.unpacked.get());
        if let Some(gap) = &mut self.gap {
            for &c in &b[..n] {
                *gap = if c == b'"' && self.last != b'\\' { 0 } else { *gap + 1 };
                over |= *gap > MAX_GAP;
                self.last = c;
            }
        }
        if over || self.o.stop.load(Relaxed) {
            self.o.over.set(self.o.over.get() | over);
            return Err(io::Error::other("enough"));
        }
        self.left -= n as u64;
        self.o.unpacked.set(self.o.unpacked.get() - n as u64);
        self.crc.update(&b[..n]);
        Ok(n)
    }
}

/// The bytes as they are in the zip. No honest zip has any of them read twice, and a packed text can be long and still hold nothing.
struct Packed<'a, R> {
    from: R,
    o: &'a Out<'a>,
}

impl<R: Read> Read for Packed<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(b)?;
        let over = n as u64 > self.o.packed.get();
        if over || self.o.stop.load(Relaxed) {
            self.o.over.set(self.o.over.get() | over);
            return Err(io::Error::other("enough"));
        }
        self.o.packed.set(self.o.packed.get() - n as u64);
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
struct Step<'a>(&'a Out<'a>, Place);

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
fn open<'a, F: Read + Seek>(f: &'a mut F, e: &Entry, o: &'a Out<'a>) -> Option<Box<dyn Read + 'a>> {
    let mut h = [0; 30];
    f.seek(SeekFrom::Start(e.at)).ok()?;
    f.read_exact(&mut h).ok()?;
    if !h.starts_with(b"PK\x03\x04") {
        return None;
    }
    f.seek(SeekFrom::Current(two(&h, 26) as i64 + two(&h, 28) as i64)).ok()?;
    let r = Packed { from: f.take(e.packed), o };
    match e.method {
        0 => Some(Box::new(r)),
        8 => Some(Box::new(DeflateDecoder::new(r))),
        _ => None,
    }
}

fn read_zip(f: &mut (impl Read + Seek), o: &Out) -> Result<(), String> {
    let (before, mut broken, mut history, mut locked) = (o.lists.borrow().len(), 0, false, false);
    let all = entries(f)?;
    o.packed.set(f.seek(SeekFrom::End(0)).map_err(|_| DAMAGED)?);
    for e in all {
        o.go_on()?;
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
        let good = open(f, &e, o).is_some_and(|r| o.whole(|| {
            let mut g = Guard::new(r, if csv { playlist::MAX_FILE } else { MAX_JSON }, o, !csv);
            if csv {
                let mut b = Vec::new();
                let good = g.read_to_end(&mut b).is_ok() && g.crc.sum() == e.crc;
                // The table of saved albums has no songs; it isn't a playlist, and no mistake either.
                good && (add_csv(b, stem, o) || true)
            } else {
                read_json(&mut g, o).is_ok() && g.crc.sum() == e.crc
            }
        }));
        o.go_on()?;
        if o.over.get() {
            o.lists.borrow_mut().truncate(before);
            return Err(TOO_BIG.into());
        }
        broken += usize::from(!good);
    }
    if o.lists.borrow().len() > before {
        o.broken.set(o.broken.get() + broken);
        return Ok(());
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

/// False when the table holds no songs.
fn add_csv(b: Vec<u8>, stem: &str, o: &Out) -> bool {
    let i = playlist::import(&heading(&b), "table.csv");
    drop(b);
    let Ok(i) = i else { return false };
    let name = source_name(stem);
    let mut songs = Vec::new();
    i.songs.into_iter().for_each(|w| o.song(&mut songs, Some(w)));
    o.skip(i.skipped);
    let any = !songs.is_empty();
    o.list(&name, songs);
    any
}

/// The playlist's name from Exportify's file name: it writes "_" for spaces, and itself or the browser puts " (1)" behind a name that is there already.
fn source_name(stem: &str) -> String {
    let n = stem.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map_or(stem, |(s, _)| s);
    let name = n.trim_end_matches('_').replace('_', " ");
    if ["liked", "liked songs"].contains(&name.to_lowercase().as_str()) { LIKED.into() } else { name }
}

/// A table from Exportify. TermiPlay's own begin the same way, but also have the address of each song's page.
fn exportify(b: &[u8]) -> bool {
    let b = heading(b);
    let head = b.split(|c| *c == b'\n').next().unwrap_or(&[]);
    let has = |w: &[u8]| head.windows(w.len()).any(|x| x == w);
    has(b"Track URI") && !has(b"Page Address")
}

/// Exportify names its columns in the language of the browser. Their order is always the same, so the English names are put there.
fn heading(b: &[u8]) -> Cow<'_, [u8]> {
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

/// The service doesn't want to be asked any more: with a number from the web, in words from the signed-in Spotify.
fn refused(e: &str) -> bool {
    ["403", "429", "503"].iter().any(|n| e.contains(&format!("answered {n}"))) || e.contains("too many requests") || e.contains("didn't allow this")
}

/// It has no such song; asking again wouldn't help.
fn unknown(e: &str) -> bool {
    e.contains("answered 404") || e.contains("answered 400") || e.contains("doesn't have this")
}

/// Turns what was read into songs. Most files say all that is needed; only the rest is asked for, a few at a time. What is known when it is stopped or refused is kept.
pub fn find(r: Found, pasted: bool, ask: &Ask) -> Result<Brought, String> {
    if ask.stop.load(Relaxed) {
        return Err(STOPPED.into());
    }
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
            Service::Spotify | Service::YouTube => (ask.title)(t).map(Some),
            Service::Local | Service::Apple | Service::Podcast => Ok(None),
        },
        None => (ask.search)(&playlist::words(w)).map(|v| playlist::best(w, &v).map(|i| v[i].clone())),
    };
    let (mut known, mut note, mut row) = (HashMap::new(), String::new(), Vec::new());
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
            let (mut failed, mut end) = (Vec::new(), None);
            // All answers of this round count, also those beside a refusal.
            for (x, a) in left.into_iter().zip(answers) {
                let who = if x.1.track.as_ref().is_some_and(|t| t.service == Service::Spotify) { "Spotify" } else { "YouTube" };
                match a {
                    Ok(t) => {
                        row.clear();
                        known.insert(x.0.as_str(), t);
                    }
                    Err(e) if unknown(&e) => {
                        row.clear();
                        known.insert(x.0.as_str(), None);
                    }
                    // Never asked again by itself: that would only make the wait longer.
                    Err(e) if refused(&e) => end = Some(format!("{who} answers no more for now. Bring them in again later for the rest.")),
                    Err(_) if again => {
                        row.push(x.0.as_str());
                        known.insert(x.0.as_str(), None);
                        if row.len() >= IN_A_ROW {
                            end.get_or_insert(format!("{who} can't be reached. Bring them in again later for the rest."));
                        }
                    }
                    Err(_) => failed.push(x),
                }
            }
            if let Some(m) = end {
                // Without a connection these weren't really asked for.
                row.iter().for_each(|k| drop(known.remove(k)));
                note = m;
                break 'all;
            }
            left = failed;
            if left.is_empty() {
                break;
            }
        }
    }
    let mut b = Brought { pasted, skipped: r.skipped, files: r.files, note, ..Default::default() };
    if pasted {
        b.open = open.iter().filter(|(k, _)| !known.contains_key(k.as_str())).take(MAX_OPEN).map(|(k, _)| k.clone()).collect();
    }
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
        true if ask.stop.load(Relaxed) => Err(STOPPED.into()),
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
    /// Songs here already whose artist or length became known.
    pub filled: usize,
}

/// Puts the songs into the playlists they came into last time, or into new ones. A playlist that wasn't brought in is never touched, whatever its name and songs.
pub fn keep(own: &mut Playlists, b: Brought) -> Kept {
    let mut k = Kept { filled: fill(own, &b.lists), ..Default::default() };
    let to = same(own, &b);
    let mut used = own.names();
    for ((name, tracks), old) in b.lists.into_iter().zip(to) {
        let id = old.unwrap_or_else(|| own.create_among(&name, &mut used));
        let Some(p) = own.all.iter_mut().find(|p| p.id == id) else { continue };
        let m = p.from.get_or_insert_with(|| Mark { name, pasted: b.pasted, ..Default::default() });
        m.open = b.open.clone();
        let gone: HashSet<&str> = m.gone.iter().map(|g| &**g).collect();
        let tracks: Vec<Track> = tracks.into_iter().filter(|t| !gone.contains(&*t.id)).collect();
        let new = own.add_all(id, &tracks);
        k.songs += new.len();
        if old.is_none() {
            k.made.push(id);
        } else if !new.is_empty() {
            k.added.push((id, new));
        }
    }
    k
}

/// For each list the playlist that it became last time.
fn same(own: &Playlists, b: &Brought) -> Vec<Option<u64>> {
    let mut to = vec![None; b.lists.len()];
    // Which playlists hold a song, or held it before the user took it out.
    let mut holds: HashMap<(String, &str), Vec<usize>> = HashMap::new();
    let group = |m: &Mark| if m.pasted { String::new() } else { m.name.to_lowercase() };
    let marked = || own.all.iter().enumerate().filter_map(|(i, p)| Some((i, p, p.from.as_ref().filter(|m| m.pasted == b.pasted)?)));
    for (i, p, m) in marked() {
        for id in p.tracks.iter().map(|t| &*t.id).chain(m.gone.iter().map(|g| &**g)) {
            let v = holds.entry((group(m), id)).or_default();
            if v.last() != Some(&i) {
                v.push(i);
            }
        }
    }
    // Two playlists may have the same name, so the pairs with the most songs in common go first.
    let mut pairs = Vec::new();
    for (l, (name, tracks)) in b.lists.iter().enumerate() {
        let name = if b.pasted { String::new() } else { name.to_lowercase() };
        let ids: HashSet<&str> = tracks.iter().map(|t| &*t.id).collect();
        let mut common = vec![0; own.all.len()];
        for id in &ids {
            holds.get(&(name.clone(), *id)).into_iter().flatten().for_each(|i| common[*i] += 1);
        }
        let all: HashSet<&str> = if b.pasted { ids.iter().copied().chain(b.open.iter().map(String::as_str)).collect() } else { HashSet::new() };
        // Links have no name. It is the same paste when both are mostly the same songs, or when it goes on with what was stopped.
        let most = |i: usize, n: usize| {
            let p = &own.all[i];
            let open = p.from.as_ref().map_or(&[][..], |m| &m.open);
            let goes_on = !open.is_empty() && open.iter().filter(|o| all.contains(o.as_str())).count() * 2 > open.len();
            n * 2 > p.tracks.len() && (n * 2 > ids.len() || goes_on)
        };
        pairs.extend(common.into_iter().enumerate().filter(|&(i, n)| n > 0 && (!b.pasted || most(i, n))).map(|(i, n)| (n, Reverse(l), Reverse(i))));
    }
    pairs.sort_unstable_by(|a, b| b.cmp(a));
    let mut taken = HashSet::new();
    for (_, l, i) in pairs {
        if to[l.0].is_none() && taken.insert(i.0) {
            to[l.0] = Some(own.all[i.0].id);
        }
    }
    to
}

/// Songs that were brought in by links have no artist. When a file knows more about them, it is put there.
fn fill(own: &mut Playlists, lists: &[(String, Vec<Track>)]) -> usize {
    let known: HashMap<&str, &Track> = lists.iter().flat_map(|l| &l.1).filter(|t| !t.artist.is_empty() || t.secs > 0).map(|t| (&*t.id, t)).collect();
    let mut n = 0;
    for t in own.all.iter_mut().filter(|p| p.from.is_some()).flat_map(|p| &mut p.tracks) {
        let Some(k) = known.get(&*t.id).filter(|_| t.artist.is_empty() || t.secs == 0) else { continue };
        let (artist, secs) = (t.artist.is_empty() && !k.artist.is_empty(), t.secs == 0 && k.secs > 0);
        if artist {
            t.artist = k.artist.clone();
        }
        if secs {
            t.secs = k.secs;
        }
        n += usize::from(artist || secs);
    }
    n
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

    static GO: AtomicBool = AtomicBool::new(false);

    fn unzip(b: Vec<u8>) -> Result<Found, String> {
        let o = Out::new(&GO);
        read_zip(&mut Cursor::new(b), &o).map(|_| o.done())
    }

    /// One text, packed: pieces that come again and again, without all of it in memory.
    fn pack(pieces: impl Iterator<Item = Vec<u8>>) -> (Vec<u8>, u32, u32) {
        let (mut e, mut crc) = (flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast()), Crc::new());
        for p in pieces {
            e.write_all(&p).unwrap();
            crc.update(&p);
        }
        (e.finish().unwrap(), crc.sum(), crc.amount())
    }

    /// Spotify's JSON of about this many MB with one song in it, and with quotes as often as a real one.
    fn long(mb: usize) -> (Vec<u8>, u32, u32) {
        let pad = format!("\"{}\",", "a".repeat(1021)).repeat(1024).into_bytes();
        let start = br#"{"tracks":[{"track":"Zombie","artist":"The Cranberries"}],"x":["#.to_vec();
        pack(std::iter::once(start).chain(std::iter::repeat_n(pad, mb)).chain(std::iter::once(b"1]}".to_vec())))
    }

    /// A zip of packed files. With `over`, every name points to the first file.
    fn zip_of(files: &[(&str, &(Vec<u8>, u32, u32))], over: bool) -> Vec<u8> {
        let (mut o, mut table) = (Vec::new(), Vec::new());
        for (i, (name, (packed, crc, size))) in files.iter().enumerate() {
            let at = if over { 0 } else { o.len() as u32 };
            let mut about = [20u16, 0x800, 8, 0, 0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
            about.extend([*crc, packed.len() as u32, *size].iter().flat_map(|v| v.to_le_bytes()));
            about.extend((name.len() as u16).to_le_bytes());
            about.extend([0, 0]);
            if i == 0 || !over {
                o.extend([b"PK\x03\x04", &about[..], name.as_bytes(), packed].concat());
            }
            table.extend([b"PK\x01\x02\x14\x00", &about[..], &[0; 10], &at.to_le_bytes(), name.as_bytes()].concat());
        }
        let (at, n) = (o.len() as u32, (files.len() as u16).to_le_bytes());
        o.extend(&table);
        o.extend([&b"PK\x05\x06\0\0\0\0"[..], &n, &n, &(table.len() as u32).to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
        o
    }

    fn bring(lists: Vec<(String, Vec<Track>)>, pasted: bool) -> Brought {
        Brought { lists, pasted, ..Default::default() }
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
        let o = Out::new(&GO);
        read_json(s.as_bytes(), &o).map(|_| o.done())
    }

    const EXPORTIFY: &str = "\"Track URI\",\"Track Name\",\"Artist URI(s)\",\"Artist Name(s)\",\"Album URI\",\"Album Name\",\"Album Artist URI(s)\",\"Album Artist Name(s)\",\"Album Release Date\",\"Album Image URL\",\"Disc Number\",\"Track Number\",\"Track Duration (ms)\",\"Track Preview URL\"\n";

    fn row(n: usize) -> String {
        format!("\"{}\",\"Title {n}\",\"spotify:artist:1\",\"Tyler\\, The Creator\",\"spotify:album:1\",\"Album\",\"spotify:artist:1\",\"Tyler\",\"2020\",\"\",\"1\",\"1\",\"217000\",\"\"\n", id(n))
    }

    #[test]
    fn links_from_the_spotify_app() {
        assert_eq!(links(&format!("{}\r\n{}?si=ab\n{}\n", link(1), link(2), link(1))), Some((vec![id(1), id(2)], 0)));
        let others = format!("https://open.spotify.com/local/a/b/c/200 https://open.spotify.com/episode/{:022} https://open.spotify.com/album/{:022}", 5, 6);
        assert_eq!(links(&format!("{} {} {others}", id(3), link(4))), Some((vec![id(3), id(4)], 3)));
        assert_eq!(links(&others), Some((vec![], 3)));
        for other in ["", "two words", &link(1), &format!("listen {} {}", link(1), link(2)), &format!("{} {} https://evil.example/x", link(1), link(2))] {
            assert_eq!(links(other), None, "{other}");
        }
        let many: String = (0..6000).map(|n| link(n) + "\n").collect();
        let (v, left) = links(&many).unwrap();
        assert_eq!((v.len(), left), (playlist::MAX_SONGS, 6000 - playlist::MAX_SONGS));
    }

    /// A library of Apple Music comes in once, and a broken one not by half.
    #[test]
    fn a_library_of_apple_music_comes_in_like_the_others() {
        let dir = std::env::temp_dir().join(format!("tp-apple-library-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("Library.XML");
        let list = |n: &str| format!("<dict><key>Name</key><string>{n}</string><key>Playlist Items</key><array><dict><key>Track ID</key><integer>7</integer></dict></array></dict>");
        let all = format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>Tracks</key><dict><key>7</key><dict><key>Track ID</key><integer>7</integer><key>Name</key><string>Zombie</string><key>Artist</key><string>The Cranberries</string><key>Total Time</key><integer>306000</integer><key>Persistent ID</key><string>00000000000000FF</string></dict></dict><key>Playlists</key><array>{}{}</array></dict></plist>", list("Rock"), list("Rain"));
        let other = |_: &Path| -> Result<playlist::Import, String> { Err("asked the wrong reader".into()) };
        let read = || read_all(&[p.clone()], &GO, &other);
        std::fs::write(&p, &all).unwrap();
        let f = read().unwrap();
        assert_eq!(f.lists.iter().map(|l| (l.name.as_str(), l.songs.len())).collect::<Vec<_>>(), [("Rock", 1), ("Rain", 1)]);
        let never = |_: &Track| -> Result<Track, String> { panic!("asked") };
        let ask = Ask { stop: &GO, tell: &|_| (), title: &never, search: &|_| panic!("asked"), rest: Duration::ZERO };
        let mut own = Playlists::default();
        let k = keep(&mut own, find(f, false, &ask).unwrap());
        assert!(k.made.len() == 2 && own.all[0].tracks[0].service == Service::Apple && own.all[0].from.is_some());
        let k = keep(&mut own, find(read().unwrap(), false, &ask).unwrap());
        assert!(own.all.len() == 2 && k.songs == 0, "the second time nothing is new");
        // A song that was taken out stays out, and a playlist made here isn't touched, whatever its name.
        let rock = own.all[0].id;
        own.drop_song(rock, 0).unwrap();
        keep(&mut own, find(read().unwrap(), false, &ask).unwrap());
        assert!(own.get(rock).unwrap().tracks.is_empty() && own.all.len() == 2);
        let mut own = Playlists::default();
        let id = own.create("Rain");
        keep(&mut own, find(read().unwrap(), false, &ask).unwrap());
        assert!(own.get(id).unwrap().tracks.is_empty() && own.get(id).unwrap().from.is_none() && own.all.len() == 3, "the other Rain comes beside it");
        std::fs::write(&p, &all[..all.len() - 40]).unwrap();
        assert!(read().unwrap_err().contains("damaged"));
        let _ = std::fs::remove_dir_all(dir);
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
        // Very deep, where a value is read past and where it is read.
        let deep = |n: usize| "[".repeat(n) + &"]".repeat(n);
        for at in [r#"{"x":DEEP,"tracks":[{"track":"a"}]}"#, r#"{"playlists":[{"y":DEEP,"items":[{"track":{"trackName":"a","z":DEEP},"localTrack":DEEP}]}]}"#] {
            assert_eq!(unzip(zip(&[("Playlist1.json", at.replace("DEEP", &deep(30_000)).as_bytes())], 8)).unwrap().lists[0].songs.len(), 1);
            assert_eq!(unzip(zip(&[("Playlist1.json", at.replace("DEEP", &deep(3_000_000)).as_bytes())], 8)).unwrap_err(), TOO_BIG);
        }
        for at in ["DEEP", r#"{"playlists":DEEP}"#, r#"{"playlists":[{"items":DEEP}]}"#, r#"{"playlists":[{"items":[{"track":{"trackName":DEEP}}]}]}"#] {
            assert_eq!(unzip(zip(&[("Playlist1.json", at.replace("DEEP", &deep(30_000)).as_bytes())], 8)).unwrap_err(), DAMAGED, "{at}");
        }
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
    fn big_files_end_at_the_limits() {
        // One that is in order, so that only the size can be what is wrong.
        let (small, big, most) = (long(1), long(70), long(60));
        assert_eq!(unzip(zip_of(&[("YourLibrary.json", &most), ("YourLibrary2.json", &most), ("YourLibrary3.json", &most)], false)).unwrap().lists.len(), 3);
        assert_eq!(unzip(zip_of(&[("YourLibrary.json", &big)], false)).unwrap_err(), TOO_BIG, "one file");
        let names = ["YourLibrary.json", "YourLibrary2.json", "YourLibrary3.json", "YourLibrary4.json"];
        assert_eq!(unzip(zip_of(&names.map(|n| (n, &most)), false)).unwrap_err(), TOO_BIG, "all files");
        assert_eq!(unzip(zip_of(&names.map(|n| (n, &most)), true)).unwrap_err(), TOO_BIG, "the same place four times");
        assert_eq!(unzip(zip_of(&names.map(|n| (n, &small)), true)).unwrap_err(), TOO_BIG, "also when it is small");
        // A table of files that is too long, by its names and by their number.
        let none = (Vec::new(), 0, 0);
        for (n, name) in [(9_000, "n".repeat(600)), (MAX_ENTRIES, "n".into())] {
            let mut v = vec![("YourLibrary.json", &small)];
            v.extend(std::iter::repeat_n((name.as_str(), &none), n));
            assert_eq!(unzip(zip_of(&v, false)).unwrap_err(), TOO_BIG);
            v.truncate(5_000);
            assert_eq!(unzip(zip_of(&v, false)).unwrap().lists.len(), 1);
        }
    }

    #[test]
    fn packed_text_that_holds_nothing_ends() {
        // Empty blocks, each five bytes, with the same place named twice.
        let empty = ([0u8, 0, 0, 0xff, 0xff].repeat(200_000), 0, 0);
        let o = Out::new(&GO);
        let z = zip_of(&[("Playlist1.json", &empty), ("Playlist2.json", &empty)], true);
        assert!(read_zip(&mut Cursor::new(z), &o).is_err() && o.over.get());
    }

    #[test]
    fn a_stop_ends_the_reading() {
        let stop = AtomicBool::new(true);
        let z = zip(&[("Playlist1.json", playlists().as_bytes())], 8);
        assert_eq!(read_zip(&mut Cursor::new(&z), &Out::new(&stop)).unwrap_err(), STOPPED);
        // In the middle of a file, packed or not.
        let o = Out::new(&stop);
        o.packed.set(100);
        assert!(Packed { from: &b"abc"[..], o: &o }.read(&mut [0; 9]).is_err() && Guard::new(&b"abc"[..], 9, &o, true).read(&mut [0; 9]).is_err() && !o.over.get());
        // Nothing arrives afterwards, though everything about the songs is known.
        let known = || Found { lists: vec![List { name: "A".into(), songs: from_links(vec![track(1)], 0).lists.remove(0).songs }], ..Default::default() };
        assert_eq!(look(known(), &stop, &named, &|_| Ok(vec![])).unwrap_err(), STOPPED);
        assert!(look(known(), &GO, &named, &|_| Ok(vec![])).is_ok());
    }

    #[test]
    fn the_text_of_an_import_is_limited() {
        let item = |n: usize| format!(r#"{{"track":{{"trackName":"{}","artistName":"{}","trackUri":"{}"}}}}"#, "夜".repeat(1000), "駆".repeat(1000), id(n));
        let list = format!(r#"{{"name":"L","items":[{}]}}"#, (0..2000).map(item).collect::<Vec<_>>().join(","));
        let r = json(&format!(r#"{{"playlists":[{}]}}"#, vec![list; 6].join(","))).unwrap();
        let songs: Vec<&Wanted> = r.lists.iter().flat_map(|l| &l.songs).collect();
        assert!(songs.iter().all(|w| w.title.chars().count() == 200 && w.artist.chars().count() == 200));
        let text: usize = songs.iter().map(|w| w.title.len() + w.artist.len() + w.track.as_ref().unwrap().id.len()).sum();
        assert!(text <= MAX_TEXT && text > MAX_TEXT - 2000 && songs.len() + r.skipped == 12_000, "{text}");
    }

    /// Files for one test, gone afterwards.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("tp-bring-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn put(&self, n: &str, b: &[u8]) -> PathBuf {
            std::fs::write(self.0.join(n), b).unwrap();
            self.0.join(n)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn other(p: &Path) -> Result<playlist::Import, String> {
        playlist::import(&std::fs::read(p).unwrap(), &p.file_name().unwrap().to_string_lossy())
    }

    #[test]
    fn files_on_the_disk() {
        let d = Dir::new("disk");
        let read = |n: &str, b: &[u8]| {
            let (o, p) = (Out::new(&GO), d.put(n, b));
            o.read(&p).map(|known| known.then(|| o.done()))
        };
        assert_eq!(read("Playlist1 (2).json", playlists().as_bytes()).unwrap().unwrap().lists.len(), 1);
        assert_eq!(read("a.ZIP", &zip(&[("YourLibrary.json", library().as_bytes())], 8)).unwrap().unwrap().lists[0].name, LIKED);
        for (n, stem) in [("road_trip (1).csv", "road trip"), ("liked.csv", LIKED), ("Liked_Songs_.csv", LIKED), ("mix_(2).csv", "mix (2)")] {
            assert_eq!(read(n, format!("{EXPORTIFY}{}", row(1)).as_bytes()).unwrap().unwrap().lists[0].name, stem);
        }
        let own = playlist::export(&playlist::Playlist { id: 1, name: "x".into(), tracks: vec![track(1)], from: None }, playlist::Format::Csv);
        for (n, b) in [("own.json", &br#"{"termiplay":1,"name":"x","tracks":[{"service":"YouTube","id":"a"}]}"#[..]), ("odd.json", b"[1]"), ("cut.json", b"{\"playlists\":[{"), ("x.csv", b"Title\na"), ("own.csv", own.as_bytes())] {
            assert!(read(n, b).unwrap().is_none(), "{n} is for the other reader");
        }
        assert!(read("b.zip", b"no").is_err() && Out::new(&GO).read(&d.0.join("gone.zip")).is_err());
    }

    #[test]
    fn files_without_playlists_are_counted() {
        let d = Dir::new("many");
        let mut v = vec![d.put("Userdata.json", b"{\"username\":\"x\"}"), d.put("StreamingHistory_music_0.json", b"[{\"msPlayed\":1}]"), d.put("broken.zip", b"no")];
        assert_eq!(read_all(&v, &GO, &other).unwrap_err(), "There are no playlists in these files.");
        assert!(read_all(&v[..1], &GO, &other).unwrap_err().contains("isn't a playlist"), "of one file the reason is told");
        v.push(d.put("Playlist1.json", playlists().as_bytes()));
        v.extend((0..60).map(|i| d.put(&format!("Other{i}.json"), b"[]")));
        v.push(d.put("YourLibrary.json", library().as_bytes()));
        v.push(d.put("mine.txt", b"Band - Song"));
        let r = read_all(&v, &GO, &other).unwrap();
        assert_eq!((r.lists.len(), r.files, r.ordinary), (3, 63, true), "the last ones are beyond the 50th");
        let many = vec![v[0].clone(); MAX_FILES + 7];
        assert_eq!(read_all(&[&v[3..4], &many].concat(), &GO, &other).unwrap().files, MAX_FILES + 7);
        assert_eq!(read_all(&v, &AtomicBool::new(true), &other).unwrap_err(), STOPPED);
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
        let mut r = from_links(pasted(vec![id(1), id(2), id(3)], [track(2)].iter()), 0);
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
        let many = || from_links(pasted((0..30).map(id).collect(), [].iter()), 0);
        for refusal in ["The server answered 429.", "The server answered 403.", "The server answered 503.", "Spotify is busy with too many requests. Try again in a minute.", "Spotify didn't allow this."] {
            asked.store(0, Relaxed);
            // The eleventh is refused while the two beside it are answered.
            let b = look(many(), &GO, &|t| {
                asked.fetch_add(1, Relaxed);
                if *t.id == *id(10) { Err(refusal.into()) } else { named(t) }
            }, &|_| Ok(vec![])).unwrap();
            assert_eq!((b.lists[0].1.len(), b.missing, asked.load(Relaxed)), (11, 0, 12), "{refusal}");
            assert!(b.note.contains("Spotify answers no more") && b.open.len() == 19 && b.open[0] == id(10), "{}", b.note);
        }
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
        let b = look(from_links(pasted((0..30).map(id).collect(), [].iter()), 0), &stop, &|t| {
            stop.store(true, Relaxed);
            named(t)
        }, &|_| Ok(vec![])).unwrap();
        assert!(b.lists[0].1.len() == AT_ONCE && b.missing == 0 && b.note.starts_with("Stopped."));
    }

    /// Links to YouTube in a text file are asked for like the others.
    #[test]
    fn bare_youtube_links_are_looked_up() {
        let t = |i: &str| Wanted { title: String::new(), artist: String::new(), secs: 0, track: Some(Track { service: Service::YouTube, id: i.into(), title: "".into(), artist: "".into(), secs: 0, cover: None }) };
        let r = Found { lists: vec![List { name: "A".into(), songs: vec![t("aaaaaaaaaaa"), t("bbbbbbbbbbb")] }], ..Default::default() };
        let asked = AtomicUsize::new(0);
        let b = look(r, &GO, &|t| {
            asked.fetch_add(1, Relaxed);
            if t.id.starts_with('a') { named(t) } else { Err("YouTube doesn't have this song, or it is private.".into()) }
        }, &|_| Ok(vec![])).unwrap();
        assert_eq!((b.lists[0].1.len(), b.missing, b.note.as_str(), asked.load(Relaxed)), (1, 1, "", 2));
    }

    fn songs(name: &str, v: std::ops::Range<usize>) -> (String, Vec<Track>) {
        (name.to_string(), v.map(track).collect())
    }

    fn sizes(own: &Playlists) -> Vec<(&str, usize)> {
        own.all.iter().map(|p| (p.name.as_str(), p.tracks.len())).collect()
    }

    #[test]
    fn playlists_of_the_user_are_never_touched() {
        let mut own = Playlists::default();
        for (name, v) in [("Chill", 0..5), ("Summer 2024", 20..30), ("Favs", 40..60)] {
            let id = own.create(name);
            own.add_all(id, &songs("", v).1);
        }
        keep(&mut own, bring(vec![songs("Chill", 4..304), songs("Summer", 20..32)], false));
        keep(&mut own, bring(vec![songs(PASTED, 40..237)], true));
        assert_eq!(sizes(&own), [("Chill", 5), ("Summer 2024", 10), ("Favs", 20), ("Chill 2", 300), ("Summer", 12), (PASTED, 197)]);
    }

    #[test]
    fn once_more_adds_only_what_is_new() {
        let mut own = Playlists::default();
        let all = || bring(vec![songs("Rock", 0..3), songs("Rock", 10..12), songs("Jazz", 20..22)], false);
        let k = keep(&mut own, all());
        assert_eq!((k.made.len(), k.songs), (3, 7));
        // Its name here may change; the name there counts.
        own.rename(k.made[2], "Evenings");
        assert_eq!(keep(&mut own, all()), Kept::default());
        // The most songs in common decide, in whatever order they come.
        let k = keep(&mut own, bring(vec![songs("rock", 2..14), songs("Rock", 0..4), songs("Jazz", 20..23)], false));
        assert_eq!((k.made.len(), k.songs), (0, 10 + 1 + 1));
        assert_eq!(sizes(&own), [("Rock", 4), ("Rock 2", 12), ("Evenings", 3)]);
        // The mark is kept in the file, and older files have none.
        let read: Playlists = serde_json::from_str(&serde_json::to_string(&own).unwrap()).unwrap();
        assert_eq!(read.all, own.all);
        let old: Playlists = serde_json::from_str(r#"{"all":[{"id":1,"name":"x","tracks":[]}]}"#).unwrap();
        assert!(old.all[0].from.is_none() && !serde_json::to_string(&old).unwrap().contains("from"));
    }

    #[test]
    fn songs_that_were_taken_out_stay_out() {
        let mut own = Playlists::default();
        let id = keep(&mut own, bring(vec![songs("A", 0..4)], false)).made[0];
        own.drop_song(id, 1);
        let (at, t) = (0, own.drop_song(id, 0).unwrap());
        let k = keep(&mut own, bring(vec![songs("A", 0..5)], false));
        assert_eq!((k.songs, own.get(id).unwrap().tracks.len()), (1, 3));
        // Undo makes it an ordinary song again.
        assert!(own.put_back(id, at, t));
        own.take_out(id, &[track(0)]);
        assert_eq!(keep(&mut own, bring(vec![songs("A", 0..5)], false)).songs, 1);
        let m = own.get(id).unwrap().from.clone().unwrap();
        assert_eq!(m.gone.len(), 1);
        let id = keep(&mut own, bring(vec![songs("Long", 0..3000)], false)).made[0];
        (0..3000).for_each(|_| drop(own.drop_song(id, 0)));
        assert_eq!(own.get(id).unwrap().from.as_ref().unwrap().gone.len(), 1000, "it stays small");
    }

    #[test]
    fn the_same_paste_is_known_again() {
        let mut own = Playlists::default();
        let paste = |own: &mut Playlists, v| keep(own, bring(vec![songs(PASTED, v)], true));
        let id = paste(&mut own, 0..20).made[0];
        own.rename(id, "Summer");
        assert_eq!(paste(&mut own, 0..25).added[0].1.len(), 5, "under its new name too");
        assert_eq!(paste(&mut own, 0..4).made.len(), 1, "a few songs of a long playlist are a playlist of their own");
        assert_eq!(paste(&mut own, 20..60).made.len(), 1, "another playlist with some of the same songs");
        assert_eq!(paste(&mut own, 100..110).made.len(), 1);
        assert_eq!(keep(&mut own, bring(vec![songs("Summer", 0..25)], false)).made.len(), 1, "a file is no paste");
    }

    #[test]
    fn a_stopped_paste_goes_on_in_the_same_playlist() {
        let mut own = Playlists::default();
        let part = |v: std::ops::Range<usize>| Brought { open: (v.end..100).take(MAX_OPEN).map(id).collect(), ..bring(vec![songs(PASTED, v)], true) };
        let made = keep(&mut own, part(0..20)).made[0];
        assert_eq!(keep(&mut own, part(0..60)).added, [(made, songs("", 20..60).1)]);
        assert_eq!(keep(&mut own, part(0..100)).added.len(), 1);
        assert!(own.get(made).unwrap().from.as_ref().unwrap().open.is_empty());
    }

    #[test]
    fn a_file_fills_in_what_links_do_not_tell() {
        let mut own = Playlists::default();
        let bare = |n| Track { artist: "".into(), ..track(n) };
        keep(&mut own, bring(vec![(PASTED.into(), vec![bare(1), bare(2)])], true));
        let mine = own.create("Mine");
        own.add(mine, &bare(1));
        let k = keep(&mut own, bring(vec![("Zip".into(), vec![Track { secs: 200, ..track(1) }])], false));
        assert_eq!(k.filled, 1);
        let t = &own.all[0].tracks;
        assert_eq!((&*t[0].artist, t[0].secs, &*t[1].artist, &*own.get(mine).unwrap().tracks[0].artist), ("Band", 200, "", ""));
        // What is known is never written over, and nothing known isn't news.
        assert_eq!(keep(&mut own, bring(vec![("Zip".into(), vec![bare(1)])], false)), Kept::default());
        assert_eq!(&*own.all[0].tracks[0].artist, "Band");
    }

    #[test]
    fn many_playlists_with_the_same_songs_are_quick() {
        let all = || bring((0..MAX_LISTS).map(|_| songs("Mix", 0..60)).collect(), false);
        let took = (0..3).map(|_| {
            let (mut own, t) = (Playlists::default(), std::time::Instant::now());
            assert_eq!(keep(&mut own, all()).made.len(), MAX_LISTS);
            assert_eq!(keep(&mut own, all()), Kept::default());
            t.elapsed()
        }).min().unwrap();
        println!("{took:?}");
        assert!(took < Duration::from_millis(700) * (if std::env::var_os("CI").is_some() { 5 } else { 1 }), "{took:?}");
    }

    #[test]
    fn many_playlists_of_one_name_are_quick() {
        let all = || bring((0..MAX_LISTS).map(|n| songs("Mix", n * 60..n * 60 + 60)).collect(), false);
        // The best of three, because the PC may be busy with something else.
        let took = (0..3).map(|_| {
            let (mut own, t) = (Playlists::default(), std::time::Instant::now());
            assert_eq!(keep(&mut own, all()).made.len(), MAX_LISTS);
            assert_eq!(keep(&mut own, all()), Kept::default());
            let id = own.all[0].id;
            own.add_all(id, &songs("", 0..20_000).1);
            own.take_out(id, &songs("", 0..20_000).1);
            assert!(own.all[0].tracks.is_empty());
            t.elapsed()
        }).min().unwrap();
        println!("{took:?}");
        assert!(took < Duration::from_secs(1) * (if std::env::var_os("CI").is_some() { 5 } else { 1 }), "{took:?}");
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
        assert_eq!(keep(&mut own, bring(b.lists.clone(), false)).songs, MAX_ALL);
        println!("kept: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        assert_eq!(keep(&mut own, bring(b.lists, false)), Kept::default());
        println!("once more: {:?}, {} MB", t.elapsed(), crate::win::memory_mb());
        drop(own);
        // The worst that fits into a small zip: long texts, as many as there may be.
        let item = |n: usize| format!(r#"{{"track":{{"trackName":"{}","artistName":"{}","trackUri":"{}"}}}}"#, "😀".repeat(500), "😀".repeat(500), id(n));
        let text = (0..14_000).map(|n| (if n == 0 { r#"{"playlists":[{"items":["# } else if n % 4000 == 0 { r#"]},{"items":["# } else { "," }).to_string() + &item(n));
        let z = zip_of(&[("Playlist1.json", &pack(text.chain(std::iter::once("]}]}".into())).map(String::into_bytes)))], false);
        let (size, before) = (z.len() >> 10, crate::win::memory_mb());
        let r = unzip(z).unwrap();
        println!("hostile zip of {size} KB: {before} to {} MB, {} songs", crate::win::memory_mb(), r.lists.iter().map(|l| l.songs.len()).sum::<usize>());
    }

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_titles() {
        let songs = ["2IZZqH4K02UIYg5EohpNHF", "0eEgMbSzOHmkOeVuNC3E0k", "0cgyeBU54kjmI54TflMANg"].map(|i| format!("spotify:track:{i}")).to_vec();
        let t = std::time::Instant::now();
        let b = find(from_links(pasted(songs, [].iter()), 0), true, &Ask { stop: &AtomicBool::new(false), tell: &|_| (), title: &title, search: &|_| Ok(vec![]), rest: Duration::from_millis(150) }).unwrap();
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
