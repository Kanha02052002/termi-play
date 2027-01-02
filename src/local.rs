//! The user's own music files: what their tags say, and what is in a folder. Only the parts of a file that describe it are read.
use crate::mood::mark;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::UNIX_EPOCH;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, Track, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataContainer, MetadataOptions, MetadataRevision, StandardTag, StandardVisualKey};

/// The kinds of file that can be played. Opus has no decoder here, so it is left out.
pub const KINDS: [&str; 6] = ["mp3", "flac", "m4a", "aac", "ogg", "wav"];

/// How much of a file is read to learn what it is.
const READ: usize = 12 * 1024 * 1024;
/// The largest picture that is taken.
const PICTURE: usize = 4 * 1024 * 1024;
/// Longer text is cut, so that no file can bloat a list of 50,000 songs.
const LONGEST: usize = 300;
const DEEPEST: usize = 12;
const MOST: usize = 50_000;
const HIDDEN: u32 = 2;
/// Set on a file whose contents are only online: offline, recall on open, recall on data access.
const ONLINE_ONLY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// One music file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub path: PathBuf,
    pub title: String,
    /// Empty when unknown, as is the album.
    pub artist: String,
    pub album: String,
    /// Its place on the album; 0 when unknown.
    pub number: u32,
    /// Length in seconds; 0 when unknown.
    pub secs: u32,
    pub size: u64,
    /// When the file was last written, in milliseconds since 1970.
    pub changed: u64,
}

pub fn is_music(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// What a file's tags say. What they leave out is taken from its name. One that ended TermiPlay before isn't opened: its name is all there is then.
pub fn read(p: &Path) -> Result<Song, String> {
    // A name that isn't proper Unicode couldn't be saved with the rest of the songs.
    if p.to_str().is_none() {
        return Err("This file's name can't be used.".into());
    }
    let meta = fs::metadata(p).map_err(|_| "This file can't be opened.")?;
    // A note in a file for each one would make the scan half as slow again. This costs nothing, and a breakdown is known by it.
    let Some(_here) = mark::all().opens(mark::key_of(p), crate::stream::Song::stamp_of(Ok(meta.clone()))) else { return Ok(named(p, &meta)) };
    tags(p, &meta)
}

fn tags(p: &Path, meta: &Metadata) -> Result<Song, String> {
    // No file is known that makes the decoders break down this early, so a test plays it.
    #[cfg(test)]
    if std::env::var_os("MARK_PANIC").is_some_and(|n| p.file_name() == Some(&n)) {
        panic!("broken down");
    }
    let mut format = open(p).ok_or("This file isn't music that TermiPlay can play.")?;
    let secs = format
        .default_track(TrackType::Audio)
        .filter(|t| t.codec_params.as_ref().and_then(|c| c.audio()).is_some_and(|a| symphonia::default::get_codecs().get_audio_decoder(a.codec).is_some()))
        .map(length)
        .ok_or("This file isn't music that TermiPlay can play.")?;
    let mut song = Song { secs, ..unread(p, meta) };
    let mut album_artist = String::new();
    each_revision(format.as_mut(), |r| {
        for c in containers(r) {
            // The first of a kind counts within one set of tags, and a later set corrects an earlier one.
            let (mut title, mut artist, mut others, mut album, mut number) = Default::default();
            for tag in &c.tags {
                match &tag.std {
                    Some(StandardTag::TrackTitle(v)) => first(&mut title, v),
                    Some(StandardTag::Artist(v)) => first(&mut artist, v),
                    Some(StandardTag::AlbumArtist(v)) => first(&mut others, v),
                    Some(StandardTag::Album(v)) => first(&mut album, v),
                    Some(StandardTag::TrackNumber(n)) if number == 0 => number = u32::try_from(*n).unwrap_or(0),
                    _ => {}
                }
            }
            for (to, from) in [(&mut song.title, title), (&mut song.artist, artist), (&mut album_artist, others), (&mut song.album, album)] {
                if !from.is_empty() {
                    *to = from;
                }
            }
            if number > 0 {
                song.number = number;
            }
        }
    });
    if song.artist.is_empty() {
        song.artist = album_artist;
    }
    // symphonia 0.6.1 reads a WAV file's tags and then drops them.
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) {
        wav_tags(p, &mut song);
    }
    fill_from_name(&mut song);
    Ok(song)
}

/// A song of which only the file's size and date are known.
fn unread(p: &Path, meta: &Metadata) -> Song {
    Song { path: p.into(), title: String::new(), artist: String::new(), album: String::new(), number: 0, secs: 0, size: meta.len(), changed: changed(meta) }
}

/// A song of which only the name is known. It is looked at again the next time.
fn named(p: &Path, meta: &Metadata) -> Song {
    let mut song = Song { changed: 0, ..unread(p, meta) };
    fill_from_name(&mut song);
    song
}

/// What the tags left out, taken from the file's name.
fn fill_from_name(song: &mut Song) {
    let (number, artist, title) = from_name(&clean(&song.path.file_stem().unwrap_or_default().to_string_lossy()));
    if song.title.is_empty() {
        // A name can consist of nothing that may be shown.
        song.title = if title.is_empty() { "Unknown".into() } else { title };
    }
    if song.artist.is_empty() {
        song.artist = artist;
    }
    if song.number == 0 {
        song.number = number;
    }
}

/// The songs in a folder and the folders in it. Files that haven't changed since `known` was made are not opened again.
/// A file that is only online is not fetched: it is listed by its name.
/// `each` is told how many have been found so far. After `stop`, what was found until then is returned.
pub fn scan(dir: &Path, known: &[Song], stop: &AtomicBool, each: &mut dyn FnMut(usize)) -> Vec<Song> {
    walk(dir, known, stop, each, MOST)
}

