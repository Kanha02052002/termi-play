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
    // Nor signs that nobody can see.
    let odd = |c: char| matches!(c, '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}' | '\u{1d159}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0100}'..='\u{e01ef}' | '\u{ad}' | '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
    // No more than four marks on one letter, or it would be drawn over its neighbours.
    let mut marks = 0;
    let mut few = |c: &char| {
        marks = if unicode_width::UnicodeWidthChar::width(*c) == Some(0) { marks + 1 } else { 0 };
        marks <= 4
    };
    let plain: String = s.chars().take(most * 4).map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !odd(*c)).filter(|c| few(c)).collect();
    let s = plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect::<String>().trim_end().to_string();
    if s.chars().all(|c| matches!(unicode_width::UnicodeWidthChar::width(c), None | Some(0))) { String::new() } else { s }
}

pub fn name(s: &str) -> String {
    clean(s, 24)
}

/// The same name as one of these gets a number. Brackets are only ever TermiPlay's own words.
pub fn another(s: &str, all: &[String]) -> String {
    let s: String = name(&s.replace(['(', ')'], " "));
    // What looks the same is the same: no matter how it is written and what can't be seen.
    let plain = |s: &str| s.chars().filter(|c| unicode_width::UnicodeWidthChar::width(*c).is_some_and(|w| w > 0) && *c != ' ').flat_map(char::to_lowercase).collect::<String>();
    let taken = |n: &str| all.iter().any(|a| plain(a) == plain(n));
    if s.is_empty() || !taken(&s) {
        return s;
    }
    let base = clean(&s, 19);
    (2..=all.len() + 2).map(|i| format!("{base} ({i})")).find(|n| !taken(n)).unwrap_or_default()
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
        // An episode isn't a song that the others could find.
        if t.service == Service::Podcast {
            return None;
        }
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
    /// A song of the reader was one too many.
    Enough,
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
    /// It isn't heard yet, or not for a moment, but nobody paused it.
    #[serde(default)]
    pub loads: bool,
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
            Down::Now(Now { song, at: n.at.clamp(-2.0, LONGEST as f64), next: n.next.into_iter().take(NEXT).filter_map(Song::cleaned).collect(), ..n })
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
    pub loads: bool,
    pub next: Vec<Song>,
}

impl Moment {
    /// Where the song is now.
    pub fn place(&self, now: Instant) -> f64 {
        self.at + if self.playing { now.saturating_duration_since(self.when).as_secs_f64() } else { 0.0 }
    }

