//! The sound of an episode, read from its server like a file: in pieces where the server gives pieces, otherwise in one go from the start.
use super::guard::{Client, Reply};
use crate::stream::Song;
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::errors::Error as Fault;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions, ReadBytes};
use symphonia::default::formats::{AdtsReader, IsoMp4Reader, MpaReader, OggReader};

/// About 16 seconds of sound.
const PIECE: u64 = 256 * 1024;
const RETRY: Duration = Duration::from_secs(30);
/// So much may be read before there is sound. An index at the end of a long episode is far smaller.
const BEFORE: u64 = 16 << 20;
pub const KIND: &str = "This episode's sound is of a kind that can't be played here.";
const OTHER: &str = "The podcast's server now has another version of this episode. Press Space to try again.";

/// Why there is nothing.
#[derive(Debug)]
enum No {
    /// Asking again helps nothing.
    Ever(String),
    Now(String),
}

fn no(status: u16) -> No {
    match status {
        404 | 410 => No::Ever("This episode is no longer on the podcast's server.".into()),
        401 | 403 => No::Ever("The podcast's server doesn't give out this episode.".into()),
        s => No::Now(format!("The podcast's server answered {s}.")),
    }
}

struct Web {
    client: Client,
    /// The address in the feed, and the one where its redirects ended. That one can run out.
    first: String,
    last: Mutex<String>,
    /// Length of the file, if the server says it.
    len: Option<u64>,
    /// Where the sound begins: pictures and texts before it aren't fetched.
    skip: u64,
    pieces: bool,
    stop: Arc<AtomicBool>,
    step: u64,
    near: Mutex<Near>,
    /// Bytes read so far, while the sound hasn't begun. None afterwards.
    before: Mutex<Option<u64>>,
}

/// What is being read: a piece, or the one answer of a server without pieces after its beginning.
#[derive(Default)]
struct Near {
    piece: Vec<u8>,
    from: u64,
    next: Option<(u64, Receiver<Result<Vec<u8>, No>>)>,
    flow: Option<(Box<dyn Read + Send>, u64)>,
}

/// `bytes 0-99/1234`: where it begins and the whole length.
fn range(s: &str) -> Option<(u64, u64)> {
    let (part, all) = s.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((part.split_once('-')?.0.trim().parse().ok()?, all.trim().parse().ok()?))
}

impl Web {
    fn ask(&self, url: &str, part: Option<(u64, u64)>) -> Result<Reply, No> {
        ask(&self.client, url, part)
    }

    fn piece(&self, url: &str, from: u64) -> Result<(Vec<u8>, String), No> {
        let len = self.len.unwrap_or(0);
        let to = (from + self.step - 1).min(len.saturating_sub(1));
        let r = self.ask(url, Some((from, to)))?;
        if r.status != 206 {
            return Err(no(r.status));
        }
        if r.head("content-range").and_then(range) != Some((from, len)) {
            return Err(No::Ever(OTHER.into()));
        }
        let (url, mut b) = (r.url, Vec::new());
        r.body.take(to + 1 - from).read_to_end(&mut b).map_err(|_| No::Now("No connection.".into()))?;
        if b.is_empty() { Err(No::Now("No connection.".into())) } else { Ok((b, url)) }
    }

    /// Goes on trying until it works, is stopped or has taken too long.
    fn trying<T>(&self, mut f: impl FnMut() -> Result<T, No>) -> std::io::Result<T> {
        let (end, mut wait) = (Instant::now() + RETRY, 300);
        loop {
            if self.stop.load(Relaxed) {
                return Err(Error::new(ErrorKind::Other, "stopped"));
            }
            match f() {
                Ok(t) => return Ok(t),
                Err(No::Ever(e)) => return Err(Error::new(ErrorKind::Other, e)),
                Err(No::Now(e)) if Instant::now() > end => return Err(Error::new(ErrorKind::Other, e)),
                Err(_) => {}
            }
            std::thread::sleep(Duration::from_millis(wait));
            wait = (wait * 2).min(4000);
        }
    }

