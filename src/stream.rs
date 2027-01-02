//! Plays a YouTube song while it downloads: small pieces in, decoded sound out. Never holds the whole song.
use crate::audio::{Feed, Fit, RATE};
use crate::youtube::{self, Link};
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as Fault;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions, ReadBytes};
use symphonia::core::units::{Time, Timestamp};
use symphonia::default::formats::IsoMp4Reader;

/// About 8 seconds of sound.
const PIECE: u64 = 128 * 1024;
const RETRY: Duration = Duration::from_secs(30);
/// Seconds after which a new reader takes over.
const RENEW: f64 = 1800.0;
/// Seconds that count as the same moment: less than one sample.
const NEAR: f64 = 1e-5;
/// A jump begins so many seconds sooner, as the first packet after it can be faded or silent. They are left out again.
const LEAD: f64 = 0.1;

/// How many pieces the player waits for right now. Songs that are saved by themselves leave the connection to it meanwhile.
pub static ASKED: AtomicUsize = AtomicUsize::new(0);

struct Asked;

impl Asked {
    fn new() -> Asked {
        ASKED.fetch_add(1, Relaxed);
        Asked
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        ASKED.fetch_sub(1, Relaxed);
    }
}

/// Fetches bytes from..=to of a link.
type Get = fn(&str, u64, u64) -> Result<Vec<u8>, String>;

/// A song on the web: what its readers share, so that a new one begins with what the last one had.
struct Web {
    id: String,
    link: Mutex<Link>,
    len: u64,
    stop: Arc<AtomicBool>,
    get: Get,
    /// Bytes fetched at once.
    step: u64,
    near: Mutex<Near>,
    /// The start of the file up to the end of its index. Empty when it has none.
    head: Mutex<Option<Vec<u8>>>,
}

/// The piece that is being read.
#[derive(Default)]
struct Near {
    piece: Vec<u8>,
    from: u64,
    renewed: bool,
    /// The piece after this one, on its way, and where it starts.
    next: Option<(u64, Receiver<Result<Vec<u8>, String>>)>,
}

impl Near {
    fn holds(&self, at: u64) -> bool {
        at >= self.from && at - self.from < self.piece.len() as u64
    }
}

impl Web {
    fn new(id: &str, link: Link, stop: Arc<AtomicBool>, get: Get, step: u64) -> Web {
        Web { id: id.into(), len: link.len, link: Mutex::new(link), stop, get, step, near: Mutex::default(), head: Mutex::default() }
    }

    fn load(&self, n: &mut Near, from: u64) -> std::io::Result<()> {
        n.piece = self.fetch(n, from)?;
        (n.from, n.renewed) = (from, false);
        // The index is nearly always in the first piece. A jump needs it later.
        if from == 0 && let Ok(Some(h)) = head(&mut &n.piece[..]) {
            *self.head.lock().unwrap() = Some(h);
        }
        Ok(())
    }

    fn fetch(&self, n: &mut Near, from: u64) -> std::io::Result<Vec<u8>> {
        if let Some((_, rx)) = n.next.take().filter(|n| n.0 == from) {
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(p)) if !p.is_empty() => return Ok(p),
                    Err(RecvTimeoutError::Timeout) if !self.stop.load(Relaxed) => {}
                    // It went wrong: ask again below, where a new link or another try can help.
                    _ => break,
                }
            }
        }
        let _asked = Asked::new();
        let to = (from + self.step - 1).min(self.len - 1);
        let end = Instant::now() + RETRY;
        let mut wait = 300;
        loop {
            if self.stop.load(Relaxed) {
                return Err(Error::new(ErrorKind::Other, "stopped"));
            }
            let url = self.link.lock().unwrap().url.clone();
            match (self.get)(&url, from, to) {
                Ok(p) if !p.is_empty() => return Ok(p),
                Ok(_) => return Err(Error::new(ErrorKind::UnexpectedEof, "The song ended early.")),
                // The link ran out: get another and carry on at the same place.
                Err(e) if e.contains("refused") && !n.renewed => {
                    n.renewed = true;
                    youtube::forget_link(&self.id);
                    let l = youtube::lookup(&self.id, &self.stop).map_err(|e| Error::new(ErrorKind::Other, e))?;
                    *self.link.lock().unwrap() = l;
                }
                Err(e) if Instant::now() > end => return Err(Error::new(ErrorKind::Other, e)),
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(wait));
                    wait = (wait * 2).min(4000);
                }
            }
        }
    }

    /// Ask for the next piece while this one plays, so that a slow answer is not heard. A song that only waits for its turn doesn't get that far.
    fn ahead(&self, n: &mut Near, at: u64) {
        let from = n.from + n.piece.len() as u64;
        if at - n.from < n.piece.len() as u64 / 4 || from >= self.len || n.next.as_ref().is_some_and(|n| n.0 == from) {
            return;
        }
        let (tx, rx) = sync_channel(1);
        let (get, url, to) = (self.get, self.link.lock().unwrap().url.clone(), (from + self.step - 1).min(self.len - 1));
        if std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            let _asked = Asked::new();
            drop(tx.send(get(&url, from, to)))
        }).is_ok() {
            n.next = Some((from, rx));
        }
    }

    /// Where the part with this second starts in the file, and at which second it begins. None when the file has no index.
    fn part(self: &Arc<Web>, secs: f64) -> Option<(u64, f64)> {
        if self.head.lock().unwrap().is_none() {
            let h = head(&mut Remote::new(self, Vec::new())).ok()?.unwrap_or_default();
            *self.head.lock().unwrap() = Some(h);
        }
        part(self.head.lock().unwrap().as_ref()?, secs)
    }

    fn start(self: &Arc<Web>) -> Result<(Reader, Arc<AtomicU64>), String> {
        let r = Remote::new(self, Vec::new());
        let top = r.top.clone();
        Ok((r.reader()?, top))
    }

    /// A reader that begins with the part at this place. The one from the file's start walks to a place through everything before it
    /// and keeps what it passed: minutes of waiting and much memory in a video of many hours.
    fn reader(self: &Arc<Web>, place: u64) -> Option<(Reader, Arc<AtomicU64>)> {
        let f = front(self.head.lock().unwrap().as_ref()?, place)?;
        let r = Remote::new(self, f);
        let top = r.top.clone();
        Some((r.reader().ok()?, top))
    }
}

