//! Reads the frames of an mp3. Podcasts are often several files joined together, with advertisements in front, and the header of the first one speaks only of itself.
//! So nothing that a header says ends the sound here: it goes on as long as there are frames. The length is only for the screen and for jumps.
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::codecs::audio::well_known::CODEC_ID_MP3;
use symphonia::core::audio::layouts;
use symphonia::core::errors::{Error, Result, SeekErrorKind};
use symphonia::core::formats::well_known::FORMAT_ID_MP3;
use symphonia::core::formats::{FormatInfo, FormatReader, MediaInfo, SeekMode, SeekTo, SeekedTo, Track};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{Metadata, MetadataLog};
use symphonia::core::packet::{Packet, PacketBuilder};
use symphonia::core::units::{Duration, TimeBase, Timestamp};
use std::num::NonZero;

const INFO: FormatInfo = FormatInfo { format: FORMAT_ID_MP3, short_name: "mp3", long_name: "MPEG Audio Layer 3" };
/// Bytes read at once.
const STEP: usize = 16 * 1024;
/// Bytes that may lie behind before they are let go.
const BEHIND: usize = 256 * 1024;
/// Frames looked at for a guess of the length, 1.7 seconds.
const LOOK: usize = 64;
/// A frame can need what lies in the ones before it.
const BACK: i64 = 4 * 1152;
/// Seconds between two places that are remembered, how many of them, and how far on it is walked there instead of guessing.
const MARK: i64 = 5;
const MARKS: usize = 20_000;
const WALK: i64 = 60;

/// What the four bytes before each frame say.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Head {
    rate: u32,
    /// In one channel.
    samples: u32,
    /// Bytes, these four as well.
    size: usize,
    /// Bytes between these four and the sound, where the headers of files hide.
    side: usize,
}

fn head(b: &[u8]) -> Option<Head> {
    const KBIT: [[u32; 15]; 2] = [[0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320], [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]];
    let &[a, b, c, d, ..] = b else { return None };
    let (kind, layer) = ((b >> 3) & 3, (b >> 1) & 3);
    let (kbit, rate) = ((c >> 4) as usize, ((c >> 2) & 3) as usize);
    if a != 0xff || b < 0xe0 || kind == 1 || layer != 1 || kbit == 0 || kbit == 15 || rate == 3 {
        return None;
    }
    let (new, mono) = (kind != 3, d >> 6 == 3);
    let rate = [44_100, 48_000, 32_000][rate] >> match kind { 3 => 0, 2 => 1, _ => 2 };
    let (samples, each) = if new { (576, 72_000) } else { (1152, 144_000) };
    let size = (each * KBIT[new as usize][kbit] / rate) as usize + (c >> 1 & 1) as usize;
    Some(Head { rate, samples, size, side: match (new, mono) { (false, false) => 32, (true, true) => 9, _ => 17 } })
}

/// How a frame's sound is made up. The decoder knows only one way at a time.
pub fn sort(b: &[u8]) -> Option<(u32, bool)> {
    head(b).map(|h| (h.rate, b[3] >> 6 == 3))
}

/// The header of a file, in a frame without sound.
#[derive(Debug, PartialEq)]
struct Tag {
    frames: Option<u32>,
    bytes: Option<u32>,
    /// Samples that the encoder put before the sound.
    delay: u32,
}

fn tag(b: &[u8], h: &Head) -> Option<Tag> {
    let word = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    if b.get(36..40) == Some(b"VBRI") {
        return Some(Tag { frames: word(50), bytes: word(46), delay: 0 });
    }
    let at = 4 + h.side;
    if !matches!(b.get(at..at + 4)?, b"Xing" | b"Info") {
        return None;
    }
    let (flags, mut next) = (word(at + 4)?, at + 8);
    let mut field = |flag: u32, n: usize| {
        let at = next;
        if flags & flag == 0 {
            return None;
        }
        next += n;
        word(at)
    };
    let (frames, bytes) = (field(1, 4), field(2, 4));
    (field(4, 100), field(8, 4));
    let known = b.get(next..next + 4).is_some_and(|n| matches!(n, b"LAME" | b"Lavf" | b"Lavc"));
    let delay = b.get(next + 21..next + 24).filter(|_| known).map_or(0, |d| 529 + ((d[0] as u32) << 4 | d[1] as u32 >> 4));
    Some(Tag { frames, bytes, delay })
}

