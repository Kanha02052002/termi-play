//! The user's own playlists: keeping them, writing them to files, reading them from files, and finding their songs on the other service.
use crate::model::{Service, Track};
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};

/// The largest file that is read. Check the size on disk first, so that a huge file never gets into memory.
pub const MAX_FILE: u64 = 20 << 20;
pub const MAX_SONGS: usize = 5000;
const MAX_NAME: usize = 60;
/// Longest title or artist kept from a file, in characters.
const MAX_TEXT: usize = 200;
/// A damaged table could otherwise fill the memory with cells.
const MAX_CELLS: usize = 256;
const MAX_CELL: usize = 8192;
const NEW_NAME: &str = "New playlist";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u64,
    pub name: String,
    /// May come from either service.
    pub tracks: Vec<Track>,
    /// Where it was brought in from. Only such a playlist is ever added to by an import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Mark>,
}

/// Remembers an import, so that the next one of the same playlist finds it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// The name it has where it comes from.
    pub name: String,
    /// Made from copied links, which have no name.
    pub pasted: bool,
    /// Songs that the user took out; they stay out.
    pub gone: Vec<std::sync::Arc<str>>,
    /// A few of the links that weren't looked up yet when it was stopped.
    pub open: Vec<String>,
}

impl Mark {
    fn took_out(&mut self, id: &std::sync::Arc<str>) {
        self.gone.retain(|g| g != id);
        self.gone.push(id.clone());
        let over = self.gone.len().saturating_sub(MAX_GONE);
        self.gone.drain(..over);
    }
}

/// More songs than this that were taken out aren't remembered; the oldest are forgotten first.
const MAX_GONE: usize = 1000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlists {
    pub all: Vec<Playlist>,
}

/// The last id given out. Without it, a new playlist could take the id of a removed one that an undo then brings back.
static LAST: AtomicU64 = AtomicU64::new(0);

impl Playlists {
    /// Makes an empty playlist at the end and returns its id. The name may get a number so that no two are the same.
    pub fn create(&mut self, name: &str) -> u64 {
        let (id, name) = (self.new_id(), self.free_name(name, None));
        self.all.push(Playlist { id, name, tracks: Vec::new(), from: None });
        id
    }

    /// The names in use, for `create_among`.
    pub fn names(&self) -> std::collections::HashSet<String> {
        self.all.iter().map(|p| p.name.to_lowercase()).collect()
    }

    /// `create` for many at once: it looks the names up in `used`, and puts the new one there.
    pub fn create_among(&mut self, name: &str, used: &mut std::collections::HashSet<String>) -> u64 {
        let (id, name) = (self.new_id(), numbered(name, |n| used.contains(&n.to_lowercase())));
        used.insert(name.to_lowercase());
        self.all.push(Playlist { id, name, tracks: Vec::new(), from: None });
        id
    }

    /// An empty name changes nothing.
    pub fn rename(&mut self, id: u64, name: &str) -> bool {
        if tidy_name(name).is_empty() || self.get(id).is_none() {
            return false;
        }
        let name = self.free_name(name, Some(id));
        self.get_mut(id).map(|p| p.name = name).is_some()
    }

    /// The place and the playlist, for undo.
    pub fn remove(&mut self, id: u64) -> Option<(usize, Playlist)> {
        let at = self.all.iter().position(|p| p.id == id)?;
        Some((at, self.all.remove(at)))
    }

    pub fn restore(&mut self, at: usize, mut p: Playlist) {
        if self.get(p.id).is_some() {
            p.id = self.new_id();
        }
        if self.taken(&p.name, None) {
            p.name = self.free_name(&p.name, None);
        }
        self.all.insert(at.min(self.all.len()), p);
    }

    pub fn get(&self, id: u64) -> Option<&Playlist> {
        self.all.iter().find(|p| p.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Playlist> {
        self.all.iter_mut().find(|p| p.id == id)
    }

    /// False when the song is already in there.
    pub fn add(&mut self, id: u64, t: &Track) -> bool {
        let Some(p) = self.get_mut(id).filter(|p| !p.tracks.contains(t)) else { return false };
        p.tracks.push(t.clone());
        true
    }

    /// The same for many songs at once. Returns those that weren't in it yet.
    pub fn add_all(&mut self, id: u64, songs: &[Track]) -> Vec<Track> {
        let Some(p) = self.get_mut(id) else { return Vec::new() };
        let mut has: std::collections::HashSet<(&str, std::sync::Arc<str>)> = p.tracks.iter().map(|t| (t.service.name(), t.id.clone())).collect();
        let new: Vec<Track> = songs.iter().filter(|t| has.insert((t.service.name(), t.id.clone()))).cloned().collect();
        p.tracks.extend(new.iter().cloned());
        new
    }

    /// Take these songs out again, for undo.
    pub fn take_out(&mut self, id: u64, songs: &[Track]) {
        if let Some(p) = self.get_mut(id) {
            let out: std::collections::HashSet<(&str, &str)> = songs.iter().map(|t| (t.service.name(), &*t.id)).collect();
            p.tracks.retain(|t| !out.contains(&(t.service.name(), &*t.id)));
        }
    }

    pub fn drop_song(&mut self, id: u64, at: usize) -> Option<Track> {
        let p = self.get_mut(id)?;
        let t = (at < p.tracks.len()).then(|| p.tracks.remove(at))?;
        if let Some(m) = &mut p.from {
            m.took_out(&t.id);
        }
        Some(t)
    }

    /// These songs gave way to other copies, or are back again. An import mustn't bring back those that aren't there.
    pub fn replaced(&mut self, id: u64, songs: &[Track]) {
        let Some(p) = self.get_mut(id) else { return };
        let Some(m) = &mut p.from else { return };
        for t in songs {
            if p.tracks.contains(t) { m.gone.retain(|g| *g != t.id) } else { m.took_out(&t.id) }
        }
    }

    /// Undo `drop_song`. False when the playlist is gone.
    pub fn put_back(&mut self, id: u64, at: usize, t: Track) -> bool {
        let Some(p) = self.get_mut(id) else { return false };
        if let Some(m) = &mut p.from {
            m.gone.retain(|g| *g != t.id);
        }
        if !p.tracks.contains(&t) {
            p.tracks.insert(at.min(p.tracks.len()), t);
        }
        true
    }

    /// Move a song up or down. Returns its new place, or None when there is no such place.
    pub fn shift(&mut self, id: u64, at: usize, by: isize) -> Option<usize> {
        let tracks = &mut self.get_mut(id)?.tracks;
        let to = at.checked_add_signed(by).filter(|&to| to < tracks.len() && at < tracks.len())?;
        let t = tracks.remove(at);
        tracks.insert(to, t);
        Some(to)
    }

    pub(crate) fn new_id(&self) -> u64 {
        // Two open windows must not give out the same number, so it holds the time and the process, not a count.
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_millis() as u64);
        let id = ((ms & 0xff_ffff_ffff) << 22) | (std::process::id() as u64 >> 2 & 0x3fff) << 8;
        let mut last = LAST.load(Ordering::Relaxed);
        loop {
            let id = id.max(last + 1);
            match LAST.compare_exchange(last, id, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) if self.get(id).is_none() => return id,
                Ok(_) => last = id,
                Err(l) => last = l,
            }
        }
    }

    /// Capitals don't count, because they don't in Windows file names either.
    fn taken(&self, name: &str, except: Option<u64>) -> bool {
        let name = name.to_lowercase();
        self.all.iter().any(|p| Some(p.id) != except && p.name.to_lowercase() == name)
    }

    fn free_name(&self, name: &str, except: Option<u64>) -> String {
        numbered(name, |n| self.taken(n, except))
    }
}

/// The name, with a number behind it when it is taken.
pub(crate) fn numbered(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let name = Some(tidy_name(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| NEW_NAME.into());
    if !taken(&name) {
        return name;
    }
    (2u64..).map(|n| {
        let end = format!(" {n}");
        format!("{}{end}", first_chars(&name, MAX_NAME - end.len()).trim_end())
    }).find(|n| !taken(n)).unwrap_or(name)
}

pub(crate) fn first_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// Characters that can't be seen. Those that turn the direction of text around can make a file look like another kind of file.
fn unseen(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Joiners matter inside emoji and some scripts, but not at the ends.
fn joins(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

pub(crate) fn tidy_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !unseen(*c)).collect();
    first_chars(s.trim_matches(|c: char| c.is_whitespace() || joins(c)), MAX_NAME).trim_end().to_string()
}

// ---- writing files ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Json,
    M3u8,
    Csv,
}

#[derive(Serialize)]
struct Written<'a> {
    termiplay: u64,
    name: &'a str,
    tracks: &'a [Track],
}

const VERSION: u64 = 1;
/// Our own column. It also tells our files from Exportify's, which write commas inside artist names as "\,".
const PAGE_COLUMN: &str = "Page Address";

pub fn export(p: &Playlist, f: Format) -> String {
    match f {
        Format::Json => serde_json::to_string_pretty(&Written { termiplay: VERSION, name: &p.name, tracks: &p.tracks }).unwrap_or_default(),
        Format::M3u8 => {
            let mut s = format!("#EXTM3U\n#PLAYLIST:{}\n", one_line(&p.name));
            for t in &p.tracks {
                let (artist, title) = (one_line(&t.artist), one_line(&t.title));
                let both = format!("{artist} - {title}");
                s += &format!("#EXTINF:{},{both}\n", t.secs);
                // An artist with a dash: say where the name ends.
                if artist_title(&both) != Some((&artist, &title)) {
                    s += &format!("#EXTART:{artist}\n");
                }
                s += &page(t);
                s.push('\n');
            }
            s
        }
        Format::Csv => {
            // Excel needs the mark at the start to read other alphabets correctly.
            let mut s = format!("\u{feff}Track URI,Track Name,Artist Name(s),Album Name,Track Duration (ms),{PAGE_COLUMN}\r\n");
            for t in &p.tracks {
                let uri = if t.service == Service::Spotify { &*t.id } else { "" };
                s += &format!("{},{},{},,{},{}\r\n", cell(uri), cell(&t.title), cell(&t.artist), u64::from(t.secs) * 1000, cell(&page(t)));
            }
            s
        }
    }
}

fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Would a spreadsheet run a cell that starts like this? Quotes don't count, since they may be taken as the cell's own.
fn runs(s: &str) -> bool {
    s.trim_start_matches(['\'', '"', ' ']).starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
}

/// The places where a cell may start: a spreadsheet set to another separator also divides inside our cells.
fn starts(s: &str) -> impl Iterator<Item = &str> {
    s.split_inclusive([';', '\t', '\r', '\n'])
}