/// Reads a song on the web like a file.
struct Remote {
    web: Arc<Web>,
    at: u64,
    /// How far it has come.
    top: Arc<AtomicU64>,
    /// Read instead of the first bytes of the file.
    front: Vec<u8>,
}

impl Remote {
    fn new(web: &Arc<Web>, front: Vec<u8>) -> Remote {
        Remote { web: web.clone(), at: 0, top: Arc::default(), front }
    }

    /// YouTube's songs are all mp4. Finding that out would also read the end of the file: a request more for every jump.
    fn reader(self) -> Result<Reader, String> {
        let mut mss = MediaSourceStream::new(Box::new(self), MediaSourceStreamOptions { buffer_len: 64 * 1024 });
        // It expects to be called after the first size, as the search for the kind leaves it.
        let format = mss.read_be_u32().map_err(Fault::from).and_then(|_| IsoMp4Reader::try_new(mss, FormatOptions::default())).map_err(|_| "This song's audio can't be read.")?;
        with_track(Box::new(format))
    }
}

impl Read for Remote {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.web.len || out.is_empty() {
            return Ok(0);
        }
        if let Some(f) = self.front.get(self.at as usize..).filter(|f| !f.is_empty()) {
            let n = f.len().min(out.len());
            out[..n].copy_from_slice(&f[..n]);
            self.at += n as u64;
            return Ok(n);
        }
        let mut near = self.web.near.lock().unwrap();
        if !near.holds(self.at) {
            self.web.load(&mut near, self.at)?;
        }
        let p = &near.piece[(self.at - near.from) as usize..];
        let n = p.len().min(out.len());
        out[..n].copy_from_slice(&p[..n]);
        self.at += n as u64;
        self.top.fetch_max(self.at, Relaxed);
        self.web.ahead(&mut near, self.at);
        Ok(n)
    }
}

impl Seek for Remote {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.web.len.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl MediaSource for Remote {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.web.len)
    }
}

fn number(b: &[u8], at: usize) -> Option<u64> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?).into())
}

/// The boxes of an mp4 file up to and with its index (sidx). None when sound comes first.
fn head(r: &mut impl Read) -> std::io::Result<Option<Vec<u8>>> {
    let mut b = Vec::new();
    loop {
        let from = b.len();
        r.by_ref().take(8).read_to_end(&mut b)?;
        let size = number(&b, from).unwrap_or(0);
        let kind = b.get(from + 4..from + 8).unwrap_or_default().to_vec();
        if size < 8 || from as u64 + size > 1 << 20 || [b"moof", b"mdat"].iter().any(|k| kind == *k) {
            return Ok(None);
        }
        r.by_ref().take(size - 8).read_to_end(&mut b)?;
        if b.len() as u64 != from as u64 + size {
            return Ok(None);
        }
        if kind == b"sidx" {
            return Ok(Some(b));
        }
    }
}

/// Where the part with this second starts in the file, and at which second it begins.
fn part(head: &[u8], secs: f64) -> Option<(u64, f64)> {
    let mut i = 0;
    while head.get(i + 4..i + 8)? != b"sidx" {
        i += (number(head, i)? as usize).max(8);
    }
    let rate = number(head, i + 16).filter(|r| *r > 0)? as f64;
    // Newer indexes give the first time and the first place in 8 bytes each.
    let wide = *head.get(i + 8)? > 0;
    let (first, list) = if wide { ((number(head, i + 28)? << 32) + number(head, i + 32)?, i + 36) } else { (number(head, i + 24)?, i + 28) };
    let count = number(head, list)? & 0xffff;
    let (mut place, mut time) = ((head.len() as u64).checked_add(first)?, 0u64);
    for n in 0..count as usize {
        let (size, long) = (number(head, list + 4 + n * 12)?, number(head, list + 8 + n * 12)?);
        // An index of indexes.
        if size >> 31 == 1 {
            return None;
        }
        if secs < (time + long) as f64 / rate || n as u64 + 1 == count {
            return Some((place, time as f64 / rate));
        }
        (place, time) = (place + size, time + long);
    }
    None
}