/// Whether what the feed says about the length can't be: a feed can mean minutes or write nonsense.
fn absurd(guess: f64, said: f64) -> bool {
    guess > 0.0 && !(guess / 2.0..=guess * 2.0).contains(&said)
}

/// The length in seconds. What the feed says is better than a guess, as long as it can be.
pub fn agreed(guess: f64, said: u32) -> f64 {
    if absurd(guess, said as f64) { guess } else { said as f64 }
}

pub struct Mp3 {
    s: Box<dyn MediaSource>,
    buf: Vec<u8>,
    /// The place in `buf`, and the one in the file where `buf` begins.
    i: usize,
    from: u64,
    /// The frame before this place ended exactly here.
    firm: bool,
    info: MediaInfo,
    tracks: [Track; 1],
    meta: MetadataLog,
    rate: u32,
    /// Where the first frame with sound is, the length of the file if it is known, and that of the sound in samples, 0 when nobody knows.
    start: u64,
    len: Option<u64>,
    length: i64,
    delay: i64,
    /// The sample at which the next frame begins.
    at: i64,
    /// Samples and where they are in the file, without a gap between the first one and here.
    marks: Vec<(i64, u64)>,
}

impl Mp3 {
    pub fn open(s: Box<dyn MediaSource>, said: u32) -> Option<Mp3> {
        let len = s.byte_len();
        let mut m = Mp3 { s, buf: Vec::new(), i: 0, from: 0, firm: false, info: MediaInfo::new(), tracks: [Track::new(0)], meta: MetadataLog::default(), rate: 0, start: 0, len, length: 0, delay: 0, at: 0, marks: Vec::new() };
        let h = m.frame().ok()??;
        m.rate = h.rate;
        let t = tag(&m.buf[m.i..][..h.size], &h);
        let top = m.place();
        if let Some(t) = &t {
            m.delay = t.delay as i64;
            m.pass(h.size);
        }
        m.start = m.place();
        // How many seconds so many bytes are, by the first frames.
        let each = m.each();
        let whole = len.map_or(0, |l| l.saturating_sub(m.start)) as f64;
        let mut guess = whole * each.unwrap_or(0.0);
        // A header is right when it knows how long the file is. One without that has to be possible at least.
        let says = t.as_ref().and_then(|t| t.frames).map_or(0.0, |n| n as f64 * h.samples as f64 / h.rate as f64);
        let right = says > 0.0 && match t.and_then(|t| t.bytes) {
            Some(b) => len.is_some_and(|l| (l - top).abs_diff(b as u64) <= (b as u64 / 50).max(4096)),
            None => (8_000.0..330_000.0).contains(&(whole * 8.0 / says)) && (said == 0 || (says - said as f64).abs() <= said as f64 / 4.0),
        };
        // An advertisement in front can be quite another sound than the rest. So before the feed is called wrong, three more places are looked at.
        if !right && said > 0 && absurd(guess, said as f64) {
            let more: Option<f64> = (1..4).map(|n| {
                m.go(m.start + whole as u64 / 4 * n).ok()?;
                m.each()
            }).sum();
            guess = more.map_or(0.0, |s| (s + each.unwrap_or(0.0)) * whole / 4.0);
        }
        m.go(m.start).ok()?;
        let secs = if right { says } else { agreed(guess, said) };
        m.length = (secs * h.rate as f64) as i64;
        let mut p = AudioCodecParameters::new();
        p.for_codec(CODEC_ID_MP3).with_sample_rate(h.rate).with_channels(layouts::CHANNEL_LAYOUT_STEREO);
        m.tracks[0].with_codec_params(CodecParameters::Audio(p)).with_time_base(TimeBase::from_recip(NonZero::new(h.rate)?));
        if m.length > 0 {
            m.tracks[0].with_num_frames(m.length as u64);
        }
        m.again();
        Some(m)
    }

    /// Seconds for each byte, by the frames from here on.
    fn each(&mut self) -> Option<f64> {
        let (mut bytes, mut secs) = (0, 0.0);
        for _ in 0..LOOK {
            let Ok(Some(h)) = self.frame() else { break };
            bytes += h.size;
            secs += h.samples as f64 / h.rate as f64;
            self.pass(h.size);
        }
        (bytes > 0).then(|| secs / bytes as f64)
    }

    fn place(&self) -> u64 {
        self.from + self.i as u64
    }

