//! Sends the songs that were played to ListenBrainz and Last.fm, once the user signed in there. Until then nothing here runs.
//! Only title, artist, album, length and the time the song began are sent. Logins and songs that wait are kept in one file that only this Windows user can read.
//! Nothing here writes to the log, and what a service answers is never repeated in a message.
use crate::model::{Service, Track};
use crate::{net, store, win};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// Songs that wait for a connection. The oldest go first when there are more.
pub const MOST: usize = 1000;
/// Songs sent together. Last.fm takes no more at once.
const GROUP: usize = 50;
/// Letters of a title, an artist or an album.
const LONG: usize = 200;
/// More than any answer needs; the one about 50 songs repeats all their names.
const MAX_ANSWER: u64 = 64 * 1024;
const MAX_SONGS: u64 = 1024 * 1024;
/// The form of the file. One with a higher number is never changed.
const VERSION: u64 = 1;
const DAY: u64 = 24 * 60 * 60;
/// Times in which private was on are kept for so long, and a song that took longer isn't sent.
const KEEP: u64 = 8 * DAY;
const PERIODS: usize = 100;
/// What couldn't be written is tried again after this time.
const RETRY: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(10) };
/// Stretches in which one song was heard.
const SPANS: usize = 32;
/// How long the user may take in the browser.
const SIGN_IN: Duration = Duration::from_secs(900);
const BUSY: &str = "Another TermiPlay window is busy with the songs to send. Try again.";
const NEWER: &str = "The logins for ListenBrainz and Last.fm were kept by a newer TermiPlay, so this one doesn't send songs. Update it with: termi-play update";
const DAMAGED: &str = "The logins for ListenBrainz and Last.fm were damaged, so you are signed out there. Press i to sign in again. Signing out later also deletes the damaged file.";
const ODD: &str = "The answer couldn't be understood. Try again later.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Site {
    ListenBrainz,
    LastFm,
}

impl Site {
    pub const ALL: [Site; 2] = [Site::ListenBrainz, Site::LastFm];

    pub fn name(self) -> &'static str {
        ["ListenBrainz", "Last.fm"][self as usize]
    }

    /// Where the user finds the token, or makes the key.
    pub fn page(self) -> &'static str {
        ["https://listenbrainz.org/settings/", "https://www.last.fm/api/account/create"][self as usize]
    }
}

/// Something that never shows up in a message, not even by mistake.
#[derive(Clone, PartialEq)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Secret")
    }
}

/// A song that was heard long enough.
#[derive(Clone, PartialEq, Debug)]
pub struct Play {
    pub title: String,
    pub artist: String,
    /// Empty when unknown.
    pub album: String,
    /// 0 when unknown.
    pub secs: u32,
    /// From when to when it was heard, in seconds since 1970, the earliest first.
    pub spans: Vec<(u64, u64)>,
}

/// How much of a song was heard. It stays with the song through a break, a room or a restart of the program.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Listen {
    pub service: Service,
    pub id: Arc<str>,
    /// Seconds of the song, without what was repeated.
    pub heard: f64,
    /// It was handed over and counts only once, or it was forgotten and is never sent.
    pub sent: bool,
    pub spans: Vec<(u64, u64)>,
}

impl Listen {
    pub fn new(t: &Track) -> Listen {
        Listen { service: t.service, id: t.id.clone(), heard: 0.0, sent: false, spans: Vec::new() }
    }

    /// Nothing about when or how long stays, only that it isn't sent.
    pub fn forget(&mut self) {
        (self.heard, self.sent, self.spans) = (0.0, true, Vec::new());
    }

    pub fn of(&self, t: &Track) -> bool {
        self.service == t.service && self.id == t.id
    }

    /// It was heard in the last `secs` seconds.
    pub fn now(&mut self, clock: u64, secs: f64) {
        let from = clock.saturating_sub(secs as u64);
        let full = self.spans.len() >= SPANS;
        match self.spans.last_mut() {
            // When there are too many, the time between two counts as heard too: then rather a song too few is sent.
            Some(s) if clock >= s.1 && (s.1 + 2 >= from || full) => s.1 = clock,
            _ => self.spans.push((from, clock)),
        }
        self.spans.truncate(SPANS);
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    /// Tell what is kept.
    Look,
    Heard(Play),
    /// Private was switched on or off at this second.
    Private(bool, u64),
    /// Sign in to ListenBrainz with this token.
    Token(Secret),
    /// Sign in to Last.fm with this key and its secret.
    Key(String, Secret),
    /// Give up signing in.
    Stop(Site),
    Out(Site),
    Page(Site),
}

/// What the page shows.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct State {
    /// Who is signed in, for each service.
    pub names: [Option<String>; 2],
    /// The service doesn't accept the login any more.
    pub refused: [bool; 2],
    pub waiting: [usize; 2],
    pub private: bool,
}