    fn load(&self, n: &mut Near, from: u64) -> std::io::Result<()> {
        if let Some((_, rx)) = n.next.take().filter(|n| n.0 == from) {
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(p)) => {
                        (n.piece, n.from) = (p, from);
                        return Ok(());
                    }
                    Err(RecvTimeoutError::Timeout) if !self.stop.load(Relaxed) => {}
                    // Ask again below.
                    _ => break,
                }
            }
        }
        let mut anew = false;
        let p = self.trying(|| {
            let url = if anew { self.first.clone() } else { self.last.lock().unwrap().clone() };
            match self.piece(&url, from) {
                Ok((p, url)) => {
                    *self.last.lock().unwrap() = url;
                    Ok(p)
                }
                // The last address ran out: once more from the feed's own.
                Err(No::Ever(_)) if !anew => {
                    anew = true;
                    Err(No::Now(String::new()))
                }
                e => e.map(|p| p.0),
            }
        })?;
        (n.piece, n.from) = (p, from);
        Ok(())
    }

    /// Ask for the next piece while this one plays.
    fn ahead(self: &Arc<Web>, n: &mut Near, at: u64) {
        let from = n.from + n.piece.len() as u64;
        if at - n.from < n.piece.len() as u64 / 4 || from >= self.len.unwrap_or(0) || n.next.as_ref().is_some_and(|n| n.0 == from) {
            return;
        }
        let (tx, rx) = sync_channel(1);
        let w = self.clone();
        let url = self.last.lock().unwrap().clone();
        if std::thread::Builder::new().stack_size(512 * 1024).spawn(move || drop(tx.send(w.piece(&url, from).map(|p| p.0)))).is_ok() {
            n.next = Some((from, rx));
        }
    }

    /// From a server without pieces: what lies before the place is read and thrown away.
    fn flow(&self, n: &mut Near, at: u64, out: &mut [u8]) -> std::io::Result<usize> {
        self.trying(|| {
            if n.flow.as_ref().is_none_or(|f| f.1 > at) {
                n.flow = None;
                let r = self.ask(&self.first, None)?;
                if r.status != 200 {
                    return Err(no(r.status));
                }
                if length(&r) != self.len {
                    return Err(No::Ever(OTHER.into()));
                }
                n.flow = Some((r.body, 0));
            }
            let Some((body, place)) = &mut n.flow else { return Ok(0) };
            let mut waste = [0; 16 * 1024];
            let got = loop {
                let gap = at - *place;
                if gap > 0 && self.stop.load(Relaxed) {
                    return Err(No::Ever("stopped".into()));
                }
                let most = (gap as usize).min(waste.len());
                match body.read(if gap > 0 { &mut waste[..most] } else { &mut *out }) {
                    Ok(0) => break None,
                    Ok(k) => {
                        *place += k as u64;
                        if gap == 0 {
                            break Some(k);
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break None,
                }
            };
            match got {
                Some(k) => Ok(k),
                // Without a known length nobody can tell the end from a broken connection.
                None if self.len.is_none() => Ok(0),
                None => {
                    n.flow = None;
                    Err(No::Now("No connection.".into()))
                }
            }
        })
    }
}

fn length(r: &Reply) -> Option<u64> {
    r.head("content-length")?.trim().parse().ok().filter(|n| *n > 0)
}

fn ask(client: &Client, url: &str, part: Option<(u64, u64)>) -> Result<Reply, No> {
    // Packed, the places in the file would be others.
    let mut head = vec![("accept-encoding", "identity"), ("accept", "audio/*,*/*;q=0.5")];
    let r = part.map(|(a, b)| format!("bytes={a}-{b}"));
    if let Some(r) = &r {
        head.push(("range", r));
    }
    client.get(url, &head).map_err(|e| if matches!(e.as_str(), super::guard::INSIDE | super::guard::ODD) { No::Ever(e) } else { No::Now(e) })
}

/// Reads an episode like a file.
struct Sound {
    web: Arc<Web>,
    at: u64,
}

impl Read for Sound {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let w = &self.web;
        let place = w.skip + self.at;
        if out.is_empty() || w.len.is_some_and(|l| place >= l) {
            return Ok(0);
        }
        let mut near = w.near.lock().unwrap_or_else(|e| e.into_inner());
        let here = place >= near.from && place - near.from < near.piece.len() as u64;
        if w.pieces && !here {
            w.load(&mut near, place)?;
        }
        let n = if w.pieces || here {
            let p = &near.piece[(place - near.from) as usize..];
            let n = p.len().min(out.len());
            out[..n].copy_from_slice(&p[..n]);
            if w.pieces {
                w.ahead(&mut near, place + n as u64);
            }
            n
        } else {
            w.flow(&mut near, place, out)?
        };
        self.at += n as u64;
        if let Some(b) = w.before.lock().unwrap().as_mut() {
            *b += n as u64;
            if *b > BEFORE {
                return Err(Error::new(ErrorKind::Other, KIND));
            }
        }
        Ok(n)
    }
}