/// Puts an apostrophe before everything a spreadsheet would run.
fn guard(s: &str) -> String {
    starts(s).fold(String::new(), |mut out, part| {
        if runs(part) {
            out.push('\'');
        }
        out + part
    })
}

/// Takes the apostrophes of `guard` away again.
fn unguard(s: &str) -> String {
    starts(s).map(|part| part.strip_prefix('\'').filter(|_| runs(part)).unwrap_or(part)).collect()
}

fn cell(s: &str) -> String {
    let s = guard(s);
    if s.contains(['"', ',', ';', '\t', '\r', '\n']) || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// A name that Windows accepts and that can't lead out of the chosen folder.
pub fn file_name(p: &Playlist, f: Format) -> String {
    let s: String = p.name.chars().filter(|c| !unseen(*c)).map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let edge = |c: char| c == '.' || c.is_whitespace() || joins(c);
    let mut s = first_chars(s.trim_matches(edge), MAX_NAME).trim_end_matches(edge).to_string();
    if s.is_empty() {
        s = "Playlist".into();
    }
    // Windows keeps these names for devices, whatever follows the first dot.
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|d| stem.strip_prefix(d).is_some_and(|n| n.chars().count() == 1 && n.contains(|c: char| c.is_ascii_digit() || "¹²³".contains(c))));
    if numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        s.insert(0, '_');
    }
    s + match f {
        Format::Json => ".json",
        Format::M3u8 => ".m3u8",
        Format::Csv => ".csv",
    }
}

const SPOTIFY: &str = "spotify:track:";

/// https address of the song.
pub fn page(t: &Track) -> String {
    match t.service {
        Service::YouTube => format!("https://music.youtube.com/watch?v={}", t.id),
        Service::Spotify => format!("https://open.spotify.com/track/{}", t.id.strip_prefix(SPOTIFY).unwrap_or(&t.id)),
        Service::Local => t.id.to_string(),
        Service::Apple => crate::apple::page(t),
        Service::Podcast => String::new(),
    }
}

// ---- reading files ----

/// A song from a file. `track` is set when the file names it exactly; otherwise it must be searched for.
/// The title is empty when the file held only an address, so the service has to be asked for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub title: String,
    pub artist: String,
    pub secs: u32,
    pub track: Option<Track>,
}

#[derive(Debug)]
pub struct Import {
    pub name: String,
    pub songs: Vec<Wanted>,
    /// Lines that weren't a song, and songs beyond the limit.
    pub skipped: usize,
}

impl Import {
    fn push(&mut self, w: Option<Wanted>) {
        match w {
            Some(w) if self.songs.len() < MAX_SONGS => self.songs.push(w),
            _ => self.skipped += 1,
        }
    }
}

impl Wanted {
    /// None when there is nothing to find the song by.
    pub(crate) fn new(title: &str, artist: &str, secs: u32, id: Option<(Service, String)>) -> Option<Wanted> {
        let (title, artist) = (tidy_text(title), tidy_text(artist));
        if title.trim().is_empty() && id.is_none() {
            return None;
        }
        let track = id.map(|(service, id)| Track { service, id: id.into(), title: title.as_str().into(), artist: artist.as_str().into(), secs, cover: None });
        Some(Wanted { title, artist, secs, track })
    }
}

/// Line breaks stay, since titles may have them. Other control characters could steer the terminal.
fn tidy_text(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')).take(MAX_TEXT).collect()
}

/// Reads a playlist. `file` is the file's name only; it decides the format and the playlist's name.
pub fn import(bytes: &[u8], file: &str) -> Result<Import, String> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(format!("This file is too big to be a playlist; the limit is {} MB.", MAX_FILE >> 20));
    }
    let text = decode(bytes).ok_or("This file isn't a playlist that TermiPlay can read.")?;
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err("This file is empty.".into());
    }
    let file = file.rsplit(['/', '\\']).next().unwrap_or("");
    let (stem, kind) = file.rsplit_once('.').unwrap_or((file, ""));
    let (name, kind) = (tidy_name(stem), kind.to_lowercase());
    let out = Import { name, songs: Vec::new(), skipped: 0 };

    let out = if kind == "json" || (text.trim_start().starts_with('{') && text.contains("\"termiplay\"")) {
        read_json(text, out)?
    } else if kind == "m3u" || kind == "m3u8" || text.trim_start().starts_with("#EXTM3U") {
        read_m3u(text, out)
    } else if let Some((rows, columns)) = table(text, kind == "csv" || kind == "tsv") {
        read_table(rows, &columns, out)
    } else if kind == "csv" && text.lines().next().is_some_and(|l| l.contains([',', ';', '\t'])) {
        return Err("This CSV file needs a first row that names its columns, such as Title and Artist.".into());
    } else {
        read_lines(text, out)
    };
    if out.songs.is_empty() && out.skipped > 0 {
        return Err("No songs were found in this file.".into());
    }
    Ok(out)
}

/// The text of a file, or None when it isn't text. Bytes that aren't UTF-8 are taken as Windows-1252, which older programs write.
fn decode(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let wide = |one: fn([u8; 2]) -> u16| {
        let units = bytes[2..].as_chunks::<2>().0.iter().map(|b| one(*b));
        Cow::Owned(char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect::<String>())
    };
    let text = match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ if bytes.contains(&0) => return None,
        _ => std::str::from_utf8(bytes).map_or_else(
            |_| {
                let mut s = String::with_capacity(bytes.len() + bytes.len() / 8);
                for c in bytes.utf8_chunks() {
                    s += c.valid();
                    s.extend(c.invalid().iter().map(|&b| windows_1252(b)));
                }
                Cow::Owned(s)
            },
            Cow::Borrowed,
        ),
    };
    // A few odd characters are damage; many mean it was never text.
    let odd = text.chars().filter(|&c| matches!(c, '\u{fffd}' | '\u{e000}'..='\u{f8ff}') || (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))).count();
    (!text.contains('\0') && odd * 50 <= text.len() + 400).then_some(text)
}

fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xa0).contains(&b) { HIGH[b as usize - 0x80] } else { b as char }
}

#[derive(Deserialize)]
struct Marker {
    #[serde(default)]
    termiplay: Option<u64>,
}

#[derive(Deserialize)]
struct Read {
    #[serde(default)]
    name: String,
    #[serde(default)]
    tracks: Songs,
}

/// Songs read one at a time, so that a damaged one is counted instead of spoiling the file, and a long list doesn't fill the memory.
#[derive(Default)]
struct Songs {
    good: Vec<Track>,
    bad: usize,
}

/// One value from a list of songs. Anything that isn't expected is read past and never kept, however large it is.
enum Value {
    Text(String),
    Number(u64),
    Song(Box<Track>),
    Other,
}

/// Longest text kept from a song, in characters; cover addresses are the longest.
const MAX_VALUE: usize = 2048;

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Value;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a value")
            }
            fn visit_str<E>(self, s: &str) -> Result<Value, E> {
                Ok(Value::Text(first_chars(s, MAX_VALUE).to_string()))
            }
            fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
                Ok(Value::Number(n))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Value, E> {
                Ok(Value::Other)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Value, E> {
                Ok(Value::Other)
            }
            fn visit_bool<E>(self, _: bool) -> Result<Value, E> {
                Ok(Value::Other)
            }
            fn visit_unit<E>(self) -> Result<Value, E> {
                Ok(Value::Other)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                while a.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Value::Other)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                let (mut service, mut id, mut title, mut artist, mut secs, mut cover) = (None, None, None, None, None, None);
                while let Some(key) = a.next_key::<Value>()? {
                    let Value::Text(key) = key else { continue };
                    if !["service", "id", "title", "artist", "secs", "cover"].contains(&key.as_str()) {
                        a.next_value::<IgnoredAny>()?;
                        continue;
                    }
                    match (key.as_str(), a.next_value()?) {
                        ("service", Value::Text(s)) => service = match s.as_str() {
                            "Spotify" => Some(Service::Spotify),
                            "YouTube" => Some(Service::YouTube),
                            "Local" => Some(Service::Local),
                            "Apple" => Some(Service::Apple),
                            _ => None,
                        },
                        ("id", Value::Text(s)) => id = Some(s),
                        ("title", Value::Text(s)) => title = Some(s),
                        ("artist", Value::Text(s)) => artist = Some(s),
                        ("secs", Value::Number(n)) => secs = u32::try_from(n).ok(),
                        ("cover", Value::Text(s)) => cover = Some(s),
                        _ => {}
                    }
                }
                let (Some(service), Some(id), Some(title), Some(artist), Some(secs)) = (service, id, title, artist, secs) else { return Ok(Value::Other) };
                Ok(Value::Song(Box::new(Track { service, id: id.into(), title: title.into(), artist: artist.into(), secs, cover: cover.map(Into::into) })))
            }
        }
        d.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Songs {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Songs, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Songs;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a list of songs")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Songs, A::Error> {
                let mut s = Songs::default();
                while let Some(x) = a.next_element::<Value>()? {
                    match x {
                        Value::Song(t) if valid_id(t.service, &t.id) && s.good.len() < MAX_SONGS => s.good.push(*t),
                        _ => s.bad += 1,
                    }
                }
                Ok(s)
            }
        }
        d.deserialize_seq(V)
    }
}

fn read_json(text: &str, mut out: Import) -> Result<Import, String> {
    match serde_json::from_str::<Marker>(text) {
        Ok(Marker { termiplay: Some(v) }) if v > VERSION => return Err("This playlist was made by a newer TermiPlay; update TermiPlay to open it.".into()),
        Ok(Marker { termiplay: Some(_) }) => {}
        _ => return Err("This JSON file isn't a playlist from TermiPlay or Spotify, or it is damaged.".into()),
    }
    let r: Read = serde_json::from_str(text).map_err(|_| "This playlist file is damaged.")?;
    let name = tidy_name(&r.name);
    if !name.is_empty() {
        out.name = name;
    }
    out.skipped = r.tracks.bad;
    for t in r.tracks.good {
        let mut w = Wanted::new(&t.title, &t.artist, t.secs, Some((t.service, t.id.to_string())));
        if let Some(t2) = w.as_mut().and_then(|w| w.track.as_mut()) {
            t2.cover = t.cover.filter(|u| cover_host(u));
        }
        out.push(w);
    }
    Ok(out)
}

/// Covers are downloaded, so a file may only name the services' own picture servers.
pub(crate) fn cover_host(u: &str) -> bool {
    let host = u.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#', '\\']).next()).unwrap_or("");
    !u.contains(char::is_control) && ["scdn.co", "spotifycdn.com", "ytimg.com", "googleusercontent.com", "ggpht.com", "mzstatic.com"].iter().any(|d| host.strip_suffix(d).is_some_and(|h| h.ends_with('.') && !h.contains(['@', ':'])))
}

