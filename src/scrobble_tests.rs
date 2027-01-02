//! Everything here talks to a small server on this PC, never to the real services.
use super::*;
use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const SECRET: &str = "fedcba9876543210fedcba9876543210";
const TOKEN: &str = "11111111-2222-3333-4444-555555555555";

#[derive(Clone, Debug)]
struct Got {
    path: String,
    head: String,
    body: String,
}

impl Got {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
    /// The fields of a form, and whether it was signed right.
    fn form(&self) -> (BTreeMap<String, String>, bool) {
        let text = |s: &str| {
            let (b, mut o, mut i) = (s.as_bytes(), Vec::new(), 0);
            while i < b.len() {
                if b[i] == b'%' {
                    o.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                    i += 3;
                } else {
                    o.push(b[i]);
                    i += 1;
                }
            }
            String::from_utf8(o).unwrap()
        };
        let mut f: BTreeMap<String, String> = self.body.split('&').map(|p| p.split_once('=').unwrap()).map(|(k, v)| (text(k), text(v))).collect();
        assert_eq!(f.remove("format").unwrap(), "json");
        let sig = f.remove("api_sig").unwrap();
        let all: String = f.iter().map(|(k, v)| format!("{k}{v}")).collect();
        (f, sig == hex(&md5((all + SECRET).as_bytes())))
    }
}

type Reply = (u16, &'static str, String);

struct Fake {
    place: Place,
    got: Arc<Mutex<Vec<Got>>>,
    opened: Arc<Mutex<Vec<String>>>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.place.file.parent().unwrap());
    }
}

/// As the services answer when all is well.
fn usual(g: &Got) -> Reply {
    let ok = |v: Value| (200, "", v.to_string());
    if g.path == "/1/validate-token" {
        return ok(json!({"code": 200, "message": "Token valid.", "valid": true, "user_name": "ana"}));
    }
    if g.path == "/1/submit-listens" {
        return ok(json!({"status": "ok"}));
    }
    let (f, right) = g.form();
    if !right {
        return (403, "", json!({"error": 13, "message": "Invalid method signature supplied"}).to_string());
    }
    match f["method"].as_str() {
        "auth.getToken" => ok(json!({"token": "token-of-this-try"})),
        "auth.getSession" => ok(json!({"session": {"name": "bob", "key": "session-of-bob", "subscriber": 0}})),
        _ => ok(json!({"scrobbles": {"@attr": {"accepted": 1, "ignored": 0}, "scrobble": {}}})),
    }
}

fn fake(special: impl Fn(&Got, usize) -> Option<Reply> + Send + Sync + 'static) -> Fake {
    static N: AtomicUsize = AtomicUsize::new(0);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let got: Arc<Mutex<Vec<Got>>> = Arc::default();
    let all = got.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let (mut b, mut one) = (Vec::new(), [0u8]);
            while !b.ends_with(b"\r\n\r\n") && s.read(&mut one).unwrap_or(0) == 1 {
                b.push(one[0]);
            }
            let head = String::from_utf8(b).unwrap().to_lowercase();
            let Some(path) = head.split(' ').nth(1).map(String::from) else { continue };
            let len = head.lines().find_map(|l| l.strip_prefix("content-length: ")).map_or(0, |n| n.parse().unwrap());
            let mut body = vec![0; len];
            s.read_exact(&mut body).unwrap();
            let g = Got { path, head, body: String::from_utf8(body).unwrap() };
            let n = {
                let mut a = all.lock().unwrap();
                a.push(g.clone());
                a.len() - 1
            };
            let (status, more, text) = special(&g, n).unwrap_or_else(|| usual(&g));
            // 0: the connection breaks after everything arrived.
            if status > 0 {
                let _ = write!(s, "HTTP/1.1 {status} X\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
            }
        }
    });
    let name = format!("test-scrobble-{}-{}", std::process::id(), N.fetch_add(1, SeqCst));
    let dir = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(&dir).unwrap();
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let o = opened.clone();
    let place = Place {
        brainz: base.clone(),
        last: format!("{base}/2.0/"),
        allow: format!("{base}/allow"),
        file: dir.join("scrobble.login"),
        hurt: Arc::default(),
        name,
        pause: [Duration::from_millis(1); 2],
        open: Arc::new(move |u| o.lock().unwrap().push(u.into())),
    };
    Fake { place, got, opened }
}