fn walk(dir: &Path, known: &[Song], stop: &AtomicBool, each: &mut dyn FnMut(usize), most: usize) -> Vec<Song> {
    let old: HashMap<&Path, &Song> = known.iter().map(|s| (s.path.as_path(), s)).collect();
    let mut found = Vec::new();
    // Folders by their real place, so that none is read twice, however it is reached.
    let mut seen = HashSet::new();
    let root = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    // Links wait until the folders themselves are done, so that songs are listed where they are.
    let (mut folders, mut links) = (vec![(dir.to_path_buf(), 0)], Vec::new());
    'all: while let Some((d, deep)) = folders.pop().or_else(|| links.pop()) {
        // A junction to a whole drive must not lead through all of it.
        if stop.load(Relaxed) || seen.len() >= MOST {
            break;
        }
        // Some virtual drives can't say where a folder really is.
        let real = fs::canonicalize(&d).unwrap_or_else(|_| d.clone());
        if !seen.insert(real.clone()) {
            continue;
        }
        let Ok(list) = fs::read_dir(&d) else { continue };
        for entry in list.flatten() {
            if found.len() >= most || stop.load(Relaxed) {
                break 'all;
            }
            let path = entry.path();
            let Ok(own) = entry.metadata() else { continue };
            let link = own.file_type().is_symlink();
            let Ok(meta) = (if link { fs::metadata(&path) } else { Ok(own.clone()) }) else { continue };
            if meta.is_dir() {
                let hidden = (own.file_attributes() | meta.file_attributes()) & HIDDEN != 0 || entry.file_name().to_string_lossy().starts_with('.');
                // A link to a folder that holds this one, or the chosen one, would lead through everything above it.
                if deep < DEEPEST && !hidden && !(link && fs::canonicalize(&path).map_or(true, |to| real.starts_with(&to) || root.starts_with(&to))) {
                    if link { &mut links } else { &mut folders }.push((path, deep + 1));
                }
            } else if is_music(&path) {
                let song = match old.get(path.as_path()) {
                    Some(s) if s.size == meta.len() && s.changed == changed(&meta) => (*s).clone(),
                    // Once the file is here, its date no longer matches and it is read.
                    _ if meta.file_attributes() & ONLINE_ONLY != 0 => {
                        if path.to_str().is_none() {
                            continue;
                        }
                        named(&path, &meta)
                    }
                    _ => match read(&path) {
                        Ok(s) => s,
                        Err(_) => continue,
                    },
                };
                found.push(song);
                each(found.len());
            }
        }
    }
    found.sort_by_cached_key(|s| (s.artist.to_lowercase(), s.album.to_lowercase(), s.number, s.title.to_lowercase(), s.path.clone()));
    found
}

/// The picture inside a file, else the one lying beside it.
pub fn cover(p: &Path) -> Option<Vec<u8>> {
    embedded(p).or_else(|| beside(p))
}

/// The picture in the song's folder.
pub fn beside(p: &Path) -> Option<Vec<u8>> {
    ["cover.jpg", "folder.jpg", "cover.png", "folder.png"].iter().find_map(|name| picture(&p.with_file_name(name)))
}

fn embedded(p: &Path) -> Option<Vec<u8>> {
    let _here = mark::all().opens(mark::key_of(p), crate::stream::Song::stamp_of(fs::metadata(p)))?;
    let mut format = open(p)?;
    let (mut front, mut any) = (None, None);
    each_revision(format.as_mut(), |r| {
        for v in containers(r).flat_map(|c| &c.visuals).filter(|v| !v.data.is_empty() && v.data.len() <= PICTURE) {
            let to = if v.usage == Some(StandardVisualKey::FrontCover) { &mut front } else { &mut any };
            *to = Some(v.data.to_vec());
        }
    });
    front.or(any)
}

fn picture(p: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(p).ok()?.take(PICTURE as u64 + 1).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty() && bytes.len() <= PICTURE).then_some(bytes)
}

/// A file that can be read only so far. A tag may claim any size, and takes that much memory as it arrives; jumping over the sound costs nothing.
struct Capped {
    file: File,
    left: usize,
}

impl Read for Capped {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::Error::other("too much to read"));
        }
        let most = out.len().min(self.left);
        let n = self.file.read(&mut out[..most])?;
        self.left -= n;
        Ok(n)
    }
}

impl Seek for Capped {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

impl MediaSource for Capped {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.file.byte_len()
    }
}

/// Read as far as is needed to know what a file is. None when it isn't sound.
fn open(p: &Path) -> Option<Box<dyn FormatReader>> {
    let file = File::open(p).ok()?;
    let mut hint = Hint::new();
    if let Some(e) = p.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let source = MediaSourceStream::new(Box::new(Capped { file, left: READ }), Default::default());
    symphonia::default::get_probe().probe(&hint, source, FormatOptions::default(), MetadataOptions::default()).ok()
}

/// A file can carry several sets of tags; they come oldest first.
fn each_revision(format: &mut dyn FormatReader, mut take: impl FnMut(&MetadataRevision)) {
    let mut all = format.metadata();
    loop {
        if let Some(r) = all.current() {
            take(r);
        }
        if all.pop().is_none() {
            break;
        }
    }
}

fn containers(r: &MetadataRevision) -> impl Iterator<Item = &MetadataContainer> {
    std::iter::once(&r.media).chain(r.per_track.iter().map(|t| &t.metadata))
}

