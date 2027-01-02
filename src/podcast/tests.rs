use super::guard::tests::{Server, answer, server};
use super::sound::tests::{MP3, give};
use super::*;

/// A podcast as it comes from the net, for the tests of the page.
pub fn a_cast(key: &str, title: &str, n: usize) -> Cast {
    let episodes = (0..n).map(|i| Episode { id: short(&format!("e{i}")), title: format!("Episode {}", n - i), date: 1_700_000_000 - i as i64 * 86400, url: format!("https://a.test/{i}.mp3"), secs: 1800, about: format!("About number {}", n - i) }).collect();
    Cast { key: short(key), url: format!("https://a.test/{key}"), secret: "00".into(), at: 1000, feed: Feed { title: title.into(), episodes, ..Default::default() }, ..Default::default() }
}

pub fn a_found(title: &str, by: &str) -> Found {
    Found { title: title.into(), by: by.into(), url: "https://a.test/feed".into(), cover: None }
}

fn feed_of(items: &str) -> String {
    super::feed::tests::wrap(items)
}

fn item(n: usize, url: &str) -> String {
    super::feed::tests::item(n, url)
}

fn get(s: &Server, path: &str) -> Result<Cast, String> {
    fetch(&s.client(30 << 20, Some(PATIENCE)), &format!("http://{}{path}", name()), None)
}

/// One test cleans up where the others keep their feeds.
fn turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Each test has feeds of its own.
fn name() -> String {
    format!("{}-{}.test", short(&format!("{:?}", std::thread::current().id())), std::process::id())
}

fn packed(b: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(b).unwrap();
    z.finish().unwrap()
}

#[test]
fn a_feed_is_kept_and_only_fetched_when_it_changed() {
    let _turn = turn();
    let s = server(|a| {
        if a.line("if-none-match").as_deref() == Some("\"one\"") {
            return answer("304 Not Modified", "", b"");
        }
        answer("200 OK", "ETag: \"one\"\r\nContent-Encoding: gzip\r\n", &packed(feed_of(&item(1, "https://a.test/1.mp3?token=geheim")).as_bytes()))
    });
    let c = get(&s, "/feed?secret=geheim").unwrap();
    assert_eq!((c.feed.title.as_str(), c.feed.episodes.len()), ("A show", 1));
    let again = get(&s, "/feed?secret=geheim").unwrap();
    assert_eq!(again.feed, c.feed);
    assert_eq!(s.paths().len(), 2);
    // Neither the address nor its secret is on the disk, nor in what the queue and the session keep.
    let b = std::fs::read(file(&c.key).unwrap()).unwrap();
    assert!(!b.windows(6).any(|w| w == b"geheim") && !b.windows(4).any(|w| w == b"test"));
    let t = c.track(&c.feed.episodes[0]);
    let said = serde_json::to_string(&t).unwrap();
    assert!(!said.contains("geheim") && !said.contains("http"), "{said}");
    assert!(valid_id(&t.id) && show_of(&t) == Some(c.key.as_str()));
    let _ = std::fs::remove_file(file(&c.key).unwrap());
}

#[test]
fn a_packed_feed_is_cut_off_at_its_limits() {
    // 30 MB of nothing, packed into some kilobytes, after one whole episode.
    let bomb = packed(feed_of(&format!("{}<x>{}</x>", item(1, "https://a.test/1.mp3"), " ".repeat(30 << 20))).as_bytes());
    assert!(bomb.len() < 1 << 20);
    // And 11 MB that can hardly be packed: more than 5 come in.
    let mut n = 7u64;
    let noise: String = (0..11 << 20).map(|_| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (b'a' + (n >> 33) as u8 % 26) as char }).collect();
    let large = packed(feed_of(&format!("{}<x>{noise}</x>", item(1, "https://a.test/1.mp3"))).as_bytes());
    assert!(large.len() as u64 > PACKED);
    let s = server(move |a| answer("200 OK", "Content-Encoding: gzip\r\n", if a.path == "/bomb" { &bomb } else { &large }));
    for path in ["/bomb", "/large"] {
        let client = s.client(30 << 20, Some(PATIENCE));
        let c = fetch(&client, &format!("http://{}{path}", name()), None).unwrap();
        assert!(c.feed.cut && c.feed.episodes.len() == 1, "{path}");
        assert!(client.came.load(Relaxed) < PACKED + (1 << 20), "{path}");
        let _ = std::fs::remove_file(file(&c.key).unwrap());
    }
}