fn read_m3u(text: &str, mut out: Import) -> Import {
    // Title and artist as one text, the artist when it has its own line, and the length of the song whose address comes next.
    let mut next: Option<(String, Option<String>, u32)> = None;
    let song = |next: Option<(String, Option<String>, u32)>, id| {
        let (both, artist, secs) = next.unwrap_or_default();
        let (a, t) = match &artist {
            Some(a) => (a.as_str(), both.strip_prefix(a.as_str()).and_then(|r| r.strip_prefix(" - ")).unwrap_or(&both)),
            None => artist_title(&both).unwrap_or(("", &both)),
        };
        Wanted::new(t.trim(), a.trim(), secs, id)
    };
    for line in text.split(['\n', '\r']) {
        // Kept untrimmed: " - Title" is a song without an artist.
        if let Some(x) = line.trim_start().strip_prefix("#EXTINF:") {
            if next.is_some() {
                out.push(song(next.take(), None));
            }
            let (secs, both) = x.split_once(',').unwrap_or((x, ""));
            let secs = secs.trim().split(|c: char| !c.is_ascii_digit()).next().unwrap_or("").parse().unwrap_or(0);
            next = Some((both.to_string(), None, secs));
        } else if let Some(x) = line.trim().strip_prefix("#PLAYLIST:") {
            let name = tidy_name(x);
            if !name.is_empty() {
                out.name = name;
            }
        } else if let (Some(x), Some(n)) = (line.trim_start().strip_prefix("#EXTART:"), &mut next) {
            n.1 = Some(x.to_string());
        } else if !line.trim().is_empty() && !line.trim_start().starts_with('#') {
            let id = address(line.trim());
            // Players write music files by name; the file's name then says what the song is.
            if id.is_none() && next.is_none() && !line.contains("://") {
                let file = line.trim().rsplit(['/', '\\']).next().unwrap_or("");
                next = Some((file.rsplit_once('.').map_or(file, |f| f.0).to_string(), None, 0));
            }
            out.push(song(next.take(), id));
        }
    }
    if next.is_some() {
        out.push(song(next, None));
    }
    out
}

/// "Artist - Title" as written by people and programs.
fn artist_title(s: &str) -> Option<(&str, &str)> {
    let (at, d) = [" - ", " – ", " — "].iter().filter_map(|d| Some((s.find(d)?, d))).min()?;
    Some((&s[..at], &s[at + d.len()..]))
}

/// One "artist - title" or address in each line. Both in one line is fine too.
fn read_lines(text: &str, mut out: Import) -> Import {
    for line in text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()) {
        let found = line.split_whitespace().find_map(|w| Some((w, address(w)?)));
        let rest = found.as_ref().map_or(Cow::Borrowed(line), |(w, _)| Cow::Owned(line.replacen(w, "", 1)));
        // "12. Artist - Title"
        let numbered = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = if numbered.len() < rest.len() { numbered.strip_prefix(". ").or_else(|| numbered.strip_prefix(") ")).unwrap_or(&rest) } else { &rest };
        out.push(match (artist_title(rest), found) {
            (Some((a, t)), f) if !t.trim().is_empty() => Wanted::new(t.trim(), a.trim(), 0, f.map(|f| f.1)),
            (_, Some((_, id))) => Wanted::new(rest.trim(), "", 0, Some(id)),
            _ => None,
        });
    }
    out
}

fn valid_id(s: Service, id: &str) -> bool {
    match s {
        Service::Spotify => id.strip_prefix(SPOTIFY).is_some_and(|i| i.len() == 22 && i.bytes().all(|b| b.is_ascii_alphanumeric())),
        Service::YouTube => id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        // Only music on this PC's own drives: a playlist from somebody else must not make Windows log in to another computer.
        Service::Local => id.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && id[1..].starts_with(":\\") && crate::local::is_music(std::path::Path::new(id)),
        Service::Apple => crate::apple::valid_id(id),
        // Playlists are for songs.
        Service::Podcast => false,
    }
}

fn exact(s: Service, id: &str) -> Option<(Service, String)> {
    let id = if s == Service::Spotify && !id.starts_with(SPOTIFY) { format!("{SPOTIFY}{id}") } else { id.to_string() };
    valid_id(s, &id).then_some((s, id))
}

/// The song an address names. Only the id is kept, so nothing else in the address is ever opened.
fn address(a: &str) -> Option<(Service, String)> {
    if a.starts_with(SPOTIFY) {
        return exact(Service::Spotify, a);
    }
    let rest = a.split_once("://").map_or(Some(a), |(s, r)| (s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http")).then_some(r))?;
    let (host, rest) = rest.split_once('/')?;
    let (path, query) = rest.split_once(['?', '#']).unwrap_or((rest, ""));
    let mut parts = path.split('/');
    match host.to_ascii_lowercase().as_str() {
        "open.spotify.com" | "play.spotify.com" => {
            // Shared links may name a language first: /intl-de/track/...
            let first = parts.find(|p| !p.starts_with("intl-") && *p != "embed")?;
            (first == "track").then(|| exact(Service::Spotify, parts.next()?))?
        }
        "youtu.be" => exact(Service::YouTube, parts.next()?),
        "www.youtube.com" | "youtube.com" | "m.youtube.com" | "music.youtube.com" | "www.youtube-nocookie.com" => match parts.next()? {
            "watch" => exact(Service::YouTube, query.split(['&', '#']).find_map(|q| q.strip_prefix("v="))?),
            "shorts" | "live" | "embed" | "v" => exact(Service::YouTube, parts.next()?),
            _ => None,
        },
        _ => None,
    }
}

// ---- tables ----

struct Rows<'a> {
    rest: &'a str,
    sep: char,
}

impl Iterator for Rows<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        if self.rest.is_empty() {
            return None;
        }
        let mut row = Vec::new();
        loop {
            let mut cell = String::new();
            if let Some((text, rest)) = quoted(self.rest.trim_start_matches(' ')) {
                (cell, self.rest) = (text, rest);
            }
            let end = self.rest.find([self.sep, '\n', '\r']).unwrap_or(self.rest.len());
            if cell.len() < MAX_CELL {
                cell += first_chars(&self.rest[..end], MAX_CELL);
            }
            if row.len() < MAX_CELLS {
                row.push(cell);
            }
            let stop = &self.rest[end..];
            if let Some(r) = stop.strip_prefix(self.sep) {
                self.rest = r;
                continue;
            }
            self.rest = stop.strip_prefix("\r\n").or_else(|| stop.strip_prefix(['\n', '\r'])).unwrap_or("");
            return Some(row);
        }
    }
}

/// A cell in quotes and what follows it. None when the quote never ends: then it is an ordinary character, and the lines below aren't lost.
fn quoted(s: &str) -> Option<(String, &str)> {
    let mut rest = s.strip_prefix('"')?;
    let mut cell = String::new();
    loop {
        let end = rest.find('"')?;
        if cell.len() < MAX_CELL {
            cell += first_chars(&rest[..end], MAX_CELL);
        }
        rest = &rest[end + 1..];
        match rest.strip_prefix('"') {
            Some(r) => {
                cell.push('"');
                rest = r;
            }
            None => return Some((cell, rest)),
        }
    }
}

/// Which cell holds what.
#[derive(Default)]
struct Columns {
    title: Option<usize>,
    artist: Option<usize>,
    length: Option<(usize, bool)>,
    playlist: Option<usize>,
    platform: Option<usize>,
    /// Cells that may name the song exactly, and the service when the column says it.
    ids: Vec<(usize, Option<Service>)>,
    ours: bool,
}

impl Columns {
    fn of(head: &[String]) -> Columns {
        let head: Vec<String> = head.iter().map(|h| h.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()).collect();
        // The first name in the list that the file has, so that the surest name wins.
        let find = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
        let ids = [
            ("trackuri", None),
            ("spotifyuri", None),
            ("pageaddress", None),
            ("spotifyid", Some(Service::Spotify)),
            ("spotifytrackid", Some(Service::Spotify)),
            ("youtubemusicid", Some(Service::YouTube)),
            ("youtubeid", Some(Service::YouTube)),
            ("videoid", Some(Service::YouTube)),
            ("trackid", None),
            ("uri", None),
            ("url", None),
            ("trackurl", None),
            ("link", None),
            ("address", None),
        ];
        Columns {
            title: find(&["trackname", "tracktitle", "songname", "songtitle", "title", "song", "track", "name"]),
            artist: find(&["artistnames", "artistname", "trackartists", "trackartist", "artists", "artist"]),
            length: find(&["trackdurationms", "durationms"]).map(|i| (i, true)).or_else(|| find(&["duration", "trackduration", "length", "time", "seconds"]).map(|i| (i, false))),
            playlist: find(&["playlistname", "playlist"]),
            platform: find(&["platform", "service", "source"]),
            ids: ids.iter().filter_map(|(n, s)| Some((find(&[n])?, *s))).collect(),
            ours: find(&["pageaddress"]).is_some(),
        }
    }

    fn known(&self) -> usize {
        self.ids.len() + [self.title, self.artist, self.length.map(|l| l.0)].iter().flatten().count()
    }
}

/// The rows below the heading, when the text starts with a heading that names songs. `sure`: the file's name says it is a table.
fn table(text: &str, sure: bool) -> Option<(Rows<'_>, Columns)> {
    // Excel's own hint about the separator.
    let text = if text.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("sep=")) { text.split_once('\n')?.1 } else { text };
    let text = text.trim_start();
    let (rows, c) = [',', ';', '\t'].into_iter().filter_map(|sep| {
        let mut rows = Rows { rest: text, sep };
        let c = Columns::of(&rows.next()?);
        Some((rows, c))
    }).reduce(|a, b| if b.1.known() > a.1.known() { b } else { a })?;
    let good = if sure { c.title.is_some() || !c.ids.is_empty() } else { c.known() > 1 && c.title.is_some() };
    good.then_some((rows, c))
}