/// The head, and then an empty box up to the place, so that everything after it keeps its place in the file.
fn front(head: &[u8], place: u64) -> Option<Vec<u8>> {
    let mut f = head.to_vec();
    match place.checked_sub(head.len() as u64)? {
        0 => {}
        gap => {
            f.extend(u32::try_from(gap).ok().filter(|g| *g >= 8)?.to_be_bytes());
            f.extend(b"free");
        }
    }
    Some(f)
}

/// A file whose sound can be read, and which of its tracks that is.
type Reader = (Box<dyn FormatReader>, u32);

fn reader(s: Box<dyn MediaSource>, kind: &str) -> Result<Reader, String> {
    if kind.starts_with("podcast-") {
        return with_track(crate::podcast::reader(s, kind).ok_or("This episode's sound can't be read.")?);
    }
    let mut hint = Hint::new();
    hint.with_extension(kind);
    let mss = MediaSourceStream::new(s, MediaSourceStreamOptions { buffer_len: 64 * 1024 });
    let format = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), Default::default()).map_err(|_| "This song's audio can't be read.")?;
    with_track(format)
}

fn with_track(format: Box<dyn FormatReader>) -> Result<Reader, String> {
    let track = format.default_track(TrackType::Audio).ok_or("This song has no audio.")?.id;
    Ok((format, track))
}

fn decoder(r: &dyn FormatReader) -> Result<Box<dyn AudioDecoder>, String> {
    let params = r.default_track(TrackType::Audio).and_then(|t| t.codec_params.as_ref()?.audio()).ok_or("This song has no audio.")?;
    Ok(symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default()).map_err(|_| "This song's audio can't be read.")?)
}

/// Move a reader to a second, counted from where it begins. Never `Coarse`: that divides by the length which an mp3's header says, and ends the program when it says 0.
fn jump((format, track): &mut Reader, secs: f64) -> Result<(), String> {
    let time = Time::try_from_secs_f64(secs).ok_or("That place doesn't exist.")?;
    format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(*track) }).map_err(|_| "Couldn't jump there.")?;
    Ok(())
}

pub(crate) type Source = Box<dyn Fn() -> Option<Box<dyn MediaSource>> + Send>;

/// A song that is open and ready to give sound.
pub struct Song {
    reader: Reader,
    decoder: Box<dyn AudioDecoder>,
    fit: Option<(u32, Fit)>,
    /// The second that was jumped to. Songs can only be entered at certain places, so what comes before it is left out.
    enter: Option<f64>,
    /// Opens a file once more, as the reader for m4a can't go back from its end. A song on the web has its own way.
    again: Option<(Source, String)>,
    raw: Vec<f32>,
    pub out: Vec<f32>,
    /// Length in seconds, 0 when unknown.
    pub secs: u32,
    /// None for a file on this PC.
    web: Option<Arc<Web>>,
    /// How far the reader has come in the file.
    top: Arc<AtomicU64>,
    /// The second of the song at which the reader begins, and the one up to which it has given sound.
    begins: f64,
    heard: f64,
    /// The reader came to the end of the file. It can't go back from there.
    ended: bool,
    /// A reader keeps a little of everything it passed, so after so many seconds a new one takes over.
    renew: f64,
    /// For a file its size and when it was changed, as one number, so that another file at the same place is noticed. Otherwise 0.
    pub stamp: u64,
    /// The YouTube song that plays in place of another service's.
    pub copy: Option<String>,
    /// An mp3 of a podcast: often several files joined together, each with a sound of its own kind.
    joined: bool,
    /// The kind of the last one.
    sort: Option<(u32, bool)>,
}

impl Song {
    pub fn open(id: &str, link: Link, stop: Arc<AtomicBool>) -> Result<Song, String> {
        Song::from_web(id, link, stop, youtube::piece, PIECE)
    }

    fn from_web(id: &str, link: Link, stop: Arc<AtomicBool>, get: Get, step: u64) -> Result<Song, String> {
        let secs = link.secs;
        let w = Arc::new(Web::new(id, link, stop, get, step));
        let (r, top) = w.start()?;
        Song::from_reader(r).map(|s| Song { secs, top, web: Some(w), ..s })
    }

    /// The size and age of a file as one number.
    pub fn stamp_of(m: std::io::Result<std::fs::Metadata>) -> u64 {
        m.map_or(0, |m| {
            let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
            changed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ m.len()
        })
    }

    /// A song in a file on this PC.
    pub fn open_file(p: &Path) -> Result<Song, String> {
        let f = std::fs::File::open(p).map_err(|_| "This file is no longer there.")?;
        let stamp = Song::stamp_of(f.metadata());
        let kind = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut s = Song::from_source(Box::new(f), &kind)?;
        let secs = |t: &symphonia::core::formats::Track| Some(t.time_base?.calc_time(Timestamp::new(i64::try_from(t.num_frames?).ok()?))?.as_secs_f64().round() as u32);
        s.stamp = stamp;
        s.secs = s.reader.0.default_track(TrackType::Audio).and_then(secs).unwrap_or(0);
        let p = p.to_path_buf();
        s.again = Some((Box::new(move || Some(Box::new(std::fs::File::open(&p).ok()?))), kind));
        Ok(s)
    }

    /// An episode of a podcast. `again` opens it from its start, without asking for what is there already.
    pub(crate) fn open_with(again: Source, kind: &str) -> Result<Song, String> {
        let mut s = Song::from_source(again().ok_or("No connection.")?, kind)?;
        s.secs = crate::podcast::secs(&*s.reader.0, kind);
        (s.again, s.joined) = (Some((again, kind.into())), kind.starts_with("podcast-mp3"));
        Ok(s)
    }

