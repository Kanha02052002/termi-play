//! Signing in to YouTube in the default browser. Chrome, Edge and Brave keep their saved logins locked to
//! themselves, so a separate window of the same browser opens with an empty profile. You sign in there and close it.
//! Then termi-play starts that browser once more without a window, asks for its YouTube login, and deletes the profile.
use crate::{store, win};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const PAGE: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";

pub enum Kind {
    /// Chrome and its relatives.
    Chrome(PathBuf),
    Firefox,
    Other(String),
}

fn kind(exe: PathBuf) -> Kind {
    let name = exe.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    match name.as_str() {
        "chrome" | "msedge" | "brave" | "vivaldi" | "chromium" => Kind::Chrome(exe),
        "firefox" => Kind::Firefox,
        _ => Kind::Other(name),
    }
}

pub fn default() -> Kind {
    win::default_browser().map_or(Kind::Other(String::new()), kind)
}

/// One text message to the browser, as a web socket frame.
fn frame(s: &str) -> Vec<u8> {
    let (b, mut o) = (s.as_bytes(), vec![0x81]);
    match b.len() {
        n if n < 126 => o.push(0x80 | n as u8),
        n if n < 65536 => {
            o.push(0x80 | 126);
            o.extend((n as u16).to_be_bytes());
        }
        n => {
            o.push(0x80 | 127);
            o.extend((n as u64).to_be_bytes());
        }
    }
    o.extend([0; 4]); // the mask; zeros leave the text as it is
    o.extend(b);
    o
}

/// The next whole text message.
fn message(r: &mut impl Read) -> std::io::Result<String> {
    let mut all = Vec::new();
    loop {
        let mut h = [0u8; 2];
        r.read_exact(&mut h)?;
        let len = match h[1] & 127 {
            126 => {
                let mut b = [0; 2];
                r.read_exact(&mut b)?;
                u16::from_be_bytes(b) as u64
            }
            127 => {
                let mut b = [0; 8];
                r.read_exact(&mut b)?;
                u64::from_be_bytes(b)
            }
            n => n as u64,
        };
        if len + all.len() as u64 > 8 << 20 {
            return Err(std::io::Error::other("too long"));
        }
        let mut body = vec![0; len as usize];
        r.read_exact(&mut body)?;
        match h[0] & 15 {
            0..=2 => all.extend(body),
            8 => return Err(std::io::Error::other("closed")),
            _ => continue,
        }
        if h[0] & 128 != 0 {
            return String::from_utf8(all).map_err(std::io::Error::other);
        }
    }
}

struct Talk(TcpStream);

impl Talk {
    fn new(port: u16, path: &str) -> std::io::Result<Talk> {
        let mut s = TcpStream::connect(("127.0.0.1", port))?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGVybWktcGxheS1sb2dpbg==\r\nSec-WebSocket-Version: 13\r\n\r\n")?;
        let (mut head, mut b) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") && head.len() < 4096 {
            s.read_exact(&mut b)?;
            head.push(b[0]);
        }
        if head.starts_with(b"HTTP/1.1 101") { Ok(Talk(s)) } else { Err(std::io::Error::other("refused")) }
    }
    fn ask(&mut self, method: &str) -> std::io::Result<Value> {
        self.0.write_all(&frame(&json!({"id": 1, "method": method}).to_string()))?;
        loop {
            let v: Value = serde_json::from_str(&message(&mut self.0)?)?;
            if v["id"] == 1 {
                return Ok(v["result"].clone());
            }
        }
    }
}

/// YouTube's part of the browser's login, in the usual cookies-file form.
fn lines(v: &Value) -> String {
    let mut o = String::new();
    for c in v["cookies"].as_array().into_iter().flatten() {
        let (d, n, x) = (c["domain"].as_str().unwrap_or(""), c["name"].as_str().unwrap_or(""), c["value"].as_str().unwrap_or(""));
        if [".youtube.com", "music.youtube.com"].contains(&d) && !format!("{n}{x}").contains(['\t', '\r', '\n']) {
            o += &format!("{d}\tTRUE\t/\tTRUE\t0\t{n}\t{x}\n");
        }
    }
    o
}

