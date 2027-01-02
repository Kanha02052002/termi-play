//! Found in review: joined files, sizes that are claimed, slow servers and connections that break.
use super::tests::{MP3, give};
use super::*;
use crate::playlist::tests::peak;
use crate::podcast::guard::tests::{Asked, Server, server};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

const M4A: &[u8] = include_bytes!("../samples/jump.m4a");

fn open(s: &Server, said: u32) -> Result<Song, (String, bool)> {
    open_with(s.client(u64::MAX, None), "http://a.test/a", &Arc::default(), said, 50_000, RETRY)
}

/// Seconds of sound up to the end.
fn rest(s: &mut Song) -> f64 {
    let mut n = 0;
    while s.next().unwrap() {
        n += s.out.len();
    }
    n as f64 / 2.0 / crate::audio::RATE as f64
}

fn of(b: Vec<u8>) -> Server {
    server(move |a| give(a, &b))
}

/// Silent frames of this many kbit, by their number in the list of those.
fn silent(index: u8, kbit: usize, mono: bool, secs: f64) -> Vec<u8> {
    let mut f = vec![0; 144_000 * kbit / 44_100];
    f[..4].copy_from_slice(&[0xff, 0xfb, index << 4, if mono { 0xc4 } else { 0x44 }]);
    f.repeat((secs * 44_100.0 / 1152.0).round() as usize)
}

/// Fails when this takes longer than it should, instead of holding on for ever.
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = sync_channel(1);
    std::thread::spawn(move || tx.send(f()));
    rx.recv_timeout(Duration::from_secs(secs)).expect("it holds on")
}

#[test]
fn joined_files_play_to_their_end() {
    let s = of(MP3.repeat(20));
    let mut o = open(&s, 51).unwrap();
    assert!((45..=56).contains(&o.secs), "{}", o.secs);
    let n = rest(&mut o);
    assert!(n > 49.0, "{n}");
    // Without a word of the feed about it, too.
    assert!(rest(&mut open(&s, 0).unwrap()) > 49.0);
}

#[test]
fn an_advertisement_of_another_kind_cuts_nothing() {
    let s = of([silent(14, 320, false, 11.0), silent(1, 32, false, 94.0)].concat());
    let mut o = open(&s, 105).unwrap();
    assert_eq!(o.secs, 105, "the guess of the first seconds is far off");
    // On by 20 seconds is exact, however the file is made.
    while o.next().unwrap() && o.out.is_empty() {}
    o.seek(25.0).unwrap();
    let n = rest(&mut o);
    assert!((n - 80.0).abs() < 0.5, "{n}");
    o.seek(0.0).unwrap();
    let n = rest(&mut o);
    assert!((n - 105.0).abs() < 0.5, "{n}");
    o.seek(60.0).unwrap();
    assert!(o.next().unwrap());
}

#[test]
fn one_voice_and_two_can_follow_each_other() {
    for (a, b) in [(true, false), (false, true)] {
        let s = of([silent(9, 128, a, 5.0), silent(9, 128, b, 20.0)].concat());
        let n = rest(&mut open(&s, 25).unwrap());
        assert!((n - 25.0).abs() < 0.5, "{n}");
    }
}

/// The length of 0 in the header once ended the whole program in a jump to the start.
#[test]
fn a_header_without_frames_does_no_harm() {
    let mut b = MP3.to_vec();
    b[49..53].fill(0);
    let s = of(b);
    let mut o = open(&s, 0).unwrap();
    assert!(o.next().unwrap());
    o.seek(0.0).unwrap();
    assert!(rest(&mut o) > 2.0);
}

#[test]
fn a_piece_of_claimed_size_does_not_fill_the_memory() {
    let mut b = M4A.to_vec();
    b[811..815].copy_from_slice(&(60u32 << 20).to_be_bytes());
    // The reader makes room as the bytes come, so they have to come.
    b.resize(80 << 20, 0);
    let s = of(b);
    let (r, most) = peak(|| open_with(s.client(u64::MAX, None), "http://a.test/a", &Arc::default(), 0, PIECE, RETRY).and_then(|mut o| { while o.next().map_err(|e| (e, true))? {} Ok(()) }));
    assert!(r.is_err());
    assert!(most < 8 << 20, "{} MB", most >> 20);
}