fn read_table(rows: Rows, c: &Columns, mut out: Import) -> Import {
    // TuneMyMusic names the playlist in each row. Only when all agree is it the name of this one.
    let (mut name, mut same) = (None, true);
    for row in rows {
        if row.iter().all(|x| x.trim().is_empty()) {
            continue;
        }
        let at = |i: Option<usize>| {
            let s = i.and_then(|i| row.get(i)).map_or("", String::as_str);
            if c.ours { Cow::Owned(unguard(s)) } else { Cow::Borrowed(s.trim()) }
        };
        let platform = match at(c.platform).to_lowercase() {
            p if p.contains("spotify") => Some(Service::Spotify),
            p if p.contains("youtube") => Some(Service::YouTube),
            _ => None,
        };
        let id = c.ids.iter().find_map(|&(i, s)| {
            let x = at(Some(i));
            address(x.trim()).or_else(|| exact(s.or(platform)?, x.trim()))
        });
        let (mut title, mut artist) = (at(c.title), at(c.artist));
        if c.artist.is_none() {
            if let Some((a, t)) = artist_title(&title).map(|(a, t)| (a.to_string(), t.to_string())) {
                (artist, title) = (a.into(), t.into());
            }
        } else if !c.ours && artist.contains("\\,") {
            artist = artist.replace("\\,", ",").into();
        }
        let secs = c.length.map_or(0, |(i, ms)| seconds(&at(Some(i)), ms));
        let list = at(c.playlist);
        if !list.is_empty() {
            same &= name.as_deref().is_none_or(|n| n == &*list);
            name.get_or_insert_with(|| list.to_string());
        }
        out.push(Wanted::new(&title, &artist, secs, id));
    }
    if let Some(n) = name.map(|n| tidy_name(&n)).filter(|n| same && !n.is_empty()) {
        out.name = n;
    }
    out
}

/// "157", "157s", "2:37", "1:02:03", or thousandths of a second. 0 when it can't be read.
fn seconds(s: &str, ms: bool) -> u32 {
    let s = s.trim().trim_end_matches('s');
    let n = s.split(':').try_fold(0.0, |sum, p| p.trim().parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0).map(|n| sum * 60.0 + n)).unwrap_or(0.0);
    // No song is this many seconds long, so the column must count thousandths.
    (if ms || (n >= 36000.0 && !s.contains(':')) { n / 1000.0 } else { n }).round() as u32
}

// ---- finding the same song on the other service ----

/// Lower case, without punctuation and the accents of Latin letters, with single spaces. In other alphabets the marks make other words, so they stay.
pub(crate) fn plain(s: &str) -> String {
    fold(s, true)
}

/// Punctuation outside the general blocks: Arabic, Hebrew, Armenian, Hindi, Thai, Burmese, Ethiopic and Khmer.
const MARKS: &str = "،؛؟۔־׀׃׳״։।॥๏๚๛၊။፡።፣፤፥፦፧፨។៕៖";

fn fold(s: &str, accents: bool) -> String {
    const ACCENTS: [(&str, &str); 23] = [
        ("àáâãäåāăąǎạảấầẩẫậắằẳẵặ", "a"), ("çćĉċč", "c"), ("ďđð", "d"), ("èéêëēĕėęěẹẻẽếềểễệ", "e"), ("ĝğġģ", "g"), ("ĥħ", "h"), ("ìíîïĩīĭįıǐịỉ", "i"), ("ĵ", "j"), ("ķ", "k"), ("ĺļľŀł", "l"), ("ñńņňŉ", "n"), ("òóôõöøōŏőơǒọỏốồổỗộớờởỡợ", "o"),
        ("ŕŗř", "r"), ("śŝşšș", "s"), ("ţťŧț", "t"), ("ùúûüũūŭůűųưǔụủứừửữự", "u"), ("ŵ", "w"), ("ýÿŷỳỵỷỹ", "y"), ("źżž", "z"), ("æ", "ae"), ("œ", "oe"), ("ß", "ss"), ("þ", "th"),
    ];
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        // Wide letters and digits, as Japanese keyboards make them.
        let c = if matches!(c, '！'..='～') { char::from_u32(c as u32 - 0xfee0).unwrap_or(c) } else { c };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if c == '&' {
            out += " and ";
        } else if c.is_alphanumeric() {
            match ACCENTS.iter().find(|a| accents && a.0.contains(c)) {
                Some(a) => out += a.1,
                None => out.push(c),
            }
        } else if matches!(c, '\'' | '’' | '‘' | '`' | '\u{fe00}'..='\u{fe0f}') || unseen(c) || joins(c) {
            // Left out, without dividing the word.
        } else if matches!(c, '\u{300}'..='\u{36f}') {
            if !accents || !out.ends_with(|l: char| l.is_ascii_alphanumeric()) {
                out.push(c);
            }
        } else if c.is_whitespace() || c < '\u{c0}' || matches!(c, '\u{2000}'..='\u{206f}' | '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}') || MARKS.contains(c) {
            out.push(' ');
        } else if matches!(c, '\u{370}'..='\u{1fff}' | '\u{3099}' | '\u{309a}' | '\u{a66f}'..='\u{abff}' | '\u{11000}'..='\u{11fff}') {
            // Vowel signs, tone marks and the like.
            out.push(c);
        }
        // What is left are emoji and other signs.
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // A title such as "+" or "÷" has only signs.
    if out.is_empty() { s.trim().to_lowercase() } else { out }
}

/// The artists in a name, each without spaces, so that "QueenVEVO", "Queen - Topic" and "Queen" are the same.
pub(crate) fn names(artist: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut add = |words: &[&str]| {
        let words = if words.len() > 1 && words[0] == "the" { &words[1..] } else { words };
        let end = words.iter().rposition(|w| !["official", "topic", "vevo"].contains(w)).map_or(words.len(), |i| i + 1);
        let n = words[..end].concat();
        let n = n.strip_suffix("vevo").filter(|n| !n.is_empty()).unwrap_or(&n).to_string();
        if !n.is_empty() && !all.contains(&n) {
            all.push(n);
        }
    };
    let whole = plain(artist);
    add(&whole.split(' ').collect::<Vec<_>>());
    for part in artist.split([',', ';', '/', '&', '+', '×', '、', '，', '|']).filter(|p| !p.trim().is_empty()) {
        let part = plain(part);
        let words: Vec<&str> = part.split(' ').collect();
        words.split(|w| ["and", "feat", "ft", "featuring", "x", "vs", "with"].contains(w)).filter(|w| !w.is_empty()).for_each(&mut add);
    }
    all
}

/// One part of a title: "Artist - Title (Official Video) | Film" has four.
#[derive(Clone)]
struct Part {
    text: String,
    bracket: bool,
}

fn parts(title: &str) -> Vec<Part> {
    let mut all = Vec::new();
    let (mut from, mut at, mut bracket) = (0, 0, false);
    let mut cut = |from: usize, to: usize, bracket: bool| {
        let text = title[from..to].trim();
        if !text.is_empty() {
            all.push(Part { text: text.to_string(), bracket });
        }
    };
    while let Some(c) = title[at..].chars().next() {
        let between = [" - ", " – ", " — ", " / ", " // "].iter().find(|d| title[at..].starts_with(**d)).map(|d| d.len());
        // Japanese titles often stand in corner brackets, so those only divide.
        let len = between.or_else(|| "()[]{}（）［］【】「」『』|｜".contains(c).then_some(c.len_utf8()));
        if let Some(len) = len {
            cut(from, at, bracket);
            bracket = "([{（［【".contains(c);
            at += len;
            from = at;
        } else {
            at += c.len_utf8();
        }
    }
    cut(from, title.len(), bracket);
    all
}

/// Words that say something about the upload, not about the song.
const UPLOAD: [&str; 20] = ["official", "oficial", "officiel", "lyric", "lyrics", "visualizer", "visualiser", "hd", "hq", "4k", "mv", "remaster", "remastered", "feat", "ft", "featuring", "explicit", "videoclip", "audiovisual", "uncensored"];
const UPLOAD_OTHER: [&str; 5] = ["公式", "歌詞", "オフィシャル", "공식", "가사"];
const SAME_RECORDING: [&str; 10] = ["album version", "original version", "single version", "full version", "video version", "radio edit", "original mix", "full song", "remastered version", "official version"];

/// The part without words about the upload; None when nothing else is in it.
fn core(p: &Part) -> Option<String> {
    let text = plain(&p.text);
    let words: Vec<&str> = text.split(' ').collect();
    if SAME_RECORDING.contains(&text.as_str()) || (text != "music" && words.iter().all(|w| ["music", "video", "audio", "clip", "full"].contains(w))) || UPLOAD_OTHER.iter().any(|w| text.contains(w)) {
        return None;
    }
    if p.bracket {
        return (!["with", "from", "prod"].contains(&words[0]) && !words.iter().any(|w| UPLOAD.contains(w))).then(|| p.text.clone());
    }
    // Without brackets, "Title Official Video" ends where those words begin.
    let raw: Vec<&str> = p.text.split_whitespace().collect();
    match raw.iter().position(|w| UPLOAD.contains(&plain(w).as_str())) {
        None => Some(p.text.clone()),
        Some(0) => None,
        // "2011 Remaster"
        Some(i) => Some(raw[..i].join(" ")).filter(|s| !s.chars().all(|c| c.is_ascii_digit())),
    }
}

/// Words that make it another recording. Both songs must have the same ones. The first ALTERED of them count in the artist's name too.
const KINDS: [&[&str]; 30] = [
    &["karaoke", "カラオケ", "노래방", "卡拉ok", "tribute", "originally performed", "style of"],
    &["cover", "covers", "covered", "カバー", "歌ってみた", "翻唱", "커버"],
    &["instrumental", "instrumentals", "インスト", "伴奏"],
    &["slowed", "daycore", "chopped"],
    &["sped up", "speed up", "spedup", "nightcore"],
    &["8d", "16d", "3d", "9d", "432hz", "528hz"],
    &["reverb", "reverbed"],
    &["bass boosted", "bassboosted", "bass boost", "bass nation", "bassnation"],
    &["reaction", "reactions", "reacts", "reacting", "review"],
    &["hour", "hours", "loop", "loops", "looped"],
    &["lofi", "lo fi", "8 bit", "8bit", "lullaby", "music box"],
    &["live", "ライブ", "라이브", "लाइव"],
    &["remix", "remixed", "rmx", "リミックス", "리믹스", "bootleg", "flip", "rework", "phonk", "hardstyle"],
    &["acoustic", "unplugged", "stripped"],
    &["demo", "rehearsal", "soundcheck"],
    &["version", "ver"],
    &["mix", "megamix", "medley"],
    &["edit", "extended"],
    &["part", "pt"],
    &["reprise"],
    &["mashup"],
    &["acapella", "a cappella", "acappella"],
    &["interlude", "skit"],
    &["intro"],
    &["outro"],
    &["piano", "guitar", "violin", "orchestral", "orchestra"],
    &["tutorial", "lesson", "chords"],
    &["parody"],
    &["teaser", "trailer", "snippet", "preview"],
    &["pitched", "muffled", "distorted"],
];
const ALTERED: usize = 11;
const REMIX: usize = 12;