/// The browser's answer, once it runs. Empty when nobody is signed in.
fn look(profile: &Path) -> Option<(String, Talk)> {
    let at = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    let (port, path) = at.split_once('\n')?;
    let mut t = Talk::new(port.trim().parse().ok()?, path.trim()).ok()?;
    let l = lines(&t.ask("Storage.getCookies").ok()?);
    Some((if l.contains("\tSAPISID\t") && l.contains("\tLOGIN_INFO\t") { l } else { String::new() }, t))
}

/// A folder for a login that is being read. It carries this process' number, so that leftovers can be told from use.
pub fn private(what: &str) -> PathBuf {
    store::data_dir().join(format!("sign-in-{what}-{}", std::process::id()))
}

/// Delete what an interrupted sign-in left behind.
pub fn sweep() {
    let _ = std::fs::remove_dir_all(store::data_dir().join("sign-in"));
    for (dir, start) in [(store::data_dir(), "sign-in-"), (std::env::temp_dir(), "termi-play-")] {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            // Nothing but the names made here, with or without what it was for.
            let id = name.strip_prefix(start).map(|n| n.strip_prefix("window-").or(n.strip_prefix("firefox-")).unwrap_or(n)).and_then(|n| n.parse().ok());
            if id.is_some_and(|id: u32| id != std::process::id() && !win::alive(id)) {
                let _ = std::fs::remove_dir_all(f.path());
            }
        }
    }
}

/// Deletes the sign-in profile, which the browser may hold for a moment after closing.
struct Profile(PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

fn start(exe: &Path, profile: &Path, more: &[&str]) -> Result<(Child, win::Job), String> {
    let mut c = Command::new(exe);
    c.arg(format!("--user-data-dir={}", profile.display())).args(["--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-mode", "--disable-extensions"]).args(more);
    let child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_| "The browser couldn't be opened.")?;
    let job = win::Job::unlimited(&child);
    Ok((child, job))
}

