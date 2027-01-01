//! Plays a YouTube song while it downloads: small pieces in, decoded sound out. Never holds the whole song.
use crate::audio::{Feed, Fit};
use crate::youtube::{self, Link};
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as Fault;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::units::{Time, Timestamp};

/// About 8 seconds of sound.
const PIECE: u64 = 128 * 1024;
const RETRY: Duration = Duration::from_secs(30);

/// A file on the web that is read piece by piece.
struct Remote {
    id: String,
    link: Arc<Mutex<Link>>,
    len: u64,
    at: u64,
    piece: Vec<u8>,
    from: u64,
    stop: Arc<AtomicBool>,
    renewed: bool,
    get: Get,
    /// The piece after this one, on its way, and where it starts.
    next: Option<(u64, Mutex<Receiver<Result<Vec<u8>, String>>>)>,
    /// Read instead of the first bytes of the file, see `Web`.
    front: Vec<u8>,
}

/// Fetches bytes from..=to of a link.
type Get = fn(&str, u64, u64) -> Result<Vec<u8>, String>;

impl Remote {
    fn load(&mut self) -> std::io::Result<()> {
        let from = self.at;
        if let Some((_, rx)) = self.next.take().filter(|n| n.0 == from) {
            let rx = rx.into_inner().unwrap();
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(p)) if !p.is_empty() => {
                        (self.piece, self.from, self.renewed) = (p, from, false);
                        return Ok(());
                    }
                    Err(RecvTimeoutError::Timeout) if !self.stop.load(Relaxed) => {}
                    // It went wrong: ask again below, where a new link or another try can help.
                    _ => break,
                }
            }
        }
        let to = (from + PIECE - 1).min(self.len - 1);
        let end = Instant::now() + RETRY;
        let mut wait = 300;
        loop {
            if self.stop.load(Relaxed) {
                return Err(Error::new(ErrorKind::Other, "stopped"));
            }
            let url = self.link.lock().unwrap().url.clone();
            match (self.get)(&url, from, to) {
                Ok(p) if !p.is_empty() => {
                    self.piece = p;
                    self.from = from;
                    self.renewed = false;
                    return Ok(());
                }
                Ok(_) => return Err(Error::new(ErrorKind::UnexpectedEof, "The song ended early.")),
                // The link ran out: get another and carry on at the same place.
                Err(e) if e.contains("refused") && !self.renewed => {
                    self.renewed = true;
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
}

impl Remote {
    /// Ask for the next piece while this one plays, so that a slow answer is not heard. A song that only waits for its turn doesn't get that far.
    fn ahead(&mut self) {
        let from = self.from + self.piece.len() as u64;
        if self.at - self.from < self.piece.len() as u64 / 4 || from >= self.len || self.next.as_ref().is_some_and(|n| n.0 == from) {
            return;
        }
        let (tx, rx) = sync_channel(1);
        let (get, url, to) = (self.get, self.link.lock().unwrap().url.clone(), (from + PIECE - 1).min(self.len - 1));
        if std::thread::Builder::new().stack_size(256 * 1024).spawn(move || drop(tx.send(get(&url, from, to)))).is_ok() {
            self.next = Some((from, Mutex::new(rx)));
        }
    }
}

impl Read for Remote {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.len || out.is_empty() {
            return Ok(0);
        }
        if let Some(f) = self.front.get(self.at as usize..).filter(|f| !f.is_empty()) {
            let n = f.len().min(out.len());
            out[..n].copy_from_slice(&f[..n]);
            self.at += n as u64;
            return Ok(n);
        }
        if self.at < self.from || self.at >= self.from + self.piece.len() as u64 {
            self.load()?;
        }
        let p = &self.piece[(self.at - self.from) as usize..];
        let n = p.len().min(out.len());
        out[..n].copy_from_slice(&p[..n]);
        self.at += n as u64;
        self.ahead();
        Ok(n)
    }
}

impl Seek for Remote {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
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
        Some(self.len)
    }
}

/// What it takes to open a song from the web again at another place. The reader walks to a place through everything before it,
/// and keeps what it passed: minutes of waiting and much memory in a video of many hours. The file's own index knows the place.
struct Web {
    id: String,
    link: Arc<Mutex<Link>>,
    len: u64,
    stop: Arc<AtomicBool>,
    /// The start of the file up to the end of its index, fetched at the first jump. Empty when it has none.
    head: Option<Vec<u8>>,
}

impl Web {
    fn remote(&self, front: Vec<u8>) -> Remote {
        Remote { id: self.id.clone(), link: self.link.clone(), len: self.len, at: 0, piece: Vec::new(), from: 0, stop: self.stop.clone(), renewed: false, get: youtube::piece, next: None, front }
    }

