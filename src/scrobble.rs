//! Sends the songs that were played to ListenBrainz and Last.fm, once the user signed in there. Until then nothing here runs.
//! Only title, artist, album, length and the time the song began are sent. Logins and songs that wait are kept in one file that only this Windows user can read.
//! Nothing here writes to the log, and what a service answers is never repeated in a message.
use crate::{net, store, win};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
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
/// More than any answer needs.
const MAX_ANSWER: u64 = 64 * 1024;
/// How long the user may take in the browser.
const SIGN_IN: Duration = Duration::from_secs(900);
const BUSY: &str = "Another TermiPlay window is busy with the songs to send. Try again.";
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
    /// When it began, in seconds since 1970.
    pub began: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    /// Tell what is kept.
    Look,
    Heard(Play),
    Private(bool),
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
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    private: bool,
    logins: [Option<Login>; 2],
    plays: Vec<Waiting>,
}

impl Kept {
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

    fn add(&mut self, p: &Play) {
        let to = self.logins.each_ref().map(|l| l.is_some());
        let (title, artist) = (clean(&p.title), clean(p.artist.strip_suffix(" - Topic").unwrap_or(&p.artist)));
        // Both services want a title and an artist.
        if self.private || to == [false; 2] || title.is_empty() || artist.is_empty() {
            return;
        }
        let mut n = [0; 8];
        let _ = getrandom::fill(&mut n);
        self.plays.push(Waiting { n: u64::from_le_bytes(n), title, artist, album: clean(&p.album), secs: p.secs, began: p.began, to });
        let over = self.plays.len().saturating_sub(MOST);
        self.plays.drain(..over);
    }
}

/// Titles can come from anybody, also from others in a room.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(LONG).collect::<String>().trim().into()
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
fn ask(url: &str, token: Option<&str>, body: Option<(&str, String)>) -> Result<Answer, String> {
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
    let whole = r.body_mut().as_reader().take(MAX_ANSWER + 1).read_to_end(&mut b).is_ok() && b.len() as u64 <= MAX_ANSWER;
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
            name: "scrobble".into(),
            // ListenBrainz asks for no more than one call in a second.
            pause: [Duration::from_millis(1100), Duration::from_secs(5)],
            open: Arc::new(|url| if !cfg!(test) { win::open_page(url) }),
        }
    }

    // ---- the file ----

    fn read(&self) -> Result<Kept, String> {
        for _ in 0..5 {
            match std::fs::read(&self.file) {
                Ok(b) => {
                    let k = win::unlock(&b).and_then(|b| serde_json::from_slice(&b).ok());
                    // One that can't be read, perhaps of a later version, is put aside and not written over.
                    return match k {
                        Some(k) => Ok(k),
                        None if store::aside(&self.file) => Ok(Kept::default()),
                        None => Err(BUSY.into()),
                    };
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Kept::default()),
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
        let empty = !k.private && k.plays.is_empty() && k.logins.iter().all(Option::is_none);
        let locked = if empty { Vec::new() } else { win::lock(text).ok_or("Windows couldn't protect the login, so it isn't kept.")? };
        let mut r = Ok(());
        for _ in 0..10 {
            r = if empty { std::fs::remove_file(&self.file).map_err(|_| "The login couldn't be deleted, because another program uses the file. Try again.".into()) } else { store::replace(&self.file, &locked) };
            if r.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        r
    }

    /// Keep a login, unless signing in was stopped. Songs that wait for somebody else are forgotten.
    fn keep(&self, s: Site, login: Login, stop: &AtomicBool) -> Result<State, String> {
        let (kept, state) = self.change(|k| {
            if stop.load(SeqCst) {
                return false;
            }
            let was = k.logins[s as usize].replace(login);
            if was.map(|l| l.name) != k.logins[s as usize].as_ref().map(|l| l.name.clone()) {
                k.done(s, |_| true);
            }
            true
        })?;
        if kept { Ok(state) } else { Err("Stopped.".into()) }
    }

    fn sign_out(&self, s: Site) -> Result<State, String> {
        Ok(self.change(|k| {
            k.logins[s as usize] = None;
            k.done(s, |_| true);
        })?.1)
    }

    // ---- signing in ----

    fn token(&self, token: &str) -> Result<Login, String> {
        check(Site::ListenBrainz, token)?;
        let a = ask(&format!("{}/1/validate-token", self.brainz), Some(token), None)?;
        if a.status == 401 || a.body["valid"] == false {
            return Err("ListenBrainz doesn't know this token. Copy it again from its page.".into());
        }
        let name = a.body["user_name"].as_str().map(clean).filter(|n| !n.is_empty() && a.status == 200 && a.body["valid"] == true).ok_or(ODD)?;
        Ok(Login { name, token: token.into(), key: String::new(), secret: String::new(), refused: false })
    }

    fn call(&self, method: &str, key: &str, secret: &str, more: impl IntoIterator<Item = (String, String)>) -> Result<Answer, String> {
        let fields = [("method".into(), method.into()), ("api_key".into(), key.into())].into_iter().chain(more).collect();
        ask(&self.last, None, Some(("application/x-www-form-urlencoded", signed(fields, secret))))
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
                (None, Some(name), Some(session)) if !name.is_empty() => return Ok(Login { name, token: session.into(), key: key.into(), secret: secret.into(), refused: false }),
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
                match ask(&format!("{}/1/submit-listens", self.brainz), Some(&l.token), Some(("application/json", body.to_string()))) {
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
                    None if a.status == 200 && a.body["scrobbles"].is_object() => Fate::Taken,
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
            // Whoever never signed in has no file, and then nothing happens.
            Order::Look | Order::Heard(_) if !self.place.file.exists() => {}
            o => {
                if let Order::Out(s) = o {
                    self.stop(s);
                }
                let (place, wake) = (self.place.clone(), self.wake.clone());
                let tx = self.orders.get_or_insert_with(|| {
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        for o in rx {
                            let r = match &o {
                                Order::Heard(p) => place.change(|k| k.add(p)),
                                Order::Private(on) => place.change(|k| k.private = *on),
                                Order::Out(s) => place.sign_out(*s).map(|s| ((), s)),
                                _ => place.change(|_| ()),
                            };
                            match r {
                                Ok((_, state)) => {
                                    let waits = state.waiting != [0; 2];
                                    tell(News::State(state));
                                    if waits {
                                        rouse(&wake, &place, &tell, None);
                                    }
                                }
                                Err(e) => tell(News::Trouble(e)),
                            }
                        }
                    });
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
            // After a stop the page shows something else already.
            if stop.load(SeqCst) {
                return;
            }
            match r {
                Ok(state) => {
                    tell(News::State(state));
                    tell(News::In(s));
                    rouse(&wake, &place, &tell, Some(s));
                }
                Err(e) => tell(News::Failed(s, e)),
            }
        });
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
mod tests;