/// Open an ordinary window to sign in, and wait until it is closed. Google refuses to sign anybody in where another program
/// controls the browser, and rightly so: nothing here watches or steers that window.
pub fn sign_in(exe: &Path, stop: &AtomicBool) -> Result<String, String> {
    let profile = Profile(private("window"));
    let _ = std::fs::remove_dir_all(&profile.0);
    std::fs::create_dir_all(&profile.0).map_err(|e| e.to_string())?;
    let (mut child, job) = start(exe, &profile.0, &["--new-window", PAGE])?;
    let end = Instant::now() + Duration::from_secs(900);
    while child.try_wait().is_ok_and(|s| s.is_none()) {
        if stop.load(Relaxed) || Instant::now() > end {
            drop(job);
            let _ = child.wait();
            return Err("YouTube sign-in wasn't finished.".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    drop(job);
    saved(exe, &profile.0, stop)
}

/// The YouTube login in our own profile, asked from the same browser without a window.
fn saved(exe: &Path, profile: &Path, stop: &AtomicBool) -> Result<String, String> {
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let (mut child, job) = start(exe, profile, &["--headless=new", "--remote-debugging-port=0", "about:blank"])?;
    let end = Instant::now() + Duration::from_secs(20);
    let r = loop {
        std::thread::sleep(Duration::from_millis(150));
        if let Some((l, mut t)) = look(profile) {
            let _ = t.ask("Browser.close");
            break if l.is_empty() { Err("Nobody was signed in when the window closed. Sign in there first, then close it.".into()) } else { Ok(l) };
        }
        if stop.load(Relaxed) || Instant::now() > end || child.try_wait().is_ok_and(|s| s.is_some()) {
            break Err("The browser didn't hand over the login. Try again, or use a cookies file.".into());
        }
    };
    let close = Instant::now() + Duration::from_secs(4);
    while r.is_ok() && Instant::now() < close && child.try_wait().is_ok_and(|s| s.is_none()) {
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(job);
    let _ = child.wait();
    r
}

// ---- the kept login, readable only by this Windows user ----

fn kept() -> PathBuf {
    store::data_dir().join("youtube.login")
}

pub fn keep(login: &str, stop: &AtomicBool) -> Result<(), String> {
    store::keep_login(stop, || store::replace(&kept(), &win::lock(login.as_bytes()).ok_or("Windows couldn't protect the login.")?))
}

pub fn read() -> Option<String> {
    String::from_utf8(win::unlock(&std::fs::read(kept()).ok()?)?).ok()
}

/// False when the login is still there. Another program, such as a virus scanner, may hold the file for a moment.
pub fn forget() -> bool {
    let mut gone = false;
    store::drop_login(|| gone = (0..5).any(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(60));
        }
        std::fs::remove_file(kept()).map_or_else(|e| e.kind() == std::io::ErrorKind::NotFound, |_| true)
    }));
    gone
}

/// At the start without a YouTube account: delete a login that couldn't be deleted when signing out.
/// A fresh one may belong to another window that is signing in at this moment.
pub fn tidy() {
    if std::fs::metadata(kept()).and_then(|m| m.modified()).is_ok_and(|t| old(t.elapsed().ok())) {
        forget();
    }
}

fn old(age: Option<Duration>) -> bool {
    age.is_some_and(|a| a > Duration::from_secs(600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_old_login_is_a_leftover() {
        assert!(old(Some(Duration::from_secs(601))) && !old(Some(Duration::from_secs(600))) && !old(None));
    }

    #[test]
    fn messages_of_every_length() {
        for n in [5, 125, 126, 65535, 65536] {
            let s = "é".repeat(n / 2) + &"a".repeat(n % 2);
            let f = frame(&s);
            // What comes back has no mask.
            let at = f.len() - s.len() - 4;
            let mut back = f[..at].to_vec();
            back[1] &= 127;
            back.extend(s.as_bytes());
            assert_eq!(message(&mut &back[..]).unwrap(), s);
        }
        // in two parts, with a ping between them
        assert_eq!(message(&mut &[1, 1, b'a', 0x89, 0, 0x80, 1, b'b'][..]).unwrap(), "ab");
        assert!(message(&mut &[0x88, 0][..]).is_err());
    }

    #[test]
    fn only_youtubes_cookies_are_taken() {
        let v = json!({"cookies": [
            {"domain": ".google.com", "name": "SID", "value": "no"},
            {"domain": ".youtube.com", "name": "SAPISID", "value": "yes"},
            {"domain": ".youtube.com", "name": "x", "value": "a\tb"}]});
        assert_eq!(lines(&v), ".youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tyes\n");
    }

    #[test]
    fn browsers_are_told_apart() {
        assert!(matches!(kind("C:/x/chrome.exe".into()), Kind::Chrome(_)));
        assert!(matches!(kind("C:/x/BRAVE.EXE".into()), Kind::Chrome(_)));
        assert!(matches!(kind("C:/x/firefox.exe".into()), Kind::Firefox));
        assert!(matches!(kind("C:/x/opera.exe".into()), Kind::Other(_)));
    }

    /// Starts a real browser without a window: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_browser_answers() {
        let Kind::Chrome(exe) = default() else { return println!("not a Chrome relative") };
        let p = Profile(std::env::temp_dir().join(format!("termi-play-browser-{}", std::process::id())));
        let t = Instant::now();
        let e = saved(&exe, &p.0, &AtomicBool::new(false)).unwrap_err();
        assert!(e.starts_with("Nobody was signed in"), "{e}");
        println!("{} answered in {:?}", exe.display(), t.elapsed());
    }
}