    /// The song from the part that holds this second, and when that part begins. None when the file has no index.
    fn at(&mut self, secs: f64) -> Option<(Remote, f64)> {
        if self.head.is_none() {
            self.head = Some(head(&mut self.remote(Vec::new())).ok()?.unwrap_or_default());
        }
        let head = self.head.as_ref()?;
        let (place, begins) = part(head, secs)?;
        Some((self.remote(front(head, place)?), begins))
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

/// A song that is open and ready to give sound.
pub struct Song {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    fit: Option<(u32, Fit)>,
    raw: Vec<f32>,
    pub out: Vec<f32>,
    /// Length in seconds, 0 when unknown.
    pub secs: u32,
    web: Option<Web>,
    /// For a file its size and when it was changed, as one number, so that another file at the same place is noticed. Otherwise 0.
    pub stamp: u64,
}

impl Song {
    pub fn open(id: &str, link: Link, stop: Arc<AtomicBool>) -> Result<Song, String> {
        let (len, secs) = (link.len, link.secs);
        let w = Web { id: id.into(), link: Arc::new(Mutex::new(link)), len, stop, head: None };
        Song::from_source(Box::new(w.remote(Vec::new())), "m4a").map(|s| Song { secs, web: Some(w), ..s })
    }

    /// A song in a file on this PC.
    pub fn open_file(p: &Path) -> Result<Song, String> {
        let f = std::fs::File::open(p).map_err(|_| "This file is no longer there.")?;
        let stamp = f.metadata().map_or(0, |m| {
            let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
            changed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ m.len()
        });
        let kind = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut s = Song::from_source(Box::new(f), &kind)?;
        let secs = |t: &symphonia::core::formats::Track| Some(t.time_base?.calc_time(Timestamp::new(i64::try_from(t.num_frames?).ok()?))?.as_secs_f64().round() as u32);
        s.stamp = stamp;
        s.secs = s.format.default_track(TrackType::Audio).and_then(secs).unwrap_or(0);
        Ok(s)
    }

    fn from_source(s: Box<dyn MediaSource>, kind: &str) -> Result<Song, String> {
        let bad = |_| "This song's audio can't be read.".to_string();
        let mut hint = Hint::new();
        hint.with_extension(kind);
        let mss = MediaSourceStream::new(s, MediaSourceStreamOptions { buffer_len: 64 * 1024 });
        let format = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), Default::default()).map_err(bad)?;
        let t = format.default_track(TrackType::Audio).ok_or("This song has no audio.")?;
        let params = t.codec_params.as_ref().and_then(|p| p.audio()).ok_or("This song has no audio.")?;
        let decoder = symphonia::default::get_codecs().make_audio_decoder(params, &AudioDecoderOptions::default()).map_err(bad)?;
        let track = t.id;
        Ok(Song { format, decoder, track, fit: None, raw: Vec::new(), out: Vec::new(), secs: 0, stamp: 0, web: None })
    }

    /// The next bit of sound in `out`. False at the end of the song.
    pub fn next(&mut self) -> Result<bool, String> {
        let mut bad = 0;
        loop {
            let p = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(false),
                Err(Fault::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => return Ok(false),
                Err(Fault::IoError(e)) => return Err(e.to_string()),
                Err(_) => return Err("This song's audio is damaged.".into()),
            };
            if p.track_id != self.track {
                continue;
            }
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
                    return Ok(true);
                }
                Err(Fault::DecodeError(_)) if bad < 50 => bad += 1,
                Err(_) => return Err("This song's audio is damaged.".into()),
            }
        }
    }

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        let mut secs = secs.max(0.0);
        if let Some((r, begins)) = self.web.as_mut().and_then(|w| w.at(secs)) {
            let s = Song::from_source(Box::new(r), "m4a").map_err(|_| "Couldn't jump there.")?;
            (self.format, self.decoder, self.track) = (s.format, s.decoder, s.track);
            secs -= begins;
        }
        let time = Time::try_from_secs_f64(secs).ok_or("That place doesn't exist.")?;
        self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }).map_err(|_| "Couldn't jump there.")?;
        self.decoder.reset();
        self.fit = None;
        Ok(())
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
mod tests {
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

    /// Half a second per answer, as on a slow evening. The sound must not have to wait for it.
    #[test]
    fn the_next_piece_is_there_before_it_is_needed() {
        fn slow(_: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
            std::thread::sleep(Duration::from_millis(500));
            Ok((from..=to).map(|i| (i / 1000) as u8).collect())
        }
        let len = PIECE * 3 + 500;
        let link = Arc::new(Mutex::new(Link::made_up(len)));
        let mut r = Remote { id: "x".into(), link, len, at: 0, piece: Vec::new(), from: 0, stop: Arc::default(), renewed: false, get: slow, next: None, front: Vec::new() };
        let (mut all, mut longest) = (Vec::<u8>::new(), Duration::ZERO);
        let mut b = [0; 4096];
        loop {
            let t = Instant::now();
            let n = r.read(&mut b).unwrap();
            if !all.is_empty() {
                longest = longest.max(t.elapsed());
            }
            if n == 0 {
                break;
            }
            all.extend(&b[..n]);
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(all.iter().enumerate().all(|(i, v)| *v == (i as u64 / 1000) as u8) && all.len() as u64 == len);
        assert!(longest < Duration::from_millis(200), "waited {longest:?}");
        // A jump away from what was fetched ahead gives the right bytes too.
        r.seek(SeekFrom::Start(PIECE / 2)).unwrap();
        r.read(&mut b).unwrap();
        r.seek(SeekFrom::Start(PIECE * 2 + 7)).unwrap();
        r.read(&mut b).unwrap();
        assert_eq!(b[0], ((PIECE * 2 + 7) / 1000) as u8);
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
        let w = Web { id: "x".into(), link: Arc::new(Mutex::new(Link::made_up(5000))), len: 5000, stop: Arc::default(), head: None };
        let mut r = Remote { get: nines, ..w.remote(vec![1; 300]) };
        let mut b = Vec::new();
        r.read_to_end(&mut b).unwrap();
        assert!(b.len() == 5000 && b[..300].iter().all(|x| *x == 1) && b[300..].iter().all(|x| *x == 9));
        r.seek(SeekFrom::Start(299)).unwrap();
        b.clear();
        r.read_to_end(&mut b).unwrap();
        assert!(b.len() == 4701 && b[..2] == [1, 9]);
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