/// How often each kind is named. Counted, so that "Live Forever (Live)" differs from "Live Forever".
fn kinds(text: &str) -> [usize; KINDS.len()] {
    let words: Vec<&str> = text.split(' ').collect();
    KINDS.map(|k| {
        k.iter().map(|w| {
            if !w.is_ascii() {
                return text.matches(w).count();
            }
            let w: Vec<&str> = w.split(' ').collect();
            words.windows(w.len()).filter(|x| *x == w).count()
        }).sum()
    })
}

/// A title taken apart for comparing. All texts are without spaces.
struct Shape {
    kinds: [usize; KINDS.len()],
    whole: String,
    /// The same with its accents.
    exact: String,
    head: String,
    /// What follows the head, apart from the words in KINDS.
    rest: String,
    /// Something in brackets after the head, and not about the upload.
    aside: bool,
}

/// The parts that make up the song's name: first those that aren't an artist, then those that aren't about the upload. Never empty for a title with text.
fn song_parts(title: &str, artists: &[String]) -> (Vec<Part>, Vec<String>) {
    let all = parts(title);
    let is_artist = |p: &Part| names(&p.text).iter().all(|n| artists.contains(n));
    let mut own: Vec<Part> = all.iter().filter(|p| !is_artist(p)).cloned().collect();
    // "Black Sabbath" by Black Sabbath, also when only "(Live)" is left.
    if own.iter().all(|p| p.bracket || core(p).is_none()) {
        own = all.iter().position(|p| !p.bracket).into_iter().map(|i| all[i].clone()).chain(own).collect();
    }
    let mut texts: Vec<String> = own.iter().filter_map(core).collect();
    if texts.is_empty() {
        texts.extend(own.first().or(all.first()).map(|p| p.text.clone()));
    }
    (own, texts)
}

fn shape(title: &str, artists: &[String]) -> Shape {
    let (own, texts) = song_parts(title, artists);
    let named = own.iter().map(|p| plain(&p.text)).filter(|t| !SAME_RECORDING.contains(&t.as_str())).collect::<Vec<_>>().join(" ");
    let exact = texts.iter().map(|t| fold(t, false).replace(' ', "")).collect();
    let texts: Vec<String> = texts.iter().map(|t| plain(t)).collect();
    let aside = own.iter().skip(1).any(|p| p.bracket && core(p).is_some());
    let rest = texts.iter().skip(1).flat_map(|t| t.split(' ')).filter(|w| !KINDS.iter().any(|k| k.contains(w))).collect();
    Shape { kinds: kinds(&named), whole: texts.concat().replace(' ', ""), head: texts.first().map(|t| t.replace(' ', "")).unwrap_or_default(), exact, rest, aside }
}

/// Whether these are the same recording, as far as title, artist and length tell.
pub(crate) fn same(a: &Track, b: &Track) -> bool {
    let w = Wanted { title: a.title.to_string(), artist: a.artist.to_string(), secs: a.secs, track: Some(a.clone()) };
    score(&w, &names(&a.artist), b).is_some()
}

/// The best answer to a search for this song, or None when none is close enough. Used to carry a playlist over to the other service.
pub fn best(w: &Wanted, found: &[Track]) -> Option<usize> {
    let wanted = names(&w.artist);
    let mut top: Option<((u8, i32), usize)> = None;
    for (i, t) in found.iter().enumerate() {
        if let Some(s) = score(w, &wanted, t).filter(|s| top.is_none_or(|(best, _)| *s > best)) {
            top = Some((s, i));
        }
    }
    top.map(|(_, i)| i)
}

/// First how well the title fits (2 exactly, 1 apart from accents, 0 nearly), then the rest; higher is closer. None means it is another song.
fn score(w: &Wanted, wanted: &[String], t: &Track) -> Option<(u8, i32)> {
    if w.title.trim().is_empty() {
        return None;
    }
    let apart = (w.secs > 0 && t.secs > 0).then(|| w.secs.abs_diff(t.secs));
    let length = match apart {
        Some(d @ 0..=7) => -(d as i32),
        Some(d @ 8..=25) => -20 - d as i32,
        Some(_) => return None,
        None => -10,
    };
    let sure_length = apart.is_none_or(|d| d <= 7);

    let theirs = names(&t.artist);
    let named_in = |title: &str, who: &[String]| parts(title).iter().any(|p| names(&p.text).iter().any(|n| who.contains(n)));
    let artist = if wanted.first().is_some_and(|n| theirs.first() == Some(n)) {
        0
    } else if wanted.iter().any(|n| theirs.contains(n)) {
        -5
    } else if sure_length && ((t.service == Service::YouTube && named_in(&t.title, wanted)) || (w.track.as_ref().is_none_or(|t| t.service == Service::YouTube) && named_in(&w.title, &theirs))) {
        // Uploads often name the artist only in the title.
        -25
    } else if wanted.is_empty() || theirs.is_empty() {
        -20
    } else {
        return None;
    };
    let by_title = artist == -25;
    // "Karaoke Hits" or "8D Tunes" as the artist says it as clearly as the title does.
    let (ours, others) = (kinds(&plain(&w.artist)), kinds(&plain(&t.artist)));
    if (0..ALTERED).any(|k| ours[k] != others[k]) {
        return None;
    }

    let both = [wanted, &theirs].concat();
    let (a, b) = (shape(&w.title, &both), shape(&t.title, &both));
    if a.kinds != b.kinds {
        return None;
    }
    let title = if a.whole == b.whole {
        if a.exact == b.exact { 2 } else { 1 }
    } else if a.head == b.head && sure_length && !(by_title && (a.aside || b.aside)) && (a.rest == b.rest || ((a.rest.is_empty() || b.rest.is_empty()) && a.kinds[REMIX] == 0)) {
        // One says more than the other: the film, or the place of a concert. In brackets on a stranger's upload it is more likely what was done to the song.
        0
    } else {
        return None;
    };
    Some((title, length + artist))
}