    fn from_source(s: Box<dyn MediaSource>, kind: &str) -> Result<Song, String> {
        Song::from_reader(reader(s, kind)?)
    }

    fn from_reader(reader: Reader) -> Result<Song, String> {
        let decoder = decoder(&*reader.0)?;
        Ok(Song { reader, decoder, fit: None, enter: None, again: None, raw: Vec::new(), out: Vec::new(), secs: 0, stamp: 0, copy: None, web: None, top: Arc::default(), begins: 0.0, heard: 0.0, ended: false, renew: RENEW, joined: false, sort: None })
    }

    /// The next bit of sound in `out`. False at the end of the song.
    pub fn next(&mut self) -> Result<bool, String> {
        let mut bad = 0;
        loop {
            if self.heard - self.begins > self.renew {
                self.change();
            }
            let p = match self.reader.0.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.ended = true;
                    return Ok(false);
                }
                Err(Fault::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => {
                    self.ended = true;
                    return Ok(false);
                }
                Err(Fault::IoError(e)) => return Err(e.to_string()),
                Err(_) => return Err("This song's audio is damaged.".into()),
            };
            if p.track_id != self.reader.1 {
                continue;
            }
            if self.web.is_some() {
                let end = Timestamp::new(p.pts.get().saturating_add(p.dur.get() as i64));
                let base = self.reader.0.tracks().iter().find(|t| t.id == p.track_id).and_then(|t| t.time_base);
                self.heard = self.begins + base.and_then(|b| b.calc_time(end)).map_or(0.0, |t| t.as_secs_f64());
            }
            if self.joined {
                let sort = crate::podcast::sort(&p.data);
                if self.sort.is_some() && self.sort != sort {
                    self.decoder = decoder(&*self.reader.0)?;
                }
                self.sort = sort;
            }
            // The decoder leaves out what the encoder put before the song.
            let begins = p.pts.saturating_add(p.trim_start);
            match self.decoder.decode(&p) {
                Ok(b) => {
                    let (rate, ch) = (b.spec().rate(), b.spec().channels().count());
                    // A damaged header can claim anything; some of it would fill the memory.
                    if !(4_000..=768_000).contains(&rate) || ch == 0 {
                        return Err("This song's audio is damaged.".into());
                    }
                    self.raw.resize(b.samples_interleaved(), 0.0);
                    b.copy_to_slice_interleaved(&mut self.raw);
                    if self.fit.as_ref().is_none_or(|(r, _)| *r != rate) {
                        self.fit = Some((rate, Fit::new(rate)));
                    }
                    if let Some((_, f)) = &mut self.fit {
                        f.run(&self.raw, ch, &mut self.out);
                    }
                    self.trim(begins);
                    return Ok(true);
                }
                Err(Fault::DecodeError(_)) if bad < 50 => bad += 1,
                Err(_) => return Err("This song's audio is damaged.".into()),
            }
        }
    }

    /// Let a new reader go on, if the sound has just come to the edge of a part. The decoder stays, so nothing is heard of it.
    fn change(&mut self) {
        let Some(w) = self.web.as_ref().filter(|w| w.head.lock().unwrap().is_some()) else { return };
        let Some((place, begins)) = w.part(self.heard + NEAR).filter(|p| (p.1 - self.heard).abs() < NEAR) else { return };
        // Should it fail, the next edge is soon enough.
        if let Some((r, top)) = w.reader(place) {
            (self.reader, self.top, self.begins) = (r, top, begins);
        }
    }

    /// It was read to its end.
    pub fn over(&self) -> bool {
        self.ended
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let secs = secs.max(0.0);
        let from = (secs - LEAD).max(0.0);
        let part = self.web.as_ref().and_then(|w| w.part(from));
        // What this reader has passed it finds again by itself, often without the network. But not once it came to the end.
        let far = part.is_some_and(|(place, begins)| begins < self.begins - NEAR || place >= self.top.load(Relaxed));
        if let Some(w) = self.web.as_ref().filter(|_| far || self.ended) {
            let there = |place: Option<u64>, begins: f64| {
                let (mut r, top) = if let Some(p) = place { w.reader(p)? } else { w.start().ok()? };
                jump(&mut r, (from - begins).max(0.0)).ok()?;
                Some((r, top, begins))
            };
            // When the index is no good, walk there from the start; but not in a song that is in its middle, where that can take minutes.
            let new = part.and_then(|(place, begins)| there(Some(place), begins)).or_else(|| if self.begins > 0.0 { None } else { there(None, 0.0) });
            (self.reader, self.top, self.begins) = new.ok_or("Couldn't jump there.")?;
        } else {
            if let Some((open, kind)) = self.again.as_ref().filter(|_| self.ended && !self.joined) {
                let s = open().and_then(|s| Song::from_source(s, kind).ok()).ok_or("Couldn't jump there.")?;
                (self.reader, self.decoder) = (s.reader, s.decoder);
            }
            let to = (from - self.begins).max(0.0);
            jump(&mut self.reader, to)?;
        }
        self.ended = false;
        self.decoder.reset();
        self.fit = None;
        self.heard = from;
        self.enter = Some(secs);
        Ok(())
    }

    /// Leave out what lies before the place that was jumped to. `begins` is where the sound in `out` begins.
    fn trim(&mut self, begins: Timestamp) {
        let Some(to) = self.enter else { return };
        let base = self.reader.0.tracks().iter().find(|t| t.id == self.reader.1).and_then(|t| t.time_base);
        let n = base.and_then(|b| b.calc_time(begins)).map_or(0, |t| (to * RATE as f64) as i64 - ((self.begins + t.as_secs_f64()) * RATE as f64).round() as i64);
        // Too far off to be right: better too early than silent.
        let n = if n < 2 * RATE as i64 { n.max(0) as usize } else { 0 };
        if n < self.out.len() / 2 {
            self.enter = None;
        }
        self.out.drain(..n.min(self.out.len() / 2) * 2);
    }
}