/// A real one, by its address in TP_FEED: cargo test live_feed -- --ignored --nocapture
#[test]
#[ignore]
fn live_feed() {
    let t = std::time::Instant::now();
    let c = fetch(&feeds(), &std::env::var("TP_FEED").unwrap(), None);
    println!("{:?} {:?}", t.elapsed(), c.as_ref().map(|c| (c.feed.title.clone(), c.feed.episodes.len(), c.feed.silent, c.feed.cut)));
    let c = c.unwrap();
    let f = file(&c.key).unwrap();
    println!("kept {} bytes, memory {} MB", std::fs::metadata(&f).unwrap().len(), win::memory_mb());
    let _ = std::fs::remove_file(f);
}

#[test]
fn what_is_no_podcast_says_so() {
    let s = server(|a| match a.path.as_str() {
        "/page" => answer("200 OK", "", b"<!doctype html><html></html>"),
        "/login" => answer("401 Unauthorized", "", b""),
        "/gone" => answer("410 Gone", "", b""),
        "/home" => answer("301 Moved", "Location: http://home.test/rss\r\n", b""),
        _ => answer("500 Oh", "", b""),
    });
    for (path, why) in [("/page", "No podcast"), ("/login", "login"), ("/gone", "no longer"), ("/home", "home network"), ("/x", "500")] {
        let e = get(&s, path).unwrap_err();
        assert!(e.contains(why) && !e.contains(".test"), "{path}: {e}");
    }
}

#[test]
fn an_episode_plays_by_its_id_and_is_found_again_when_it_moved() {
    let n = Arc::new(AtomicU64::new(0));
    let s = server(move |a| match a.path.as_str() {
        "/feed" => {
            let old = n.fetch_add(1, Relaxed) == 0;
            answer("200 OK", "", feed_of(&item(1, if old { "http://a.test/old.mp3" } else { "http://a.test/new.mp3" })).as_bytes())
        }
        "/new.mp3" => give(a, MP3),
        _ => answer("404 Not Found", "", b""),
    });
    let c = get(&s, "/feed").unwrap();
    let t = c.track(&c.feed.episodes[0]);
    let client = || s.client(u64::MAX, None);
    let play = |t: &Track| open_by(t, &Arc::default(), &client, &client);
    assert!(play(&t).unwrap().next().unwrap());
    // One that isn't in the feed any more, one of an unknown podcast, and an id that is none.
    let other = |id: String| Track { id: id.into(), ..t.clone() };
    for id in [format!("ep:{}:{}", c.key, short("x")), format!("ep:{}:{}", short("y"), short("x")), "ep:../../x:y".into(), "x".into()] {
        assert_eq!(play(&other(id)).err().unwrap(), (GONE.to_string(), true));
    }
    let _ = std::fs::remove_file(file(&c.key).unwrap());
}

