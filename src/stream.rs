//! Plays a YouTube song while it downloads: small pieces in, decoded sound out. Never holds the whole song.
use crate::audio::{Feed, Fit, RATE};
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

type Source = Box<dyn Fn() -> Option<Box<dyn MediaSource>> + Send>;

/// A song that is open and ready to give sound.
pub struct Song {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    fit: Option<(u32, Fit)>,
    /// The second that was jumped to. Songs can only be entered at certain places, so what comes before it is left out.
    enter: Option<f64>,
    /// The end was reached. The reader for m4a can't go back from there, so a jump opens the song again with `again`.
    over: bool,
    again: Option<(Source, String)>,
    raw: Vec<f32>,
    pub out: Vec<f32>,
    /// Length in seconds, 0 when unknown.
    pub secs: u32,
    /// For a file its size and when it was changed, as one number, so that another file at the same place is noticed. Otherwise 0.
    pub stamp: u64,
}

impl Song {
    pub fn open(id: &str, link: Link, stop: Arc<AtomicBool>) -> Result<Song, String> {
        let (len, secs) = (link.len, link.secs);
        let (id, link) = (id.to_string(), Arc::new(Mutex::new(link)));
        let open = move || Remote { id: id.clone(), link: link.clone(), len, at: 0, piece: Vec::new(), from: 0, stop: stop.clone(), renewed: false, get: youtube::piece, next: None };
        let s = Song::from_source(Box::new(open()), "m4a")?;
        Ok(Song { secs, again: Some((Box::new(move || Some(Box::new(open()))), "m4a".into())), ..s })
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
        let p = p.to_path_buf();
        s.again = Some((Box::new(move || Some(Box::new(std::fs::File::open(&p).ok()?))), kind));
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
        Ok(Song { format, decoder, track, fit: None, enter: None, over: false, again: None, raw: Vec::new(), out: Vec::new(), secs: 0, stamp: 0 })
    }

    /// The next bit of sound in `out`. False at the end of the song.
    pub fn next(&mut self) -> Result<bool, String> {
        let mut bad = 0;
        loop {
            let p = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.over = true;
                    return Ok(false);
                }
                Err(Fault::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => {
                    self.over = true;
                    return Ok(false);
                }
                Err(Fault::IoError(e)) => return Err(e.to_string()),
                Err(_) => return Err("This song's audio is damaged.".into()),
            };
            if p.track_id != self.track {
                continue;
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

    pub fn seek(&mut self, secs: f64) -> Result<(), String> {
        if std::mem::take(&mut self.over) {
            if let Some((s, kind)) = self.again.as_ref().and_then(|(open, kind)| Some((open()?, kind))) {
                let s = Song::from_source(s, kind).map_err(|_| "Couldn't jump there.")?;
                (self.format, self.decoder, self.track) = (s.format, s.decoder, s.track);
            }
        }
        // A little sooner: the first packet after a jump can be faded or silent.
        let time = Time::try_from_secs_f64((secs - 0.1).max(0.0)).ok_or("That place doesn't exist.")?;
        self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) }).map_err(|_| "Couldn't jump there.")?;
        self.decoder.reset();
        self.fit = None;
        self.enter = Some(secs.max(0.0));
        Ok(())
    }

    /// Leave out what lies before the place that was jumped to. `begins` is where the sound in `out` begins.
    fn trim(&mut self, begins: Timestamp) {
        let Some(to) = self.enter else { return };
        let base = self.format.tracks().iter().find(|t| t.id == self.track).and_then(|t| t.time_base);
        let n = base.and_then(|b| b.calc_time(begins)).map_or(0, |t| (to * RATE as f64) as i64 - (t.as_secs_f64() * RATE as f64).round() as i64);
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

    /// Half a second per answer, as on a slow evening. The sound must not have to wait for it.
    #[test]
    fn the_next_piece_is_there_before_it_is_needed() {
        fn slow(_: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
            std::thread::sleep(Duration::from_millis(500));
            Ok((from..=to).map(|i| (i / 1000) as u8).collect())
        }
        let len = PIECE * 3 + 500;
        let link = Arc::new(Mutex::new(Link::made_up(len)));
        let mut r = Remote { id: "x".into(), link, len, at: 0, piece: Vec::new(), from: 0, stop: Arc::default(), renewed: false, get: slow, next: None };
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