pub enum News {
    State(State),
    In(Site),
    Failed(Site, String),
    /// Said once, when it happens.
    Refused(Site),
    Trouble(String),
}

// ---- what is kept ----

#[derive(Clone, Serialize, Deserialize)]
struct Login {
    name: String,
    /// ListenBrainz' token, or the session of Last.fm.
    token: String,
    /// Last.fm's key and secret of the user's own.
    #[serde(default)]
    key: String,
    #[serde(default)]
    secret: String,
    #[serde(default)]
    refused: bool,
    /// Songs that began before the sign-in aren't sent.
    #[serde(default)]
    since: u64,
    /// What a later version keeps here.
    #[serde(flatten)]
    more: Map<String, Value>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Waiting {
    /// A random number, to find it again.
    n: u64,
    title: String,
    artist: String,
    #[serde(default)]
    album: String,
    #[serde(default)]
    secs: u32,
    began: u64,
    /// Which services still have to get it.
    to: [bool; 2],
    #[serde(flatten)]
    more: Map<String, Value>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    version: u64,
    /// On now, and since when; then from when to when it was on before.
    private: bool,
    since: u64,
    periods: Vec<(u64, u64)>,
    logins: [Option<Login>; 2],
    plays: Vec<Waiting>,
    #[serde(flatten)]
    more: Map<String, Value>,
}

/// Whose logins these are: a name, and when it signed in.
type Who = [Option<(String, u64)>; 2];

impl Kept {
    fn who(&self) -> Who {
        self.logins.each_ref().map(|l| l.as_ref().map(|l| (l.name.clone(), l.since)))
    }

    fn state(&self) -> State {
        State {
            names: self.logins.each_ref().map(|l| l.as_ref().map(|l| l.name.clone())),
            refused: self.logins.each_ref().map(|l| l.as_ref().is_some_and(|l| l.refused)),
            waiting: [0, 1].map(|i| self.plays.iter().filter(|p| p.to[i]).count()),
            private: self.private,
        }
    }

    /// This service needn't get these any more.
    fn done(&mut self, s: Site, which: impl Fn(&Waiting) -> bool) {
        self.plays.iter_mut().filter(|p| which(p)).for_each(|p| p.to[s as usize] = false);
        self.plays.retain(|p| p.to != [false; 2]);
    }

    /// Every window tells its switch here, and every song is compared with all of them.
    fn switch(&mut self, on: bool, at: u64) {
        if on == self.private || self.logins.iter().all(Option::is_none) {
            return;
        }
        if on {
            self.since = at;
        } else {
            // A clock may have been set back in between.
            self.periods.push((self.since.min(at), self.since.max(at)));
            self.periods.retain(|p| p.1 + KEEP >= at);
            while self.periods.len() > PERIODS {
                // Rather a song too few is sent.
                let first = self.periods.remove(0);
                self.periods[0] = (first.0.min(self.periods[0].0), first.1.max(self.periods[0].1));
            }
        }
        self.private = on;
    }

    /// Whether some of this was heard in private.
    fn secret(&self, spans: &[(u64, u64)]) -> bool {
        self.private || self.periods.iter().any(|p| spans.iter().any(|s| s.0 <= p.1 && p.0 <= s.1))
    }

    /// What couldn't be written at once comes with the logins of that time, as far as they were known.
    fn take(&mut self, o: &Order, then: Option<&Who>) {
        let now = self.who();
        match o {
            Order::Heard(p) => self.add_for(p, then),
            // Nobody switches off what somebody else switched on.
            Order::Private(false, _) if then.is_some_and(|t| !(0..2).any(|i| t[i].is_some() && t[i] == now[i])) => {}
            Order::Private(on, at) => self.switch(*on, *at),
            _ => {}
        }
    }

    #[cfg(test)]
    fn add(&mut self, p: &Play) {
        self.add_for(p, None);
    }

