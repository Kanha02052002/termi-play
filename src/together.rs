//! Listen together: one TermiPlay opens a room, up to seven others follow its song and place, each from its own accounts.
//! Here is everything that needs no network: the code, the messages, the clocks, and how to stay together.
pub mod home;
pub mod net;
#[cfg(windows)]
pub mod bluetooth;

use crate::model::{Service, Track};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::Instant;

/// How many can be in a room besides the one who opened it.
pub const GUESTS: usize = 7;
/// How many of the next songs are told.
pub const NEXT: usize = 20;
/// The longest message from the room, and the longest from a guest, before it is encrypted.
pub const MAX_DOWN: usize = 32 << 10;
pub const MAX_UP: usize = 4 << 10;
/// The longest song that is believed, in seconds.
const LONGEST: u32 = 360_000;

// ---- the code ----

/// Nothing here looks like something else: no 0 O, 1 I L, 2 Z, 5 S, 8 B, U V.
const SIGNS: &[u8; 24] = b"ACDEFGHJKMNPQRTWXY34679U";
const LONG: usize = 16;

/// What opens a room: 16 signs of 24, so 73 random bits. Made anew for every room.
#[derive(Clone, PartialEq)]
pub struct Code([u8; LONG]);

/// Never shown by accident.
impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Code")
    }
}

impl Code {
    pub fn new() -> Result<Code, String> {
        let (mut c, mut n) = ([0; LONG], 0);
        while n < LONG {
            let mut b = [0u8; 32];
            getrandom::fill(&mut b).map_err(|_| "Windows gave no random numbers.")?;
            // 240 is ten times 24; the bytes above it would favour the first signs.
            for x in b.into_iter().filter(|x| *x < 240) {
                if n < LONG {
                    c[n] = SIGNS[x as usize % SIGNS.len()];
                    n += 1;
                }
            }
        }
        Ok(Code(c))
    }

    /// As somebody typed it: small letters, spaces and dashes don't matter.
    pub fn read(s: &str) -> Option<Code> {
        let v: Vec<u8> = s.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| u8::try_from(c.to_ascii_uppercase()).ok().filter(|b| SIGNS.contains(b))).collect::<Option<_>>()?;
        v.try_into().ok().map(Code)
    }

    /// In four groups, to read aloud.
    pub fn show(&self) -> String {
        self.0.chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
    }

    /// The handshake takes a secret of 32 bytes.
    fn key(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::new().chain_update(b"TermiPlay listen together, code of a room\n").chain_update(self.0).finalize().into()
    }
}

// ---- the messages ----

/// Text from somebody else: one line, without signs that steer a terminal or turn the writing direction.
pub fn clean(s: &str, most: usize) -> String {
    let odd = |c: char| matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
    // No more than four marks on one letter, or it would be drawn over its neighbours.
    let mut marks = 0;
    let mut few = |c: &char| {
        marks = if unicode_width::UnicodeWidthChar::width(*c) == Some(0) { marks + 1 } else { 0 };
        marks <= 4
    };
    let plain: String = s.chars().take(most * 4).map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !odd(*c)).filter(|c| few(c)).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect::<String>().trim_end().to_string()
}

pub fn name(s: &str) -> String {
    clean(s, 24)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum At {
    YouTube,
    Spotify,
    /// A file of one PC. It is only named, and the others look for it on YouTube.
    Elsewhere,
}

/// A song as it is told to others. Never a file, an address or a picture's address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub at: At,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub secs: u32,
}

const SPOTIFY: &str = "spotify:track:";

fn known(at: At, id: &str) -> bool {
    match at {
        At::YouTube => id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        At::Spotify => id.strip_prefix(SPOTIFY).is_some_and(|i| i.len() == 22 && i.bytes().all(|b| b.is_ascii_alphanumeric())),
        At::Elsewhere => id.is_empty(),
    }
}

impl Song {
    pub fn of(t: &Track) -> Option<Song> {
        let at = match t.service {
            Service::YouTube if known(At::YouTube, &t.id) => At::YouTube,
            Service::Spotify if known(At::Spotify, &t.id) => At::Spotify,
            _ => At::Elsewhere,
        };
        // The path of a file stays here.
        let id = if at == At::Elsewhere { String::new() } else { t.id.to_string() };
        Song { at, id, title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs }.cleaned()
    }

