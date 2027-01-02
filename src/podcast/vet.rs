//! Stands between an m4a and its reader. The reader believes what the indexes of the file say, so it only gets indexes that were looked at: the very bytes that were checked, and of them only what belongs to the sound. Everything else, like pictures and chapters, is an empty box for it and is never fetched.
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use symphonia::core::io::MediaSource;

/// Bytes of one packet. Real ones have some hundred.
const PACKET: u32 = 2 << 20;
/// Bytes of all tables of the file. 10 hours at 48 kHz have 7 MB, or 14 with a place for each packet.
const TABLES: u64 = 16 << 20;
/// Bytes of the lists of one part of a file, and of those of all parts together.
const PART: u64 = 1 << 20;
const PARTS: u64 = 16 << 20;
/// Parts, lists in them, and packets in those. A day in parts of 2 seconds has 43,200 parts and 4 million packets.
const FRAGMENTS: usize = 50_000;
const LISTS: usize = 60_000;
const PACKETS: u64 = 5 << 20;
const TRACKS: usize = 16;
/// Boxes of the file, and those inside of one index.
const BOXES: usize = 200_000;
const INSIDE: usize = 2000;

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn no() -> Error {
    Error::new(ErrorKind::Other, "This episode's sound can't be read.")
}

/// What the reader gets of a box: these bytes at these places of the file, and zeros between them.
type Kept = Vec<(u64, Vec<u8>)>;

/// The beginning of a box.
struct Top {
    size: u64,
    kind: [u8; 4],
    bytes: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Part {
    at: u64,
    size: u64,
    /// Bytes before what is in it.
    top: u64,
    first: [u8; 16],
    /// What an index was when it was checked. None for the sound itself.
    sum: Option<u64>,
}

/// The track with the sound: its number and the usual size of a packet in the parts.
#[derive(Clone, Copy, Default)]
struct Sound {
    id: u32,
    size: u32,
}

/// What is found while an index is read.
#[derive(Default)]
struct Look {
    kept: Kept,
    boxes: usize,
    bytes: u64,
    most: u64,
    tracks: usize,
    /// Of the track, or the part of one, that is being read.
    id: u32,
    sounds: bool,
    size: Option<u32>,
    /// Packets in lists that don't say how large each one is.
    bare: u64,
    sound: Option<Sound>,
    /// Track, usual size and place of each entry for parts.
    usual: Vec<(u32, u32, u64)>,
    lists: usize,
    packets: u64,
}

impl Look {
    fn put(&mut self, at: u64, b: &[u8]) {
        match self.kept.last_mut() {
            Some((from, last)) if *from + last.len() as u64 == at => last.extend(b),
            _ => self.kept.push((at, b.to_vec())),
        }
    }

    /// The box that begins here is an empty one for the reader.
    fn clear(&mut self, at: u64) {
        if let Some((from, b)) = self.kept.iter_mut().rev().find(|k| k.0 <= at) {
            let i = (at - *from) as usize + 4;
            if let Some(kind) = b.get_mut(i..i + 4) {
                kind.copy_from_slice(b"free");
            }
        }
    }

    /// Forget what is in the box that begins here.
    fn drop(&mut self, at: u64, top: u64) {
        while self.kept.last().is_some_and(|k| k.0 >= at + top) {
            self.kept.pop();
        }
        if let Some((from, b)) = self.kept.last_mut() {
            b.truncate((at + top - *from) as usize);
            b.shrink_to_fit();
        }
        self.clear(at);
    }

    /// The list of a part's packets.
    fn list(&mut self, b: &[u8]) -> Option<()> {
        let (flags, count) = (word(b, 0)?, word(b, 4)?);
        let mut at = 8 + if flags & 1 != 0 { 4 } else { 0 };
        if flags & 4 != 0 {
            // The reader takes two signs of these for a first entry in a list, also when there is none.
            let first = word(b, at)?;
            if (first & 4 != 0 && flags & 0x100 == 0) || (first & 0x200 != 0 && flags & 0x200 == 0) {
                return None;
            }
            at += 4;
        }
        self.lists += 1;
        self.packets += count as u64;
        if self.packets > PACKETS {
            return None;
        }
        if flags & 0x200 == 0 {
            self.bare += count as u64;
        }
        let each = [0x100, 0x200, 0x400, 0x800].iter().filter(|f| flags & **f != 0).count() * 4;
        if each == 0 {
            return Some(());
        }
        let all = b.get(at..at.checked_add((count as usize).checked_mul(each)?)?)?;
        let size = if flags & 0x100 != 0 { 4 } else { 0 };
        (flags & 0x200 == 0 || all.chunks_exact(each).all(|e| word(e, size) <= Some(PACKET))).then_some(())
    }