    /// Whether so many bytes lie ahead. False at the end.
    fn need(&mut self, n: usize) -> std::io::Result<bool> {
        while self.buf.len() - self.i < n {
            if self.i > BEHIND {
                self.buf.drain(..self.i);
                self.from += self.i as u64;
                self.i = 0;
            }
            let was = self.buf.len();
            self.buf.resize(was + STEP, 0);
            let r = self.s.read(&mut self.buf[was..]);
            self.buf.truncate(was + *r.as_ref().unwrap_or(&0));
            match r {
                Ok(0) => return Ok(false),
                Err(e) if e.kind() != ErrorKind::Interrupted => return Err(e),
                _ => {}
            }
        }
        Ok(true)
    }

    fn go(&mut self, place: u64) -> std::io::Result<()> {
        self.firm = false;
        if let Some(i) = place.checked_sub(self.from).filter(|i| *i <= self.buf.len() as u64) {
            self.i = i as usize;
            return Ok(());
        }
        (self.i, self.from) = (0, place);
        self.buf.clear();
        self.s.seek(SeekFrom::Start(place)).map(drop)
    }

    fn pass(&mut self, size: usize) {
        self.i += size;
        self.firm = true;
    }

    /// Go to the next frame. None at the end.
    fn frame(&mut self) -> std::io::Result<Option<Head>> {
        loop {
            if !self.need(4)? {
                return Ok(None);
            }
            // The names and pictures of the next one of the joined files.
            if self.firm && self.buf[self.i..].starts_with(b"ID3") && self.need(10)? {
                let more = super::sound::tag(&self.buf[self.i..]).unwrap_or(0);
                if more > 0 && self.len.map_or(more < 16 << 20, |l| self.place() + more < l) {
                    self.go(self.place() + more)?;
                    self.firm = true;
                    continue;
                }
            }
            if let Some(h) = head(&self.buf[self.i..]) {
                if !self.need(h.size)? {
                    // Half a frame at the end.
                    if self.firm {
                        return Ok(None);
                    }
                } else if self.firm || !self.need(h.size + 4)? {
                    return Ok(Some(h));
                } else {
                    let next = &self.buf[self.i + h.size..];
                    if head(next).is_some_and(|n| n.rate == h.rate) || next.starts_with(b"ID3") || next.starts_with(b"TAG") {
                        return Ok(Some(h));
                    }
                }
            }
            self.firm = false;
            self.i += 1;
        }
    }

    /// The next frame with sound.
    fn sound(&mut self) -> std::io::Result<Option<Head>> {
        while let Some(h) = self.frame()? {
            if tag(&self.buf[self.i..][..h.size], &h).is_none() {
                return Ok(Some(h));
            }
            self.pass(h.size);
        }
        Ok(None)
    }

    fn mark(&mut self) {
        if self.marks.len() < MARKS && self.marks.last().is_none_or(|m| self.at - m.0 >= MARK * self.rate as i64) {
            self.marks.push((self.at, self.place()));
        }
    }

    /// Everything is counted from the start again.
    fn again(&mut self) {
        self.at = -self.delay;
        self.marks = vec![(self.at, self.start)];
    }

    /// How long this frame is, in samples of the first one's rate: joined files can have others.
    fn long(&self, h: &Head) -> i64 {
        (h.samples as u64 * self.rate as u64 / h.rate as u64) as i64
    }

    /// Where a place that was never passed is, by how much of the file and of the sound lie on both sides of what is known.
    fn guess(&self, want: i64) -> Option<u64> {
        let len = self.len.filter(|_| self.length > 0)?;
        let part = |bytes: u64, of: i64, all: i64| (bytes as u128 * of.max(0) as u128 / all.max(1) as u128) as u64;
        let (here, first) = (self.place(), *self.marks.first()?);
        Some(if want >= self.at {
            here + part(len.saturating_sub(here), want - self.at, (self.length - self.at).max(want - self.at))
        } else {
            self.start + part(first.1.saturating_sub(self.start), want, first.0)
        })
    }