impl Seek for Sound {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.byte_len().and_then(|l| l.checked_add_signed(n)),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        // No file is that long; the sum with what was skipped has to stay a number.
        self.at = at.filter(|a| *a < 1 << 60).ok_or(ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl MediaSource for Sound {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.web.len.map(|l| l.saturating_sub(self.web.skip))
    }
}

/// The kinds are told by the first bytes, as servers say all sorts of things.
fn kind(b: &[u8]) -> Option<&'static str> {
    match b {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("podcast-m4a"),
        [b'O', b'g', b'g', b'S', ..] => Some("podcast-ogg"),
        [0xff, b, ..] if b & 0xf6 == 0xf0 => Some("podcast-aac"),
        [0xff, b, ..] if b & 0xe0 == 0xe0 => Some("podcast-mp3"),
        _ => None,
    }
}

/// The reader for a kind of `kind`. It is made directly: searching for it would also read the end of the file.
pub fn reader(s: Box<dyn MediaSource>, kind: &str) -> Option<Box<dyn FormatReader>> {
    let mut mss = MediaSourceStream::new(s, MediaSourceStreamOptions { buffer_len: 64 * 1024 });
    let o = FormatOptions::default();
    Some(match kind {
        // It expects to be called after the first size.
        "podcast-m4a" => Box::new(mss.read_be_u32().map_err(Fault::from).and_then(|_| IsoMp4Reader::try_new(mss, o)).ok()?),
        "podcast-ogg" => Box::new(OggReader::try_new(mss, o).ok()?),
        "podcast-aac" => Box::new(AdtsReader::try_new(mss, o).ok()?),
        "podcast-mp3" => Box::new(MpaReader::try_new(mss, o).ok()?),
        _ => return None,
    })
}

/// Open an episode. True with an error: it is the episode's own, so the queue goes on.
pub fn open(client: Client, url: &str, stop: &Arc<AtomicBool>) -> Result<Song, (String, bool)> {
    open_with(client, url, stop, PIECE)
}