/// The INFO list of a WAV file, which may come before or after the sound.
fn wav_tags(p: &Path, song: &mut Song) -> Option<()> {
    let mut f = File::open(p).ok()?;
    let mut head = [0; 12];
    f.read_exact(&mut head).ok()?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return None;
    }
    // A real file has a handful of parts.
    for _ in 0..64 {
        let mut head = [0; 8];
        f.read_exact(&mut head).ok()?;
        let len = u32::from_le_bytes(head[4..].try_into().unwrap());
        let mut skip = i64::from(len) + i64::from(len % 2);
        if &head[..4] == b"LIST" && len <= 64 * 1024 {
            let mut list = Vec::new();
            (&mut f).take(len.into()).read_to_end(&mut list).ok()?;
            skip -= list.len() as i64;
            let mut rest = list.strip_prefix(b"INFO").unwrap_or_default();
            while let Some((head, after)) = rest.split_at_checked(8) {
                let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
                let value = &after[..len.min(after.len())];
                let value = value.split(|b| *b == 0).next().unwrap_or_default();
                // Older programs wrote these in the Windows code page, close to Latin-1.
                let value = clean(&std::str::from_utf8(value).map_or_else(|_| value.iter().map(|b| char::from(*b)).collect(), String::from));
                match &head[..4] {
                    b"INAM" if !value.is_empty() => song.title = value,
                    b"IART" if !value.is_empty() => song.artist = value,
                    b"IPRD" if !value.is_empty() => song.album = value,
                    b"ITRK" | b"IPRT" => song.number = value.split('/').next().and_then(|n| n.parse().ok()).unwrap_or(song.number),
                    _ => {}
                }
                rest = after.get(len.saturating_add(len % 2)..).unwrap_or_default();
            }
        }
        f.seek_relative(skip).ok()?;
    }
    Some(())
}

/// Whole seconds, 0 when the file doesn't say.
fn length(t: &Track) -> u32 {
    let secs = match (t.duration, t.time_base, t.num_frames, t.codec_params.as_ref().and_then(|c| c.audio()).and_then(|a| a.sample_rate)) {
        (Some(d), Some(base), ..) => u128::from(d.get()) * u128::from(base.numer.get()) / u128::from(base.denom.get()),
        (_, _, Some(n), Some(rate)) if rate > 0 => u128::from(n / u64::from(rate)),
        _ => 0,
    };
    u32::try_from(secs).unwrap_or(0)
}

fn changed(m: &Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

fn first(to: &mut String, value: &str) {
    if to.is_empty() {
        *to = clean(value);
    }
}

/// Tags and names end up on a terminal, which must not take orders from them.
pub fn clean(s: &str) -> String {
    let order = |c: char| c.is_control() || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let kept: String = s.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !order(*c)).take(LONGEST).collect();
    kept.trim().into()
}

/// Number, artist and title from a name such as "03 - Artist - Title (2015)".
fn from_name(name: &str) -> (u32, String, String) {
    let (number, rest) = numbered(name);
    let rest = without_year(rest);
    match rest.split_once(" - ") {
        Some((artist, title)) => (number, artist.trim().into(), title.trim().into()),
        None => (number, String::new(), rest.into()),
    }
}

/// A track number in front. "99 Luftballons" and "1979" are titles, so more than a space must follow, unless the number starts with 0.
fn numbered(name: &str) -> (u32, &str) {
    let digits = name.len() - name.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (number, after) = name.split_at(digits);
    let rest = after.trim_start_matches([' ', '.', '-', '_', ')']);
    let mark = &after[..after.len() - rest.len()];
    let parted = match mark {
        "" => false,
        " " => number.starts_with('0'),
        // "1-800" and "21.12" are not numbered.
        "-" | "." => !rest.starts_with(|c: char| c.is_ascii_digit()),
        _ => true,
    };
    if (1..=3).contains(&digits) && parted && !rest.is_empty() { (number.parse().unwrap_or(0), rest) } else { (0, name) }
}