    fn jump(&mut self, to: i64) -> Result<()> {
        let want = to - BACK;
        if want <= 0 {
            self.go(self.start)?;
            self.again();
            return Ok(());
        }
        let last = self.marks.last().map_or(0, |m| m.0).max(self.at);
        let known = self.marks.first().is_some_and(|m| m.0 <= want) && want <= last + WALK * self.rate as i64;
        if let Some(place) = if known { None } else { self.guess(want) } {
            // The last of it is enough to end with.
            let place = place.min(self.len.unwrap_or(u64::MAX).saturating_sub(4096)).max(self.start);
            self.go(place)?;
            self.at = want;
            self.marks.clear();
            self.sound()?.ok_or(Error::SeekError(SeekErrorKind::OutOfRange))?;
            self.mark();
            return Ok(());
        }
        match self.marks.iter().rev().find(|m| m.0 <= want).copied() {
            // From here on, when that is nearer.
            Some(m) if self.at > want || m.0 > self.at => {
                self.go(m.1)?;
                self.at = m.0;
            }
            Some(_) => {}
            None => {
                self.go(self.start)?;
                self.again();
            }
        }
        loop {
            let h = self.sound()?.ok_or(Error::SeekError(SeekErrorKind::OutOfRange))?;
            let next = self.at + self.long(&h);
            if next > want {
                return Ok(());
            }
            self.mark();
            self.at = next;
            self.pass(h.size);
        }
    }
}

impl FormatReader for Mp3 {
    fn format_info(&self) -> &FormatInfo {
        &INFO
    }

    fn media_info(&self) -> &MediaInfo {
        &self.info
    }

    fn metadata(&mut self) -> Metadata<'_> {
        self.meta.metadata()
    }

    fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    fn next_packet(&mut self) -> Result<Option<Packet>> {
        let Some(h) = self.sound()? else { return Ok(None) };
        self.mark();
        let (at, long) = (Timestamp::new(self.at), self.long(&h));
        let p = PacketBuilder::new().track_id(0).pts(at).trimmed_dur(Duration::new(long as u64), None).data(self.buf[self.i..][..h.size].to_vec()).build();
        self.at = self.at.saturating_add(long);
        self.pass(h.size);
        Ok(Some(p))
    }

    fn seek(&mut self, _: SeekMode, to: SeekTo) -> Result<SeekedTo> {
        let to = match to {
            SeekTo::Timestamp { ts, .. } => ts.get(),
            SeekTo::Time { time, .. } => (time.as_secs_f64() * self.rate as f64) as i64,
        };
        self.jump(to)?;
        Ok(SeekedTo { track_id: 0, required_ts: Timestamp::new(to), actual_ts: Timestamp::new(self.at) })
    }

    fn into_inner<'s>(self: Box<Self>) -> MediaSourceStream<'s>
    where
        Self: 's,
    {
        MediaSourceStream::new(self.s, MediaSourceStreamOptions::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_are_read() {
        for (b, want) in [
            ([0xff, 0xfb, 0x90, 0x44], Some((44_100, 1152, 417, 32))),
            ([0xff, 0xfb, 0x92, 0xc4], Some((44_100, 1152, 418, 17))),
            ([0xff, 0xfb, 0xe4, 0x00], Some((48_000, 1152, 960, 32))),
            ([0xff, 0xf3, 0x40, 0xc4], Some((22_050, 576, 104, 9))),
            ([0xff, 0xe3, 0x18, 0xc4], Some((8_000, 576, 72, 9))),
            // No free rate, no forbidden one, no other layer, no reserved version.
            ([0xff, 0xfb, 0x00, 0], None), ([0xff, 0xfb, 0xf0, 0], None), ([0xff, 0xfb, 0x9c, 0], None), ([0xff, 0xfd, 0x90, 0], None), ([0xff, 0xeb, 0x90, 0], None), ([0xff, 0xff, 0xff, 0xff], None),
        ] {
            assert_eq!(head(&b).map(|h| (h.rate, h.samples, h.size, h.side)), want, "{b:x?}");
        }
        assert!(head(&[0xff, 0xfb]).is_none());
    }

    #[test]
    fn only_a_header_that_fits_is_believed() {
        let t = tag(&include_bytes!("../samples/jump.mp3")[20..202], &head(&[0xff, 0xfb, 0x40, 0xc4]).unwrap()).unwrap();
        assert_eq!((t.frames, t.bytes, t.delay), (Some(97), Some(10318), 529 + 576));
        assert_eq!((agreed(100.0, 0), agreed(100.0, 90), agreed(100.0, 1000), agreed(0.0, 7)), (100.0, 90.0, 100.0, 7.0));
    }
}