fn play(n: u64) -> Play {
    Play { title: format!("Title {n}"), artist: "Ärtist & Co".into(), album: if n % 2 == 0 { "Album".into() } else { String::new() }, secs: if n % 3 == 0 { 0 } else { 200 }, spans: vec![(1_800_000_000 + n, 1_800_000_100 + n)] }
}

fn login(s: Site) -> Login {
    serde_json::from_value(match s {
        Site::ListenBrainz => json!({"name": "ana", "token": TOKEN}),
        Site::LastFm => json!({"name": "bob", "token": "session-of-bob", "key": KEY, "secret": SECRET}),
    }).unwrap()
}

/// What the windows of one user share, for the tests of the screen. The services don't answer, so every song that is kept stays.
pub struct Shared(Fake);

impl Shared {
    pub fn new() -> Shared {
        Shared(fake(|_, _| Some((503, "", String::new()))).with(&[ListenBrainz], 0))
    }
    pub fn desk(&self) -> Desk {
        Desk::at(self.0.place.clone())
    }
    /// Titles of the songs that will be sent.
    pub fn waiting(&self) -> Vec<String> {
        self.0.place.change(|k| k.plays.iter().map(|p| p.title.clone()).collect()).unwrap().0
    }
}

impl Fake {
    /// Signed in, with so many songs waiting.
    fn with(self, sites: &[Site], n: u64) -> Fake {
        for s in sites {
            self.place.keep(*s, login(*s), &AtomicBool::new(false)).unwrap();
        }
        self.place.change(|k| (0..n).for_each(|n| k.add(&play(n)))).unwrap();
        self
    }
    fn deliver(&self, s: Site, line: &mut Line) -> (bool, Vec<News>) {
        let news = std::cell::RefCell::new(Vec::new());
        let left = self.place.deliver(s, line, &|n| news.borrow_mut().push(n));
        (left, news.into_inner())
    }
    fn state(&self) -> State {
        self.place.change(|_| ()).unwrap().1
    }
    fn got(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }
    /// Titles that reached ListenBrainz, in order.
    fn listens(&self) -> Vec<String> {
        self.got().iter().filter(|g| g.path.ends_with("listens")).flat_map(|g| g.json()["payload"].as_array().unwrap().clone()).map(|p| p["track_metadata"]["track_name"].as_str().unwrap().into()).collect()
    }
}

fn refusals(n: &[News]) -> usize {
    n.iter().filter(|n| matches!(n, News::Refused(_))).count()
}

use Site::{LastFm, ListenBrainz};

#[test]
fn md5_is_right_for_every_length() {
    for (n, sum) in [
        (0, "d41d8cd98f00b204e9800998ecf8427e"),
        (1, "0cc175b9c0f1b6a831c399e269772661"),
        (55, "ef1772b6dff9a122358552954ad0df65"),
        (56, "3b0c8ac703f828b04c6c197006d17218"),
        (57, "652b906d60af96844ebd21b674f35e93"),
        (63, "b06521f39153d618550606be297466d5"),
        (64, "014842d480b571495a4a0363793f7367"),
        (119, "8a7bd0732ed6a28ce75f6dabc90e1613"),
        (120, "5f61c0ccad4cac44c75ff505e1f1e537"),
        (1000, "cabe45dcc9ae5b66ba86600cca6b8ba8"),
    ] {
        assert_eq!(hex(&md5(&vec![b'a'; n])), sum, "{n}");
    }
    assert_eq!(hex(&md5(b"message digest")), "f96b697d7cb7938d525a2f31aaf161d0");
}

#[test]
fn calls_are_signed_by_the_order_of_their_names() {
    let f = [("method", "track.scrobble"), ("api_key", "k"), ("artist[1]", "É"), ("artist[10]", "A"), ("artist[0]", "B")].map(|(k, v)| (k.to_string(), v.to_string()));
    let body = signed(f.into(), "secret");
    assert!(body.contains("api_sig=5a42ae8fa77187393669e3ed9de4285c"), "{body}");
    assert!(body.contains("artist%5B1%5D=%C3%89") && body.contains("format=json") && !body.contains("secret"));
}