/// Send the rest of a song to the speakers. Returns when it is over, replaced or broken.
pub fn play(song: &mut Song, feed: &Feed, turn: u64) -> Result<(), String> {
    loop {
        if !song.next()? {
            feed.end(turn);
            return Ok(());
        }
        if !feed.push(turn, &song.out) {
            return Ok(());
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A rate of 0 once meant an endless loop that fills the memory.
    #[test]
    fn a_sound_file_with_an_impossible_rate_is_refused() {
        for rate in [0u32, 8, 4_000_000_000, 44_100] {
            let n = 4000u32;
            let mut b = Vec::new();
            b.extend(b"RIFF");
            b.extend((36 + n).to_le_bytes());
            b.extend(b"WAVEfmt ");
            b.extend(16u32.to_le_bytes());
            [1u16, 1].iter().for_each(|x| b.extend(x.to_le_bytes()));
            b.extend(rate.to_le_bytes());
            b.extend(rate.saturating_mul(2).to_le_bytes());
            [2u16, 16].iter().for_each(|x| b.extend(x.to_le_bytes()));
            b.extend(b"data");
            b.extend(n.to_le_bytes());
            b.extend(vec![0; n as usize]);
            let path = std::env::temp_dir().join(format!("termi-play-rate-{rate}-{}.wav", std::process::id()));
            std::fs::write(&path, b).unwrap();
            let fine = Song::open_file(&path).and_then(|mut s| s.next());
            let _ = std::fs::remove_file(&path);
            assert_eq!(fine.is_ok(), rate == 44_100, "{rate}");
        }
    }

    /// Such a header once ended the whole program, but only in the rough kind of jump.
    #[test]
    fn a_song_whose_header_knows_no_frames_can_be_jumped_in() {
        let mut b = include_bytes!("samples/jump.mp3").to_vec();
        b[49..53].fill(0);
        let path = std::env::temp_dir().join(format!("termi-play-zero-{}.mp3", std::process::id()));
        std::fs::write(&path, b).unwrap();
        let mut s = Song::open_file(&path).unwrap();
        let _ = (s.next(), s.seek(0.0), s.next(), s.seek(1.0), s.next());
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    /// A repeated part starts where it was marked, so a jump has to land on the very sample.
    #[test]
    fn a_jump_lands_exactly() {
        let n = 44_100u32 * 2;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + n * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        [1u16, 1].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.extend(44_100u32.to_le_bytes());
        b.extend(88_200u32.to_le_bytes());
        [2u16, 16].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.extend(b"data");
        b.extend((n * 2).to_le_bytes());
        (0..n).for_each(|i| b.extend(((i % 30_000) as i16).to_le_bytes()));
        let path = std::env::temp_dir().join(format!("termi-play-jump-{}.wav", std::process::id()));
        std::fs::write(&path, b).unwrap();
        let mut s = Song::open_file(&path).unwrap();
        for frame in [12_345u32, 44_100, 1, 70_001] {
            s.seek((frame as f64 + 0.5) / 44_100.0).unwrap();
            while s.next().unwrap() && s.out.is_empty() {}
            assert_eq!((s.out[0] * 32768.0).round() as u32, frame % 30_000);
        }
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    /// The first packet after a jump can be faded or silent, so the sound there has to be as if the song had been played up to it.
    #[test]
    fn a_jump_in_a_compressed_song_lands_exactly() {
        let songs: [(&str, &[u8]); 3] = [("m4a", include_bytes!("samples/jump.m4a")), ("ogg", include_bytes!("samples/jump.ogg")), ("mp3", include_bytes!("samples/jump.mp3"))];
        let mut wrong = Vec::new();
        for (kind, b) in songs {
            let path = std::env::temp_dir().join(format!("termi-play-jump-{}.{kind}", std::process::id()));
            std::fs::write(&path, b).unwrap();
            let mut s = Song::open_file(&path).unwrap();
            let mut all = Vec::new();
            while s.next().unwrap() {
                all.extend_from_slice(&s.out);
            }
            assert!(all.len() > 2 * 2 * RATE as usize, "{kind}");
            for frame in [0usize, 1, 700, 12_345, 44_100, 45_056, 70_001, 30_000] {
                s.seek((frame as f64 + 0.5) / RATE as f64).unwrap();
                let mut got = Vec::new();
                while got.len() < 6000 && s.next().unwrap_or_else(|e| panic!("{kind}, {frame}: {e}")) {
                    got.extend_from_slice(&s.out);
                }
                let off = all[frame * 2..].iter().zip(&got).take(6000).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                if off > 0.001 {
                    wrong.push((kind, frame, off));
                }
            }
            drop(s);
            let _ = std::fs::remove_file(&path);
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// The reader itself asks only for the first piece. Each of the others was asked for by a helper, and was there, before it was needed.
    #[test]
    fn the_next_piece_is_there_before_it_is_needed() {
        static ASKED: Mutex<Vec<(u64, std::thread::ThreadId)>> = Mutex::new(Vec::new());
        fn slow(_: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
            ASKED.lock().unwrap().push((from, std::thread::current().id()));
            std::thread::sleep(Duration::from_millis(50));
            Ok((from..=to).map(|i| (i / 1000) as u8).collect())
        }
        let len = PIECE * 3 + 500;
        let w = Arc::new(Web::new("x", Link::made_up(len), Arc::default(), slow, PIECE));
        let mut r = Remote::new(&w, Vec::new());
        let (mut all, mut b) = (Vec::<u8>::new(), [0; 4096]);
        loop {
            let n = r.read(&mut b).unwrap();
            if n == 0 {
                break;
            }
            all.extend(&b[..n]);
            // With half of this piece still to play the next one must be on its way. Its answer is let in here, however busy the PC is.
            let mut near = w.near.lock().unwrap();
            let from = near.from + near.piece.len() as u64;
            if r.at - near.from >= PIECE / 2 && from < len && near.next.as_ref().is_some_and(|n| n.0 == from) {
                let (_, rx) = near.next.take().unwrap();
                let (tx, there) = sync_channel(1);
                tx.send(rx.recv().unwrap()).unwrap();
                near.next = Some((from, there));
            } else {
                assert!(r.at - near.from < PIECE / 2 || from == len, "nobody asked for the piece at {from}");
            }
        }
        assert!(all.iter().enumerate().all(|(i, v)| *v == (i as u64 / 1000) as u8) && all.len() as u64 == len);
        let asked = |mine: bool| ASKED.lock().unwrap().iter().filter(|a| (a.1 == std::thread::current().id()) == mine).map(|a| a.0).collect::<Vec<_>>();
        assert_eq!((asked(true), asked(false)), (vec![0], vec![PIECE, PIECE * 2, PIECE * 3]));
        // A jump away from what was fetched ahead gives the right bytes too.
        for at in [PIECE / 2, PIECE * 2 + 7] {
            r.seek(SeekFrom::Start(at)).unwrap();
            r.read(&mut b).unwrap();
            assert_eq!(b[0], (at / 1000) as u8);
        }
    }

    /// The start of a file with an index of three parts of 10, 10 and 5 seconds.
    fn indexed(wide: bool, gap: u32) -> Vec<u8> {
        let mut x = vec![u8::from(wide), 0, 0, 0, 0, 0, 0, 1];
        x.extend(1000u32.to_be_bytes());
        x.extend(vec![0; if wide { 12 } else { 4 }]);
        x.extend(gap.to_be_bytes());
        x.extend([0, 0, 0, 3]);
        for (size, long) in [(500u32, 10_000u32), (600, 10_000), (300, 5_000)] {
            [size, long, 0].iter().for_each(|n| x.extend(n.to_be_bytes()));
        }
        let mut b = Vec::new();
        for (kind, inside) in [(b"ftyp", &b"dash"[..]), (b"moov", &[7; 90]), (b"sidx", &x)] {
            b.extend((inside.len() as u32 + 8).to_be_bytes());
            b.extend(kind);
            b.extend(inside);
        }
        b
    }

    #[test]
    fn a_jump_finds_its_part_in_the_index() {
        for (wide, gap) in [(false, 0), (true, 0), (false, 40), (true, 40)] {
            let h = indexed(wide, gap);
            let mut file = h.clone();
            file.extend([1; 3000]);
            assert_eq!(head(&mut &file[..]).unwrap().unwrap(), h);
            let first = h.len() as u64 + u64::from(gap);
            for (secs, want) in [(0.0, (0, 0.0)), (9.9, (0, 0.0)), (10.0, (500, 10.0)), (24.0, (1100, 20.0)), (99.0, (1100, 20.0))] {
                assert_eq!(part(&h, secs), Some((first + want.0, want.1)), "{wide} {gap} {secs}");
            }
            // The empty box reaches exactly to the part.
            let f = front(&h, first + 500).unwrap();
            assert_eq!(number(&f, h.len()).unwrap() + h.len() as u64, first + 500);
        }
    }

    /// Then the reader walks there itself, as it always did.
    #[test]
    fn a_file_without_a_usable_index_is_left_alone() {
        let h = indexed(false, 0);
        let no = |b: &[u8]| head(&mut &b[..]).unwrap().is_none();
        assert!(no(&[]) && no(&h[..h.len() - 1]) && no(&[0; 64]) && no(&[255; 64]) && no(b"\0\0\0\x08moof\0\0\0\x08sidx"));
        for n in 0..h.len() {
            let _ = part(&h[..n], 24.0);
        }
        let mut deep = h.clone();
        let at = deep.len() - 36;
        deep[at] |= 0x80;
        assert_eq!(part(&deep, 24.0), None);
        assert_eq!(front(&h, h.len() as u64 + 3), None);
        assert_eq!(front(&h, 5), None);
    }

    #[test]
    fn the_front_is_read_before_the_file() {
        fn nines(_: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
            Ok(vec![9; (to - from + 1) as usize])
        }
        let w = Arc::new(Web::new("x", Link::made_up(5000), Arc::default(), nines, PIECE));
        let mut r = Remote::new(&w, vec![1; 300]);
        let mut b = Vec::new();
        r.read_to_end(&mut b).unwrap();
        assert!(b.len() == 5000 && b[..300].iter().all(|x| *x == 1) && b[300..].iter().all(|x| *x == 9));
        r.seek(SeekFrom::Start(299)).unwrap();
        b.clear();
        r.read_to_end(&mut b).unwrap();
        assert!(b.len() == 4701 && b[..2] == [1, 9]);
    }

    /// 32 seconds of a rising tone in seven parts of about 5 seconds, with an index, as YouTube's files are.
    const PARTS: &[u8] = include_bytes!("../tests/data/parts.m4a");
    /// Where the parts after the first begin, in seconds.
    const EDGE: f64 = 221_184.0 / 44_100.0;
    /// What was asked for: the link, the first byte, and by whom.
    static ASKED: Mutex<Vec<(String, u64, std::thread::ThreadId)>> = Mutex::new(Vec::new());

    /// The file as a server gives it. The link's words say what is wrong with it.
    fn serve(url: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
        ASKED.lock().unwrap().push((url.into(), from, std::thread::current().id()));
        let mut b = PARTS.to_vec();
        if url.contains("damaged") {
            // The first part is said to be shorter than it is.
            b[696 + 42] -= 1;
        }
        // From the sixth part on there is nothing to be had.
        if url.contains("broken") && from >= 64_000 {
            return Ok(Vec::new());
        }
        let to = if url.contains("broken") { to.min(63_999) } else { to };
        Ok(b[from as usize..=to as usize].to_vec())
    }
    pub fn web(url: &str, step: u64) -> Song {
        let mut l = Link::made_up(PARTS.len() as u64);
        l.url = url.into();
        Song::from_web("x", l, Arc::default(), serve, step).unwrap()
    }
    /// The same file without the index, read by walking.
    fn walked() -> Song {
        Song::from_source(Box::new(std::io::Cursor::new(PARTS)), "m4a").unwrap()
    }
    /// The next so many packets of sound.
    fn sound(s: &mut Song, n: usize) -> Vec<f32> {
        let mut o = Vec::new();
        for _ in 0..n {
            if !s.next().unwrap() {
                break;
            }
            o.extend(&s.out);
        }
        o
    }
    fn waited_for(url: &str) -> usize {
        ASKED.lock().unwrap().iter().filter(|a| a.0 == url && a.2 == std::thread::current().id()).count()
    }

    /// Forwards, back, at the edge of a part, in the last one; also when the index lies.
    #[test]
    fn a_jump_sounds_like_walking_there() {
        for (url, step) in [("same", PIECE), ("same small", 7000), ("damaged", PIECE), ("damaged small", 7000)] {
            // One walker for all jumps: the decoder makes up noise, and goes on with it after a jump.
            let (mut s, mut w) = (web(url, step), walked());
            for at in [0.0, 12.3, 12.0, EDGE - 0.001, EDGE + 1e-6, EDGE * 3.0 + 1e-6, 31.0, 3.0, 20.0, 0.0] {
                w.seek(at).unwrap();
                s.seek(at).unwrap_or_else(|e| panic!("{url} {at}: {e}"));
                let (a, b) = (sound(&mut s, 30), sound(&mut w, 30));
                assert!(a == b && !a.is_empty(), "{url} {at}: {} and {}", a.len(), b.len());
            }
        }
    }

    /// A part begins where its index says, and the lead before it belongs to the part before.
    #[test]
    fn a_jump_in_a_song_on_the_web_lands_exactly() {
        let (mut s, all) = (web("exact", 7000), sound(&mut web("exact", PIECE), usize::MAX));
        for at in [EDGE, EDGE + 0.05, EDGE - 0.001, 12.345, EDGE * 3.0, 31.0, 0.03, EDGE * 2.0, 0.0] {
            s.seek(at).unwrap();
            let (got, frame) = (sound(&mut s, 12), (at * RATE as f64) as usize);
            // The tone rises, so only one place fits.
            let off = |by: i64| all[(frame as i64 + by) as usize * 2..].iter().zip(&got).take(4000).map(|(a, b)| (a - b).abs()).sum::<f32>();
            let best = (-(frame.min(3000) as i64)..3000).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap();
            assert!(got.len() >= 4000 && best.abs() <= 44, "{at}: {best} frames beside it");
        }
    }

    #[test]
    fn after_the_end_one_can_jump_back() {
        for url in ["ended", "damaged ended"] {
            for at in [31.0, 3.0] {
                let (mut s, mut w, mut n) = (web(url, 7000), walked(), 0);
                while s.next().unwrap() {
                    n += 1;
                }
                // The other one stops before it notices the end.
                sound(&mut w, n);
                s.seek(at).unwrap();
                w.seek(at).unwrap();
                assert!(sound(&mut s, 20) == sound(&mut w, 20), "{url} {at}");
            }
        }
    }

    #[test]
    fn a_jump_that_fails_changes_nothing() {
        for start in [0.0, 16.0] {
            let (mut s, mut w) = (web("broken", 4000), walked());
            s.seek(start).unwrap();
            w.seek(start).unwrap();
            assert!(sound(&mut s, 5) == sound(&mut w, 5));
            assert!(s.seek(28.0).is_err());
            assert!(sound(&mut s, 5) == sound(&mut w, 5), "{start}");
            // And a place that is there can still be reached.
            s.seek(2.0).unwrap();
            w.seek(2.0).unwrap();
            assert!(sound(&mut s, 5) == sound(&mut w, 5), "{start}");
        }
    }

    #[test]
    fn a_small_jump_needs_no_network() {
        let mut s = web("one piece", PIECE);
        for at in [2.0, 9.0, 3.0, 20.0, 31.0] {
            s.seek(at).unwrap();
            sound(&mut s, 5);
        }
        assert_eq!(waited_for("one piece"), 1, "the whole file was there after opening it");
        // Inside a part whose beginning is no longer held.
        let mut s = web("pieces", 6000);
        s.seek(EDGE * 2.0 + 1.0).unwrap();
        sound(&mut s, 100);
        let was = waited_for("pieces");
        s.seek(EDGE * 2.0 + 3.2).unwrap();
        sound(&mut s, 2);
        assert_eq!(waited_for("pieces"), was);
    }

    /// The reader keeps what it passed, so it is changed now and then. Nobody may hear that.
    #[test]
    fn a_new_reader_in_between_is_not_heard() {
        for step in [PIECE, 7000] {
            let mut s = web("renewed", step);
            s.renew = 4.0;
            let (a, b) = (sound(&mut s, usize::MAX), sound(&mut walked(), usize::MAX));
            assert!(s.begins > 20.0, "it was never changed: {}", s.begins);
            assert!(a == b, "{} and {}", a.len(), b.len());
        }
        // Also after a jump, and not before it is time.
        let (mut s, mut w) = (web("renewed", PIECE), walked());
        s.renew = 6.0;
        s.seek(11.0).unwrap();
        w.seek(11.0).unwrap();
        let begins = s.begins;
        assert!(sound(&mut s, 100) == sound(&mut w, 100) && s.begins == begins);
        assert!(sound(&mut s, usize::MAX) == sound(&mut w, usize::MAX) && s.begins > begins);
    }

    /// Needs the network and yt-dlp: cargo test -- --ignored live_edges
    /// A new reader takes over only where a part ends exactly with a packet of 1024 samples.
    #[test]
    #[ignore]
    fn live_edges() {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        fn counted(url: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
            COUNT.fetch_add(1, Relaxed);
            youtube::piece(url, from, to)
        }
        let stop = Arc::new(AtomicBool::new(false));
        let l = youtube::lookup("bhLfxROL-k4", &stop).unwrap();
        let secs = l.secs as f64;
        let mut s = Song::from_web("bhLfxROL-k4", l, stop, counted, PIECE).unwrap();
        println!("opened with {} requests", COUNT.load(Relaxed));
        let w = s.web.clone().unwrap();
        let (mut at, mut n, mut odd) = (0.0, 0, 0);
        while let Some((_, begins)) = w.part(at + NEAR).filter(|p| n == 0 || p.1 > at - NEAR) {
            let packets = begins * 44_100.0 / 1024.0;
            odd += usize::from((packets - packets.round()).abs() > 1e-3);
            n += 1;
            at = (begins + 1.0).ceil();
            while w.part(at).is_some_and(|p| p.1 <= begins) && at < secs {
                at += 1.0;
            }
            if at >= secs {
                break;
            }
            at = w.part(at).unwrap().1;
        }
        println!("{n} parts, {odd} that don't begin with a packet");
        // Just before an edge, and over it.
        let edge = w.part(secs * 0.9).unwrap().1;
        s.seek(edge - 0.1).unwrap();
        let was = s.begins;
        s.renew = 1.0;
        sound(&mut s, 12);
        println!("over the edge at {edge}: the reader began at {was}, now at {}, {} requests in all", s.begins, COUNT.load(Relaxed));
        assert!(odd == 0 && (s.begins - edge).abs() < NEAR);
    }

    /// Needs the network and yt-dlp: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_play_and_seek() {
        let stop = Arc::new(AtomicBool::new(false));
        let l = youtube::lookup("vabnZ9-ex7o", &stop).unwrap();
        let t = Instant::now();
        let mut s = Song::open("vabnZ9-ex7o", l, stop).unwrap();
        println!("opened in {:?}", t.elapsed());
        let mut n = 0;
        while n < 44100 * 2 * 3 {
            assert!(s.next().unwrap());
            n += s.out.len();
        }
        let t = Instant::now();
        s.seek(120.0).unwrap();
        assert!(s.next().unwrap());
        println!("jumped in {:?}", t.elapsed());
        let t = Instant::now();
        let (mut left, mut peak) = (0usize, 0f32);
        while s.next().unwrap() {
            left += s.out.len();
            peak = s.out.iter().fold(peak, |m, x| m.max(x.abs()));
        }
        println!("rest: {:.1} s in {:?}, peak {peak}", left as f32 / 88200.0, t.elapsed());
        assert!(peak > 0.1 && left > 88200 * 30);
    }
}