/// What to search for: title and first artist, without "(Official Video)" and the like.
pub fn words(w: &Wanted) -> String {
    let (_, texts) = song_parts(&w.title, &names(&w.artist));
    let mut s = texts.join(" ");
    let first = w.artist.split([',', ';']).map(str::trim).find(|a| !a.is_empty()).unwrap_or("");
    let first = first.strip_suffix(" - Topic").or_else(|| first.strip_suffix("VEVO")).or_else(|| first.strip_suffix(" Official")).unwrap_or(first);
    let first: Vec<&str> = first.split_whitespace().collect();
    let end = first.iter().skip(1).position(|a| ["feat", "ft", "featuring"].contains(&plain(a).as_str())).map_or(first.len(), |i| i + 1);
    for a in &first[..end] {
        s.push(' ');
        s += a;
    }
    first_chars(&one_line(&s).split_whitespace().collect::<Vec<_>>().join(" "), 200).trim_end().to_string()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const SP: &str = "spotify:track:3nqQXoyQOWXiESFLlDF1hG";

    fn t(service: Service, id: &str, title: &str, artist: &str, secs: u32) -> Track {
        Track { service, id: id.into(), title: title.into(), artist: artist.into(), secs, cover: None }
    }
    fn yt(title: &str, artist: &str, secs: u32) -> Track {
        t(Service::YouTube, "NJAv_7lHUI-", title, artist, secs)
    }
    fn w(title: &str, artist: &str, secs: u32) -> Wanted {
        Wanted { title: title.into(), artist: artist.into(), secs, track: None }
    }
    fn list(name: &str, tracks: Vec<Track>) -> Playlist {
        Playlist { id: 1, name: name.into(), tracks, from: None }
    }
    fn is_same(w: &Wanted, t: &Track) -> bool {
        let x = w.track.as_ref().unwrap();
        x == t && x.title == t.title && x.artist == t.artist && x.secs == t.secs && w.title == *t.title && w.artist == *t.artist && w.secs == t.secs
    }
    /// Is this answer taken for that song?
    fn fits(a: &Wanted, title: &str, artist: &str, secs: u32) -> bool {
        best(a, &[yt(title, artist, secs)]).is_some()
    }

    // ---- keeping ----

    #[test]
    fn names_are_trimmed_shortened_and_never_the_same() {
        let mut p = Playlists::default();
        let ids = ["  Road trip ", "road TRIP", "", " \n ", "Road trip 2"].map(|n| p.create(n));
        let got: Vec<_> = ids.iter().map(|i| p.get(*i).unwrap().name.as_str()).collect();
        assert_eq!(got, ["Road trip", "road TRIP 2", "New playlist", "New playlist 2", "Road trip 2 2"]);
        let long = "é".repeat(80);
        let (a, b) = (p.create(&long), p.create(&long));
        assert_eq!(p.get(a).unwrap().name, "é".repeat(60));
        assert_eq!(p.get(b).unwrap().name, format!("{} 2", "é".repeat(58)));
        assert!(p.rename(a, "Road Trip") && p.get(a).unwrap().name == "Road Trip 3");
        assert!(p.rename(a, "ROAD trip 3") && p.get(a).unwrap().name == "ROAD trip 3");
        assert!(!p.rename(a, "  ") && !p.rename(0, "x"));
    }

    #[test]
    fn a_removed_playlist_comes_back_even_after_a_new_one() {
        let mut p = Playlists::default();
        let (a, b) = (p.create("A"), p.create("B"));
        let (at, gone) = p.remove(b).unwrap();
        let c = p.create("B");
        assert_ne!(b, c);
        p.restore(at, gone.clone());
        assert_eq!(p.all.iter().map(|x| (x.id, x.name.as_str())).collect::<Vec<_>>(), [(a, "A"), (b, "B 2"), (c, "B")]);
        p.restore(99, gone);
        assert!(p.all[3].id != b && p.remove(12345).is_none());
        let mut full = Playlists { all: vec![Playlist { id: u64::MAX, name: "x".into(), tracks: vec![], from: None }] };
        assert_ne!(full.create("y"), u64::MAX);
    }

    #[test]
    fn songs_are_added_once_moved_and_dropped() {
        let mut p = Playlists::default();
        let id = p.create("A");
        let all: Vec<_> = (0..4).map(|i| t(Service::YouTube, &format!("aaaaaaaaaa{i}"), "x", "y", 1)).collect();
        assert!(all.iter().all(|x| p.add(id, x)));
        assert!(!p.add(id, &all[2]) && !p.add(0, &all[2]));
        assert_eq!(p.shift(id, 0, 2), Some(2));
        assert_eq!(p.get(id).unwrap().tracks, [1, 2, 0, 3].map(|i| all[i].clone()));
        assert_eq!((p.shift(id, 0, -1), p.shift(id, 3, 1), p.shift(id, 9, -7), p.shift(id, 0, isize::MAX)), (None, None, None, None));
        assert_eq!(p.drop_song(id, 2).unwrap(), all[0]);
        assert!(p.drop_song(id, 3).is_none());
        let back: Playlists = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back.all, p.all);
        assert!(serde_json::from_str::<Playlists>("{}").unwrap().all.is_empty());
    }

    // ---- files ----

    fn odd_songs() -> Vec<Track> {
        let odd = ["Say \"Hi\", now; ok", "Two\nlines", "Two\r\nlines, \"and\" more", "🎵 Fête 👩‍👩‍👧", "तुम ही हो", "夜に駆ける", "=1+1", "+1", "-", "@me", "'=x", "'quoted'", "''-", "＝1", "\tTab", " space ", "A - B - C", "#1 Crush", "a\\, b", "\"", "'"];
        odd.iter().enumerate().flat_map(|(i, s)| [t(Service::Spotify, &format!("{SPOTIFY}{i:022}"), s, "A, B & \"C\"; D", 200 + i as u32), t(Service::YouTube, &format!("{i:011}"), "Title", s, 0)]).collect()
    }

    #[test]
    fn json_and_csv_give_back_every_song_unchanged() {
        let mut p = list("Mein \"Mix\" 夜", odd_songs());
        p.tracks[0].cover = Some("https://i.scdn.co/image/ab67".into());
        p.tracks[1].cover = Some("https://evil.example/x?i.scdn.co".into());
        for f in [Format::Json, Format::Csv] {
            let r = import(export(&p, f).as_bytes(), "File name.x").unwrap();
            assert_eq!((r.songs.len(), r.skipped), (p.tracks.len(), 0), "{f:?}");
            for (a, b) in r.songs.iter().zip(&p.tracks) {
                assert!(is_same(a, b), "{f:?} {a:?} {b:?}");
            }
            if f == Format::Json {
                assert_eq!(r.name, p.name);
                assert_eq!(r.songs[0].track.as_ref().unwrap().cover, p.tracks[0].cover);
                assert!(r.songs[1].track.as_ref().unwrap().cover.is_none());
            } else {
                assert_eq!(r.name, "File name");
            }
        }
    }

    #[test]
    fn a_song_from_this_pc_survives_export_and_import() {
        let song = Track { service: Service::Local, id: "D:\\Music\\a.mp3".into(), title: "A".into(), artist: "B".into(), secs: 9, cover: None };
        let p = list("Mine", vec![song]);
        let r = import(export(&p, Format::Json).as_bytes(), "x.json").unwrap();
        assert_eq!((r.songs.len(), r.skipped), (1, 0));
        assert!(is_same(&r.songs[0], &p.tracks[0]));
    }

    #[test]
    fn m3u8_gives_back_every_song_with_line_breaks_as_spaces() {
        let p = list("Mix\n夜", odd_songs());
        let text = export(&p, Format::M3u8);
        assert!(text.starts_with("#EXTM3U\n#PLAYLIST:Mix 夜\n#EXTINF:200,A, B & \"C\"; D - Say \"Hi\", now; ok\nhttps://open.spotify.com/track/0000000000000000000000\n"), "{text}");
        let r = import(text.as_bytes(), "a.m3u8").unwrap();
        assert_eq!((r.name.as_str(), r.songs.len(), r.skipped), ("Mix 夜", p.tracks.len(), 0));
        for (a, b) in r.songs.iter().zip(&p.tracks) {
            assert_eq!(a.track.as_ref(), Some(b));
            assert_eq!((a.title.as_str(), a.artist.as_str(), a.secs), (one_line(&b.title).trim(), one_line(&b.artist).trim(), b.secs));
        }
        let r = import(export(&list("x", vec![yt("Song", "", 5)]), Format::M3u8).as_bytes(), "a.m3u8").unwrap();
        assert_eq!((r.songs[0].title.as_str(), r.songs[0].artist.as_str()), ("Song", ""));
    }

    #[test]
    fn csv_has_the_exportify_columns_and_no_cell_that_runs() {
        let text = export(&list("x", vec![t(Service::Spotify, SP, "=cmd|'/c calc'!A1", "+a,b", 157), yt("-1", "@x", 3)]), Format::Csv);
        assert_eq!(
            text,
            "\u{feff}Track URI,Track Name,Artist Name(s),Album Name,Track Duration (ms),Page Address\r\nspotify:track:3nqQXoyQOWXiESFLlDF1hG,'=cmd|'/c calc'!A1,\"'+a,b\",,157000,https://open.spotify.com/track/3nqQXoyQOWXiESFLlDF1hG\r\n,'-1,'@x,,3000,https://music.youtube.com/watch?v=NJAv_7lHUI-\r\n"
        );
    }

    #[test]
    fn an_empty_playlist_survives_too() {
        for f in [Format::Json, Format::M3u8, Format::Csv] {
            let p = list("Empty", vec![]);
            let r = import(export(&p, f).as_bytes(), &file_name(&p, f)).unwrap();
            assert_eq!((r.name.as_str(), r.songs.len(), r.skipped), ("Empty", 0, 0));
        }
    }

    #[test]
    fn exportify_files() {
        let s = "\u{feff}\"Track URI\",\"Track Name\",\"Artist URI(s)\",\"Artist Name(s)\",\"Album URI\",\"Album Name\",\"Album Artist URI(s)\",\"Album Artist Name(s)\",\"Album Release Date\",\"Album Image URL\",\"Disc Number\",\"Track Number\",\"Track Duration (ms)\",\"Track Preview URL\",\"Explicit\",\"Popularity\",\"ISRC\",\"Added By\",\"Added At\"\n\
            \"spotify:track:3nqQXoyQOWXiESFLlDF1hG\",\"Unholy (feat. Kim Petras)\",\"spotify:artist:1, spotify:artist:2\",\"Sam Smith, Tyler\\, The Creator\",\"spotify:album:1\",\"Unholy\",\"spotify:artist:1\",\"Somebody else\",\"2022-09-22\",\"https://i.scdn.co/image/x\",\"1\",\"1\",\"156943\",\"\",\"false\",\"90\",\"GBUM72205415\",\"spotify:user:x\",\"2022-09-30T04:00:00Z\"\n\
            \"spotify:local:a:b:c:200\",\"Home recording\",\"\",\"Me\",\"\",\"\",\"\",\"\",\"\",\"\",\"0\",\"0\",\"200000\",\"\",\"false\",\"0\",\"\",\"\",\"\"\n";
        let r = import(s.as_bytes(), "road_trip.csv").unwrap();
        assert_eq!((r.name.as_str(), r.songs.len(), r.skipped), ("road_trip", 2, 0));
        assert!(is_same(&r.songs[0], &t(Service::Spotify, SP, "Unholy (feat. Kim Petras)", "Sam Smith, Tyler, The Creator", 157)));
        assert_eq!(r.songs[1], w("Home recording", "Me", 200));
    }

    #[test]
    fn tunemymusic_files() {
        let s = "Track name,Artist name,Album,Playlist name,Type,ISRC,Spotify - id\r\nAs It Was,Harry Styles,As It Was,Summer,Playlist,USSM12200612,4LRPiXqCikLlN15c3yImP7\r\n\"Hello, Goodbye\",The Beatles,1,Summer,Playlist,,\r\n";
        let r = import(s.as_bytes(), "My Spotify Library.csv").unwrap();
        assert_eq!((r.name.as_str(), r.skipped), ("Summer", 0));
        assert_eq!(&*r.songs[0].track.as_ref().unwrap().id, "spotify:track:4LRPiXqCikLlN15c3yImP7");
        assert_eq!(r.songs[1], w("Hello, Goodbye", "The Beatles", 0));
        let r = import(format!("{s}Other,One,,Winter,Playlist,,\r\n").as_bytes(), "All.csv").unwrap();
        assert_eq!((r.name.as_str(), r.songs.len()), ("All", 3));
        let r = import("Track name,Artist name,YouTube Music – id\nA,B,NJAv_7lHUI-\n".as_bytes(), "All.csv").unwrap();
        assert!(is_same(&r.songs[0], &yt("A", "B", 0)));
    }

    #[test]
    fn soundiiz_files() {
        let s = "\u{feff}title,artist,album,isrc,platform,trackId,duration,addedDate,addedBy,url\n\"Tití Me Preguntó\",\"Bad Bunny\",\"Un Verano Sin Ti\",QM6MZ2214878,spotify,1IHWl5LamUGEuP4ozKQSXZ,244s,\"2022-09-30 04:00\",,https://open.spotify.com/track/1IHWl5LamUGEuP4ozKQSXZ\nA,B,C,,youtube,NJAv_7lHUI-,3:05,,,\nD,E,F,,deezer,12345678901,61s,,,https://www.deezer.com/track/12345678901\n";
        for sep in [",", ";", "\t"] {
            let r = import(s.replace(',', sep).as_bytes(), "playlistExport.csv").unwrap();
            assert!(is_same(&r.songs[0], &t(Service::Spotify, "spotify:track:1IHWl5LamUGEuP4ozKQSXZ", "Tití Me Preguntó", "Bad Bunny", 244)));
            assert!(is_same(&r.songs[1], &yt("A", "B", 185)));
            assert_eq!(r.songs[2], w("D", "E", 61));
        }
    }

    #[test]
    fn rough_csv_files_keep_their_songs() {
        // Windows-1252 bytes, also next to correct UTF-8.
        let r = import(b"Title;Artist\r\nD\xe9j\xe0 vu;Beyonc\xe9\r\n\x93Heroes\x94;\xc3\x89lan\r\n", "a.csv").unwrap();
        assert_eq!(r.songs, [w("Déjà vu", "Beyoncé", 0), w("“Heroes”", "Élan", 0)]);
        // Line breaks inside quotes, an empty line, a row without a title, lone quotes.
        let r = import("sep=,\r\nTITLE, Artist \r\n\"One\nTwo, \"\"Three\"\"\",X\r\n\r\n,Nobody\r\n\"Heroes\" live,Bowie\r\n\"Never closed,Y\r\nLast,Z".as_bytes(), "a.csv").unwrap();
        assert_eq!(r.songs, [w("One\nTwo, \"Three\"", "X", 0), w("Heroes live", "Bowie", 0), w("\"Never closed", "Y", 0), w("Last", "Z", 0)]);
        assert_eq!(r.skipped, 1);
        let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain("Title\tArtist\n夜\tYOASOBI\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(import(&wide, "a.txt").unwrap().songs, [w("夜", "YOASOBI", 0)]);
        assert_eq!(import(b"Title,Artist\nA\x1b[2J\x07,B\n", "a.csv").unwrap().songs, [w("A[2J", "B", 0)]);
    }

    #[test]
    fn files_that_are_no_playlist_are_refused_in_plain_words() {
        let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &[7; 300]].concat();
        let noise: Vec<u8> = (0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8 | 1).collect();
        let cases: [(&[u8], &str); 11] = [
            (&vec![b'a'; 50 << 20], "a.csv"), (&png, "a.csv"), (&noise, "a.txt"), (&[[0xff, 0xfe].as_slice(), &noise].concat(), "a.m3u8"), (b"", "a.csv"), (b"\xef\xbb\xbf \r\n", "a.m3u"), (b"Date,Price\n1,2\n", "a.csv"), (b"[1,2]", "a.json"), (b"{\"name\":\"x\",\"tracks\":[]}", "a.json"), (b"{\"termiplay\":1,\"tracks\":7}", "a.json"), (b"Just some words.\nAnd more.", "a.txt"),
        ];
        for (bytes, file) in cases {
            let e = import(bytes, file).unwrap_err();
            assert!(e.ends_with('.') && e.len() < 90 && !e.contains('\n'), "{file}: {e}");
        }
        assert!(import(&vec![b'a'; 50 << 20], "a.csv").unwrap_err().contains("20 MB"));
        assert!(import(b"{\"termiplay\":2}", "a.json").unwrap_err().contains("newer"));
    }

    #[test]
    fn damaged_songs_in_json_are_counted() {
        let s = format!(r#"{{"termiplay":1,"name":"a\u001b[2Jb","more":[1],"tracks":[{{"service":"Spotify","id":"{SP}","title":"A","artist":"B","secs":1}},{{"service":"YouTube","id":"../../x","title":"A","artist":"B","secs":1}},{{"service":"Tidal"}},5,null,{{"service":"YouTube","id":"NJAv_7lHUI-","title":"A","artist":"B","secs":-1}}]}}"#);
        let r = import(s.as_bytes(), "a.json").unwrap();
        assert_eq!((r.songs.len(), r.skipped, r.name.as_str()), (1, 5, "a [2Jb"));
        let deep = format!("{{\"termiplay\":1,\"tracks\":{}", "[".repeat(100_000));
        assert!(import(deep.as_bytes(), "a.json").is_err());
    }

    #[test]
    fn no_more_songs_than_the_limit() {
        let many: String = (0..MAX_SONGS + 7).map(|i| format!("A - {i}\n")).collect();
        for (head, file) in [("", "a.txt"), ("Title\n", "a.csv")] {
            let r = import(format!("{head}{many}").as_bytes(), file).unwrap();
            assert_eq!((r.songs.len(), r.skipped), (MAX_SONGS, 7));
        }
        let row = format!("Title,Artist\nA,B{}\n", ",".repeat(1_000_000));
        assert_eq!(import(row.as_bytes(), "a.csv").unwrap().songs, [w("A", "B", 0)]);
    }

    #[test]
    fn hostile_files_stay_fast() {
        let now = std::time::Instant::now();
        for (unit, file) in [("\"a\n", "a.csv"), ("\"", "a.csv"), ("\"\"\"", "a.csv"), (",", "a.csv"), ("- ", "a.txt"), ("#EXTINF:", "a.m3u")] {
            let _ = import(format!("Title,Artist\n{}", unit.repeat((4 << 20) / unit.len())).as_bytes(), file);
        }
        assert!(now.elapsed().as_secs() < 20, "{:?}", now.elapsed());
    }

    #[test]
    fn plain_text_and_other_players_lists() {
        let r = import("1. Queen - Bohemian Rhapsody\r\nhttps://youtu.be/NJAv_7lHUI-?si=x\r\n\r\n99 Problems – Live - x\nwhat is this\nAdele - Hello https://open.spotify.com/intl-de/track/3nqQXoyQOWXiESFLlDF1hG?si=1\nhttps://open.spotify.com/album/3nqQXoyQOWXiESFLlDF1hG\n".as_bytes(), "My list.txt").unwrap();
        assert_eq!((r.name.as_str(), r.songs.len(), r.skipped), ("My list", 4, 2));
        assert_eq!(r.songs[0], w("Bohemian Rhapsody", "Queen", 0));
        assert!(is_same(&r.songs[1], &yt("", "", 0)));
        assert_eq!(r.songs[2], w("Live - x", "99 Problems", 0));
        assert!(is_same(&r.songs[3], &t(Service::Spotify, SP, "Hello", "Adele", 0)));
        let r = import(b"#EXTM3U\n#EXTINF:-1 x=\"1\",Adele - Hello\nC:\\Music\\a.mp3\nD:\\Queen - Radio Ga Ga.mp3\nhttp://radio.example/stream\n", "a.m3u").unwrap();
        assert_eq!((r.songs, r.skipped), (vec![w("Hello", "Adele", 0), w("Radio Ga Ga", "Queen", 0)], 1));
    }

    #[test]
    fn addresses_name_a_song_or_nothing() {
        for a in ["https://www.youtube.com/watch?list=x&v=NJAv_7lHUI-&t=1", "HTTPS://Music.YouTube.com/watch?v=NJAv_7lHUI-", "youtube.com/shorts/NJAv_7lHUI-", "youtu.be/NJAv_7lHUI-"] {
            assert_eq!(address(a), Some((Service::YouTube, "NJAv_7lHUI-".into())), "{a}");
        }
        for a in ["https://evil.example/watch?v=NJAv_7lHUI-", "https://youtube.com@evil.example/watch?v=NJAv_7lHUI-", "file://youtu.be/NJAv_7lHUI-", "https://youtu.be/short", "spotify:track:x", "spotify:album:3nqQXoyQOWXiESFLlDF1hG", "https://open.spotify.com/track/", "é", ""] {
            assert_eq!(address(a), None, "{a}");
        }
        assert_eq!(page(&t(Service::Spotify, SP, "", "", 0)), "https://open.spotify.com/track/3nqQXoyQOWXiESFLlDF1hG");
        assert_eq!(page(&yt("", "", 0)), "https://music.youtube.com/watch?v=NJAv_7lHUI-");
    }

    #[test]
    fn file_names_are_safe() {
        let n = |s: &str| file_name(&list(s, vec![]), Format::Csv);
        assert_eq!(n(r#"a\b/c:d*e?f"g<h>i|j"#), "a_b_c_d_e_f_g_h_i_j.csv");
        for (name, file) in [("CON", "_CON.csv"), ("con.x", "_con.x.csv"), ("nul ", "_nul.csv"), ("Com1", "_Com1.csv"), ("LPT³", "_LPT³.csv"), ("COM10", "COM10.csv"), ("Concert", "Concert.csv"), ("...", "Playlist.csv"), (". .", "Playlist.csv"), ("", "Playlist.csv"), ("..\\..\\x", "_.._x.csv"), ("a.", "a.csv"), ("x\u{202e}gpj", "xgpj.csv"), ("夜 🎵", "夜 🎵.csv")] {
            assert_eq!(n(name), file, "{name}");
        }
        assert!(n(&"🎵".repeat(300)).encode_utf16().count() < 200);
        // Ask Windows itself.
        let dir = std::env::temp_dir().join(format!("termi-play-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in [r#"\/:*?"<>|"#, "CON", "...", "..", "aux.b", "a\nb", "COM¹"] {
            for f in [Format::Json, Format::M3u8, Format::Csv] {
                let file = file_name(&list(name, vec![]), f);
                std::fs::write(dir.join(&file), "x").unwrap();
                assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_str() == Some(&file)), "{file}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // ---- finding ----

    #[test]
    fn best_picks_the_right_recording() {
        let a = w("Bohemian Rhapsody - Remastered 2011", "Queen", 354);
        let found = [
            yt("Bohemian Rhapsody (Live Aid)", "Queen", 355),
            yt("Bohemian Rhapsody", "Pentatonix", 354),
            yt("Bohemian Rhapsody (Karaoke Version)", "Sing King", 354),
            yt("Queen – Bohemian Rhapsody (Official Video Remastered)", "Queen Official", 360),
            yt("Bohemian Rhapsody", "Queen", 355),
            yt("Bohemian Rhapsody", "Queen", 600),
        ];
        assert_eq!(best(&a, &found), Some(4));
        assert_eq!(best(&a, &found[..4]), Some(3));
        assert_eq!(best(&a, &found[..3]), None);
        assert_eq!(best(&a, &[]), None);
    }

    #[test]
    fn best_knows_the_same_song_in_other_words() {
        for (title, artist, title2, artist2) in [
            ("Unholy (feat. Kim Petras)", "Sam Smith, Kim Petras", "Unholy ft. Kim Petras", "SamSmithWorldVEVO, Sam Smith"),
            ("Tití Me Preguntó", "Bad Bunny", "Bad Bunny - Titi Me Pregunto (Video Oficial)", "Bad Bunny"),
            ("Don't Stop Me Now", "Queen", "Dont Stop Me Now [HD]", "QueenVEVO"),
            ("Video Killed the Radio Star", "The Buggles", "The Buggles - Video Killed The Radio Star (Official Music Video)", "Trevor Horn"),
            ("Live Forever", "Oasis", "Oasis - Live Forever (Official Video)", "Oasis"),
            ("Kesariya (From \"Brahmastra\")", "Pritam, Arijit Singh, Amitabh Bhattacharya", "Kesariya - Brahmāstra | Ranbir Kapoor | Arijit Singh | Pritam", "Sony Music India"),
            ("तुम ही हो", "अरिजीत सिंह", "तुम ही हो (Official Video)", "अरिजीत सिंह"),
            ("アイドル", "YOASOBI", "YOASOBI「アイドル」 Official Music Video", "Ayase / YOASOBI"),
            ("Ｌｅｍｏｎ", "米津玄師", "米津玄師 - Lemon【公式】", "Kenshi Yonezu"),
            ("Black Sabbath - 2009 Remaster", "Black Sabbath", "Black Sabbath", "Black Sabbath"),
            ("÷", "X", "÷", "X"),
            ("Music", "Madonna", "Madonna - Music (Official Video)", "Madonna"),
            ("Hello - Radio Edit", "Adele", "Hello", "Adele"),
            ("Me & You", "AC/DC", "Me and You", "ACDC"),
            ("Song (Live)", "X", "Song (Live at Wembley)", "X"),
            ("(I Can't Get No) Satisfaction", "The Rolling Stones", "I Can't Get No Satisfaction", "Rolling Stones"),
        ] {
            assert!(fits(&w(title, artist, 200), title2, artist2, 203), "{title} / {title2}");
            assert!(fits(&w(title2, artist2, 200), title, artist, 203), "{title2} / {title}");
        }
    }

    #[test]
    fn best_refuses_other_recordings_and_other_songs() {
        for (title, artist, title2, artist2) in [
            ("Hello", "Adele", "Hello (Remix)", "Adele"),
            ("Hello", "Adele", "Hello (Live)", "Adele"),
            ("Hello", "Adele", "Hello - Adele (Cover)", "Some Singer"),
            ("Hello", "Adele", "Hello", "Piano Covers, Adele"),
            ("Hello", "Adele", "Adele - Hello (Karaoke)", "Adele"),
            ("Hello", "Adele", "Hello slowed + reverb", "Adele"),
            ("Hello", "Adele", "Hello (Sped Up)", "Adele"),
            ("Hello", "Adele", "Hello [Instrumental]", "Adele"),
            ("Hello", "Adele", "Hello", "Lionel Richie"),
            ("Hello", "Adele", "Hello Again", "Adele"),
            ("Live Forever", "Oasis", "Live Forever (Live)", "Oasis"),
            ("Hello (A Remix)", "Adele", "Hello (B Remix)", "Adele"),
            ("Love Story", "Taylor Swift", "Love Story (Taylor's Version)", "Taylor Swift"),
            ("アイドル", "YOASOBI", "アイドル 歌ってみた", "YOASOBI"),
            ("アイドル", "YOASOBI", "夜に駆ける", "YOASOBI"),
            ("तुम ही हो", "अरिजीत सिंह", "तुम", "अरिजीत सिंह"),
            ("Black Sabbath", "Black Sabbath", "Black Sabbath - Paranoid", "Black Sabbath"),
            ("", "Adele", "Hello", "Adele"),
        ] {
            assert!(!fits(&w(title, artist, 200), title2, artist2, 200), "{title} / {title2} {artist2}");
            assert!(title.is_empty() || !fits(&w(title2, artist2, 200), title, artist, 200), "{title2} / {title}");
        }
    }

    #[test]
    fn best_weighs_the_length() {
        let a = w("Hello", "Adele", 200);
        assert!(fits(&a, "Hello", "Adele", 225) && !fits(&a, "Hello", "Adele", 226));
        assert!(fits(&a, "Hello", "Adele", 0) && fits(&w("Hello", "Adele", 0), "Hello", "Adele", 999));
        assert_eq!(best(&a, &[yt("Hello", "Adele", 215), yt("Hello", "Adele", 0), yt("Hello", "Adele", 206)]), Some(2));
        assert!(fits(&w("Hello", "", 200), "Hello", "Adele", 200));
    }

    #[test]
    fn words_to_search_for() {
        for (title, artist, s) in [
            ("Queen – Bohemian Rhapsody (Official Video Remastered)", "Queen Official", "Bohemian Rhapsody Queen"),
            ("Unholy (feat. Kim Petras)", "Sam Smith, Kim Petras", "Unholy Sam Smith"),
            ("Song Official Video", "QueenVEVO", "Song Queen"),
            ("Hello (Live)", "Adele feat. X", "Hello Live Adele"),
            ("Two\nlines", "Simon & Garfunkel", "Two lines Simon & Garfunkel"),
            ("夜に駆ける", "YOASOBI", "夜に駆ける YOASOBI"),
            ("(Official Video)", "", "Official Video"),
            ("", "", ""),
        ] {
            assert_eq!(words(&w(title, artist, 0)), s);
        }
        assert!(words(&w(&"x".repeat(999), "y", 0)).len() <= 200);
    }

    // ---- found in review ----

    /// Counts what each test thread holds, so that the memory test sees only its own work.
    struct Counting;
    thread_local!(static HELD: std::cell::Cell<(isize, isize)> = const { std::cell::Cell::new((0, 0)) });
    fn count(by: isize) {
        let _ = HELD.try_with(|h| {
            let now = h.get().0 + by;
            h.set((now, h.get().1.max(now)));
        });
    }
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
            count(l.size() as isize);
            unsafe { std::alloc::System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
            count(-(l.size() as isize));
            unsafe { std::alloc::System.dealloc(p, l) }
        }
    }
    /// Bytes that this thread takes at most while it does this, beside what it had. Any memory at all shows.
    pub fn most_taken(f: impl FnOnce()) -> isize {
        let before = HELD.with(|h| { h.set((h.get().0, h.get().0)); h.get().0 });
        f();
        HELD.with(|h| h.get().1) - before
    }

    /// What this does, and the most bytes that this thread held for it.
    pub fn peak<T>(f: impl FnOnce() -> T) -> (T, isize) {
        let before = HELD.with(|h| {
            h.set((h.get().0, h.get().0));
            h.get().0
        });
        let r = f();
        (r, HELD.with(|h| h.get().1) - before)
    }
    #[global_allocator]
    static COUNTING: Counting = Counting;

    #[test]
    fn a_crafted_json_file_does_not_fill_the_memory() {
        let many = "0,".repeat(4 << 20);
        for inner in [format!("[{many}0]"), format!("{{\"x\":[{many}0]}}"), format!("{{\"title\":[{many}0]}}"), format!("{many}0"), format!("{{\"title\":\"{many}\"}}")] {
            let text = format!("{{\"termiplay\":1,\"tracks\":[{inner}]}}");
            let before = HELD.with(|h| {
                h.set((h.get().0, h.get().0));
                h.get().0
            });
            assert!(import(text.as_bytes(), "a.json").is_err());
            let peak = HELD.with(|h| h.get().1) - before;
            assert!(peak < 2 * text.len() as isize, "{} MB for a file of {} MB", peak >> 20, text.len() >> 20);
        }
    }

    #[test]
    fn no_cell_runs_when_the_table_is_split_elsewhere() {
        let odd = ["x;=1+1;y", "x\t+1", "x\n=1+1", "x\r\n@a", "x;\"=1+1", "x; '-1", "x;'=1;''=2", ";;=1", "\t=1", "a;b;c", "'", ";'", "=1;=2"];
        let p = list("x", odd.iter().flat_map(|s| [yt(s, "a", 5), yt("a", s, 5)]).collect());
        let text = export(&p, Format::Csv);
        // A spreadsheet that divides at these characters sees quotes as ordinary signs, or as the start of a cell.
        for part in text.split([';', '\t', '\n', '\r']) {
            assert!(!part.trim_start_matches(['"', ' ']).starts_with(['=', '+', '-', '@']), "{part}");
        }
        for (a, b) in import(text.as_bytes(), "a.csv").unwrap().songs.iter().zip(&p.tracks) {
            assert!(is_same(a, b), "{a:?} {b:?}");
        }
        assert_eq!(import(b"Title,Artist\n'-Tis,B\n", "a.csv").unwrap().songs[0].title, "'-Tis");
    }

    #[test]
    fn best_refuses_altered_recordings() {
        for (extra, by) in [
            ("8D Audio", "8D Tunes"), ("Bass Boosted", "BassNation"), ("Reaction", "Some Guy"), ("1 Hour", "Loops"), ("1 Hour Loop", "X"), ("Reverb", "X"), ("Slowed + Reverb", "X"), ("Slowed", "X"), ("Sped Up", "X"), ("Nightcore", "X"), ("Interlude", "X"), ("Intro", "X"), ("Outro", "X"), ("Lofi", "X"), ("Piano", "X"), ("Parody", "X"), ("Teaser", "X"), ("432Hz", "X"), ("Dreamy Vibes", "X"),
        ] {
            let own = w("Hello", "Adele", 200);
            assert!(!fits(&own, &format!("Adele - Hello ({extra})"), by, 200), "{extra} by {by}");
            let same = w(&format!("Hello ({extra})"), "Adele", 200);
            assert!(fits(&same, &format!("Hello ({extra})"), "Adele", 200), "{extra} twice");
            if extra != "Dreamy Vibes" {
                assert!(!fits(&own, &format!("Hello ({extra})"), "Adele", 200) && !fits(&same, "Hello", "Adele", 200), "{extra}");
                assert!(!fits(&own, &format!("Hello {extra}"), "Adele", 200), "{extra} without brackets");
            }
        }
        assert!(!fits(&w("Hello", "Adele", 200), "Adele - Hello", "8D Tunes", 200));
        assert!(fits(&w("Chain Reaction", "Diana Ross", 200), "Diana Ross - Chain Reaction (Official Video)", "DianaRossVEVO", 200));
    }

    #[test]
    fn best_tells_marks_of_other_alphabets_apart() {
        for (a, b) in [("ขาว", "ข่าว"), ("पक्का", "पकका"), ("सड़क", "सडक"), ("и\u{306}", "и"), ("か\u{3099}", "か")] {
            assert!(!fits(&w(a, "X", 200), b, "X", 200) && !fits(&w(b, "X", 200), a, "X", 200), "{a} {b}");
            assert_eq!(best(&w(a, "X", 200), &[yt(b, "X", 200), yt(a, "X", 203)]), Some(1));
        }
        assert!(fits(&w("Cafe\u{301}", "X", 200), "Café", "X", 200) && fits(&w("पक्\u{200d}का।", "X", 200), "पक्का", "X", 200));
    }

    #[test]
    fn best_prefers_the_exact_title() {
        assert_eq!(best(&w("Papá", "X", 200), &[yt("Papa", "X", 200), yt("Papá", "X", 206)]), Some(1));
        assert_eq!(best(&w("Papa", "X", 200), &[yt("Papá", "X", 200), yt("X - Papa (Official Video)", "X", 206)]), Some(1));
        assert_eq!(best(&w("Hello", "X", 200), &[yt("Hello (Blue)", "X", 200), yt("Hello", "X", 224)]), Some(1));
    }

    #[test]
    fn smaller_findings() {
        for (title, artist) in [("x", "Sigur – Rós"), ("Title", "X -"), ("a – b", "Y"), ("a", "— b")] {
            let r = import(export(&list("x", vec![yt(title, artist, 5)]), Format::M3u8).as_bytes(), "a.m3u8").unwrap();
            assert_eq!((r.songs[0].title.as_str(), r.songs[0].artist.as_str()), (title, artist));
        }
        let mut a = w("Hello - Goodbye", "X", 200);
        a.track = Some(t(Service::Spotify, SP, "", "", 200));
        assert!(!fits(&a, "Hello", "Goodbye", 200));
        assert!(fits(&w("Here Comes The Sun - Remastered Version", "X", 200), "Here Comes The Sun (Official Version)", "X", 200));
        assert_eq!(import(b"{Intro} - Band\n", "a.txt").unwrap().songs, [w("Band", "{Intro}", 0)]);
        assert!(import(b"A,B\nC,D\n", "a.csv").unwrap_err().contains("first row"));
        assert_eq!(file_name(&list("\u{200b}\u{200d}\u{61c}", vec![]), Format::Csv), "Playlist.csv");
        assert_eq!(words(&w("Hello", "Queen Official", 0)), "Hello Queen");
    }
}