fn open_with(client: Client, url: &str, stop: &Arc<AtomicBool>, step: u64) -> Result<Song, (String, bool)> {
    let say = |n: No| match n { No::Ever(e) => (e, true), No::Now(e) => (e, false) };
    // The first answer tells everything: the length, whether there are pieces, and where the sound begins.
    let mut r = ask(&client, url, Some((0, step - 1))).map_err(say)?;
    let part = if r.status == 206 { r.head("content-range").and_then(range) } else { None };
    if r.status == 206 && part.is_none_or(|p| p.0 != 0 || p.1 == 0) {
        r = ask(&client, url, None).map_err(say)?;
    }
    if !matches!(r.status, 200 | 206) {
        return Err(say(no(r.status)));
    }
    let pieces = r.status == 206;
    let len = if pieces { part.map(|p| p.1) } else { length(&r) };
    let (last, mut near) = (r.url.clone(), Near::default());
    // Without pieces the beginning is kept too, as it is looked at more than once.
    (&mut r.body).take(step.min(PIECE)).read_to_end(&mut near.piece).map_err(|_| ("No connection.".to_string(), false))?;
    if !pieces {
        near.flow = Some((r.body, near.piece.len() as u64));
    }
    let mut w = Web { client, first: url.into(), last: Mutex::new(last), len, skip: 0, pieces, stop: stop.clone(), step, near: Mutex::new(near), before: Mutex::new(Some(0)) };
    let mut first = Vec::new();
    for _ in 0..4 {
        let web = Arc::new(w);
        first.clear();
        let got = Sound { web: web.clone(), at: 0 }.take(12).read_to_end(&mut first);
        // A helper that fetches ahead can still hold it for a moment; it isn't begun for so few bytes unless the pieces are tiny.
        w = take(web).ok_or(("No connection.".to_string(), false))?;
        got.map_err(|e| (e.to_string(), false))?;
        // Names, chapters and pictures before the sound.
        let Some(more) = tag(&first) else { break };
        w.skip += more;
        if w.len.is_some_and(|l| w.skip >= l) {
            return Err((KIND.into(), true));
        }
    }
    let k = kind(&first).or_else(|| loose(&first, url)).ok_or((KIND.to_string(), true))?;
    let w = Arc::new(w);
    let source = { let w = w.clone(); move || Some(Box::new(Sound { web: w.clone(), at: 0 }) as Box<dyn MediaSource>) };
    let s = Song::open_with(Box::new(source), k).map_err(|e| (e, false))?;
    *w.before.lock().unwrap() = None;
    Ok(s)
}