    /// None when it isn't a song at all.
    fn cleaned(self) -> Option<Song> {
        let s = Song { title: clean(&self.title, 200), artist: clean(&self.artist, 100), secs: self.secs.min(LONGEST), ..self };
        (known(s.at, &s.id) && !s.title.is_empty()).then_some(s)
    }

    /// None when it has to be looked for first.
    pub fn track(&self) -> Option<Track> {
        let (service, cover) = match self.at {
            At::YouTube => (Service::YouTube, Some(format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", self.id).into())),
            At::Spotify => (Service::Spotify, None),
            At::Elsewhere => return None,
        };
        Some(Track { service, id: self.id.as_str().into(), title: self.title.as_str().into(), artist: self.artist.as_str().into(), secs: self.secs, cover })
    }
}

/// From a guest to the room.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Up {
    Hello(String),
    /// The guest's clock.
    Ping(f64),
    Add(Song),
    Bye,
}

/// From the room to a guest.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Down {
    /// The guest's clock as it was sent, and the room's.
    Pong(f64, f64),
    Now(Now),
    /// Everybody, and which of them the reader is. The first one opened the room.
    People(Vec<String>, usize),
    Full,
    Bye,
}

/// What the room plays. `when` is the room's clock at the moment the song was at `at`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Now {
    /// Another number for every song that starts, also when the same one starts again.
    pub turn: u64,
    pub song: Option<Song>,
    pub at: f64,
    pub when: f64,
    pub playing: bool,
    pub next: Vec<Song>,
}

pub fn write(x: &impl Serialize, most: usize) -> Option<Vec<u8>> {
    serde_json::to_vec(x).ok().filter(|v| v.len() <= most)
}

/// None for anything that isn't a proper message.
pub fn read_up(b: &[u8]) -> Option<Up> {
    Some(match serde_json::from_slice(b).ok().filter(|_| b.len() <= MAX_UP)? {
        Up::Hello(n) => Up::Hello(name(&n)),
        Up::Add(s) => Up::Add(s.cleaned()?),
        Up::Ping(t) if !t.is_finite() => return None,
        m => m,
    })
}

pub fn read_down(b: &[u8]) -> Option<Down> {
    Some(match serde_json::from_slice(b).ok().filter(|_| b.len() <= MAX_DOWN)? {
        Down::Now(n) => {
            if !n.at.is_finite() || !n.when.is_finite() {
                return None;
            }
            let song = match n.song {
                Some(s) => Some(s.cleaned()?),
                None => None,
            };
            Down::Now(Now { song, at: n.at.clamp(0.0, LONGEST as f64), next: n.next.into_iter().take(NEXT).filter_map(Song::cleaned).collect(), ..n })
        }
        Down::People(v, you) => {
            let v: Vec<String> = v.iter().take(GUESTS + 1).map(|n| name(n)).collect();
            if you >= v.len() {
                return None;
            }
            Down::People(v, you)
        }
        Down::Pong(a, b) if !a.is_finite() || !b.is_finite() => return None,
        m => m,
    })
}

// ---- the same moment on two PCs ----

/// How far the room's clock is ahead of this one. Of the last round trips the quickest tells it best.
#[derive(Default)]
pub struct Clock(VecDeque<(f64, f64)>);

impl Clock {
    /// Sent at, the room's clock in the answer, answered at.
    pub fn heard(&mut self, sent: f64, theirs: f64, got: f64) {
        let took = got - sent;
        if (0.0..5.0).contains(&took) {
            self.0.push_back((took, theirs - (sent + got) / 2.0));
            if self.0.len() > 16 {
                self.0.pop_front();
            }
        }
    }

    pub fn ahead(&self) -> Option<f64> {
        self.0.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1)
    }
}

/// What the room plays, with this PC's own time.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub turn: u64,
    pub song: Option<Song>,
    pub at: f64,
    pub when: Instant,
    pub playing: bool,
    pub next: Vec<Song>,
}

impl Moment {
    /// Where the song is now.
    pub fn place(&self, now: Instant) -> f64 {
        self.at + if self.playing { now.saturating_duration_since(self.when).as_secs_f64() } else { 0.0 }
    }