    fn add_for(&mut self, p: &Play, then: Option<&Who>) {
        let (Some(began), Some(end)) = (p.spans.first().map(|s| s.0), p.spans.last().map(|s| s.1)) else { return };
        if self.secret(&p.spans) || began + KEEP - DAY < end {
            return;
        }
        let (who, clock) = (self.who(), seconds());
        let to = [0, 1].map(|i| who[i].as_ref().is_some_and(|w| {
            let known = then.map(|t| &t[i]);
            // A sign-in that is still to come only means that the clock was set back. For a song that waited that holds only if the login is surely the same.
            known.is_none_or(|k| k.is_none() || *k == who[i]) && (w.1 <= began || (w.1 > clock && known != Some(&None)))
        }));
        let (title, artist) = (clean(&p.title), clean(p.artist.strip_suffix(" - Topic").unwrap_or(&p.artist)));
        // Both services want a title and an artist.
        if to == [false; 2] || title.is_empty() || artist.is_empty() {
            return;
        }
        let mut n = [0; 8];
        let _ = getrandom::fill(&mut n);
        self.plays.push(Waiting { n: u64::from_le_bytes(n), title, artist, album: clean(&p.album), secs: p.secs, began, to, more: Map::new() });
        let over = self.plays.len().saturating_sub(MOST);
        self.plays.drain(..over);
    }
}

/// Titles can come from anybody, also from others in a room.
fn clean(s: &str) -> String {
    crate::local::clean(s).chars().take(LONG).collect::<String>().trim().into()
}

/// A right that only one thread among all TermiPlay windows has at a time. It stays on the thread that took it, as Windows wants.
struct Turn(HANDLE);

impl Turn {
    /// None when somebody else keeps it for longer than `wait`.
    fn take(name: &str, wait: Duration) -> Option<Turn> {
        let wide: Vec<u16> = format!("Local\\termi-play-{name}").encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in a zero and outlives the call; the handle is closed once, here or in drop.
        let h = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        // Abandoned means that a window ended in the middle; what is kept is read afresh anyway.
        if h.is_null() || !matches!(unsafe { WaitForSingleObject(h, wait.as_millis() as u32) }, WAIT_OBJECT_0 | WAIT_ABANDONED) {
            if !h.is_null() {
                unsafe { CloseHandle(h) };
            }
            return None;
        }
        Some(Turn(h))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: taken by this thread; a raw handle keeps Turn from moving to another.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

// ---- talking to the services ----

struct Answer {
    status: u16,
    /// Seconds the service asks to wait.
    wait: Option<u64>,
    body: Value,
}

/// What became of songs that were sent.
#[derive(Debug, PartialEq)]
enum Fate {
    Taken,
    /// Something is wrong with them, and sending them again wouldn't help.
    Bad,
    /// The login isn't accepted.
    Login,
    /// Another time; perhaps after so many seconds.
    Later(Option<u64>),
}

/// Send something, only over https and never on to another address.
fn ask(url: &str, token: Option<&str>, body: Option<(&str, String)>, most: u64) -> Result<Answer, String> {
    let auth = token.map(|t| format!("Token {t}"));
    let r = match body {
        Some((kind, body)) => {
            let mut r = net::agent().post(url).header("content-type", kind);
            if let Some(a) = auth {
                r = r.header("authorization", a);
            }
            r.config().https_only(!cfg!(test)).max_redirects(0).max_redirects_will_error(false).build().send(body)
        }
        None => {
            let mut r = net::agent().get(url);
            if let Some(a) = auth {
                r = r.header("authorization", a);
            }
            r.config().https_only(!cfg!(test)).max_redirects(0).max_redirects_will_error(false).build().call()
        }
    };
    let mut r = r.map_err(|e| net::plain(&e))?;
    let wait = ["retry-after", "x-ratelimit-reset-in"].iter().find_map(|h| r.headers().get(*h)?.to_str().ok()?.trim().parse().ok());
    let mut b = Vec::new();
    let whole = r.body_mut().as_reader().take(most + 1).read_to_end(&mut b).is_ok() && b.len() as u64 <= most;
    Ok(Answer { status: r.status().as_u16(), wait, body: if whole { serde_json::from_slice(&b).unwrap_or_default() } else { Value::Null } })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// Last.fm signs its calls with MD5 (RFC 1321). It protects nothing else here.
fn md5(data: &[u8]) -> [u8; 16] {
    const TURNS: [[u32; 4]; 4] = [[7, 12, 17, 22], [5, 9, 14, 20], [4, 11, 16, 23], [6, 10, 15, 21]];
    let mut all = data.to_vec();
    all.push(0x80);
    all.resize(all.len().next_multiple_of(64) + if all.len() % 64 > 56 || all.len() % 64 == 0 { 64 } else { 0 }, 0);
    let end = all.len() - 8;
    all[end..].copy_from_slice(&(data.len() as u64 * 8).to_le_bytes());
    let mut sum = [0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in all.chunks_exact(64) {
        let word = |i: usize| u32::from_le_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        let [mut a, mut b, mut c, mut d] = sum;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), 7 * i % 16),
            };
            let k = (((i + 1) as f64).sin().abs() * 4294967296.0) as u32;
            let n = b.wrapping_add(a.wrapping_add(f).wrapping_add(k).wrapping_add(word(g)).rotate_left(TURNS[i / 16][i % 4]));
            (a, d, c, b) = (d, c, b, n);
        }
        for (s, v) in sum.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut o = [0; 16];
    sum.iter().enumerate().for_each(|(i, s)| o[i * 4..i * 4 + 4].copy_from_slice(&s.to_le_bytes()));
    o
}

/// The body of a call to Last.fm: every field by name, each name with its value, then the secret; that gives the signature. `format` doesn't count.
fn signed(mut fields: BTreeMap<String, String>, secret: &str) -> String {
    let all: String = fields.iter().map(|(k, v)| format!("{k}{v}")).collect();
    fields.insert("api_sig".into(), hex(&md5((all + secret).as_bytes())));
    fields.insert("format".into(), "json".into());
    let escape = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    fields.iter().map(|(k, v)| format!("{}={}", escape(k), escape(v))).collect::<Vec<_>>().join("&")
}

/// Tokens, keys and sessions go into headers and addresses, so nothing else may be in them.
fn plain(s: &str) -> bool {
    (8..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether this looks like ListenBrainz' token, or like a key or secret of Last.fm.
pub fn check(s: Site, text: &str) -> Result<(), String> {
    match s {
        Site::ListenBrainz if !plain(text) => Err("That isn't a token of ListenBrainz. It is made of letters, digits and dashes.".into()),
        Site::LastFm if text.len() != 32 || !text.bytes().all(|b| b.is_ascii_hexdigit()) => Err("That isn't right. Last.fm's key and secret have 32 characters each, from 0 to 9 and a to f.".into()),
        _ => Ok(()),
    }
}

/// The number of an error of Last.fm, which can come with any status.
fn error(a: &Answer) -> Option<u64> {
    let e = &a.body["error"];
    e.as_u64().or_else(|| e.as_str()?.parse().ok())
}

/// Where the services are and where things are kept. Tests put a small server and a file of their own here.
#[derive(Clone)]
struct Place {
    brainz: String,
    last: String,
    allow: String,
    file: PathBuf,
    /// A damaged file was put aside, and that wasn't said yet.
    hurt: Arc<AtomicBool>,
    /// For the turns among windows.
    name: String,
    /// Between two calls, and between two looks whether the user has agreed.
    pause: [Duration; 2],
    open: Arc<dyn Fn(&str) + Send + Sync>,
}

impl Place {
    fn real() -> Place {
        // A test that comes here by mistake reaches nobody.
        let at = |s: &str| if cfg!(test) { "http://127.0.0.1:9".to_string() } else { s.into() };
        Place {
            brainz: at("https://api.listenbrainz.org"),
            last: at("https://ws.audioscrobbler.com/2.0/"),
            allow: at("https://www.last.fm/api/auth/"),
            file: store::data_dir().join("scrobble.login"),
            hurt: Arc::default(),
            name: "scrobble".into(),
            // ListenBrainz asks for no more than one call in a second.
            pause: [Duration::from_millis(1100), Duration::from_secs(5)],
            open: Arc::new(|url| if !cfg!(test) { win::open_page(url) }),
        }
    }

    // ---- the file ----

    fn read(&self) -> Result<Kept, String> {
        let new = || Kept { version: VERSION, ..Kept::default() };
        for _ in 0..5 {
            match std::fs::read(&self.file) {
                Ok(b) => {
                    let v: Option<Value> = win::unlock(&b).and_then(|b| serde_json::from_slice(&b).ok());
                    if v.as_ref().is_some_and(|v| v["version"].as_u64().is_some_and(|n| n > VERSION)) {
                        return Err(NEWER.into());
                    }
                    return match v.and_then(|v| serde_json::from_value(v).ok()) {
                        Some(k) => Ok(Kept { version: VERSION, ..k }),
                        None if store::aside(&self.file) => {
                            self.hurt.store(true, SeqCst);
                            Ok(new())
                        }
                        None => Err(BUSY.into()),
                    };
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(new()),
                // A virus scanner may hold it for a moment.
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        Err(BUSY.into())
    }

    /// Look at what is kept or change it, one thread of all windows at a time.
    fn change<T>(&self, f: impl FnOnce(&mut Kept) -> T) -> Result<(T, State), String> {
        let _turn = Turn::take(&self.name, Duration::from_secs(5)).ok_or(BUSY)?;
        let mut k = self.read()?;
        let text = |k: &Kept| serde_json::to_vec(k).map_err(|e| e.to_string());
        let was = text(&k)?;
        let o = f(&mut k);
        let now = text(&k)?;
        if now != was {
            self.write(&k, &now)?;
        }
        Ok((o, k.state()))
    }

    fn write(&self, k: &Kept, text: &[u8]) -> Result<(), String> {
        // Without a login there is nothing to keep, and nothing to be private about.
        let empty = k.logins.iter().all(Option::is_none);
        let locked = if empty { Vec::new() } else { win::lock(text).ok_or("Windows couldn't protect the login, so it isn't kept.")? };
        let mut r = Ok(());
        for _ in 0..10 {
            r = if empty { std::fs::remove_file(&self.file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|_| "The login couldn't be deleted, because another program uses the file. Try again.".into()) } else { store::replace(&self.file, &locked) };
            if r.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        r
    }

    /// Keep a login, unless signing in was stopped. Songs that wait for somebody else are forgotten.
    fn keep(&self, s: Site, mut login: Login, stop: &AtomicBool) -> Result<State, String> {
        let (kept, state) = self.change(|k| {
            if stop.load(SeqCst) {
                return false;
            }
            match k.logins[s as usize].take().filter(|l| l.name == login.name) {
                Some(was) => login.since = was.since,
                None => k.done(s, |_| true),
            }
            k.logins[s as usize] = Some(login);
            true
        })?;
        if kept { Ok(state) } else { Err("Stopped.".into()) }
    }

    /// Also says when something else with a login couldn't be deleted.
    fn sign_out(&self, s: Site) -> Result<(State, Option<String>), String> {
        let state = self.change(|k| {
            k.logins[s as usize] = None;
            k.done(s, |_| true);
        })?.1;
        Ok((state, self.sweep().err()))
    }

    /// A damaged file and one that was never finished can hold a login too.
    fn sweep(&self) -> Result<(), String> {
        let _turn = Turn::take(&self.name, Duration::from_secs(5)).ok_or(BUSY)?;
        self.hurt.store(false, SeqCst);
        let (Some(dir), Some(stem)) = (self.file.parent(), self.file.file_stem().and_then(|s| s.to_str())) else { return Ok(()) };
        let ours = ["damaged", "new"].map(|e| format!("{stem}.{e}"));
        let mut left = true;
        for _ in 0..10 {
            left = false;
            for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if f.file_name().to_str().is_some_and(|n| ours.iter().any(|o| n.starts_with(o.as_str()))) {
                    left |= std::fs::remove_file(f.path()).is_err();
                }
            }
            if !left {
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        if left { Err("You are signed out, but a damaged file with a login couldn't be deleted. Close other programs, then sign in and out once more.".into()) } else { Ok(()) }
    }

    /// A damaged file is told once.
    fn told(&self, tell: &dyn Fn(News)) {
        if self.hurt.swap(false, SeqCst) {
            tell(News::Trouble(DAMAGED.into()));
        }
    }

    // ---- signing in ----

    fn token(&self, token: &str) -> Result<Login, String> {
        check(Site::ListenBrainz, token)?;
        let a = ask(&format!("{}/1/validate-token", self.brainz), Some(token), None, MAX_ANSWER)?;
        if a.status == 401 || a.body["valid"] == false {
            return Err("ListenBrainz doesn't know this token. Copy it again from its page.".into());
        }
        let name = a.body["user_name"].as_str().map(clean).filter(|n| !n.is_empty() && a.status == 200 && a.body["valid"] == true).ok_or(ODD)?;
        Ok(Login { name, token: token.into(), key: String::new(), secret: String::new(), refused: false, since: seconds(), more: Map::new() })
    }

    fn call(&self, method: &str, key: &str, secret: &str, more: impl IntoIterator<Item = (String, String)>) -> Result<Answer, String> {
        let fields = [("method".into(), method.into()), ("api_key".into(), key.into())].into_iter().chain(more).collect();
        ask(&self.last, None, Some(("application/x-www-form-urlencoded", signed(fields, secret))), if method == "track.scrobble" { MAX_SONGS } else { MAX_ANSWER })
    }

    /// Ask for a token, let the user allow it in the browser, and trade it for a session.
    fn session(&self, key: &str, secret: &str, stop: &AtomicBool) -> Result<Login, String> {
        check(Site::LastFm, key).and(check(Site::LastFm, secret))?;
        let a = self.call("auth.getToken", key, secret, [])?;
        let token = match (error(&a), a.body["token"].as_str().filter(|t| plain(t))) {
            (Some(4 | 10 | 13 | 26), _) => return Err("Last.fm doesn't accept this key and secret. Copy both again.".into()),
            (None, Some(t)) => t.to_string(),
            _ => return Err(ODD.into()),
        };
        (self.open)(&format!("{}?api_key={key}&token={token}", self.allow));
        let end = Instant::now() + SIGN_IN;
        loop {
            let next = Instant::now() + self.pause[1];
            while Instant::now() < next {
                if stop.load(SeqCst) {
                    return Err("Stopped.".into());
                }
                std::thread::sleep(Duration::from_millis(50).min(self.pause[1]));
            }
            if Instant::now() > end {
                return Err("TermiPlay wasn't allowed in the browser in time. Try again.".into());
            }
            // A lost connection only means to look again.
            let Ok(a) = self.call("auth.getSession", key, secret, [("token".into(), token.clone())]) else { continue };
            let s = &a.body["session"];
            match (error(&a), s["name"].as_str().map(clean), s["key"].as_str().filter(|k| plain(k))) {
                (None, Some(name), Some(session)) if !name.is_empty() => return Ok(Login { name, token: session.into(), key: key.into(), secret: secret.into(), refused: false, since: seconds(), more: Map::new() }),
                // Not allowed yet, or Last.fm is busy.
                (Some(8 | 11 | 14 | 16 | 29), ..) => {}
                (None, ..) if a.status >= 500 || a.status == 429 => {}
                _ => return Err("Last.fm didn't finish the sign-in. Try again.".into()),
            }
        }
    }

    // ---- sending ----

    fn send(&self, s: Site, l: &Login, plays: &[Waiting]) -> Fate {
        match s {
            Site::ListenBrainz => {
                let listen = |p: &Waiting| {
                    let mut song = json!({"artist_name": p.artist, "track_name": p.title});
                    if !p.album.is_empty() {
                        song["release_name"] = p.album.clone().into();
                    }
                    if p.secs > 0 {
                        song["additional_info"] = json!({"duration": p.secs});
                    }
                    json!({"listened_at": p.began, "track_metadata": song})
                };
                let body = json!({"listen_type": if plays.len() == 1 { "single" } else { "import" }, "payload": plays.iter().map(listen).collect::<Vec<_>>()});
                match ask(&format!("{}/1/submit-listens", self.brainz), Some(&l.token), Some(("application/json", body.to_string())), MAX_ANSWER) {
                    Err(_) => Fate::Later(None),
                    Ok(a) => match a.status {
                        200 => Fate::Taken,
                        400 | 413 => Fate::Bad,
                        401 => Fate::Login,
                        _ => Fate::Later(a.wait),
                    },
                }
            }
            Site::LastFm => {
                let mut f = vec![("sk".to_string(), l.token.clone())];
                for (i, p) in plays.iter().enumerate() {
                    f.extend([(format!("artist[{i}]"), p.artist.clone()), (format!("track[{i}]"), p.title.clone()), (format!("timestamp[{i}]"), p.began.to_string())]);
                    if !p.album.is_empty() {
                        f.push((format!("album[{i}]"), p.album.clone()));
                    }
                    if p.secs > 0 {
                        f.push((format!("duration[{i}]"), p.secs.to_string()));
                    }
                }
                let Ok(a) = self.call("track.scrobble", &l.key, &l.secret, f) else { return Fate::Later(None) };
                match error(&a) {
                    // Songs that Last.fm leaves out are in this answer too; they are done as well.
                    // So are they when the answer is cut or can't be read: an error would be short, and sending them again would never end.
                    None if a.status == 200 => Fate::Taken,
                    None | Some(2 | 3 | 8 | 11 | 16 | 29) => Fate::Later(a.wait),
                    Some(4 | 9 | 10 | 13 | 14 | 15 | 17 | 26) => Fate::Login,
                    Some(_) => Fate::Bad,
                }
            }
        }
    }

    /// Send what waits for this service. True when something is left for later.
    fn deliver(&self, s: Site, line: &mut Line, tell: &dyn Fn(News)) -> bool {
        let i = s as usize;
        // One window sends at a time, or both would send the same.
        let Some(_turn) = Turn::take(&format!("{}-send-{i}", self.name), Duration::ZERO) else {
            line.until = Some(Instant::now() + Duration::from_secs(30));
            return true;
        };
        // After a group was refused, its songs go one by one: only the wrong ones are dropped.
        let mut single = 0;
        loop {
            let most = if single > 0 { 1 } else { GROUP };
            let next = self.change(|k| {
                // What was sent is crossed out first, also when the file was in use before.
                k.done(s, |p| line.done.contains(&p.n));
                let l = k.logins[i].clone().filter(|l| !l.refused && !k.private)?;
                Some((l, k.plays.iter().filter(|p| p.to[i]).take(most).cloned().collect::<Vec<_>>()))
            });
            let (next, state) = match next {
                Ok(n) => n,
                Err(_) => {
                    line.until = Some(Instant::now() + Duration::from_secs(30));
                    return true;
                }
            };
            if !line.done.is_empty() {
                line.done.clear();
                tell(News::State(state));
            }
            let Some((login, plays)) = next.filter(|n| !n.1.is_empty()) else { return false };
            match self.send(s, &login, &plays) {
                Fate::Bad if plays.len() > 1 => single = plays.len(),
                Fate::Taken | Fate::Bad => {
                    line.fails = 0;
                    single = single.saturating_sub(1);
                    line.done = plays.iter().map(|p| p.n).collect();
                }
                Fate::Login => {
                    // Perhaps somebody signed in anew in the meantime.
                    let r = self.change(|k| k.logins[i].as_mut().filter(|l| l.token == login.token && !l.refused).map(|l| l.refused = true).is_some());
                    if let Ok((true, state)) = r {
                        tell(News::State(state));
                        tell(News::Refused(s));
                    }
                    return false;
                }
                Fate::Later(wait) => {
                    line.later(wait);
                    return true;
                }
            }
            std::thread::sleep(self.pause[0]);
        }
    }
}

fn seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// How sending to one service goes.
#[derive(Default)]
struct Line {
    /// Not before this.
    until: Option<Instant>,
    fails: u32,
    /// Sent, but not crossed out yet.
    done: Vec<u64>,
}

impl Line {
    /// A minute, then twice as long each time, up to half an hour; or as long as the service says, up to an hour.
    fn later(&mut self, wait: Option<u64>) {
        let own = (60u64 << self.fails.min(5)).min(1800);
        self.fails += 1;
        self.until = Some(Instant::now() + Duration::from_secs(own.max(wait.unwrap_or(0).min(3600))));
    }
}

type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// Takes orders from the main loop, which never waits for it. Without a login there are no threads.
pub struct Desk {
    place: Place,
    /// What is kept is read and changed in the order of the orders.
    orders: Option<Sender<Order>>,
    /// Wakes the thread that sends; with a service when somebody signed in there.
    wake: Arc<Mutex<Option<Sender<Option<Site>>>>>,
    /// Gives up the sign-in under way.
    stops: [Arc<AtomicBool>; 2],
}

impl Default for Desk {
    fn default() -> Self {
        Desk::at(Place::real())
    }
}

impl Desk {
    fn at(place: Place) -> Desk {
        Desk { place, orders: None, wake: Arc::default(), stops: Default::default() }
    }

    fn stop(&mut self, s: Site) -> Arc<AtomicBool> {
        self.stops[s as usize].store(true, SeqCst);
        self.stops[s as usize] = Arc::default();
        self.stops[s as usize].clone()
    }

    pub fn order(&mut self, o: Order, tell: impl Fn(News) + Send + Sync + 'static) {
        let tell: Tell = Arc::new(tell);
        match o {
            Order::Page(s) => (self.place.open)(s.page()),
            Order::Stop(s) => _ = self.stop(s),
            Order::Token(t) => self.sign_in(Site::ListenBrainz, tell, move |p, _| p.token(&t.0)),
            Order::Key(key, secret) => self.sign_in(Site::LastFm, tell, move |p, stop| p.session(&key, &secret.0, stop)),
            // Without a login there is no file. Another window may have signed out, so the page is told.
            Order::Look | Order::Heard(_) | Order::Private(..) if !self.place.file.exists() => tell(News::State(State::default())),
            o => {
                if let Order::Out(s) = o {
                    self.stop(s);
                }
                let (place, wake) = (self.place.clone(), self.wake.clone());
                let tx = self.orders.get_or_insert_with(|| {
                    let (tx, rx) = channel();
                    std::thread::spawn(move || keeper(&rx, &place, &wake, &tell));
                    tx
                });
                let _ = tx.send(o);
            }
        }
    }

    fn sign_in(&mut self, s: Site, tell: Tell, f: impl FnOnce(&Place, &AtomicBool) -> Result<Login, String> + Send + 'static) {
        let (stop, place, wake) = (self.stop(s), self.place.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let r = f(&place, &stop).and_then(|l| place.keep(s, l, &stop));
            place.told(&*tell);
            match r {
                Ok(state) => {
                    tell(News::State(state));
                    tell(News::In(s));
                    rouse(&wake, &place, &tell, Some(s));
                }
                // After a stop the page shows something else already. A login that was kept in the same moment is told all the same: the page signs out again.
                Err(_) if stop.load(SeqCst) => {}
                Err(e) => tell(News::Failed(s, e)),
            }
        });
    }
}

/// Writes down what the orders say, one after the other.
fn keeper(rx: &Receiver<Order>, place: &Place, wake: &Mutex<Option<Sender<Option<Site>>>>, tell: &Tell) {
    // Songs and switches that couldn't be written yet, in their order, and whose logins they belong to: a switch that got lost would send a private song.
    let mut late: Vec<(Order, Who)> = Vec::new();
    let mut who = Who::default();
    let mut said = None;
    loop {
        let o = if late.is_empty() { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(RETRY) };
        let o = match o {
            Ok(o) => o,
            Err(RecvTimeoutError::Timeout) => Order::Look,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let r = place.change(|k| {
            late.iter().for_each(|(o, w)| k.take(o, Some(w)));
            k.take(&o, None);
            k.who()
        });
        let r = r.map(|(w, state)| {
            late.clear();
            who = w;
            (state, None)
        });
        let r = match o {
            Order::Out(s) => {
                let r = place.sign_out(s);
                if r.is_ok() {
                    who[s as usize] = None;
                }
                r
            }
            _ => r,
        };
        place.told(&**tell);
        match r {
            Ok((state, left)) => {
                said = None;
                let waits = state.waiting != [0; 2];
                tell(News::State(state));
                if let Some(e) = left {
                    tell(News::Trouble(e));
                }
                if waits {
                    rouse(wake, place, tell, None);
                }
            }
            Err(e) => {
                let mut e = e;
                if e == NEWER {
                    // Trying again doesn't help, and nothing is sent.
                    late.clear();
                } else {
                    if let Order::Private(on, _) = o {
                        said = None;
                        e = format!("Private is {} here. It is saved as soon as the file is free.", if on { "on" } else { "off" });
                    }
                    if matches!(o, Order::Heard(_) | Order::Private(..)) {
                        late.push((o, who.clone()));
                    }
                    if late.len() > PERIODS {
                        // Songs are given up first.
                        let i = late.iter().position(|o| matches!(o.0, Order::Heard(_))).unwrap_or(0);
                        late.remove(i);
                    }
                }
                // The same isn't said with every song.
                if said.as_ref() != Some(&e) {
                    tell(News::Trouble(e.clone()));
                }
                said = Some(e);
            }
        }
    }
}

/// Wake the thread that sends. There is none until the first song waits.
fn rouse(wake: &Mutex<Option<Sender<Option<Site>>>>, place: &Place, tell: &Tell, s: Option<Site>) {
    let mut w = wake.lock().unwrap_or_else(|e| e.into_inner());
    let tx = w.get_or_insert_with(|| {
        let (tx, rx) = channel();
        let (place, tell) = (place.clone(), tell.clone());
        std::thread::spawn(move || {
            let mut lines: [Line; 2] = Default::default();
            let mut left = [false; 2];
            loop {
                let due = Site::ALL.iter().filter(|s| left[**s as usize]).filter_map(|s| lines[*s as usize].until).min();
                let first = match due {
                    Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                if matches!(first, Err(RecvTimeoutError::Disconnected)) {
                    return;
                }
                for s in first.into_iter().chain(rx.try_iter()).flatten() {
                    // Another login: what went wrong with the one before doesn't count.
                    (lines[s as usize].until, lines[s as usize].fails) = (None, 0);
                }
                let online = cfg!(test) || win::online();
                for s in Site::ALL {
                    let line = &mut lines[s as usize];
                    if line.until.is_some_and(|t| t > Instant::now()) {
                        left[s as usize] = true;
                    } else if !online {
                        line.until = Some(Instant::now() + Duration::from_secs(60));
                        left[s as usize] = true;
                    } else {
                        line.until = None;
                        left[s as usize] = place.deliver(s, line, &*tell);
                    }
                }
            }
        });
        tx
    });
    let _ = tx.send(s);
}

#[cfg(test)]
#[path = "scrobble_tests.rs"]
pub mod tests;