#[test]
fn listenbrainz_gets_only_what_the_page_says() {
    let f = fake(|_, _| None);
    let l = f.place.token(TOKEN).unwrap();
    assert_eq!((l.name.as_str(), l.token.as_str()), ("ana", TOKEN));
    let f = f.with(&[ListenBrainz], 3);
    assert!(!f.deliver(ListenBrainz, &mut Line::default()).0);
    let got = f.got();
    assert!(got.len() == 2 && got.iter().all(|g| g.head.contains(&format!("authorization: token {TOKEN}"))));
    let listen = |n: u64, mut song: Value| {
        song["artist_name"] = "Ärtist & Co".into();
        song["track_name"] = format!("Title {n}").into();
        json!({"listened_at": 1_800_000_000 + n, "track_metadata": song})
    };
    let length = json!({"duration": 200});
    assert_eq!(got[1].json(), json!({"listen_type": "import", "payload": [listen(0, json!({"release_name": "Album"})), listen(1, json!({"additional_info": length})), listen(2, json!({"release_name": "Album", "additional_info": length}))]}));
    assert_eq!(f.state().waiting, [0, 0]);
    // One alone is a single.
    f.place.change(|k| k.add(&play(7))).unwrap();
    f.deliver(ListenBrainz, &mut Line::default());
    assert_eq!(f.got()[2].json()["listen_type"], "single");
}

#[test]
fn lastfm_from_the_key_to_songs_in_groups() {
    // Not allowed yet, twice.
    let f = fake(|g, n| (g.body.contains("getSession") && n < 3).then(|| (403, "", json!({"error": 14, "message": "This token has not been authorized"}).to_string())));
    let l = f.place.session(KEY, SECRET, &AtomicBool::new(false)).unwrap();
    assert_eq!((l.name.as_str(), l.token.as_str()), ("bob", "session-of-bob"));
    assert_eq!(f.opened.lock().unwrap()[..], [format!("{}?api_key={KEY}&token=token-of-this-try", f.place.allow)]);
    assert_eq!(f.got().len(), 4);
    let f = f.with(&[LastFm], 120);
    f.got.lock().unwrap().clear();
    assert!(!f.deliver(LastFm, &mut Line::default()).0);
    let got = f.got();
    let counts: Vec<usize> = got.iter().map(|g| g.form().0.keys().filter(|k| k.starts_with("track[")).count()).collect();
    assert_eq!(counts, [50, 50, 20]);
    let (fields, right) = got[0].form();
    assert!(right);
    for (k, v) in [("method", "track.scrobble"), ("api_key", KEY), ("sk", "session-of-bob"), ("artist[10]", "Ärtist & Co"), ("track[10]", "Title 10"), ("timestamp[10]", "1800000010"), ("album[10]", "Album"), ("duration[10]", "200")] {
        assert_eq!(fields[k], v);
    }
    assert!(!fields.contains_key("album[1]") && !fields.contains_key("duration[3]"));
    let names: std::collections::BTreeSet<&str> = fields.keys().map(|k| k.split('[').next().unwrap()).collect();
    assert_eq!(names.into_iter().collect::<Vec<_>>(), ["album", "api_key", "artist", "duration", "method", "sk", "timestamp", "track"]);
}

#[test]
fn a_wrong_token_or_key_is_told() {
    let f = fake(|g, _| Some(if g.path.contains("validate") { (200, "", json!({"valid": false, "message": "Token invalid."}).to_string()) } else { (403, "", json!({"error": 10}).to_string()) }));
    assert!(f.place.token(TOKEN).err().unwrap().contains("doesn't know this token"));
    assert!(f.place.session(KEY, SECRET, &AtomicBool::new(false)).err().unwrap().contains("key and secret"));
    // What can't be a token is never sent.
    for bad in ["", "short", "has a space in it", "a\r\nX-Evil: 1234", "ünïcödé-token"] {
        assert!(f.place.token(bad).is_err());
    }
    for bad in ["", "0123", &KEY.replace('0', "g"), &format!("{KEY}0")] {
        assert!(f.place.session(bad, SECRET, &AtomicBool::new(false)).is_err() && f.place.session(KEY, bad, &AtomicBool::new(false)).is_err());
    }
    assert_eq!(f.got().len(), 2);
    assert!(f.opened.lock().unwrap().is_empty());
}