    /// Whether the others have to hear of this, when they know `last`. Once a second they do anyway.
    pub fn is_news(&self, last: &Moment) -> bool {
        (self.turn, &self.song, self.playing, self.loads, &self.next) != (last.turn, &last.song, last.playing, last.loads, &last.next)
            || (self.at - last.place(self.when)).abs() > 0.1
            || self.when.saturating_duration_since(last.when).as_secs_f64() >= 1.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Stay,
    /// Go to this place.
    Jump(f64),
    /// Jumps lead nowhere near. It stays as it is until the next song.
    Enough,
}

/// Apart by more than this, in seconds, it jumps.
const FAR: f64 = 0.3;
/// Milliseconds between two jumps; twice as many after every jump that led to the wrong place.
const REST: f64 = 3000.0;
/// Closer than FAR it plays up to 2% faster or slower. That begins when it is NEAR or more apart, and ends when it is right.
const NEAR: f64 = 0.015;
const RIGHT: f64 = 0.004;
/// Seconds over which the measured places are evened out: one alone can be 10 ms beside the truth.
const EVEN: f64 = 1.0;
/// So many such jumps, and it is enough.
const TRIES: u32 = 3;
/// Milliseconds until the sound has to go on after a jump, and after a start.
const SILENT: f64 = 20_000.0;
const STARTS: f64 = 3000.0;

/// On the way to another place: nothing is heard until the place moves on.
struct Way {
    since: f64,
    want: f64,
    low: f64,
    jump: bool,
}

/// Keeps one player beside another.
#[derive(Default)]
pub struct Keeper {
    way: Option<Way>,
    /// No jump before this.
    rest: f64,
    jumped: Option<f64>,
    /// How much later than asked the sound goes on after a jump; less than nothing when it goes on too far ahead. Learned from the jumps.
    late: f64,
    /// Jumps in a row that led to the wrong place.
    wrong: u32,
    enough: bool,
    /// How much faster than normal it plays now: 0 is exactly as the song is.
    fine: f64,
    /// How far ahead of the room it is, evened out, and when that was looked at.
    off: Option<f64>,
    seen: f64,
}

impl Keeper {
    /// `want` and `at` in seconds, `t` in milliseconds.
    pub fn step(&mut self, want: f64, at: f64, t: f64) -> Move {
        let off = at - want;
        if let Some(w) = &mut self.way {
            w.low = w.low.min(at);
            let sounds = at > w.low + 0.05;
            if !sounds && t - w.since < if w.jump { SILENT } else { STARTS } {
                return Move::Stay;
            }
            // Only now it shows where the jump led. Nothing is learned from it when the room went elsewhere meanwhile.
            let held = (want - w.want - (t - w.since) / 1000.0).abs() < 0.5;
            let jump = w.jump && held;
            self.way = None;
            if jump && sounds {
                self.late = (self.late - off).clamp(-2.0, 10.0);
            }
            if jump && off.abs() > FAR {
                self.wrong += 1;
                self.rest = t + REST * f64::from(1 << (self.wrong - 1));
                if self.wrong >= TRIES {
                    self.enough = true;
                    return Move::Enough;
                }
            }
        }
        if off.abs() > FAR {
            self.plain();
            if self.enough || t < self.rest {
                return Move::Stay;
            }
            self.way = Some(Way { since: t, want, low: f64::MAX, jump: true });
            (self.jumped, self.rest) = (Some(t), t + REST);
            return Move::Jump((want + self.late).max(0.0));
        }
        if t > self.rest + 10_000.0 {
            self.wrong = 0;
        }
        let secs = ((t - std::mem::replace(&mut self.seen, t)) / 1000.0).clamp(0.0, 1.0);
        // What the speed has changed since is known, so only the rest is evened out and nothing lags behind.
        let e = self.off.map_or(off, |e| {
            let e = e + self.fine * secs;
            e + (off - e) * (1.0 - (-secs / EVEN).exp())
        });
        self.off = Some(e);
        let enough = if self.fine == 0.0 { NEAR } else { RIGHT };
        self.fine = if e.abs() < enough { 0.0 } else { (-e / 2.0).clamp(-0.02, 0.02) };
        // In steps, so that the player isn't told something new all the time.
        self.fine = (self.fine * 1000.0).round() / 1000.0;
        Move::Stay
    }

    /// How many times as fast it should play now: 0.98 to 1.02, and exactly 1 when all is well.
    pub fn pace(&self) -> f64 {
        1.0 + self.fine
    }

    fn plain(&mut self) {
        (self.fine, self.off) = (0.0, None);
    }

    /// Another song starts here.
    pub fn again(&mut self, t: f64) {
        *self = Keeper { late: self.late, way: Some(Way { since: t, want: 0.0, low: f64::MAX, jump: false }), ..Keeper::default() };
    }

    /// Somebody set by ear how late the speakers are, and wants to hear it.
    pub fn tune(&mut self) {
        self.plain();
    }

    /// A pause, or the end of one. However often that happens, jumps keep their distance.
    pub fn pause(&mut self) {
        self.way = None;
        self.plain();
    }

    /// The user did something here, so the next jump needn't wait long.
    pub fn soon(&mut self) {
        self.pause();
        if self.wrong == 0 {
            self.rest = self.jumped.map_or(0.0, |j| j + 1000.0);
        }
    }