    fn leaf(&mut self, kind: &[u8; 4], b: &[u8], at: u64) -> Option<()> {
        match kind {
            b"tkhd" => self.id = word(b, if b.first() == Some(&1) { 20 } else { 12 })?,
            b"hdlr" => self.sounds = b.get(8..12)? == b"soun",
            b"stsz" => {
                let fine = match word(b, 4)? {
                    0 => b.get(12..)?.chunks_exact(4).all(|n| word(n, 0) <= Some(PACKET)),
                    n => n <= PACKET,
                };
                return fine.then_some(());
            }
            b"trex" => self.usual.push((word(b, 4)?, word(b, 16)?, at)),
            b"tfhd" => {
                let flags = word(b, 0)?;
                self.id = word(b, 4)?;
                let before = [(1, 8), (2, 4), (8, 4)].iter().map(|(f, n)| if flags & f != 0 { *n } else { 0 }).sum::<usize>();
                self.size = if flags & 0x10 == 0 { None } else { Some(word(b, 8 + before)?) };
            }
            b"trun" => self.list(b)?,
            _ => {}
        }
        Some(())
    }
}

/// A file of boxes.
pub struct Vetted {
    s: Box<dyn MediaSource>,
    len: u64,
    at: u64,
    /// Up to here the boxes are known.
    edge: u64,
    boxes: Vec<Part>,
    /// The index that is being read, by its number.
    held: Option<(usize, Kept)>,
    sums: RandomState,
    sound: Option<Sound>,
    /// Bytes of tables and of lists so far, parts, lists and packets.
    used: [u64; 2],
    fragments: usize,
    lists: usize,
    packets: u64,
}

impl Vetted {
    pub fn new(s: Box<dyn MediaSource>) -> Vetted {
        // Without a length the reader refuses it too.
        let len = s.byte_len().unwrap_or(0);
        Vetted { s, len, at: 0, edge: 0, boxes: Vec::new(), held: None, sums: RandomState::new(), sound: None, used: [0; 2], fragments: 0, lists: 0, packets: 0 }
    }

    fn part(&mut self, from: u64, n: u64) -> Result<Vec<u8>> {
        self.s.seek(SeekFrom::Start(from))?;
        let mut b = vec![0; n as usize];
        self.s.read_exact(&mut b)?;
        Ok(b)
    }

    /// The box here, which ends before `end`.
    fn top(&mut self, at: u64, end: u64) -> Result<Top> {
        let mut bytes = self.part(at, 8)?;
        let kind = bytes[4..8].try_into().unwrap();
        let size = match word(&bytes, 0).unwrap_or(0) {
            1 if end - at >= 16 => {
                bytes.extend(self.part(at + 8, 8)?);
                u64::from_be_bytes(bytes[8..16].try_into().unwrap())
            }
            n => n as u64,
        };
        Ok(Top { size, kind, bytes })
    }

    /// What is in an index, without what isn't needed of it.
    fn walk(&mut self, l: &mut Look, mut at: u64, end: u64, deep: usize) -> Result<()> {
        while end - at >= 8 {
            let t = self.top(at, end)?;
            let top = t.bytes.len() as u64;
            l.boxes += 1;
            if t.size < top || t.size > end - at || l.boxes > INSIDE || deep > 8 {
                return Err(no());
            }
            l.put(at, &t.bytes);
            match &t.kind {
                b"mdia" | b"minf" | b"stbl" | b"mvex" => self.walk(l, at + top, at + t.size, deep + 1)?,
                b"trak" => {
                    l.tracks += 1;
                    (l.id, l.sounds) = (0, false);
                    self.walk(l, at + top, at + t.size, deep + 1)?;
                    if l.tracks > TRACKS {
                        return Err(no());
                    }
                    if l.sounds && l.sound.is_none() {
                        l.sound = Some(Sound { id: l.id, size: 0 });
                    } else {
                        l.drop(at, top);
                    }
                }
                b"traf" => {
                    (l.id, l.size, l.bare) = (0, None, 0);
                    self.walk(l, at + top, at + t.size, deep + 1)?;
                    l.lists += 1;
                    if let Some(s) = self.sound.filter(|s| s.id == l.id) {
                        let size = l.size.unwrap_or(s.size);
                        // So many packets have to fit into what is left of the file.
                        if l.bare > 0 && (size == 0 || size > PACKET || l.bare * size as u64 > self.len - at) {
                            return Err(no());
                        }
                    } else {
                        l.drop(at, top);
                    }
                }
                b"mvhd" | b"tkhd" | b"mdhd" | b"hdlr" | b"smhd" | b"stsd" | b"stts" | b"stsc" | b"stsz" | b"stco" | b"co64" | b"mehd" | b"trex" | b"mfhd" | b"tfhd" | b"trun" => {
                    l.bytes += t.size;
                    if l.bytes > l.most {
                        return Err(no());
                    }
                    let b = self.part(at + top, t.size - top)?;
                    l.leaf(&t.kind, &b, at).ok_or_else(no)?;
                    l.put(at + top, &b);
                }
                _ => l.clear(at),
            }
            at += t.size;
        }
        Ok(())
    }

