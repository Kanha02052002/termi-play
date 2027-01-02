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