fn take(mut w: Arc<Web>) -> Option<Web> {
    let end = Instant::now() + RETRY;
    loop {
        match Arc::try_unwrap(w) {
            Ok(w) => return Some(w),
            Err(_) if Instant::now() > end => return None,
            Err(a) => w = a,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How long the tag is that begins here.
fn tag(b: &[u8]) -> Option<u64> {
    let [b'I', b'D', b'3', _, _, flags, a, b, c, d, ..] = b else { return None };
    let n = [a, b, c, d].iter().fold(0u64, |n, b| n << 7 | (**b & 0x7f) as u64);
    Some(n + if flags & 0x10 != 0 { 20 } else { 10 })
}

/// Empty bytes before the first sound are usual in mp3. A web page or a text isn't.
fn loose(b: &[u8], url: &str) -> Option<&'static str> {
    (b.first() == Some(&0) && url.split('?').next().is_some_and(|u| u.to_ascii_lowercase().ends_with(".mp3"))).then_some("podcast-mp3")
}

/// Seconds, as the file says it or as its size lets one guess.
pub fn secs(f: &dyn FormatReader) -> u32 {
    let t = f.default_track(TrackType::Audio);
    t.and_then(|t| Some(t.time_base?.calc_time(symphonia::core::units::Timestamp::new(i64::try_from(t.num_frames?).ok()?))?.as_secs_f64().round() as u32)).unwrap_or(0)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::podcast::guard::tests::{Asked, Server, answer, server};

    pub const MP3: &[u8] = include_bytes!("../samples/jump.mp3");
    const M4A: &[u8] = include_bytes!("../samples/jump.m4a");
    const OGG: &[u8] = include_bytes!("../samples/jump.ogg");

    /// As most servers answer.
    pub fn give(a: &Asked, b: &[u8]) -> Vec<u8> {
        match a.range() {
            Some((from, to)) if from < b.len() => {
                let to = to.min(b.len() - 1);
                answer("206 Partial Content", &format!("Content-Range: bytes {from}-{to}/{}\r\n", b.len()), &b[from..=to])
            }
            Some(_) => answer("416 Range Not Satisfiable", "", b""),
            None => answer("200 OK", "", b),
        }
    }

    fn open(s: &Server, path: &str, step: u64) -> Result<Song, (String, bool)> {
        open_with(s.client(u64::MAX, None), &format!("http://a.test{path}"), &Arc::default(), step)
    }

    fn all(s: &mut Song) -> Vec<f32> {
        let mut o = Vec::new();
        while s.next().unwrap() {
            o.extend(&s.out);
        }
        o
    }

    fn file(b: &'static [u8], kind: &str) -> Vec<f32> {
        let p = std::env::temp_dir().join(format!("termi-play-podcast-{}-{:?}.{kind}", std::process::id(), std::thread::current().id()));
        std::fs::write(&p, b).unwrap();
        let o = all(&mut Song::open_file(&p).unwrap());
        let _ = std::fs::remove_file(&p);
        o
    }

    /// Long enough for jumps: the same sound again and again, without the first frame, which says how long it is.
    fn long() -> Vec<u8> {
        let start = (200..MP3.len() - 1).find(|i| MP3[*i] == 0xff && MP3[i + 1] == MP3[MP3.iter().position(|b| *b == 0xff).unwrap() + 1]).unwrap();
        MP3[start..].repeat(40)
    }

    #[test]
    fn every_kind_sounds_as_from_a_file() {
        let s = server(|a| match a.path.as_str() {
            "/moved.mp3" => answer("302 Found", "Location: http://b.test/a.mp3\r\n", b""),
            "/whole.mp3" => answer("200 OK", "", MP3),
            "/whole.m4a" => answer("200 OK", "", M4A),
            "/tag.mp3" => {
                // A large picture, which nobody needs.
                let mut b = b"ID3\x04\0\0\0\x0f\0\0".to_vec();
                b.extend(vec![0xff; 15 << 14]);
                b.extend(MP3);
                give(a, &b)
            }
            p if p.ends_with("m4a") => give(a, M4A),
            p if p.ends_with("ogg") => give(a, OGG),
            _ => give(a, MP3),
        });
        for (path, kind, b) in [("/a.mp3", "mp3", MP3), ("/moved.mp3", "mp3", MP3), ("/whole.mp3", "mp3", MP3), ("/whole.m4a", "m4a", M4A), ("/tag.mp3", "mp3", MP3), ("/a.m4a", "m4a", M4A), ("/a.ogg", "ogg", OGG)] {
            let want = file(b, kind);
            for step in [PIECE, 5000] {
                let mut o = open(&s, path, step).unwrap_or_else(|e| panic!("{path} {step}: {e:?}"));
                assert!(all(&mut o) == want && !want.is_empty(), "{path} {step}");
                // From the end back to a place in it.
                o.seek(1.0).unwrap();
                assert!(o.next().unwrap(), "{path} {step}");
            }
        }
        // Once found, the last address is used: not every piece goes all the way.
        let paths = s.paths();
        assert!(paths.iter().filter(|p| *p == "/moved.mp3").count() <= 3, "{paths:?}");
    }

    #[test]
    fn pictures_before_the_sound_are_not_fetched() {
        let s = server(|a| {
            let mut b = b"ID3\x04\0\0\0\x0f\0\0".to_vec();
            b.extend(vec![1; 15 << 14]);
            b.extend(MP3);
            give(a, &b)
        });
        assert!(open(&s, "/a.mp3", 4096).unwrap().next().unwrap());
        let asked: Vec<_> = s.asked.lock().unwrap().iter().filter_map(|a| a.range()).map(|r| r.0).collect();
        assert!(asked[1..].iter().all(|a| *a > 15 << 14 || *a == 4096), "{asked:?}");
    }

    #[test]
    fn a_jump_in_a_long_episode_fetches_only_what_it_needs() {
        let b = Arc::new(long());
        let (n, c) = (b.len(), b.clone());
        let s = server(move |a| give(a, &c));
        let mut o = open(&s, "/a.mp3", 20_000).unwrap();
        assert!(o.secs > 60, "{}", o.secs);
        let to = o.secs as f64 * 0.8;
        o.seek(to).unwrap();
        assert!(o.next().unwrap());
        o.seek(5.0).unwrap();
        assert!(o.next().unwrap());
        let got: usize = s.asked.lock().unwrap().iter().filter_map(|a| a.range()).map(|r| r.1 + 1 - r.0).sum();
        assert!(got < n / 3, "{got} of {n}");
    }

    #[test]
    fn without_pieces_and_without_a_length_it_plays_from_the_start() {
        let s = server(|_| {
            let mut o = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
            o.extend(MP3);
            o
        });
        let mut o = open(&s, "/a.mp3", PIECE).unwrap();
        assert!(all(&mut o).len() > 88_200);
        o.seek(1.0).unwrap();
        assert!(o.next().unwrap());
    }

    #[test]
    fn what_is_gone_or_no_sound_says_so() {
        let s = server(|a| match a.path.as_str() {
            "/404" => answer("404 Not Found", "", b""),
            "/403" => answer("403 Forbidden", "", b""),
            "/500" => answer("500 Oh", "", b""),
            "/page" => answer("200 OK", "Content-Type: audio/mpeg\r\n", b"<html><body>Please sign in</body></html>"),
            "/home" => answer("302 Found", "Location: http://192.168.1.1/a.mp3\r\n", b""),
            "/empty" => answer("200 OK", "", b""),
            // A tag longer than the file.
            "/tag" => give(a, b"ID3\x04\0\0\x7f\x7f\x7f\x7fxxxxxxxxxxxx"),
            // Says it is an mp4, with an index of four gigabytes.
            "/mp4" => give(a, b"\0\0\0\x10ftypM4A \0\0\0\0\xff\xff\xff\xffmoov\0\0\0\0"),
            _ => give(a, &[0xff; 50_000]),
        });
        for (path, why, over) in [("/404", "no longer", true), ("/403", "doesn't give", true), ("/500", "500", false), ("/page", KIND, true), ("/home", "home network", true), ("/empty", KIND, true), ("/tag", KIND, true), ("/mp4", "can't be read", false), ("/noise", "can't be read", false)] {
            let e = open(&s, path, PIECE).err().unwrap_or_else(|| panic!("{path}"));
            assert!(e.0.contains(why) && e.1 == over, "{path}: {e:?}");
        }
    }

    /// Advertisements are put in anew for each listener on some servers. The file is then another one, and its places mean something else.
    #[test]
    fn another_version_of_the_file_is_never_mixed_in() {
        let n = Arc::new(AtomicU64::new(0));
        let s = server(move |a| {
            let mut b = MP3.to_vec();
            if n.fetch_add(1, Relaxed) > 1 {
                b.extend([0; 100]);
            }
            give(a, &b)
        });
        let mut o = open(&s, "/a.mp3", 3000).unwrap();
        let e = loop {
            match o.next() {
                Ok(true) => {}
                Ok(false) => panic!("played on"),
                Err(e) => break e,
            }
        };
        assert!(e.contains("another version"), "{e}");
    }

    #[test]
    fn an_address_that_ran_out_is_asked_for_again() {
        let n = Arc::new(AtomicU64::new(0));
        let s = server(move |a| {
            if a.path == "/a.mp3" {
                return answer("302 Found", &format!("Location: /file{}\r\n", n.load(Relaxed) / 4), b"");
            }
            let fresh = a.path == format!("/file{}", n.fetch_add(1, Relaxed) / 4);
            if fresh { give(a, MP3) } else { answer("403 Forbidden", "", b"") }
        });
        assert!(all(&mut open(&s, "/a.mp3", 4000).unwrap()) == file(MP3, "mp3"));
    }

    #[test]
    fn when_it_is_stopped_it_stops() {
        let s = server(|a| if a.range().is_some_and(|r| r.0 == 0) { give(a, MP3) } else { answer("503 Later", "", b"") });
        let stop = Arc::<AtomicBool>::default();
        let mut o = open_with(s.client(u64::MAX, None), "http://a.test/a.mp3", &stop, 6000).unwrap();
        let t = Instant::now();
        std::thread::spawn({ let stop = stop.clone(); move || { std::thread::sleep(Duration::from_millis(300)); stop.store(true, Relaxed) } });
        while o.next().is_ok_and(|m| m) {}
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }
}