fn without_year(s: &str) -> &str {
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some((before, year)) = s.strip_suffix(close).and_then(|s| s.rsplit_once(open)) {
            let before = before.trim_end();
            if !before.is_empty() && year.len() == 4 && (year.starts_with("19") || year.starts_with("20")) && year.bytes().all(|b| b.is_ascii_digit()) {
                return before;
            }
        }
    }
    s
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A folder of its own, removed afterwards.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("tp-local-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }

        fn put(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, bytes).unwrap();
            p
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn join(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    fn chunk(id: &[u8], body: &[u8]) -> Vec<u8> {
        join(&[id, &(body.len() as u32).to_le_bytes(), body, &[0][..body.len() % 2]])
    }

    /// `secs` of silence, with a LIST INFO part when tags are given.
    fn wav(secs: u32, tags: &[(&[u8], &str)]) -> Vec<u8> {
        let format = join(&[&1u16.to_le_bytes(), &1u16.to_le_bytes(), &8000u32.to_le_bytes(), &8000u32.to_le_bytes(), &1u16.to_le_bytes(), &8u16.to_le_bytes()]);
        let mut info = b"INFO".to_vec();
        for (id, v) in tags {
            info.extend(chunk(id, &join(&[v.as_bytes(), b"\0"])));
        }
        let list = if tags.is_empty() { Vec::new() } else { chunk(b"LIST", &info) };
        let body = join(&[b"WAVE", &chunk(b"fmt ", &format), &list, &chunk(b"data", &vec![128; 8000 * secs as usize])]);
        chunk(b"RIFF", &body)
    }

    fn syncsafe(n: usize) -> [u8; 4] {
        [(n >> 21) as u8 & 127, (n >> 14) as u8 & 127, (n >> 7) as u8 & 127, n as u8 & 127]
    }

    fn frame(id: &[u8], body: &[u8]) -> Vec<u8> {
        join(&[id, &(body.len() as u32).to_be_bytes(), &[0, 0], body])
    }

    fn text(id: &[u8], v: &str) -> Vec<u8> {
        frame(id, &join(&[&[3], v.as_bytes()]))
    }

    fn apic(kind: u8, data: &[u8]) -> Vec<u8> {
        frame(b"APIC", &join(&[b"\0image/jpeg\0", &[kind], b"\0", data]))
    }

    /// An ID3v2.3 tag and half a second or so of MPEG frames.
    fn mp3(frames: &[Vec<u8>]) -> Vec<u8> {
        let tags = frames.concat();
        let mut audio = vec![0; 417];
        audio[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        join(&[b"ID3\x03\0\0", &syncsafe(tags.len()), &tags, &audio.repeat(40)])
    }

    fn block(kind: u8, body: &[u8]) -> Vec<u8> {
        join(&[&[kind], &(body.len() as u32).to_be_bytes()[1..], body])
    }

    /// The head of a FLAC file of 7 seconds: stream info, comments and a picture.
    fn flac(comments: &[&str], picture: &[u8]) -> Vec<u8> {
        let info = join(&[&4096u16.to_be_bytes(), &4096u16.to_be_bytes(), &[0; 6], &((44100u64 << 44) | (1 << 41) | (15 << 36) | (44100 * 7)).to_be_bytes(), &[0; 16]]);
        let le = |s: &str| join(&[&(s.len() as u32).to_le_bytes(), s.as_bytes()]);
        let mut vorbis = join(&[&le("test"), &(comments.len() as u32).to_le_bytes()]);
        for c in comments {
            vorbis.extend(le(c));
        }
        let n = |v: usize| (v as u32).to_be_bytes();
        let pic = join(&[&n(3), &n(10), b"image/jpeg", &n(0), &[0; 16], &n(picture.len()), picture]);
        // The start of a first frame, with its checksum.
        let mut sound = vec![0xff, 0xf8, 0xc9, 0x18, 0x00];
        sound.push(sound.iter().fold(0u8, |crc, b| (0..8).fold(crc ^ b, |c, _| (c << 1) ^ if c & 0x80 != 0 { 7 } else { 0 })));
        sound.resize(64, 0);
        join(&[b"fLaC", &block(0, &info), &block(4, &vorbis), &block(0x86, &pic), &sound])
    }

    fn atom(id: &[u8], body: &[&[u8]]) -> Vec<u8> {
        let body = body.concat();
        join(&[&(body.len() as u32 + 8).to_be_bytes(), id, &body])
    }

    /// A fragmented MP4 as saved songs are: AAC, tags and a cover, its length in the segment index if asked.
    fn m4a(picture: &[u8], index: bool) -> Vec<u8> {
        m4a_of(picture, index, &[0; 8])
    }

    /// `run` is what the list of the first samples says.
    fn m4a_of(picture: &[u8], index: bool, run: &[u8]) -> Vec<u8> {
        let n = |v: u32| v.to_be_bytes();
        let esds = atom(b"esds", &[&n(0), &[3, 25, 0, 1, 0, 4, 17, 0x40, 0x15, 0, 0, 0], &n(128000), &n(128000), &[5, 2, 0x12, 0x10, 6, 1, 2]]);
        let mp4a = atom(b"mp4a", &[&[0; 6], &[0, 1], &[0; 8], &[0, 2, 0, 16], &n(0), &n(44100 << 16), &esds]);
        let stbl = atom(b"stbl", &[&atom(b"stsd", &[&n(0), &n(1), &mp4a]), &atom(b"stts", &[&n(0), &n(0)]), &atom(b"stsc", &[&n(0), &n(0)]), &atom(b"stsz", &[&n(0), &n(0), &n(0)]), &atom(b"stco", &[&n(0), &n(0)])]);
        let hdlr = |kind: &[u8]| atom(b"hdlr", &[&n(0), &n(0), kind, &[0; 13]]);
        let mdhd = atom(b"mdhd", &[&n(0), &n(0), &n(0), &n(44100), &n(0), &[0x55, 0xc4, 0, 0]]);
        let minf = atom(b"minf", &[&atom(b"smhd", &[&n(0), &n(0)]), &stbl]);
        let tkhd = atom(b"tkhd", &[&n(3), &n(0), &n(0), &n(1), &n(0), &n(0), &[0; 60]]);
        let trak = atom(b"trak", &[&tkhd, &atom(b"mdia", &[&mdhd, &hdlr(b"soun"), &minf])]);
        let data = |kind: u32, v: &[u8]| atom(b"data", &[&n(kind), &n(0), v]);
        let item = |id: &[u8], v: &str| atom(id, &[&data(1, v.as_bytes())]);
        let ilst = atom(b"ilst", &[&item(b"\xa9nam", "Saved Title"), &item(b"\xa9ART", "Saved Artist"), &item(b"\xa9alb", "Saved Album"), &atom(b"trkn", &[&data(0, &[0, 0, 0, 4, 0, 9, 0, 0])]), &atom(b"covr", &[&data(13, picture)])]);
        let udta = atom(b"udta", &[&atom(b"meta", &[&n(0), &hdlr(b"mdir"), &ilst])]);
        let mvhd = atom(b"mvhd", &[&n(0), &n(0), &n(0), &n(1000), &n(0), &[0; 76], &n(2)]);
        let mvex = atom(b"mvex", &[&atom(b"trex", &[&n(0), &n(1), &n(1), &n(0), &n(0), &n(0)])]);
        let ftyp = atom(b"ftyp", &[b"dash", &n(0), b"iso6mp41"]);
        let moov = atom(b"moov", &[&mvhd, &trak, &mvex, &udta]);
        let sidx = atom(b"sidx", &[&n(0), &n(1), &n(44100), &n(0), &n(0), &[0, 0, 0, 1], &n(100), &n(44100 * 9), &n(0x9000_0000)]);
        let tfhd = atom(b"tfhd", &[&n(0x20000), &n(1)]);
        let trun = atom(b"trun", &[run]);
        let moof = atom(b"moof", &[&atom(b"mfhd", &[&n(0), &n(1)]), &atom(b"traf", &[&tfhd, &trun])]);
        join(&[&ftyp, &moov, if index { &sidx } else { &[] }, &moof, &atom(b"mdat", &[&[0; 64]])])
    }

    /// One wrong field: the first sample is said to have a length of its own, and has none. symphonia 0.6.1 panics over that when the song is read.
    pub(crate) fn broken() -> Vec<u8> {
        m4a_of(b"jpeg", true, &[0, 0, 0, 4, 0, 0, 0, 1, 0, 0, 0, 4])
    }

    pub(crate) fn whole() -> Vec<u8> {
        mp3(&[text(b"TIT2", "Tagged"), text(b"TPE1", "Somebody")])
    }

    /// What a mark for each file costs. cargo test scan_of_a_thousand -- --ignored --nocapture
    #[test]
    #[ignore]
    fn scan_of_a_thousand() {
        let (d, home) = (Dir::new("speed"), Dir::new("speed-home"));
        let b = whole();
        (0..1000).for_each(|i| _ = d.put(&format!("{}/{i}.mp3", i / 50), &b));
        crate::mood::mark::all().open(&home.0);
        let mut all: Vec<f64> = (0..15).map(|_| {
            let from = std::time::Instant::now();
            assert_eq!(scan(&d.0, &[], &AtomicBool::new(false), &mut |_| ()).len(), 1000);
            from.elapsed().as_secs_f64() * 1000.0
        }).collect();
        crate::mood::mark::all().close();
        all.sort_by(f64::total_cmp);
        println!("1000 files: {:.0} ms at best, {:.0} ms in the middle, {:.0} ms at worst", all[0], all[7], all[14]);
    }

    fn page(kind: u8, granule: u64, number: u32, packet: &[u8]) -> Vec<u8> {
        let mut table = vec![255; packet.len() / 255];
        // No end is marked on a page whose packet goes on in the next one.
        if granule != u64::MAX {
            table.push((packet.len() % 255) as u8);
        }
        let mut p = join(&[b"OggS", &[0, kind], &granule.to_le_bytes(), &7u32.to_le_bytes(), &number.to_le_bytes(), &[0; 4], &[table.len() as u8], &table, packet]);
        let crc = p.iter().fold(0u32, |crc, b| (0..8).fold(crc ^ (u32::from(*b) << 24), |c, _| (c << 1) ^ if c >> 31 != 0 { 0x04c1_1db7 } else { 0 }));
        p[22..26].copy_from_slice(&crc.to_le_bytes());
        p
    }

    /// The smallest Vorbis setup header: one codebook, floor, residue, mapping and mode, written from the low bit up.
    fn setup() -> Vec<u8> {
        let (mut out, mut used) = (b"\x05vorbis".to_vec(), 8);
        for (value, bits) in [(0u32, 8), (0x564342, 24), (1, 16), (1, 24), (0, 7), (0, 4), (0, 6), (0, 16), (0, 6), (1, 16), (0, 11), (0, 6), (0, 16), (0, 72), (0, 6), (0, 8), (0, 4), (0, 6), (0, 16), (0, 4), (0, 24), (0, 6), (0, 1), (0, 16), (0, 16), (0, 8), (1, 1)] {
            for i in 0..bits {
                if used == 8 {
                    out.push(0);
                    used = 0;
                }
                *out.last_mut().unwrap() |= ((value.checked_shr(i).unwrap_or(0) & 1) as u8) << used;
                used += 1;
            }
        }
        out
    }

    /// Ogg Vorbis of 5 seconds: the three headers and one page of sound.
    fn ogg(comments: &[&str]) -> Vec<u8> {
        let le = |s: &str| join(&[&(s.len() as u32).to_le_bytes(), s.as_bytes()]);
        let ident = join(&[b"\x01vorbis", &[0; 4], &[2], &44100u32.to_le_bytes(), &[0; 12], &[0xb8, 1]]);
        let mut said = join(&[b"\x03vorbis", &le("test"), &(comments.len() as u32).to_le_bytes()]);
        for c in comments {
            said.extend(le(c));
        }
        said.push(1);
        let mut pages = page(2, 0, 0, &ident);
        // A long comment goes over several pages.
        let mut number = 1;
        let mut pieces = said.chunks(255 * 254).peekable();
        while let Some(piece) = pieces.next() {
            let goes_on = pieces.peek().is_some();
            pages.extend(page(u8::from(number > 1), if goes_on { u64::MAX } else { 0 }, number, piece));
            number += 1;
        }
        pages.extend(page(0, 0, number, &setup()));
        pages.extend(page(4, 44100 * 5, number + 1, &[0; 40]));
        pages
    }

    /// AAC in its bare form, with an ID3v2 tag in front.
    fn aac(frames: &[Vec<u8>]) -> Vec<u8> {
        let tags = frames.concat();
        let mut sound = vec![0xff, 0xf1, 0x50, 0x80, 27 >> 3, (27 & 7) << 5 | 0x1f, 0xfc];
        sound.resize(27, 0);
        join(&[b"ID3\x03\0\0", &syncsafe(tags.len()), &tags, &sound.repeat(40)])
    }

    fn said(s: &Song) -> (&str, &str, &str, u32) {
        (&s.title, &s.artist, &s.album, s.number)
    }

    fn quiet(dir: &Path, known: &[Song]) -> Vec<Song> {
        scan(dir, known, &AtomicBool::new(false), &mut |_| {})
    }

    fn titles(v: &[Song]) -> Vec<&str> {
        v.iter().map(|s| s.title.as_str()).collect()
    }

    fn run(program: &str, args: &[&std::ffi::OsStr]) {
        assert!(std::process::Command::new(program).args(args).output().unwrap().status.success(), "{program} failed");
    }

    #[test]
    fn names_say_what_tags_do_not() {
        for (name, number, artist, title) in [
            ("03 - Artist - Title", 3, "Artist", "Title"),
            ("Artist - Title (2015)", 0, "Artist", "Title"),
            ("Title [1999]", 0, "", "Title"),
            ("Just a title", 0, "", "Just a title"),
            ("03. Title", 3, "", "Title"),
            ("03 Title", 3, "", "Title"),
            ("7_Title", 7, "", "Title"),
            ("12) Title", 12, "", "Title"),
            ("99 Luftballons", 0, "", "99 Luftballons"),
            ("1979", 0, "", "1979"),
            ("50 Cent - In Da Club", 0, "50 Cent", "In Da Club"),
            ("1-800-273", 0, "", "1-800-273"),
            ("05", 0, "", "05"),
            ("(2015)", 0, "", "(2015)"),
            ("Title (Live)", 0, "", "Title (Live)"),
        ] {
            assert_eq!(from_name(name), (number, artist.into(), title.into()), "{name}");
        }
        assert!(is_music(Path::new("a.MP3")) && is_music(Path::new("a.flac")) && !is_music(Path::new("a.opus")) && !is_music(Path::new("mp3")));
    }

    #[test]
    fn tags_of_each_kind_are_read() {
        let d = Dir::new("tags");
        let p = d.put("a.wav", &wav(3, &[(b"INAM", "Wav Title"), (b"IART", "Wav Artist"), (b"IPRD", "Wav Album")]));
        let s = read(&p).unwrap();
        assert_eq!((said(&s), s.secs, s.size), (("Wav Title", "Wav Artist", "Wav Album", 0), 3, fs::metadata(&p).unwrap().len()));
        assert!(s.changed > 0 && s.path == p);

        let s = read(&d.put("b.mp3", &mp3(&[text(b"TIT2", "Mp3 Title"), text(b"TPE1", "Mp3 Artist"), text(b"TALB", "Mp3 Album"), text(b"TRCK", "3/12")]))).unwrap();
        assert_eq!(said(&s), ("Mp3 Title", "Mp3 Artist", "Mp3 Album", 3));
        assert_eq!(s.secs, 1);
        // The album's artist stands in when no other is named.
        let s = read(&d.put("c.mp3", &mp3(&[text(b"TPE2", "Band")]))).unwrap();
        assert_eq!(s.artist, "Band");

        let s = read(&d.put("d.flac", &flac(&["TITLE=Flac Title", "ARTIST=One", "ARTIST=Two", "ALBUM=Flac Album", "TRACKNUMBER=5"], b"art"))).unwrap();
        assert_eq!((said(&s), s.secs), (("Flac Title", "One", "Flac Album", 5), 7));

        let s = read(&d.put("e.m4a", &m4a(b"jpeg", true))).unwrap();
        assert_eq!((said(&s), s.secs), (("Saved Title", "Saved Artist", "Saved Album", 4), 9));
        assert_eq!(read(&d.put("f.m4a", &m4a(b"jpeg", false))).unwrap().secs, 0, "no length known");

        let s = read(&d.put("g.ogg", &ogg(&["TITLE=Ogg Title", "ARTIST=Ogg Artist", "ALBUM=Ogg Album", "TRACKNUMBER=6"]))).unwrap();
        assert_eq!((said(&s), s.secs), (("Ogg Title", "Ogg Artist", "Ogg Album", 6), 5));
        let s = read(&d.put("h.aac", &aac(&[text(b"TIT2", "Aac Title"), text(b"TPE1", "Aac Artist")]))).unwrap();
        assert_eq!(said(&s), ("Aac Title", "Aac Artist", "", 0));
    }

    #[test]
    fn missing_empty_and_unsafe_tags() {
        let d = Dir::new("names");
        let s = read(&d.put("03 - Artist - Title.mp3", &mp3(&[]))).unwrap();
        assert_eq!(said(&s), ("Title", "Artist", "", 3));
        let s = read(&d.put("Artist - Title (2015).flac", &flac(&["TITLE=", "ARTIST=  ", "TRACKNUMBER=x"], b""))).unwrap();
        assert_eq!(said(&s), ("Title", "Artist", "", 0));
        let s = read(&d.put("04 Name.wav", &wav(1, &[(b"INAM", "")]))).unwrap();
        assert_eq!(said(&s), ("Name", "", "", 4));
        // Tags after the sound count too.
        let mut late = wav(1, &[]);
        late.extend(chunk(b"LIST", &join(&[b"INFO", &chunk(b"INAM", b"Caf\xe9\0"), &chunk(b"ITRK", b"8\0")])));
        let size = (late.len() as u32 - 8).to_le_bytes();
        late[4..8].copy_from_slice(&size);
        let s = read(&d.put("late.wav", &late)).unwrap();
        assert_eq!(said(&s), ("Caf\u{e9}", "", "", 8));
        let long = "x".repeat(5000);
        let s = read(&d.put("g.mp3", &mp3(&[text(b"TIT2", "\x1b[2JBad\r\n\u{9b}Title\u{202e}\x07"), text(b"TPE1", &long)]))).unwrap();
        assert_eq!((s.title.as_str(), s.artist.len()), ("[2JBad  Title", LONGEST));
        assert_eq!(read(&d.put("\u{200e}.mp3", &mp3(&[]))).unwrap().title, "Unknown");
        assert_eq!(clean("a\u{61c}b"), "ab");
        assert_eq!(read(&d.put("n.wav", &wav(1, &[(b"ITRK", "3/12")]))).unwrap().number, 3);
    }

    #[test]
    fn what_is_not_music_is_refused_quickly() {
        let d = Dir::new("bad");
        let noise: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8 & 0x7f).collect();
        let started = Instant::now();
        for (name, bytes) in [("text.mp3", b"This is a letter, not a song. ".repeat(200)), ("empty.flac", Vec::new()), ("noise.wav", noise.clone()), ("noise.m4a", noise), ("page.ogg", b"<html></html>".to_vec())] {
            let p = d.put(name, &bytes);
            assert!(read(&p).is_err(), "{name}");
            assert_eq!(cover(&p), None, "{name}");
        }
        assert!(read(&d.0.join("absent.mp3")).is_err() && read(&d.0).is_err());
        assert!(quiet(&d.0, &[]).is_empty());
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
    }

    /// A tag takes memory as it is read, so reading stops at a limit. Sound that is jumped over doesn't count.
    #[test]
    fn huge_tags_are_not_taken_in() {
        let d = Dir::new("huge");
        let big = vec![b'x'; READ + 1];
        let comment = format!("COMMENT={}", String::from_utf8_lossy(&big));
        for (name, bytes) in [("a.mp3", mp3(&[apic(3, &big)])), ("b.m4a", m4a(&big, true)), ("c.flac", flac(&[], &big)), ("d.ogg", ogg(&[&comment])), ("e.aac", aac(&[apic(3, &big)]))] {
            let p = d.put(name, &bytes);
            assert!(read(&p).is_err(), "{name}");
            assert_eq!(cover(&p), None, "{name}");
        }
        // The description of a song may also come after its sound.
        let short = m4a(b"art", false);
        let (kind, rest) = short.split_at(u32::from_be_bytes(short[..4].try_into().unwrap()) as usize);
        let late = join(&[kind, &atom(b"mdat", &[&vec![0; 2 * READ]]), rest]);
        assert_eq!(read(&d.put("late.m4a", &late)).unwrap().title, "Saved Title");
    }

    /// A file that is only online would be downloaded by opening it.
    #[test]
    fn online_only_files_are_not_opened() {
        let d = Dir::new("online");
        let p = d.put("03 - Band - Away.mp3", &mp3(&[text(b"TIT2", "From the tags")]));
        d.put("junk.mp3", b"not music at all");
        let offline = |on: &str| {
            for name in ["03 - Band - Away.mp3", "junk.mp3"] {
                run("attrib", &[on.as_ref(), d.0.join(name).as_os_str()]);
            }
        };
        offline("+o");
        let found = quiet(&d.0, &[]);
        assert_eq!(titles(&found), ["junk", "Away"]);
        assert_eq!((said(&found[1]), found[1].secs, found[1].changed), (("Away", "Band", "", 3), 0, 0));
        offline("-o");
        // Once it is here it is read, and what was read is kept when it goes away again.
        let here = quiet(&d.0, &found);
        assert_eq!(titles(&here), ["From the tags"]);
        assert_eq!(here[0].path, p);
        offline("+o");
        assert_eq!(titles(&quiet(&d.0, &here)), ["junk", "From the tags"]);
    }

    /// Cut short anywhere, or with wrong bytes and wild lengths: an error or a song, never a panic or a long wait.
    #[test]
    fn damaged_files() {
        let d = Dir::new("damaged");
        let whole = [
            ("a.wav", wav(1, &[(b"INAM", "T")])),
            ("b.mp3", mp3(&[text(b"TIT2", "T"), apic(3, b"art")])),
            ("c.flac", flac(&["TITLE=T"], b"art")),
            ("d.m4a", m4a(b"art", true)),
            ("e.ogg", ogg(&["TITLE=T"])),
            ("f.aac", aac(&[text(b"TIT2", "T")])),
        ];
        let started = Instant::now();
        for (name, good) in &whole {
            // Past the tags there is only sound.
            let head = good.len().min(1200);
            for at in (0..head).step_by(5) {
                let mut cases = vec![good[..at].to_vec()];
                for wild in [&[0xff; 4][..], &[0; 4], &[0x7f, 0xff, 0xff, 0xf0]] {
                    let mut b = good.clone();
                    b.iter_mut().skip(at).zip(wild).for_each(|(b, w)| *b = *w);
                    cases.push(b);
                }
                for bytes in cases {
                    let p = d.put(name, &bytes);
                    let t = Instant::now();
                    let _ = read(&p);
                    let _ = cover(&p);
                    assert!(t.elapsed() < Duration::from_secs(5), "{name} at {at}: {:?}", t.elapsed());
                }
            }
        }
        println!("damaged files took {:?}", started.elapsed());
    }

    #[test]
    fn covers() {
        let d = Dir::new("covers");
        let front = d.put("a.mp3", &mp3(&[apic(4, b"back"), apic(3, b"front"), apic(0, b"other")]));
        assert_eq!(cover(&front).unwrap(), b"front");
        assert_eq!(cover(&d.put("b.flac", &flac(&[], b"flac art"))).unwrap(), b"flac art");
        assert_eq!(cover(&d.put("c.m4a", &m4a(b"m4a art", true))).unwrap(), b"m4a art");
        let big = vec![7; PICTURE + 1];
        let huge = [d.put("huge/d.mp3", &mp3(&[apic(3, &big)])), d.put("huge/e.m4a", &m4a(&big, true)), d.put("huge/f.flac", &flac(&[], &big))];
        for p in &huge {
            assert_eq!(cover(p), None, "{p:?}");
            assert!(read(p).is_ok(), "{p:?}");
        }
        d.put("huge/folder.jpg", b"folder");
        assert_eq!(cover(&huge[0]).unwrap(), b"folder");
        d.put("huge/cover.jpg", b"beside");
        assert_eq!(cover(&huge[1]).unwrap(), b"beside");
        d.put("huge/cover.jpg", &big);
        assert_eq!(cover(&huge[2]).unwrap(), b"folder", "one that is too large is passed over");
    }

    #[test]
    fn scans_in_order_and_takes_known_songs() {
        let d = Dir::new("scan");
        for name in ["b - Two.wav", "a - 02 z.wav", "sub/A - One.wav", "notes.txt", "x.opus"] {
            d.put(name, &wav(1, &[]));
        }
        d.put("broken.mp3", b"no");
        let mut counts = Vec::new();
        let all = scan(&d.0, &[], &AtomicBool::new(false), &mut |n| counts.push(n));
        assert_eq!(titles(&all), ["02 z", "One", "Two"]);
        assert_eq!(counts, [1, 2, 3]);

        // Unchanged files are not opened: what was known stays, even for a file that can no longer be read as music.
        let mut known = all.clone();
        known[0].title = "0 remembered".into();
        let p = known[0].path.clone();
        let when = fs::metadata(&p).unwrap().modified().unwrap();
        fs::write(&p, vec![0; known[0].size as usize]).unwrap();
        File::options().write(true).open(&p).unwrap().set_modified(when).unwrap();
        assert_eq!(titles(&quiet(&d.0, &known)), ["0 remembered", "One", "Two"]);
        File::options().write(true).open(&p).unwrap().set_modified(when + Duration::from_secs(5)).unwrap();
        assert_eq!(titles(&quiet(&d.0, &known)), ["One", "Two"]);

        let stop = AtomicBool::new(false);
        assert_eq!(scan(&d.0, &[], &stop, &mut |_| stop.store(true, Relaxed)).len(), 1);
        assert!(scan(&d.0, &[], &stop, &mut |_| {}).is_empty());
        assert_eq!(walk(&d.0, &[], &AtomicBool::new(false), &mut |_| {}, 1).len(), 1);
        assert!(quiet(&d.0.join("absent"), &[]).is_empty());
    }

    #[test]
    fn goes_twelve_folders_deep_and_no_further() {
        let d = Dir::new("deep");
        let mut at = String::new();
        for n in 1..=14 {
            at += "f/";
            d.put(&format!("{at}{n}.wav"), &wav(0, &[]));
        }
        let mut numbers: Vec<u32> = quiet(&d.0, &[]).iter().map(|s| s.title.parse().unwrap()).collect();
        numbers.sort();
        assert_eq!(numbers, (1..=DEEPEST as u32).collect::<Vec<_>>());
    }

    /// A folder that can't be listed, until this is dropped, so that it can be cleared up even after a failure.
    struct Denied<'a>(&'a Path, String);

    impl<'a> Denied<'a> {
        fn new(p: &'a Path) -> Denied<'a> {
            let me = std::env::var("USERNAME").unwrap();
            run("icacls", &[p.as_os_str(), "/deny".as_ref(), format!("{me}:(RD)").as_ref()]);
            Denied(p, me)
        }
    }

    impl Drop for Denied<'_> {
        fn drop(&mut self) {
            run("icacls", &[self.0.as_os_str(), "/remove:d".as_ref(), self.1.as_ref()]);
        }
    }

    #[test]
    fn hidden_folders_links_and_locked_folders() {
        let d = Dir::new("links");
        let song = wav(1, &[]);
        d.put("home/music/in.wav", &song);
        d.put("home/music/.git/dot.wav", &song);
        d.put("home/music/secret/hidden.wav", &song);
        d.put("home/music/locked/locked.wav", &song);
        d.put("home/music/album/album.wav", &song);
        d.put("elsewhere/linked.wav", &song);
        d.put("home/above.wav", &song);
        let home = d.0.join("home");
        let music = home.join("music");
        run("attrib", &["+h".as_ref(), music.join("secret").as_os_str()]);
        let junction = |from: &str, to: &Path| run("cmd", &["/c".as_ref(), "mklink".as_ref(), "/J".as_ref(), d.0.join(from).as_os_str(), to.as_os_str()]);
        junction("home\\music\\album\\up", &home);
        junction("home\\music\\album\\round", &music);
        junction("home\\music\\again", &music.join("album"));
        junction("home\\music\\other", &d.0.join("elsewhere"));
        junction("elsewhere\\back", &music);
        // Holds the chosen folder, though not the folder this link is in.
        junction("elsewhere\\higher", &home);
        let locked = music.join("locked");
        let found = {
            let _denied = Denied::new(&locked);
            quiet(&music, &[])
        };
        // The junctions go first, so that clearing up can't follow them.
        for j in ["home\\music\\album\\up", "home\\music\\album\\round", "home\\music\\again", "home\\music\\other", "elsewhere\\back", "elsewhere\\higher"] {
            fs::remove_dir(d.0.join(j)).unwrap();
        }
        assert_eq!(titles(&found), ["album", "in", "linked"]);
        assert!(found.iter().any(|s| s.path == music.join("album").join("album.wav")), "listed where it is, not through a link");
    }
}