    /// Read and check the box here, which is no sound. What it uses is given back in `Look`.
    fn index(&mut self, at: u64, size: u64, t: &Top) -> Result<Look> {
        let top = t.bytes.len() as u64;
        let used = if &t.kind == b"moof" { 1 } else { 0 };
        let mut l = Look { most: [TABLES, PARTS][used].saturating_sub(self.used[used]), ..Default::default() };
        if used == 1 {
            l.most = l.most.min(PART);
        }
        l.put(at, &t.bytes);
        match &t.kind {
            b"moov" => {
                self.walk(&mut l, at + top, at + size, 0)?;
                let id = l.sound.map(|s| s.id);
                for (of, usual, place) in std::mem::take(&mut l.usual) {
                    match &mut l.sound {
                        Some(s) if id == Some(of) => s.size = usual,
                        _ => l.clear(place),
                    }
                }
            }
            b"moof" => self.walk(&mut l, at + top, at + size, 0)?,
            b"ftyp" | b"sidx" => {
                l.bytes = size;
                if size > PART || l.bytes > l.most {
                    return Err(no());
                }
                let b = self.part(at + top, size - top)?;
                l.put(at + top, &b);
            }
            _ => l.clear(at),
        }
        Ok(l)
    }

    fn sum(&self, kept: &Kept) -> u64 {
        let mut h = self.sums.build_hasher();
        for (at, b) in kept {
            h.write_u64(*at);
            h.write(b);
        }
        h.finish()
    }

    /// Look at the box that begins at the edge.
    fn next(&mut self) -> Result<()> {
        let at = self.edge;
        let t = self.top(at, self.len)?;
        let top = t.bytes.len() as u64;
        let size = if t.size == 0 { self.len - at } else { t.size };
        // Only the sound may be longer than the file: it plays as far as it goes.
        if size < top || self.boxes.len() >= BOXES || (&t.kind != b"mdat" && size > self.len - at) {
            return Err(no());
        }
        let mut sum = None;
        if &t.kind != b"mdat" {
            let l = self.index(at, size, &t)?;
            match &t.kind {
                b"moov" if self.sound.is_some() => return Err(no()),
                b"moov" => self.sound = l.sound,
                b"moof" => self.fragments += 1,
                _ => {}
            }
            self.used[(&t.kind == b"moof") as usize] += l.bytes;
            self.lists += l.lists;
            self.packets += l.packets;
            if self.fragments > FRAGMENTS || self.lists > LISTS || self.packets > PACKETS {
                return Err(no());
            }
            sum = Some(self.sum(&l.kept));
            self.held = Some((self.boxes.len(), l.kept));
        }
        let mut first = [0; 16];
        first[..top as usize].copy_from_slice(&t.bytes);
        self.boxes.push(Part { at, size, top, first, sum });
        self.edge = at.saturating_add(size);
        Ok(())
    }

    /// Have this index at hand. Should it be read again, it has to be what it was.
    fn hold(&mut self, n: usize) -> Result<()> {
        if self.held.as_ref().is_some_and(|h| h.0 == n) {
            return Ok(());
        }
        self.held = None;
        let (at, size, sum) = (self.boxes[n].at, self.boxes[n].size, self.boxes[n].sum);
        let t = self.top(at, self.len)?;
        // What it uses was counted the first time.
        let used = std::mem::take(&mut self.used);
        let l = self.index(at, size, &t);
        self.used = used;
        let l = l?;
        if Some(self.sum(&l.kept)) != sum {
            return Err(no());
        }
        self.held = Some((n, l.kept));
        Ok(())
    }
}

impl Read for Vetted {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        while self.at >= self.edge && self.edge.saturating_add(8) <= self.len {
            self.next()?;
        }
        if self.at >= self.edge.min(self.len) || out.is_empty() {
            return Ok(0);
        }
        let n = self.boxes.partition_point(|b| b.at <= self.at) - 1;
        let (b, at) = (self.boxes[n], self.at);
        let (left, inside) = ((b.at.saturating_add(b.size) - at).min(out.len() as u64) as usize, at - b.at);
        let got = if b.sum.is_some() {
            self.hold(n)?;
            let kept = self.held.as_ref().map(|h| &h.1[..]).unwrap_or_default();
            let i = kept.partition_point(|k| k.0 <= at);
            let here = i.checked_sub(1).map(|i| &kept[i]).and_then(|k| k.1.get((at - k.0) as usize..)).unwrap_or_default();
            if here.is_empty() {
                let gap = kept.get(i).map_or(left, |k| left.min((k.0 - at) as usize));
                out[..gap].fill(0);
                gap
            } else {
                let n = left.min(here.len());
                out[..n].copy_from_slice(&here[..n]);
                n
            }
        } else if inside < b.top {
            let (from, k) = (inside as usize, left.min((b.top - inside) as usize));
            out[..k].copy_from_slice(&b.first[from..from + k]);
            k
        } else {
            self.s.seek(SeekFrom::Start(at))?;
            self.s.read(&mut out[..left])?
        };
        self.at += got as u64;
        Ok(got)
    }
}

impl Seek for Vetted {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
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