#[test]
fn odd_answers_sign_nobody_in() {
    let long = format!("{{\"valid\":true,\"user_name\":\"{}\"}}", "x".repeat(MAX_ANSWER as usize));
    for reply in [(200, "", "nonsense".to_string()), (200, "", "{}".into()), (200, "", long), (302, "location: /1/other\r\n", String::new()), (500, "", String::new()), (200, "", r#"{"valid":true,"user_name":"\u0000 "}"#.into()), (200, "", r#"{"token":"a&b=c d e f"}"#.into())] {
        let f = fake(move |_, _| Some(reply.clone()));
        assert!(f.place.token(TOKEN).is_err() && f.place.session(KEY, SECRET, &AtomicBool::new(false)).is_err());
        assert_eq!(f.got().len(), 2, "no redirect is followed");
        assert!(f.opened.lock().unwrap().is_empty());
    }
}

#[test]
fn songs_wait_for_a_connection_and_go_once() {
    let down = Arc::new(AtomicBool::new(true));
    let d = down.clone();
    let f = fake(move |_, _| d.load(SeqCst).then(|| (503, "", String::new()))).with(&Site::ALL, 60);
    let mut line = Line::default();
    for fails in 1..=3 {
        assert!(f.deliver(ListenBrainz, &mut line).0 && line.fails == fails);
    }
    assert!(line.until.unwrap() > Instant::now() + Duration::from_secs(200));
    assert_eq!(f.state().waiting, [60, 60]);
    down.store(false, SeqCst);
    f.got.lock().unwrap().clear();
    assert!(!f.deliver(ListenBrainz, &mut line).0 && line.fails == 0);
    assert_eq!(f.listens(), (0..60).map(|n| format!("Title {n}")).collect::<Vec<_>>());
    assert_eq!(f.state().waiting, [0, 60], "the other service still gets them");
    f.deliver(ListenBrainz, &mut line);
    assert_eq!(f.got().len(), 2);
}

#[test]
fn a_service_says_how_long_to_wait() {
    for (head, least) in [("x-ratelimit-reset-in: 700\r\n", 690), ("retry-after: 99999999\r\n", 3590), ("retry-after: soon\r\n", 50)] {
        let f = fake(move |_, _| Some((429, head, String::new()))).with(&[ListenBrainz], 1);
        let mut line = Line::default();
        f.deliver(ListenBrainz, &mut line);
        let wait = line.until.unwrap() - Instant::now();
        assert!(wait > Duration::from_secs(least) && wait <= Duration::from_secs(3600), "{wait:?}");
    }
    let mut l = Line::default();
    (0..50).for_each(|_| l.later(None));
    assert!(l.until.unwrap() <= Instant::now() + Duration::from_secs(1800));
}

#[test]
fn only_the_refused_song_is_dropped() {
    let f = fake(|g, _| {
        let bad = g.body.contains("Title 3\"") || g.body.contains("Title%203&");
        bad.then(|| if g.path.contains("listens") { (400, "", json!({"code": 400, "error": "bad"}).to_string()) } else { (400, "", json!({"error": 6}).to_string()) })
    }).with(&Site::ALL, 55);
    for s in Site::ALL {
        f.got.lock().unwrap().clear();
        let (left, news) = f.deliver(s, &mut Line::default());
        assert!(!left && refusals(&news) == 0);
        // The group, its 50 songs one by one, and the rest together again.
        assert_eq!(f.got().len(), 52, "{s:?}");
        assert_eq!(f.state().waiting[s as usize], 0);
    }
}

#[test]
fn a_refused_login_is_told_once_and_the_songs_wait() {
    for (s, reply) in [(ListenBrainz, (401, "", "{}".to_string())), (LastFm, (403, "", json!({"error": 9}).to_string())), (LastFm, (200, "", json!({"error": "9"}).to_string()))] {
        let f = fake(move |_, _| Some(reply.clone())).with(&[s], 2);
        let mut line = Line::default();
        let (left, news) = f.deliver(s, &mut line);
        assert!(!left && refusals(&news) == 1);
        f.place.change(|k| k.add(&play(9))).unwrap();
        assert_eq!(refusals(&f.deliver(s, &mut line).1), 0);
        assert_eq!((f.got().len(), f.state().refused[s as usize], f.state().waiting[s as usize]), (1, true, 3));
        // The same user again: nothing is lost. Somebody else: these songs aren't theirs.
        assert_eq!(f.place.keep(s, login(s), &AtomicBool::new(false)).unwrap().waiting[s as usize], 3);
        let other = Login { name: "eve".into(), ..login(s) };
        assert_eq!(f.place.keep(s, other, &AtomicBool::new(false)).unwrap().waiting, [0, 0]);
    }
}

#[test]
fn signing_out_deletes_the_login_and_its_songs() {
    let f = fake(|_, _| None).with(&Site::ALL, 5);
    let b = std::fs::read(&f.place.file).unwrap();
    for t in [TOKEN, SECRET, "session-of-bob", "Title 1", "ana"] {
        assert!(!b.windows(t.len()).any(|w| w == t.as_bytes()), "{t} can be read");
    }
    let s = f.place.sign_out(ListenBrainz).unwrap().0;
    assert_eq!((s.names, s.waiting), ([None, Some("bob".into())], [0, 5]));
    assert!(!f.deliver(ListenBrainz, &mut Line::default()).0 && f.got().is_empty());
    f.place.sign_out(LastFm).unwrap();
    assert!(!f.place.file.exists());
    // A sign-in that was stopped in the same moment keeps nothing.
    assert!(f.place.keep(LastFm, login(LastFm), &AtomicBool::new(true)).is_err() && !f.place.file.exists());
}

#[test]
fn a_stopped_sign_in_ends() {
    let f = fake(|g, _| g.body.contains("getSession").then(|| (403, "", json!({"error": 14}).to_string())));
    let stop = Arc::new(AtomicBool::new(false));
    let (p, s) = (f.place.clone(), stop.clone());
    let t = std::thread::spawn(move || p.session(KEY, SECRET, &s).err());
    std::thread::sleep(Duration::from_millis(60));
    stop.store(true, SeqCst);
    assert_eq!(t.join().unwrap().unwrap(), "Stopped.");
}

#[test]
fn what_may_wait() {
    let f = fake(|_, _| None);
    f.place.change(|k| k.add(&play(1))).unwrap();
    assert!(!f.place.file.exists(), "nobody is signed in");
    let f = f.with(&[ListenBrainz], MOST as u64 + 5);
    let (first, s) = f.place.change(|k| k.plays[0].title.clone()).unwrap();
    assert_eq!((s.waiting, first.as_str()), ([MOST, 0], "Title 5"));
    f.place.sign_out(ListenBrainz).unwrap();
    let f = f.with(&[ListenBrainz], 0);
    f.place.change(|k| k.private = true).unwrap();
    assert_eq!(f.place.change(|k| k.add(&play(1))).unwrap().1.waiting, [0, 0]);
    f.place.change(|k| k.private = false).unwrap();
    // No title, no artist; control characters and endless names.
    let odd = |title: &str, artist: &str| Play { title: title.into(), artist: artist.into(), ..play(2) };
    let n = f.place.change(|k| {
        [odd("", "a"), odd("a", "\u{1b} "), odd(&"é".repeat(900), "Queen - Topic"), odd("a\u{1b}[2Jb", "c")].iter().for_each(|p| k.add(p));
        k.plays.iter().map(|p| (p.title.chars().count(), p.artist.clone())).collect::<Vec<_>>()
    }).unwrap().0;
    assert_eq!(n, [(LONG, "Queen".to_string()), (5, "c".into())]);
}

#[test]
fn nothing_goes_out_while_private() {
    let f = fake(|_, _| None).with(&[ListenBrainz], 2);
    f.place.change(|k| k.private = true).unwrap();
    assert!(!f.deliver(ListenBrainz, &mut Line::default()).0 && f.got().is_empty());
    f.place.change(|k| k.private = false).unwrap();
    f.deliver(ListenBrainz, &mut Line::default());
    assert_eq!(f.listens().len(), 2);
}

#[test]
fn two_windows_send_each_song_once() {
    let f = fake(|_, _| None).with(&[ListenBrainz], 0);
    std::thread::scope(|s| {
        for w in 0..2 {
            let p = f.place.clone();
            s.spawn(move || {
                for n in 0..40 {
                    p.change(|k| k.add(&play(w * 100 + n))).unwrap();
                    p.deliver(ListenBrainz, &mut Line::default(), &|_| ());
                }
            });
        }
    });
    f.deliver(ListenBrainz, &mut Line::default());
    let mut all = f.listens();
    all.sort();
    let n = all.len();
    all.dedup();
    assert_eq!((n, all.len()), (80, 80));
}

#[test]
fn a_file_in_use_sends_nothing_twice() {
    use std::os::windows::fs::OpenOptionsExt;
    // While the song is on its way, another program takes the file.
    let held: Arc<Mutex<Option<std::fs::File>>> = Arc::default();
    let at: Arc<Mutex<PathBuf>> = Arc::default();
    let (h, a) = (held.clone(), at.clone());
    let f = fake(move |_, _| {
        *h.lock().unwrap() = Some(std::fs::OpenOptions::new().read(true).share_mode(0).open(&*a.lock().unwrap()).unwrap());
        None
    }).with(&[ListenBrainz], 1);
    *at.lock().unwrap() = f.place.file.clone();
    let mut line = Line::default();
    assert!(f.deliver(ListenBrainz, &mut line).0 && line.done.len() == 1);
    *held.lock().unwrap() = None;
    assert!(!f.deliver(ListenBrainz, &mut line).0);
    assert_eq!((f.listens().len(), f.state().waiting), (1, [0, 0]));
}

#[test]
fn a_file_that_cannot_be_read_is_put_aside() {
    let f = fake(|_, _| None);
    std::fs::write(&f.place.file, b"of a later version").unwrap();
    assert_eq!(f.state(), State::default());
    assert_eq!(std::fs::read(f.place.file.with_extension("damaged")).unwrap(), b"of a later version");
}

#[test]
fn the_desk_from_signing_in_to_signing_out() {
    let f = fake(|_, _| None);
    let mut d = Desk::at(f.place.clone());
    let (tx, rx) = channel();
    let order = |d: &mut Desk, o| {
        let tx = Mutex::new(tx.clone());
        d.order(o, move |n| _ = tx.lock().unwrap().send(n));
    };
    let until = |what: &dyn Fn(&News) -> bool| while !what(&rx.recv_timeout(Duration::from_secs(20)).unwrap()) {};
    order(&mut d, Order::Heard(play(1)));
    order(&mut d, Order::Look);
    std::thread::sleep(Duration::from_millis(50));
    assert!(rx.try_iter().all(|n| matches!(n, News::State(s) if s == State::default())) && !f.place.file.exists() && d.orders.is_none());
    order(&mut d, Order::Token(Secret(TOKEN.into())));
    until(&|n| matches!(n, News::In(ListenBrainz)));
    order(&mut d, Order::Heard(play(2)));
    until(&|n| matches!(n, News::State(s) if s.waiting == [1, 0]));
    until(&|n| matches!(n, News::State(s) if s.waiting == [0, 0]));
    assert_eq!(f.listens(), ["Title 2"]);
    order(&mut d, Order::Key(KEY.into(), Secret(SECRET.into())));
    until(&|n| matches!(n, News::In(LastFm)));
    order(&mut d, Order::Out(ListenBrainz));
    order(&mut d, Order::Out(LastFm));
    until(&|n| matches!(n, News::State(s) if s.names == [None, None]));
    assert!(!f.place.file.exists());
    order(&mut d, Order::Page(LastFm));
    assert_eq!(f.opened.lock().unwrap().last().unwrap(), LastFm.page());
}

#[test]
fn secrets_and_real_addresses_stay_out_of_tests() {
    assert_eq!(format!("{:?}", Order::Key("k".into(), Secret("abc".into()))), "Key(\"k\", Secret)");
    let p = Place::real();
    assert!([&p.brainz, &p.last, &p.allow].iter().all(|a| *a == "http://127.0.0.1:9"));
}

#[test]
fn a_full_file_stays_small_and_quick() {
    let f = fake(|_, _| None).with(&Site::ALL, 0);
    let long = Play { title: "t".repeat(60), artist: "a".repeat(30), album: "b".repeat(40), ..play(1) };
    f.place.change(|k| (0..MOST).for_each(|_| k.add(&long))).unwrap();
    let t = Instant::now();
    f.place.change(|k| k.add(&long)).unwrap();
    println!("full: {} bytes, one more song in {:?}", std::fs::metadata(&f.place.file).unwrap().len(), t.elapsed());
    assert!(std::fs::metadata(&f.place.file).unwrap().len() < 400_000);
}

// ---- what a review found ----

#[test]
fn a_long_answer_to_songs_that_arrived_is_an_answer() {
    let one = json!({"artist": {"#text": "Ärtist", "corrected": "0"}, "track": {"#text": "x".repeat(2000), "corrected": "0"}});
    let good = json!({"scrobbles": {"@attr": {"accepted": 50, "ignored": 0}, "scrobble": vec![one; 50]}}).to_string();
    assert!(good.len() > 100_000);
    // Whole, larger than anything that is read, cut, and nothing at all.
    for text in [good.clone(), good.replace('x', "xxxxxxxxxxxxxxxx"), good[..50_000].to_string(), String::new()] {
        let f = fake(move |_, _| Some((200, "", text.clone()))).with(&[LastFm], 60);
        assert!(!f.deliver(LastFm, &mut Line::default()).0);
        assert_eq!((f.got().len(), f.state().waiting), (2, [0, 0]));
    }
}

/// What a desk says to these orders within a while.
fn says(f: &Fake, orders: &[Order]) -> Vec<News> {
    let mut d = Desk::at(f.place.clone());
    let (tx, rx) = channel();
    for o in orders {
        let tx = Mutex::new(tx.clone());
        d.order(o.clone(), move |n| _ = tx.lock().unwrap().send(n));
    }
    let mut all = Vec::new();
    while let Ok(n) = rx.recv_timeout(Duration::from_millis(1500)) {
        all.push(n);
    }
    all
}

fn files(f: &Fake) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(f.place.file.parent().unwrap()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}

#[test]
fn a_damaged_file_is_told_and_goes_when_signing_out() {
    let f = fake(|_, _| None);
    std::fs::write(&f.place.file, b"rubbish").unwrap();
    let told = says(&f, &[Order::Look, Order::Look]);
    assert_eq!(told.iter().filter(|n| matches!(n, News::Trouble(t) if t.contains("damaged"))).count(), 1);
    assert_eq!(files(&f), ["scrobble.damaged"]);
    let f = f.with(&[ListenBrainz], 1);
    // What a crash in the middle of writing leaves, and what belongs to somebody else.
    for n in ["scrobble.new77-3", "scrobble.damaged2", "other.login"] {
        std::fs::write(f.place.file.with_file_name(n), b"token").unwrap();
    }
    says(&f, &[Order::Out(ListenBrainz)]);
    assert_eq!(files(&f), ["other.login"]);
}

#[test]
fn uninstalling_takes_every_file_with_a_login() {
    assert!(include_str!("../install.ps1").contains("-Filter 'scrobble.*'"));
}

fn raw(f: &Fake) -> Value {
    serde_json::from_slice(&win::unlock(&std::fs::read(&f.place.file).unwrap()).unwrap()).unwrap()
}

#[test]
fn a_later_version_loses_nothing() {
    let f = fake(|_, _| None).with(&[ListenBrainz], 1);
    let mut v = raw(&f);
    v["mood"] = json!({"a": 1});
    v["logins"][0]["colour"] = "red".into();
    v["plays"][0]["stars"] = 5.into();
    let write = |v: &Value| std::fs::write(&f.place.file, win::lock(v.to_string().as_bytes()).unwrap()).unwrap();
    write(&v);
    f.place.change(|k| k.add(&play(2))).unwrap();
    let now = raw(&f);
    assert_eq!((&now["mood"], &now["logins"][0]["colour"], &now["plays"][0]["stars"]), (&json!({"a": 1}), &json!("red"), &json!(5)));
    // One with another form is left alone, and that is said once.
    let later = json!({"version": 2, "logins": {"x": 1}});
    write(&later);
    let told = says(&f, &[Order::Look, Order::Heard(play(3)), Order::Heard(play(4))]);
    assert_eq!(told.iter().filter(|n| matches!(n, News::Trouble(t) if t.contains("newer"))).count(), 1);
    assert_eq!((raw(&f), files(&f)), (later, vec!["scrobble.login".to_string()]));
}

#[test]
fn names_cannot_turn_the_text_around() {
    let f = fake(|_, _| Some((200, "", json!({"valid": true, "user_name": "a\u{202e}nn\u{2066}a\u{200f}"}).to_string())));
    assert_eq!(f.place.token(TOKEN).unwrap().name, "anna");
}

#[test]
fn without_a_login_there_is_nothing_to_switch() {
    let f = fake(|_, _| None);
    f.place.change(|k| k.private = true).unwrap();
    assert!(files(&f).is_empty());
    assert!(matches!(&says(&f, &[Order::Look])[..], [News::State(s)] if *s == State::default()), "the page learns that nobody is signed in");
}

/// Nobody else can use this file while it is held.
fn hold(p: &std::path::Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap()
}

/// A window of its own: what it says to an order, within a while.
struct One(Desk, std::sync::mpsc::Receiver<News>, std::sync::mpsc::Sender<News>);

impl One {
    fn new(f: &Fake) -> One {
        let (tx, rx) = channel();
        let mut o = One(Desk::at(f.place.clone()), rx, tx);
        o.says(Order::Look);
        o
    }
    fn says(&mut self, o: Order) -> Vec<News> {
        let tx = Mutex::new(self.2.clone());
        self.0.order(o, move |n| _ = tx.lock().unwrap().send(n));
        let first = self.1.recv_timeout(Duration::from_secs(10)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        std::iter::once(first).chain(self.1.try_iter()).collect()
    }
}

fn trouble(n: &[News]) -> String {
    n.iter().filter_map(|n| if let News::Trouble(t) = n { Some(t.as_str()) } else { None }).collect::<Vec<_>>().join("|")
}

#[test]
fn a_song_that_waited_in_memory_never_goes_to_somebody_else() {
    let now = seconds();
    // Who signs in afterwards, when by the clock of the PC, and whether the song was private.
    for (who, since, private) in [("eve", now, false), ("eve", now + 5000, false), ("ana", now, true)] {
        let f = fake(|_, _| Some((503, "", String::new()))).with(&[ListenBrainz], 0);
        let mut w = One::new(&f);
        if private {
            w.says(Order::Private(true, now - 900));
        }
        let held = hold(&f.place.file);
        assert!(!trouble(&w.says(Order::Heard(Play { spans: vec![(now - 500, now - 300)], ..play(1) }))).is_empty());
        drop(held);
        // In another window.
        f.place.change(|k| (k.logins, k.private, k.periods, k.plays) = ([None, None], false, Vec::new(), Vec::new())).unwrap();
        f.place.keep(ListenBrainz, Login { name: who.into(), since, ..login(ListenBrainz) }, &AtomicBool::new(false)).unwrap();
        w.says(Order::Look);
        assert_eq!(f.state().waiting, [0, 0], "{who} {since} {private}");
    }
    // It is kept for whoever heard it.
    let f = fake(|_, _| Some((503, "", String::new()))).with(&[ListenBrainz], 0);
    let mut w = One::new(&f);
    let held = hold(&f.place.file);
    w.says(Order::Heard(play(1)));
    drop(held);
    w.says(Order::Look);
    assert_eq!(f.state().waiting, [1, 0]);
}

#[test]
fn signed_out_is_told_though_a_damaged_file_stays() {
    let f = fake(|_, _| None).with(&[ListenBrainz], 0);
    let bad = f.place.file.with_extension("damaged");
    std::fs::write(&bad, b"token").unwrap();
    let held = hold(&bad);
    let told = One::new(&f).says(Order::Out(ListenBrainz));
    drop(held);
    assert!(trouble(&told).contains("couldn't be deleted"));
    assert!(told.iter().any(|n| matches!(n, News::State(s) if *s == State::default())), "the page learns it");
}

#[test]
fn private_that_cannot_be_written_yet_is_written_later() {
    let f = fake(|_, _| None).with(&[ListenBrainz], 0);
    let mut w = One::new(&f);
    let held = hold(&f.place.file);
    assert_eq!(trouble(&w.says(Order::Private(true, 5))), "Private is on here. It is saved as soon as the file is free.");
    drop(held);
    // By itself, without another order.
    assert!((0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        f.state().private
    }));
}