    /// Whether the others have to hear of this, when they know `last`. Once a second they do anyway.
    pub fn is_news(&self, last: &Moment) -> bool {
        (self.turn, &self.song, self.playing, &self.next) != (last.turn, &last.song, last.playing, &last.next)
            || (self.at - last.place(self.when)).abs() > 0.1
            || self.when.saturating_duration_since(last.when).as_secs_f64() >= 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Stay,
    /// Play this many times as fast.
    Pace(f32),
    /// Go to this place.
    Jump(f64),
}

/// Apart by more than this, in seconds, it jumps.
const FAR: f64 = 0.3;
/// Milliseconds between two jumps, and until a jump shows where it led.
const REST: f64 = 4000.0;
const SETTLED: f64 = 1500.0;

/// Keeps one player beside another.
#[derive(Default)]
pub struct Keeper {
    jumped: Option<f64>,
    /// How much later than asked the sound goes on after a jump. Learned from the jumps.
    late: f64,
    learnt: bool,
    paced: bool,
}

impl Keeper {
    /// `want` and `at` in seconds, `t` in milliseconds.
    pub fn step(&mut self, want: f64, at: f64, t: f64) -> Move {
        let off = at - want;
        if let Some(j) = self.jumped {
            if t - j >= SETTLED && !std::mem::replace(&mut self.learnt, true) && off.abs() < 2.0 {
                self.late = (self.late - off).clamp(0.0, 1.5);
            }
            if t - j < SETTLED || (t - j < REST && off.abs() > FAR) {
                return Move::Stay;
            }
        }
        if off.abs() > FAR {
            (self.jumped, self.learnt, self.paced) = (Some(t), false, false);
            return Move::Jump((want + self.late).max(0.0));
        }
        // At most 2% faster or slower, and back to normal when it is close.
        if off.abs() > if self.paced { 0.01 } else { 0.03 } {
            self.paced = true;
            return Move::Pace((1.0 - off / 5.0).clamp(0.98, 1.02) as f32);
        }
        if std::mem::take(&mut self.paced) { Move::Pace(1.0) } else { Move::Stay }
    }

    /// Another song, or a pause: the next step may jump at once.
    pub fn again(&mut self) {
        (self.jumped, self.learnt, self.paced) = (None, false, false);
    }
}

// ---- between the screen and the network ----

/// Where a room is looked for.
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Network,
    Address(std::net::SocketAddr),
    Bluetooth(u64),
}

/// What the screen asks for. `public` says that a network which Windows calls public is all right.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Open { bluetooth: bool, name: String, public: bool },
    Join { code: Code, to: To, name: String, public: bool },
    Leave,
    Now(Moment),
    Add(Song),
    /// Look for this song on YouTube.
    Find(Song),
    /// Which PCs are paired by Bluetooth.
    Radio,
}

pub enum News {
    /// The code, and the addresses of the room.
    Open(String, Vec<String>),
    /// Windows calls the network public, so the user has to say yes.
    Public,
    In,
    People(Vec<String>, usize),
    Joined(String),
    Left(String),
    /// Somebody adds a song.
    Added(String, Song),
    Now(Moment),
    /// It didn't work, or it is over, and why.
    Over(String),
    Found(Song, Option<Track>),
    /// None without Bluetooth.
    Radio(Option<Vec<(u64, String)>>),
}

/// Holds the room that is open.
#[derive(Default)]
pub struct Desk(Option<net::Room>);

impl Desk {
    /// `tell` may be called from any thread.
    pub fn order(&mut self, o: Order, tell: impl Fn(News) + Send + Sync + 'static) {
        let tell: net::Tell = std::sync::Arc::new(tell);
        match o {
            Order::Open { bluetooth, name, public } => {
                self.0 = None;
                self.0 = Some(net::Room::open(bluetooth, name, public, tell));
            }
            Order::Join { code, to, name, public } => {
                self.0 = None;
                self.0 = Some(net::Room::join(code, to, name, public, tell));
            }
            Order::Leave => self.0 = None,
            Order::Now(m) => _ = self.0.as_ref().map(|r| r.now(&m)),
            Order::Add(s) => _ = self.0.as_ref().map(|r| r.add(s)),
            Order::Find(s) => drop(std::thread::spawn(move || {
                let t = look(&s);
                tell(News::Found(s, t));
            })),
            Order::Radio => drop(std::thread::spawn(move || tell(News::Radio(paired())))),
        }
    }
}