    /// Whether the paused player may go to another place now. It counts as a jump.
    pub fn park(&mut self, t: f64) -> bool {
        let yes = t >= self.rest;
        if yes {
            (self.jumped, self.rest) = (Some(t), t + REST);
        }
        yes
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

/// What the screen asks for. `yes` is the network that somebody agreed to use, though it isn't a private one at home.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Open { bluetooth: bool, name: String, yes: Option<home::Net> },
    Join { code: Code, to: To, name: String, yes: Option<home::Net> },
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
    /// The addresses are others now.
    Where(Vec<String>),
    /// None of these is a private network at home, so the user has to say yes to one.
    Ask(Vec<home::Net>),
    /// The newest from the room.
    Newest(std::sync::Arc<Latest>),
    In,
    People(Vec<String>, usize),
    Joined(String),
    Left(String),
    /// Somebody adds a song.
    Added(String, Song),
    /// The room left songs out that were sent from here.
    Enough,
    Now(Moment),
    /// It didn't work, or it is over, and why.
    Over(String),
    Found(Song, Option<Track>),
    /// None without Bluetooth.
    Radio(Option<Vec<(u64, String)>>),
}

/// What the room said last. Older news that nobody has looked at yet are left out.
#[derive(Default)]
pub struct Latest(std::sync::Mutex<(Option<Moment>, Option<(Vec<String>, usize)>)>);

impl Latest {
    /// True when the one who reads has to be told.
    fn put(&self, m: Option<Moment>, p: Option<(Vec<String>, usize)>) -> bool {
        let mut l = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let empty = l.0.is_none() && l.1.is_none();
        (l.0, l.1) = (m.or(l.0.take()), p.or(l.1.take()));
        empty
    }