#[test]
fn what_is_typed_is_words_or_an_address() {
    let feed = |s: &str| Typed::Feed(s.into());
    for (s, want) in [
        (" history of rome ", Typed::Words("history of rome".into())), ("99.9", Typed::Words("99.9".into())), ("AC/DC", Typed::Words("AC/DC".into())), ("and/or x.y", Typed::Words("and/or x.y".into())),
        ("https://a.test/feed", feed("https://a.test/feed")), ("http://a.test", feed("http://a.test")), ("a.test/rss", feed("https://a.test/rss")),
        ("feed://a.test/rss", feed("https://a.test/rss")), ("feed:https://a.test/rss", feed("https://a.test/rss")), ("PCAST://a.test/x", feed("https://a.test/x")),
        ("https://podcasts.apple.com/us/podcast/the-daily/id1200361736?i=1", Typed::Apple(1200361736)), ("podcasts.apple.com/de/podcast/id5", Typed::Apple(5)), ("https://podcasts.apple.com/us/browse", feed("https://podcasts.apple.com/us/browse")),
    ] {
        assert_eq!(typed(s), want, "{s}");
    }
    assert_eq!(coded("a b&c=ä#"), "a%20b%26c%3D%C3%A4%23");
}

#[test]
fn what_apple_finds_is_cleaned() {
    let b = br#"{"resultCount":4,"results":[
        {"collectionName":"A \u202e\u001b[31mShow","artistName":"Ann","feedUrl":"https://a.test/rss","artworkUrl100":"https://a.test/i/100x100bb.jpg"},
        {"collectionName":"No feed","artistName":"B"},
        {"collectionName":"Odd","feedUrl":"file:///c:/x"},
        {"collectionName":"","feedUrl":"https://a.test/rss"}, 7]}"#;
    assert_eq!(found(b).unwrap(), [Found { title: "A [31mShow".into(), by: "Ann".into(), url: "https://a.test/rss".into(), cover: Some("https://a.test/i/300x300bb.jpg".into()) }]);
    for b in [&b"[]"[..], b"", b"{\"results\":3}", b"<html>"] {
        assert!(found(b).is_none());
    }
}

fn ep(n: usize) -> Track {
    Track { service: Service::Podcast, id: format!("ep:{}:{}", short("p"), short(&n.to_string())).into(), title: "T".into(), artist: "P".into(), secs: 100, cover: None }
}

