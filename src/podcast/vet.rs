//! Looks at the indexes of an m4a before its reader does. They say how large each packet is, and the reader keeps all of it in memory, as much as a server sends.
use std::io::{Error, ErrorKind, Read, Seek, SeekFrom};
use symphonia::core::io::MediaSource;

/// Bytes of one packet. Real ones have some hundred.
const PACKET: u32 = 2 << 20;
/// Bytes of the index of a whole file, of one of its parts, and of all those of its parts together.
const INDEX: u64 = 8 << 20;
const PART: u64 = 1 << 20;
const PARTS: u64 = 32 << 20;

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Whether nothing in these boxes is too large or leads the reader to what isn't there.
fn fine(b: &[u8], deep: usize) -> bool {
    let mut i = 0;
    while b.len() - i >= 8 {
        let size = word(b, i).unwrap_or(0) as usize;
        if size < 8 || size > b.len() - i {
            return false;
        }
        let body = &b[i + 8..i + size];
        let ok = match &b[i + 4..i + 8] {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"mvex" | b"moof" | b"traf" => deep < 8 && fine(body, deep + 1),
            b"stsz" => match word(body, 4) {
                Some(0) => body.get(12..).is_some_and(|l| l.chunks_exact(4).all(|n| word(n, 0) <= Some(PACKET))),
                n => n.is_some_and(|n| n <= PACKET),
            },
            b"trex" => word(body, 16).is_some_and(|n| n <= PACKET),
            b"tfhd" => usual(body).is_some_and(|n| n <= PACKET),
            b"trun" => list(body).is_some(),
            _ => true,
        };
        if !ok {
            return false;
        }
        i += size;
    }
    true
}

/// The size of a part's packets, where they have no list of their own. 0 when it isn't said.
fn usual(b: &[u8]) -> Option<u32> {
    let flags = word(b, 0)?;
    let before = [(1, 8), (2, 4), (8, 4)].iter().map(|(f, n)| if flags & f != 0 { *n } else { 0 }).sum::<usize>();
    if flags & 0x10 == 0 { Some(0) } else { word(b, 8 + before) }
}

/// The list of a part's packets. None when it isn't as it says.
fn list(b: &[u8]) -> Option<()> {
    let (flags, count) = (word(b, 0)?, word(b, 4)? as usize);
    let mut at = 8 + if flags & 1 != 0 { 4 } else { 0 };
    if flags & 4 != 0 {
        // The reader takes two signs of these for a first entry in a list, also when there is none.
        let first = word(b, at)?;
        if (first & 4 != 0 && flags & 0x100 == 0) || (first & 0x200 != 0 && flags & 0x200 == 0) {
            return None;
        }
        at += 4;
    }
    let each = [0x100, 0x200, 0x400, 0x800].iter().filter(|f| flags & **f != 0).count() * 4;
    if each == 0 {
        return Some(());
    }
    let all = b.get(at..at.checked_add(count.checked_mul(each)?)?)?;
    let size = if flags & 0x100 != 0 { 4 } else { 0 };
    (flags & 0x200 == 0 || all.chunks_exact(each).all(|e| word(e, size) <= Some(PACKET))).then_some(())
}

/// A file of boxes. Nothing of it is given out before the index it belongs to was looked at.
pub struct Vetted {
    s: Box<dyn MediaSource>,
    at: u64,
    /// Up to here the boxes are known.
    edge: u64,
    parts: u64,
}

fn no() -> Error {
    Error::new(ErrorKind::Other, "This episode's sound can't be read.")
}

impl Vetted {
    pub fn new(s: Box<dyn MediaSource>) -> Vetted {
        Vetted { s, at: 0, edge: 0, parts: 0 }
    }

    fn part(&mut self, from: u64, n: u64) -> std::io::Result<Vec<u8>> {
        self.s.seek(SeekFrom::Start(from))?;
        let mut b = Vec::new();
        (&mut self.s).take(n).read_to_end(&mut b)?;
        Ok(b)
    }

    /// Look at the box that begins at the edge.
    fn next(&mut self) -> std::io::Result<()> {
        let h = self.part(self.edge, 16)?;
        let (Some(small), Some(kind)) = (word(&h, 0), h.get(4..8)) else {
            self.edge = u64::MAX;
            return Ok(());
        };
        let (size, top) = match small {
            0 => (u64::MAX, 8),
            1 => (h.get(8..16).map_or(0, |b| u64::from_be_bytes(b.try_into().unwrap())), 16),
            n => (n as u64, 8),
        };
        let most = match kind {
            b"moov" | b"meta" | b"sidx" => INDEX,
            b"moof" => PART,
            _ => u64::MAX,
        };
        if size < top || size > most {
            return Err(no());
        }
        if matches!(kind, b"moov" | b"moof") {
            if kind == b"moof" {
                self.parts += size;
            }
            let b = self.part(self.edge + top, size - top)?;
            if self.parts > PARTS || !fine(&b, 0) {
                return Err(no());
            }
        }
        self.edge = self.edge.saturating_add(size);
        Ok(())
    }
}

impl Read for Vetted {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.at >= self.edge {
            self.next()?;
        }
        let n = (self.edge - self.at).min(out.len() as u64) as usize;
        self.s.seek(SeekFrom::Start(self.at))?;
        let n = self.s.read(&mut out[..n])?;
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Vetted {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match to {
            SeekFrom::Current(n) => self.at.checked_add_signed(n).ok_or(ErrorKind::InvalidInput)?,
            to => self.s.seek(to)?,
        };
        Ok(self.at)
    }
}

impl MediaSource for Vetted {
    fn is_seekable(&self) -> bool {
        self.s.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        self.s.byte_len()
    }
}