fn bx(kind: &[u8], body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// The song, and after it a fragment with this list of packets.
fn in_parts(trun: &[u32], data: &[u8]) -> Vec<u8> {
    let id = u32::from_be_bytes(M4A[172..176].try_into().unwrap());
    let mut moov = M4A[36..1182].to_vec();
    moov.extend(bx(b"mvex", &bx(b"trex", &words(&[0, id, 1, 1024, 0, 0]))));
    // Where the sound begins, which is 40 bytes later now.
    let at = 1063 - 36;
    let place = u32::from_be_bytes(moov[at..at + 4].try_into().unwrap()) + 40;
    moov[at..at + 4].copy_from_slice(&place.to_be_bytes());
    let traf = bx(b"traf", &[bx(b"tfhd", &words(&[0, id])), bx(b"trun", &words(trun))].concat());
    let moof = bx(b"moof", &[bx(b"mfhd", &words(&[0, 1])), traf].concat());
    [&M4A[..28], &bx(b"moov", &moov), &M4A[1182..], &moof, &bx(b"mdat", data)].concat()
}

#[test]
fn an_empty_list_in_a_fragment_is_refused() {
    let whole = rest(&mut open(&of(M4A.to_vec()), 0).unwrap());
    let play = |b: Vec<u8>| {
        let s = of(b);
        let mut o = open(&s, 0).unwrap();
        let mut n = 0;
        loop {
            match o.next() {
                Ok(true) => n += o.out.len(),
                Ok(false) => break Ok(n as f64 / 2.0 / crate::audio::RATE as f64),
                Err(e) => break Err(e),
            }
        }
    };
    // A good one plays: two packets of the song once more.
    let size = |i: usize| u32::from_be_bytes(M4A[611 + i * 4..][..4].try_into().unwrap());
    let data = &M4A[1198..][..(size(0) + size(1)) as usize];
    // From the start of the fragment to its data.
    let moof = 8 + 16 + 8 + 16 + 8 + 20;
    let n = play(in_parts(&[0x201, 2, moof + 8, size(0), size(1)], data)).unwrap();
    assert!(n > whole + 0.03, "{n} {whole}");
    // The flags of the first packet speak of a list that isn't there.
    for first in [0x4, 0x200] {
        assert!(play(in_parts(&[0x4, 2, first], data)).is_err());
    }
    // A packet of 60 MB, and a list longer than its box.
    for trun in [&[0x200, 1, 60 << 20][..], &[0x200, 9, 5]] {
        let (r, most) = peak(|| play(in_parts(trun, data)));
        assert!(r.is_err() && most < 8 << 20, "{r:?} {} MB", most >> 20);
    }
}

/// A server that sends this for a question, and then a byte now and then for a minute.
fn drips(f: impl Fn(&Asked) -> Vec<u8> + Send + Sync + 'static) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (at, f) = (l.local_addr().unwrap(), Arc::new(f));
    std::thread::spawn(move || {
        for s in l.incoming().take(50).flatten() {
            let f = f.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let lines: Vec<String> = BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).map(|l| l.to_lowercase()).collect();
                let _ = s.write_all(&f(&Asked { host: String::new(), path: String::new(), lines }));
                for _ in 0..3000 {
                    if s.write_all(&[0]).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
        }
    });
    Server { at, asked: Arc::default() }
}

#[test]
fn a_server_that_drips_is_given_up() {
    let e = within(12, || {
        let s = drips(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 900000\r\n\r\n".to_vec());
        open_with(s.client(u64::MAX, None), "http://a.test/a", &Arc::default(), 0, PIECE, Duration::from_secs(1)).err().unwrap()
    });
    assert!(e.0.contains("too slow") && !e.1, "{e:?}");
    // In the middle as well, with pieces and without.
    for pieces in [true, false] {
        let e = within(15, move || {
            let b = MP3.repeat(60);
            let s = drips(move |a| match a.range().filter(|_| pieces) {
                Some((from, to)) => {
                    let more = if from == 0 { &b[..=to] } else { &[] };
                    [format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{to}/{}\r\n\r\n", to + 1 - from, b.len()).as_bytes(), more].concat()
                }
                None => [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", b.len()).as_bytes(), &b[..300_000]].concat(),
            });
            let mut o = open_with(s.client(u64::MAX, None), "http://a.test/a", &Arc::default(), 0, 50_000, Duration::from_secs(1)).unwrap();
            loop {
                match o.next() {
                    Ok(true) => {}
                    r => break r,
                }
            }
        });
        assert!(e.clone().is_err_and(|e| e.contains("too slow")), "{pieces}: {e:?}");
    }
}

#[test]
fn a_server_that_drips_is_left_when_it_is_stopped() {
    let took = within(12, || {
        let s = drips(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 900000\r\n\r\n".to_vec());
        let stop = Arc::<AtomicBool>::default();
        std::thread::spawn({ let stop = stop.clone(); move || { std::thread::sleep(Duration::from_millis(300)); stop.store(true, Relaxed) } });
        let t = Instant::now();
        assert!(open_with(s.client(u64::MAX, None), "http://a.test/a", &stop, 0, PIECE, RETRY).is_err());
        t.elapsed()
    });
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn a_connection_that_breaks_is_no_end() {
    // Broken off within its chunk.
    let s = server(|_| [b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\nfffff\r\n", &MP3.repeat(40)[..]].concat());
    let mut o = open(&s, 0).unwrap();
    let e = loop {
        match o.next() {
            Ok(true) => {}
            r => break r,
        }
    };
    assert!(e.is_err(), "{e:?}");
    // Closed as if it were whole, but the feed knows of an hour.
    let s = server(|_| [b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n", &MP3.repeat(40)[..]].concat());
    for (said, fine) in [(3600, false), (101, true), (0, true)] {
        let mut o = open(&s, said).unwrap();
        let e = loop {
            match o.next() {
                Ok(true) => {}
                r => break r,
            }
        };
        assert_eq!(e.is_ok(), fine, "{said}: {e:?}");
    }
}

// ---- found in the second review ----

fn read(b: impl MediaSource + 'static) -> Result<usize, String> {
    walk(Box::new(b), 0.0)
}

/// The packets from this second on.
fn walk(b: Box<dyn MediaSource>, from: f64) -> Result<usize, String> {
    let mut r = reader(b, "podcast-m4a").ok_or("refused")?;
    if from > 0.0 {
        let time = symphonia::core::units::Time::try_from_secs_f64(from).unwrap();
        r.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: None }).map_err(|e| e.to_string())?;
    }
    let mut n = 0;
    while r.next_packet().map_err(|e| e.to_string())?.is_some() {
        n += 1;
        assert!(n < 3_000_000, "it never ends");
    }
    Ok(n)
}

fn memory(b: Vec<u8>) -> std::io::Cursor<Vec<u8>> {
    std::io::Cursor::new(b)
}

/// The same boxes with what `f` puts in their place.
fn remade(b: &[u8], f: &dyn Fn(&[u8], &[u8]) -> Option<Vec<u8>>) -> Vec<u8> {
    let (mut o, mut i) = (Vec::new(), 0);
    while i + 8 <= b.len() {
        let n = u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let (kind, body) = (&b[i + 4..i + 8], &b[i + 8..i + n]);
        match f(kind, body) {
            Some(new) => o.extend(new),
            None if matches!(kind, b"trak" | b"mdia" | b"minf" | b"stbl") => o.extend(bx(kind, &remade(body, f))),
            None => o.extend(bx(kind, body)),
        }
        i += n;
    }
    o
}

/// A whole book: so many packets of one byte, 47 in each chunk, and pictures in the index.
fn book(packets: u32, pictures: usize) -> Vec<u8> {
    let chunks = packets.div_ceil(47);
    let moov = |from: u32| {
        let inner = remade(&M4A[36..1182], &|kind, _| Some(match kind {
            b"stts" => bx(b"stts", &words(&[0, 1, packets, 1024])),
            b"stsc" => bx(b"stsc", &words(&[0, 1, 1, 47, 1])),
            b"stsz" => bx(b"stsz", &[words(&[0, 0, packets]), words(&vec![1; packets as usize])].concat()),
            b"stco" => bx(b"stco", &[words(&[0, chunks]), words(&(0..chunks).map(|c| from + c * 47).collect::<Vec<_>>())].concat()),
            _ => return None,
        }));
        bx(b"moov", &[bx(b"udta", &vec![7; pictures]), inner].concat())
    };
    let from = 28 + moov(0).len() as u32 + 8;
    [&M4A[..28], &moov(from), &bx(b"mdat", &vec![1; packets as usize])].concat()
}

/// So many tracks, and fragments of so many packets for the first one.
fn fragments(tracks: u32, parts: u32, packets: u32) -> Vec<u8> {
    let (mut moov, mut trex) = (Vec::new(), Vec::new());
    for n in 1..=tracks {
        moov.extend(remade(&M4A[36..1182], &|kind, b| match kind {
            b"mvhd" if n > 1 => Some(vec![]),
            b"udta" => Some(vec![]),
            b"tkhd" => Some(bx(kind, &[&b[..12], &n.to_be_bytes(), &b[16..]].concat())),
            b"stts" | b"stsc" | b"stco" => Some(bx(kind, &words(&[0, 0]))),
            b"stsz" => Some(bx(kind, &words(&[0, 0, 0]))),
            b"edts" => Some(vec![]),
            _ => None,
        }));
        trex.extend(bx(b"trex", &words(&[0, n, 1, 1024, 1, 0])));
    }
    moov.extend(bx(b"mvex", &trex));
    let mut o = [&M4A[..28], &bx(b"moov", &moov)].concat();
    for n in 0..parts {
        let trun = bx(b"trun", &[words(&[0x201, packets, 8 + 16 + 8 + 16 + 20 + packets * 4 + 8]), words(&vec![1; packets as usize])].concat());
        let traf = bx(b"traf", &[bx(b"tfhd", &words(&[0x20000, 1])), trun].concat());
        o.extend(bx(b"moof", &[bx(b"mfhd", &words(&[0, n + 1])), traf].concat()));
        o.extend(bx(b"mdat", &vec![1; packets as usize]));
    }
    o
}

#[test]
fn ogg_is_left_out() {
    let e = open(&of(include_bytes!("../samples/jump.ogg").to_vec()), 0).err().expect("it was opened");
    assert_eq!(e, ("This kind of sound (Ogg) isn't supported for podcasts yet.".into(), true));
}

/// A server can answer anything else when it is asked for the same place again.
struct Two {
    b: [std::io::Cursor<Vec<u8>>; 2],
    place: u64,
    times: usize,
}

impl Read for Two {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let at = self.b[0].position();
        let n = self.b[self.times.min(1)].read(out)?;
        self.b.iter_mut().for_each(|b| b.set_position(at + n as u64));
        self.times += (at..at + n as u64).contains(&self.place) as usize;
        Ok(n)
    }
}

impl Seek for Two {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = self.b[0].seek(to)?;
        self.b[1].set_position(at);
        Ok(at)
    }
}

impl MediaSource for Two {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        self.b[0].byte_len()
    }
}

#[test]
fn only_what_was_checked_is_read() {
    let mut good = M4A.to_vec();
    good.resize(80 << 20, 0);
    let mut bad = good.clone();
    bad[811..815].copy_from_slice(&(60u32 << 20).to_be_bytes());
    let two = Two { b: [memory(good), memory(bad)], place: 812, times: 0 };
    let (r, most) = peak(|| read(two));
    assert_eq!(r, Ok(109));
    assert!(most < 4 << 20, "{} MB", most >> 20);
}

#[test]
fn many_tracks_are_refused_and_a_day_in_fragments_is_not() {
    let b = memory(fragments(6000, 500, 1));
    let (r, most) = peak(|| read(b));
    assert!(r.is_err() && most < 20 << 20, "{r:?} {} MB", most >> 20);
    assert_eq!(read(memory(fragments(3, 5, 10))), Ok(50));
    // 24 hours in parts of 4 seconds.
    let b = memory(fragments(1, 21_600, 172));
    let (r, most) = peak(|| walk(Box::new(b), 86_000.0));
    assert!(r.is_ok() && most < 50 << 20, "{r:?} {} MB", most >> 20);
}

#[test]
fn a_long_book_with_pictures_opens() {
    let b = memory(book(48_000 * 36_000 / 1024, 3 << 20));
    let (r, most) = peak(|| walk(Box::new(b), 36_000.0));
    assert!(r.as_ref().is_ok_and(|n| *n > 10_000), "{r:?}");
    assert!(most < 50 << 20, "{} MB", most >> 20);
}

#[test]
fn packets_without_a_size_or_without_an_end_are_refused() {
    for trun in [&[0, u32::MAX][..], &[0, 4_000_000], &[0x100, 2, 1024, 1024]] {
        let b = in_parts(trun, &[1; 100]);
        assert!(within(20, move || read(memory(b))).is_err(), "{trun:x?}");
    }
}

#[test]
fn the_length_of_the_feed_counts_unless_it_is_absurd() {
    let s = of([silent(10, 160, false, 30.0), silent(9, 128, false, 870.0)].concat());
    let mut o = open(&s, 900).unwrap();
    assert_eq!(o.secs, 900);
    o.seek(500.0).unwrap();
    let n = rest(&mut o);
    assert!((n - 400.0).abs() < 8.0, "{n}");
    for said in [45, 7200] {
        let secs = open(&s, said).unwrap().secs;
        assert!((700..1000).contains(&secs), "{said}: {secs}");
    }
}