#[test]
fn two_windows_lose_nothing() {
    let (x, y) = (a_cast("x", "X", 3), a_cast("y", "Y", 3));
    let mut base = Book::default();
    base.follow(&x).unwrap();
    base.mark(&ep(1), 50.0, false);
    base.set_speed("x", 120);
    let (mut a, mut b) = (base.clone(), base.clone());
    // One follows another podcast and goes on with an episode, the other stops following the first and finishes one.
    a.follow(&y).unwrap();
    a.mark(&ep(1), 60.0, false);
    a.looked(&x.key, &x.feed, 5_000_000_000, true);
    b.leave(&x.key);
    b.mark(&ep(2), 99.0, true);
    b.set_speed("x", 90);
    let (mut one, mut two) = (a.clone(), b.clone());
    one.join(b);
    two.join(a);
    for r in [&one, &two] {
        assert_eq!(r.followed().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Y"], "what was let go doesn't come back");
        assert_eq!((r.place(&ep(1)).unwrap().at, r.place(&ep(2)).unwrap().done, r.speed("x")), (60.0, true, 90));
    }
    // Followed again it is there again.
    two.follow(&x).unwrap();
    one.join(two);
    assert_eq!(one.followed().len(), 2);
}

#[test]
fn only_so_much_is_remembered() {
    let mut b = Book::default();
    for n in 0..PLACES + 50 {
        b.mark(&ep(n), 20.0, false);
    }
    assert_eq!(b.places.len(), PLACES);
    assert!(b.place(&ep(0)).is_none() && b.place(&ep(PLACES + 49)).is_some());
    for n in 0..SHOWS {
        b.follow(&a_cast(&n.to_string(), "N", 1)).unwrap();
    }
    assert!(b.follow(&a_cast("more", "N", 1)).is_err());
    b.mark(&ep(3), f64::NAN, false);
    assert_eq!(b.place(&ep(3)).unwrap().at, 0.0);
    b.set_speed("x", 4000);
    assert_eq!(b.speed("x"), 150);
}

#[test]
fn new_episodes_are_counted_until_they_are_seen() {
    let mut b = Book::default();
    let c = a_cast("x", "X", 3);
    b.follow(&c).unwrap();
    let mut more = c.clone();
    more.feed.episodes.insert(0, Episode { id: short("new"), date: 1_700_100_000, ..Default::default() });
    b.looked(&c.key, &more.feed, 2000, false);
    assert_eq!(b.followed()[0].new, 1);
    assert_eq!(b.old(2000 + 60, 7200).len(), 0);
    assert_eq!(b.old(2000 + 7200, 7200).len(), 1);
    b.looked(&c.key, &more.feed, 3000, true);
    assert_eq!(b.followed()[0].new, 0);
}

#[test]
fn what_is_kept_is_read_again() {
    let mut b = Book::default();
    b.follow(&a_cast("kept", "K", 2)).unwrap();
    b.mark(&ep(1), 33.0, false);
    let all = keep(b.clone()).unwrap();
    let read = load();
    assert!(all.follows(&short("kept")) && read.follows(&short("kept")));
    assert_eq!(read.place(&ep(1)).unwrap().at, 33.0);
    // What an older or damaged file holds doesn't stop it.
    let odd: Book = serde_json::from_str(r#"{"shows":[{"key":"../x"}],"other":1}"#).unwrap();
    assert_eq!(odd.shows.len(), 1);
    let _ = std::fs::remove_file(store::data_dir().join(FILE));
}

#[test]
fn feeds_that_nobody_needs_are_deleted() {
    let _turn = turn();
    let made: Vec<Cast> = (0..LOOSE + 5).map(|n| a_cast(&format!("sweep{n}"), "S", 1)).collect();
    made.iter().for_each(|c| put(c).unwrap());
    let all = || made.iter().filter(|c| file(&c.key).unwrap().exists()).count();
    sweep(&made.iter().map(|c| c.key.clone()).collect::<Vec<_>>());
    assert_eq!(all(), LOOSE + 5);
    sweep(&[made[0].key.clone()]);
    assert!(all() <= LOOSE + 1 && file(&made[0].key).unwrap().exists());
    made.iter().for_each(|c| _ = std::fs::remove_file(file(&c.key).unwrap()));
}

// ---- found in review ----

/// As if the test's server had encryption.
fn lasting(s: &Server, path: &str) -> Result<Cast, String> {
    let mut c = s.client(30 << 20, Some(PATIENCE));
    c.safe = "http://";
    fetch(&c, &format!("http://{}{path}", name()), None)
}

#[test]
fn a_podcast_that_moved_for_good_is_asked_for_at_its_new_place() {
    let _turn = turn();
    let gone = Arc::new(AtomicBool::new(false));
    let g = gone.clone();
    let s = server(move |a| match a.path.as_str() {
        "/old" if g.load(Relaxed) => answer("200 OK", "", feed_of(&item(2, "https://a.test/2.mp3")).as_bytes()),
        "/old" => answer("301 Moved", "Location: /new\r\n", b""),
        "/away" => answer("302 Found", "Location: /new\r\n", b""),
        "/mixed" => answer("308 Moved", "Location: /away\r\n", b""),
        "/home" => answer("301 Moved", "Location: http://home.test/rss\r\n", b""),
        "/new" if g.load(Relaxed) => answer("404 Not Found", "", b""),
        _ => answer("200 OK", "", feed_of(&item(1, "https://a.test/1.mp3")).as_bytes()),
    });
    // What is asked for at the first time and at the second. Only what moved for good is remembered.
    let mut keys = Vec::new();
    for (path, first, then) in [("/old", vec!["/old", "/new"], vec!["/new"]), ("/away", vec!["/away", "/new"], vec!["/away", "/new"]), ("/mixed", vec!["/mixed", "/away", "/new"], vec!["/away", "/new"])] {
        for want in [first, then] {
            s.asked.lock().unwrap().clear();
            keys.push(lasting(&s, path).unwrap().key);
            assert_eq!(s.paths(), want);
        }
    }
    assert_eq!(keys[0], keys[1], "it stays the same podcast");
    // Its new place is gone: the first one is asked again, and from then on.
    gone.store(true, Relaxed);
    for want in [vec!["/new", "/old"], vec!["/old"]] {
        s.asked.lock().unwrap().clear();
        assert_eq!(lasting(&s, "/old").unwrap().feed.episodes[0].title, "Episode 2");
        assert_eq!(s.paths(), want);
    }
    assert!(get(&s, "/home").is_err());
    keys.iter().for_each(|k| drop(std::fs::remove_file(file(k).unwrap())));
}

#[test]
fn a_new_place_is_only_remembered_when_it_is_safe_and_a_podcast() {
    let _turn = turn();
    let sold = Arc::new(AtomicBool::new(false));
    let g = sold.clone();
    let s = server(move |a| match a.path.as_str() {
        "/old" if g.load(Relaxed) => answer("200 OK", "", feed_of(&item(2, "https://a.test/2.mp3")).as_bytes()),
        "/old" => answer("301 Moved", "Location: /new\r\n", b""),
        "/new" if g.load(Relaxed) => answer("200 OK", "", b"<html><body>This name is for sale</body></html>"),
        _ => answer("200 OK", "", feed_of(&item(1, "https://a.test/1.mp3")).as_bytes()),
    });
    // Without encryption anybody in between can say that it moved.
    for _ in 0..2 {
        s.asked.lock().unwrap().clear();
        get(&s, "/old").unwrap();
        assert_eq!(s.paths(), ["/old", "/new"]);
    }
    lasting(&s, "/old").unwrap();
    sold.store(true, Relaxed);
    for want in [vec!["/new", "/old"], vec!["/old"]] {
        s.asked.lock().unwrap().clear();
        let c = lasting(&s, "/old").unwrap();
        assert_eq!(c.feed.episodes[0].title, "Episode 2");
        assert_eq!(s.paths(), want);
        if want.len() == 1 {
            let _ = std::fs::remove_file(file(&c.key).unwrap());
        }
    }
}

#[test]
fn an_episode_from_the_future_is_new_only_once() {
    let _turn = turn();
    let s = server(|_| answer("200 OK", "", feed_of("<item><guid>f</guid><title>F</title><pubDate>01 Jan 2999 00:00:00 GMT</pubDate><enclosure url='https://a.test/1.mp3' type='audio/mpeg'/></item>").as_bytes()));
    let c = get(&s, "/future").unwrap();
    let mut b = Book::default();
    b.follow(&c).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let c = get(&s, "/future").unwrap();
    b.looked(&c.key, &c.feed, c.at, false);
    assert_eq!(b.followed()[0].new, 0);
    let _ = std::fs::remove_file(file(&c.key).unwrap());
}

#[test]
fn a_picture_that_ended_the_program_is_not_fetched_again() {
    let d = std::env::temp_dir().join(format!("tp-pod-cover-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let marks = |fell: bool| { let m = Marks::default(); m.open(&d); (m, fell) };
    let key = short("cover");
    let (m, _) = marks(true);
    picture(&m, &key, "https://a.test/a.jpg", || Some(vec![1]), |_| { m.fell(); Some(()) }).unwrap();
    let (m, _) = marks(false);
    assert!(picture(&m, &key, "https://a.test/a.jpg", || panic!("fetched"), |_| Some(())).is_none());
    // Another picture of the same podcast gets its chance.
    assert!(picture(&m, &key, "https://a.test/b.jpg", || Some(vec![1]), |_| Some(())).is_some());
    let _ = std::fs::remove_dir_all(&d);
}