#[cfg(windows)]
fn paired() -> Option<Vec<(u64, String)>> {
    bluetooth::paired()
}
#[cfg(not(windows))]
fn paired() -> Option<Vec<(u64, String)>> {
    None
}

/// The same song on YouTube.
fn look(s: &Song) -> Option<Track> {
    use crate::{playlist, youtube};
    let w = playlist::Wanted { title: s.title.clone(), artist: s.artist.clone(), secs: s.secs, track: None };
    let found = youtube::search(&playlist::words(&w)).ok()?;
    playlist::best(&w, &found).map(|i| found[i].clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    pub(super) fn song(i: usize) -> Song {
        Song { at: At::YouTube, id: format!("{i:011}"), title: format!("Song {i}"), artist: "Somebody".into(), secs: 200 }
    }

    #[test]
    fn a_code_is_random_and_easy_to_type() {
        let (a, b) = (Code::new().unwrap(), Code::new().unwrap());
        assert!(a != b && a.key() != b.key());
        assert!((SIGNS.len() as f64).log2() * LONG as f64 > 70.0);
        assert!(SIGNS.iter().enumerate().all(|(i, s)| !SIGNS[..i].contains(s) && !b"0O1IL2Z5S8BV".contains(s)));
        let s = a.show();
        assert_eq!(s.len(), 19);
        assert_eq!(Code::read(&format!(" {} ", s.to_lowercase().replace('-', " "))), Some(a.clone()));
        for bad in ["", "ACDE", &s[1..], &format!("{s}A"), &s.replace(&s[..1], "0"), "ÄCDE-FGHJ-KMNP-QRTW", "ＡCDEFGHJKMNPQRTW"] {
            assert!(Code::read(bad).is_none(), "{bad}");
        }
        assert_eq!(format!("{a:?}"), "Code");
        // Every sign comes up.
        let all: std::collections::HashSet<u8> = (0..60).flat_map(|_| Code::new().unwrap().0).collect();
        assert_eq!(all.len(), SIGNS.len());
    }

    #[test]
    fn a_file_is_only_named() {
        let t = Track { service: Service::Local, id: "C:\\Users\\me\\secret.mp3".into(), title: "T".into(), artist: "A".into(), secs: 9, cover: None };
        let s = Song::of(&t).unwrap();
        assert_eq!((s.at, s.id.as_str()), (At::Elsewhere, ""));
        assert!(!String::from_utf8(write(&Up::Add(s.clone()), MAX_UP).unwrap()).unwrap().contains("secret"));
        assert!(s.track().is_none());
        assert_eq!(Song::of(&song(3).track().unwrap()), Some(song(3)));
    }

    #[test]
    fn a_message_names_a_song_and_nothing_else() {
        let add = |at: &str, id: &str, title: &str| read_up(serde_json::json!({"Add": {"at": at, "id": id, "title": title, "artist": "A", "secs": 4_000_000_000u32}}).to_string().as_bytes());
        for (at, id) in [("Elsewhere", "C:\\Windows\\x.mp3"), ("YouTube", "https://evil.example/"), ("YouTube", "--exec=calc"), ("YouTube", "../../../ab/c"), ("Spotify", "spotify:album:3nqQXoyQOWXiESFLlDF1hG"), ("Local", "x"), ("YouTube", "")] {
            assert!(add(at, id, "T").is_none(), "{at} {id}");
        }
        let Some(Up::Add(s)) = add("YouTube", "abcdefghi_-", "\x1b[2J\x07a\u{202e}b\r\nc\u{2066}") else { panic!() };
        assert_eq!((s.title.as_str(), s.secs), ("[2J ab c", LONGEST));
        assert!(add("YouTube", "abcdefghi_-", "\u{200b}\n").is_none(), "no title");
        for bad in [&b""[..], b"{", b"[]", b"\"Nothing\"", b"{\"Ping\":null}", b"{\"Ping\":1e999}", b"\xff\xfe", &b"[".repeat(3000)] {
            assert!(read_up(bad).is_none(), "{bad:?}");
        }
        assert!(read_up(format!("{{\"Hello\":\"{}\"}}", "x".repeat(MAX_UP)).as_bytes()).is_none());
        assert_eq!(read_up(br#"{"Hello":"  a\u001b[31m  name that is much longer than it may be "}"#), Some(Up::Hello("a [31m name that is much".into())));
    }

    #[test]
    fn the_longest_news_fit_and_hostile_ones_are_cut() {
        let big = Song { title: "𝕬".repeat(500), artist: "\"𝕬".repeat(500), ..song(1) }.cleaned().unwrap();
        let n = Now { turn: 1, song: Some(big.clone()), at: 1.5, when: 2.5, playing: true, next: vec![big.clone(); NEXT] };
        let b = write(&Down::Now(n.clone()), MAX_DOWN).expect("fits");
        assert_eq!(read_down(&b), Some(Down::Now(n.clone())));
        assert!(write(&Up::Add(big), MAX_UP).is_some());
        let many = Now { next: vec![song(1); 90], at: -5.0, ..n };
        let Some(Down::Now(m)) = read_down(&serde_json::to_vec(&Down::Now(many)).unwrap()) else { panic!() };
        assert_eq!((m.next.len(), m.at), (NEXT, 0.0));
        assert!(read_down(br#"{"People":[["a"],1]}"#).is_none());
        let Some(Down::People(v, 0)) = read_down(&serde_json::to_vec(&Down::People(vec!["a\n".into(); 50], 0)).unwrap()) else { panic!() };
        assert_eq!((v.len(), v[0].as_str()), (GUESTS + 1, "a"));
    }

    #[test]
    fn clocks_that_differ_are_compared() {
        // The room's clock is 1234.5 s ahead; some trips are slow in one direction.
        let (mut c, mut n) = (Clock::default(), 7u64);
        assert!(c.ahead().is_none());
        for i in 0..16 {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let (out, back) = (0.002 + (n >> 40 & 63) as f64 / 1000.0, 0.002 + (n >> 50 & 63) as f64 / 1000.0);
            let sent = i as f64;
            c.heard(sent, sent + out + 1234.5, sent + out + back);
        }
        assert!((c.ahead().unwrap() - 1234.5).abs() < 0.02, "{:?}", c.ahead());
        c.heard(5.0, 9.0, 4.0);
        c.heard(5.0, 9.0, 500.0);
        assert!((c.ahead().unwrap() - 1234.5).abs() < 0.02, "nonsense is left out");
    }

    #[test]
    fn changes_are_told_at_once_and_the_rest_once_a_second() {
        let t = Instant::now();
        let m = Moment { turn: 1, song: Some(song(1)), at: 10.0, when: t, playing: true, next: vec![] };
        let later = |ms: u64, at: f64| Moment { at, when: t + Duration::from_millis(ms), ..m.clone() };
        assert!(!later(500, 10.5).is_news(&m));
        assert!(later(1000, 11.0).is_news(&m));
        assert!(later(500, 90.0).is_news(&m), "a jump");
        assert!(Moment { playing: false, ..later(100, 10.1) }.is_news(&m));
        assert!(Moment { turn: 2, ..later(100, 10.1) }.is_news(&m));
        assert_eq!(Moment { playing: false, ..m.clone() }.place(t + Duration::from_secs(9)), 10.0);
    }

    /// A player whose jumps come `late`, and that can change its speed or not.
    fn run(late: f64, can: bool, start: f64) -> (f64, usize) {
        let (mut k, mut at, mut want, mut jumps, mut pace, mut stuck) = (Keeper::default(), start, 50.0, 0, 1.0, 0.0);
        for i in 0..3000 {
            want += 0.01;
            if stuck > 0.0 { stuck -= 0.01 } else { at += 0.01 * pace }
            match k.step(want, at, i as f64 * 10.0) {
                Move::Jump(to) => (at, jumps, stuck) = (to, jumps + 1, late),
                Move::Pace(p) if can => pace = p as f64,
                _ => {}
            }
        }
        (at - want, jumps)
    }

    #[test]
    fn it_stays_together_with_few_jumps() {
        for late in [0.0, 0.1, 0.5, 1.2] {
            for start in [0.0, 49.5, 80.0] {
                let (off, jumps) = run(late, false, start);
                assert!(off.abs() <= FAR && (1..=2).contains(&jumps), "late {late} from {start}: {off} after {jumps}");
                let (off, jumps) = run(late, true, start);
                assert!(off.abs() < 0.05 && jumps <= 2, "with speed, late {late} from {start}: {off} after {jumps}");
            }
        }
        assert_eq!(run(0.0, false, 50.2).1, 0, "near enough without a jump");
    }
}