    pub fn take(&self) -> Vec<News> {
        let (m, p) = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        p.map(|(v, you)| News::People(v, you)).into_iter().chain(m.map(News::Now)).collect()
    }
}

/// Holds the room that is open.
#[derive(Default)]
pub struct Desk(Option<net::Room>);

impl Desk {
    /// `tell` may be called from any thread.
    pub fn order(&mut self, o: Order, tell: impl Fn(News) + Send + Sync + 'static) {
        let tell: net::Tell = std::sync::Arc::new(tell);
        match o {
            Order::Open { bluetooth, name, yes } => {
                self.0 = None;
                self.0 = Some(net::Room::open(bluetooth, name, yes, tell));
            }
            Order::Join { code, to, name, yes } => {
                self.0 = None;
                self.0 = Some(net::Room::join(code, to, name, yes, tell));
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

    /// Chance that is the same in every run, for messages that are broken in many ways.
    pub(crate) struct Dice(pub u64);

    impl Dice {
        pub fn up_to(&mut self, n: usize) -> usize {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n.max(1)
        }

        /// Random bytes, or these with a few of them changed, taken out, doubled or put in.
        pub fn change(&mut self, from: &[u8]) -> Vec<u8> {
            if self.up_to(5) == 0 {
                let n = self.up_to(80);
                return (0..n).map(|_| self.up_to(256) as u8).collect();
            }
            const SIGNS: &[&[u8]] = &[b"\"", b"{", b"}", b"[", b"]", b",", b":", b"null", b"-", b"1e999", b"9999999999999999999999", b"0.5", b"\\u0000", b"\\ud800", b"\\u202e", b"true", b"\xff", b"\0"];
            let mut b = from.to_vec();
            for _ in 0..self.up_to(4) {
                let (i, n) = (self.up_to(b.len()), self.up_to(12));
                let end = (i + n).min(b.len());
                match self.up_to(6) {
                    0 if !b.is_empty() => b[i] = self.up_to(256) as u8,
                    1 if !b.is_empty() => b[i] ^= 1 << self.up_to(8),
                    2 => drop(b.drain(i..end)),
                    3 => b.extend_from_within(i..end),
                    4 => b.truncate(i),
                    _ => {
                        let s = SIGNS[self.up_to(SIGNS.len())];
                        b.splice(i..i, s.iter().copied());
                    }
                }
            }
            b
        }
    }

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
        for (at, id) in [("Elsewhere", "C:\\Windows\\x.mp3"), ("YouTube", "https://evil.example/"), ("YouTube", "--exec=calc"), ("YouTube", "../../../ab/c"), ("Spotify", "spotify:album:3nqQXoyQOWXiESFLlDF1hG"), ("Local", "x"), ("Apple", "apple:1"), ("Elsewhere", "apple:1"), ("YouTube", "apple:1"), ("YouTube", "")] {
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
        let n = Now { turn: 1, song: Some(big.clone()), at: 1.5, when: 2.5, playing: true, loads: true, next: vec![big.clone(); NEXT] };
        let b = write(&Down::Now(n.clone()), MAX_DOWN).expect("fits");
        assert_eq!(read_down(&b), Some(Down::Now(n.clone())));
        assert!(write(&Up::Add(big), MAX_UP).is_some());
        let many = Now { next: vec![song(1); 90], at: -5.0, ..n };
        let Some(Down::Now(m)) = read_down(&serde_json::to_vec(&Down::Now(many)).unwrap()) else { panic!() };
        assert_eq!((m.next.len(), m.at), (NEXT, -2.0));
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
        let m = Moment { turn: 1, song: Some(song(1)), at: 10.0, when: t, playing: true, loads: false, next: vec![] };
        let later = |ms: u64, at: f64| Moment { at, when: t + Duration::from_millis(ms), ..m.clone() };
        assert!(!later(500, 10.5).is_news(&m));
        assert!(later(1000, 11.0).is_news(&m));
        assert!(later(500, 90.0).is_news(&m), "a jump");
        assert!(Moment { playing: false, ..later(100, 10.1) }.is_news(&m));
        assert!(Moment { turn: 2, ..later(100, 10.1) }.is_news(&m));
        assert_eq!(Moment { playing: false, ..m.clone() }.place(t + Duration::from_secs(9)), 10.0);
    }

    /// What came of three minutes: how far apart at the end, jumps, seconds without sound, and whether it was enough.
    struct Ran {
        off: f64,
        jumps: usize,
        silent: f64,
        enough: bool,
    }

    /// A player whose jumps come as `late` as this says for each, and that can change its speed or not.
    fn run(late: impl Fn(usize) -> f64, can: bool, start: f64) -> Ran {
        let (mut k, mut at, mut want, mut pace, mut stuck) = (Keeper::default(), start, 50.0, 1.0, 0.0);
        let mut r = Ran { off: 0.0, jumps: 0, silent: 0.0, enough: false };
        for i in 0..18_000 {
            want += 0.01;
            if stuck > 0.0 { (stuck, r.silent) = (stuck - 0.01, r.silent + 0.01) } else { at += 0.01 * pace }
            match k.step(want, at, i as f64 * 10.0) {
                Move::Jump(to) => {
                    // Later than nothing: it is silent for so long. Before it: it goes on too far ahead.
                    let l = late(r.jumps);
                    (at, stuck) = (to - l.min(0.0), l.max(0.0));
                    r.jumps += 1;
                }
                Move::Enough => r.enough = true,
                Move::Stay => {}
            }
            if can {
                pace = k.pace();
            }
        }
        r.off = at - want;
        r
    }

    #[test]
    fn it_stays_together_with_few_jumps() {
        for late in [-1.0, 0.0, 0.1, 0.2, 0.5, 1.2, 1.8, 2.5, 4.0, 6.0] {
            for start in [0.0, 49.5, 80.0] {
                for can in [false, true] {
                    let r = run(|_| late, can, start);
                    assert!(r.off.abs() <= if can { NEAR } else { FAR } && (1..=2).contains(&r.jumps) && !r.enough, "late {late} from {start}, speed {can}: {} after {}", r.off, r.jumps);
                }
            }
        }
        assert_eq!(run(|_| 0.0, false, 50.2).jumps, 0, "near enough without a jump");
    }

    /// Measured places are up to 10 ms beside the truth. Once it is near, the speed stays alone.
    #[test]
    fn a_small_gap_closes_without_a_jump_and_without_hunting() {
        for start in [0.2, -0.2, 0.29, 0.05, 0.0] {
            let (mut k, mut r, mut off, mut near, mut turns) = (Keeper::default(), Dice(5), start, 0.0, Vec::new());
            for i in 0..20_000 {
                let (t, was) = (i as f64 * 30.0, k.pace());
                let noise = r.up_to(2001) as f64 / 100_000.0 - 0.01;
                assert_eq!(k.step(50.0 + t / 1000.0, 50.0 + t / 1000.0 + off + noise, t), Move::Stay, "no jump");
                assert!((0.98..=1.02).contains(&k.pace()));
                off += (k.pace() - 1.0) * 0.03;
                if off.abs() > 0.05 {
                    near = t;
                }
                if (was == 1.0) != (k.pace() == 1.0) {
                    turns.push(t);
                }
            }
            assert!(near < 13_000.0 && off.abs() < 0.015 && k.pace() == 1.0, "{start}: {off}, {near}");
            assert!(turns.len() <= 2 && turns.iter().all(|t| *t < 30_000.0), "{start}: {turns:?}");
        }
    }

    #[test]
    fn jumps_that_lead_nowhere_come_to_an_end() {
        // Every jump takes another time, from 0.2 to 6 seconds.
        let r = run(|i| [2.0, 6.0, 0.2, 5.0, 1.0, 4.0][i % 6], false, 0.0);
        assert!(r.enough && r.jumps == 3 && r.silent < 9.0, "{} jumps, {} s silent", r.jumps, r.silent);
        // The next song is tried again, and a room that goes elsewhere isn't a failed jump.
        let mut k = Keeper { enough: true, wrong: 3, ..Keeper::default() };
        k.again(0.0);
        assert_eq!((k.step(50.0, 10.0, 0.0), k.step(50.1, 10.1, 100.0)), (Move::Stay, Move::Jump(50.1)), "once it is heard");
        let (mut want, mut jumps) = (50.1, 0);
        for i in 1..20 {
            want += 100.0;
            jumps += matches!(k.step(want, i as f64, 100.0 + i as f64 * 1500.0), Move::Jump(_)) as u32;
            assert!(!k.enough);
        }
        assert!(jumps <= 10, "{jumps} jumps in 30 s");
    }

    #[test]
    fn what_cannot_be_seen_is_left_out_and_equal_names_are_marked() {
        for s in ["\u{3164}", "\u{2800}\u{2800}", "\u{115f}\u{1160}", "\u{ffa0}", "\u{fe0f}", "\u{200d}\u{301}", " \u{3000}\u{34f} "] {
            assert_eq!(name(s), "", "{s:?}");
        }
        assert_eq!(name("B\u{3164}o\u{2800}"), "Bo");
        let all = ["Ana".to_string(), "Bo".into(), "".into()];
        assert_eq!(another("Ana", &all), "Ana (2)");
        assert_eq!(another("a n\u{200d}a", &all), "a n\u{200d}a (2)");
        assert_eq!(another("Ana", &[all[0].clone(), "Ana (2)".into()]), "Ana (3)");
        assert_eq!(another("Ana (opened it)", &all), "Ana opened it");
        assert_eq!((another("", &all), another("Cy", &all)), (String::new(), "Cy".into()));
        // The number stays when it is read by the others.
        let long = "x".repeat(24);
        let two = another(&long, &[long.clone()]);
        assert!(two.ends_with("(2)") && name(&two) == two, "{two}");
    }

    /// A panic in any thread would end the program.
    #[test]
    fn no_message_makes_it_stumble() {
        let n = Now { turn: 7, song: Some(song(1)), at: 1.5, when: 2.5, playing: true, loads: false, next: vec![song(2), Song { at: At::Elsewhere, id: String::new(), ..song(3) }] };
        let down: Vec<Vec<u8>> = [Down::Now(n), Down::People(vec!["Ana".into(), "Bo 夜".into()], 1), Down::Pong(1.0, 2.0), Down::Full, Down::Bye, Down::Enough].iter().map(|d| write(d, MAX_DOWN).unwrap()).collect();
        let up: Vec<Vec<u8>> = [Up::Hello("Bo".into()), Up::Ping(3.0), Up::Add(song(4)), Up::Bye].iter().map(|u| write(u, MAX_UP).unwrap()).collect();
        let (mut r, mut clock, mut good) = (Dice(11), Clock::default(), [0, 0]);
        let now = Instant::now();
        for i in 0..200_000 {
            let b = &down[r.up_to(down.len())];
            if let Some(d) = read_down(&r.change(b)) {
                good[0] += 1;
                match d {
                    Down::Now(n) => {
                        let m = Moment { turn: n.turn, song: n.song, at: n.at, when: now, playing: n.playing, loads: n.loads, next: n.next };
                        assert!(m.place(now).is_finite() && m.next.len() <= NEXT);
                        m.song.iter().chain(&m.next).for_each(|s| _ = s.track());
                    }
                    Down::People(v, you) => assert!(you < v.len() && v.iter().all(|n| *n == name(n))),
                    Down::Pong(a, b) => clock.heard(a, b, i as f64),
                    _ => {}
                }
                assert!(clock.ahead().is_none_or(|a| !a.is_nan()));
            }
            let b = &up[r.up_to(up.len())];
            good[1] += read_up(&r.change(b)).is_some() as u32;
        }
        assert!(good.iter().all(|g| (1000..190_000).contains(g)), "both kinds have to come up: {good:?}");
    }
}
