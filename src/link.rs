//! Saving a playlist to the user's own Spotify or YouTube account, through the official web APIs.
//! Everybody uses a Client ID they made themselves. The link is kept in Windows Credential Manager.
//! Nothing here writes to the log, and what a service answers is never repeated in a message.
use crate::model::Service;
use crate::{net, win};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// The port in the address that is registered with Spotify.
const PORT: u16 = 8888;
/// Windows stores no more than this for one login.
const MAX_SECRET: usize = 2560;
/// More than any answer needs.
const MAX_ANSWER: u64 = 256 * 1024;
/// Each song costs 50 of the 10,000 units YouTube gives an app per day, and so does the playlist.
const MAX_YOUTUBE: usize = 190;
/// The longest wait a service may ask for, in seconds.
const MAX_WAIT: u64 = 30;
/// After a stop, an answer that is already on its way gets this long.
const GRACE: Duration = Duration::from_secs(2);
/// How long to wait for another window that renews the same link. Longer than its requests can take.
const TURN: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 100 });
/// YouTube songs that may be forbidden before the first one is added; after that it isn't about the songs.
const MAX_BARRED: usize = 3;

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct App {
    pub id: String,
    /// Empty for Spotify, optional for YouTube.
    pub secret: String,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("App").field("id", &self.id).field("secret", &if self.secret.is_empty() { "" } else { "(hidden)" }).finish()
    }
}

/// Does this look like a Client ID?
pub fn check(s: Service, id: &str) -> Result<(), String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("Paste the Client ID first.".into());
    }
    match s {
        Service::Spotify if id.len() == 32 && id.bytes().all(|b| b.is_ascii_alphanumeric()) => Ok(()),
        Service::Spotify => Err("A Spotify Client ID is 32 letters and digits. Copy it again from the app's page.".into()),
        Service::YouTube if id.starts_with("GOCSPX-") => Err("This is the client secret. The Client ID ends in .apps.googleusercontent.com.".into()),
        Service::YouTube | Service::Local | Service::Apple | Service::Podcast => {
            let name = id.strip_suffix(".apps.googleusercontent.com").unwrap_or("");
            let ok = id.len() <= 200 && name.starts_with(|c: char| c.is_ascii_digit()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if ok { Ok(()) } else { Err("A Google Client ID starts with digits and ends in .apps.googleusercontent.com. Copy it again.".into()) }
        }
    }
}

/// What to do by hand, once.
pub fn steps(s: Service) -> &'static [&'static str] {
    match s {
        Service::Spotify => &[
            "Open developer.spotify.com/dashboard and sign in. This needs Spotify Premium.",
            "Choose \"Create app\". Any name and description will do.",
            "As redirect address, add http://127.0.0.1:8888/callback",
            "Tick \"Web API\", then save.",
            "Copy the Client ID and paste it here. The client secret isn't needed.",
        ],
        Service::YouTube | Service::Local | Service::Apple | Service::Podcast => &[
            "Open console.cloud.google.com and create a project.",
            "Find \"YouTube Data API v3\" there and enable it.",
            "Open \"Google Auth platform\" and set it up with the audience \"External\".",
            "Under \"Audience\", add yourself as a test user. The link then ends after 7 days.",
            "To keep the link for longer, choose \"Publish app\" there.",
            "Under \"Clients\", create a client of the type \"Desktop app\".",
            "Copy its Client ID and client secret, and paste them here.",
        ],
    }
}

/// Where that is done.
pub fn page(s: Service) -> &'static str {
    match s {
        Service::Spotify => "https://developer.spotify.com/dashboard",
        Service::YouTube | Service::Local | Service::Apple | Service::Podcast => "https://console.cloud.google.com/",
    }
}

/// Link the account through the browser.
pub fn connect(s: Service, app: &App, stop: &AtomicBool) -> Result<(), String> {
    Place::real(s).connect(app, stop)
}

pub fn linked(s: Service) -> bool {
    Place::real(s).kept().is_some()
}

pub fn forget(s: Service) {
    erase(&Place::real(s).name);
}

pub struct Saved {
    pub added: usize,
    /// Songs the service doesn't have or doesn't accept.
    pub failed: usize,
    pub address: String,
}

/// Create a private playlist in the account and add these songs (ids of this service only). `seen` gets songs added so far.
/// Stopped once the playlist exists, this returns what was added until then. When the service refuses every song, that is an error.
pub fn save(s: Service, name: &str, ids: &[String], stop: &AtomicBool, seen: &mut dyn FnMut(usize)) -> Result<Saved, String> {
    Place::real(s).save(name, ids, stop, seen)
}

// ---- inside ----

/// A service, and where it is found. Tests put a small server of their own here.
#[derive(Clone)]
struct Place {
    service: Service,
    sign_in: String,
    token: String,
    api: String,
    /// The name of the stored link.
    name: String,
    /// The port to wait on for the browser; 0 for any.
    port: u16,
    open: Arc<dyn Fn(&str) + Send + Sync>,
}

/// What is stored. The app belongs to it: a link only works with the app that made it.
#[derive(Serialize, Deserialize, PartialEq)]
struct Kept {
    id: String,
    secret: String,
    refresh: String,
}

struct Access {
    token: String,
    until: Instant,
}

enum Fail {
    /// Stopped by the user; true when a request was under way, so that its result isn't known.
    Stopped(bool),
    /// The service doesn't take this song, or one of these songs: why, and whether it was forbidden.
    Song(String, bool),
    /// Nothing was changed.
    Said(String),
    /// The change may have been made all the same.
    Unsure(String),
}

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Said(s)
    }
}

struct Answer {
    status: u16,
    /// Seconds to wait, when the service asks for that.
    wait: Option<u64>,
    body: Value,
}

impl Place {
    fn real(service: Service) -> Place {
        let (sign_in, token, api, name, port) = match service {
            Service::Spotify => ("https://accounts.spotify.com/authorize", "https://accounts.spotify.com/api/token", "https://api.spotify.com/v1", "link-spotify", PORT),
            Service::YouTube | Service::Local | Service::Apple | Service::Podcast => ("https://accounts.google.com/o/oauth2/v2/auth", "https://oauth2.googleapis.com/token", "https://youtube.googleapis.com/youtube/v3", "link-youtube", 0),
        };
        Place { service, sign_in: sign_in.into(), token: token.into(), api: api.into(), name: name.into(), port, open: Arc::new(win::open_page) }
    }

    fn youtube(&self) -> bool {
        self.service == Service::YouTube
    }

    fn kept(&self) -> Option<Kept> {
        let _one = vault();
        self.stored()
    }

    /// For those who hold the vault already.
    fn stored(&self) -> Option<Kept> {
        serde_json::from_slice(&win::read_secret(&self.name)?).ok()
    }

    fn keep(&self, k: &Kept) -> Result<(), String> {
        let _one = vault();
        self.store(k)
    }

    fn store(&self, k: &Kept) -> Result<(), String> {
        let b = serde_json::to_vec(k).map_err(|_| "The link couldn't be stored.")?;
        if b.len() > MAX_SECRET {
            return Err(format!("{} sent a login that is too long for Windows to store.", self.service.name()));
        }
        win::save_secret(&self.name, &b)
    }

    // ---- linking ----

    fn connect(&self, app: &App, stop: &AtomicBool) -> Result<(), String> {
        let who = self.service.name();
        check(self.service, &app.id)?;
        let id = app.id.trim().to_string();
        let secret = if self.youtube() { app.secret.trim().to_string() } else { String::new() };
        if secret.len() > 200 || !secret.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("This client secret doesn't look right. Copy it again.".into());
        }
        let l = TcpListener::bind(("127.0.0.1", self.port)).or_else(|_| TcpListener::bind(("127.0.0.1", 0))).map_err(|_| "Windows didn't let TermiPlay wait for the browser's answer.")?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let back = format!("http://127.0.0.1:{}/callback", l.local_addr().map_err(|e| e.to_string())?.port());
        let (proof, state) = (random()?, random()?);
        let (scope, more) = match self.service {
            Service::Spotify => ("playlist-modify-private", ""),
            Service::YouTube | Service::Local | Service::Apple | Service::Podcast => ("https://www.googleapis.com/auth/youtube.force-ssl", "&access_type=offline&prompt=consent"),
        };
        let challenge = base64(&Sha256::digest(&proof));
        let ask = form(&[("client_id", &id), ("response_type", "code"), ("redirect_uri", &back), ("code_challenge_method", "S256"), ("code_challenge", &challenge), ("state", &state), ("scope", scope)]);
        (self.open)(&format!("{}?{ask}{more}", self.sign_in));
        let code = self.wait(&l, &state, stop)?;
        drop(l);

        let mut f = vec![("grant_type", "authorization_code"), ("client_id", &id), ("code", &code), ("redirect_uri", &back), ("code_verifier", &proof)];
        if !secret.is_empty() {
            f.push(("client_secret", &secret));
        }
        let (url, f) = (self.token.clone(), form(&f));
        let stopped = || format!("Linking {who} was stopped.");
        let a = away(stop, move || send(&url, "application/x-www-form-urlencoded", f, None)).ok_or_else(stopped)??;
        if a.status != 200 {
            return Err(self.refused(&a).unwrap_or_else(|| format!("{who} didn't accept the sign-in. Try again.")));
        }
        // Google lets people leave the permission out.
        if a.body["scope"].as_str().is_some_and(|s| !s.split(' ').any(|s| s == scope)) {
            return Err(format!("{who} signed you in, but without permission to make playlists. Try again and allow it."));
        }
        let refresh = a.body["refresh_token"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| format!("{who} didn't send a lasting login. Try again."))?.to_string();
        if stop.load(SeqCst) {
            return Err(stopped());
        }
        self.keep(&Kept { id, secret, refresh })
    }

    /// Wait for the browser to come back with the code.
    fn wait(&self, l: &TcpListener, state: &str, stop: &AtomicBool) -> Result<String, String> {
        let who = self.service.name();
        // Google's pages take some reading the first time.
        let end = Instant::now() + Duration::from_secs(300);
        loop {
            if stop.load(SeqCst) {
                return Err(format!("Linking {who} was stopped."));
            }
            if Instant::now() > end {
                return Err(format!("Linking {who} wasn't finished in the browser."));
            }
            let Ok((mut s, _)) = l.accept() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let got = code_in(&request(&mut s, stop), state);
            let (head, say) = match &got {
                Some(Ok(_)) => ("200 OK", "Thank you. Go back to TermiPlay; this page can be closed."),
                Some(Err(())) => ("200 OK", "Nothing was linked. This page can be closed."),
                None => ("404 Not Found", "This isn't an answer TermiPlay is waiting for."),
            };
            let _ = write!(s, "HTTP/1.1 {head}\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{say}", say.len());
            match got {
                Some(Ok(code)) => return Ok(code),
                Some(Err(())) => return Err(format!("{who} didn't give permission, so nothing was linked.")),
                None => {}
            }
        }
    }

    /// Why no login was given, where the user can do something about it.
    fn refused(&self, a: &Answer) -> Option<String> {
        let who = self.service.name();
        match a.body["error"].as_str() {
            Some("invalid_client" | "unauthorized_client" | "deleted_client") => Some(format!("{who} doesn't accept this Client ID or secret. Check them and link again.")),
            Some("invalid_request") if self.youtube() => Some("Google didn't accept the request. Check that the client secret is filled in, and link again.".into()),
            _ if a.status == 429 || a.status >= 500 => Some(format!("{who} is busy. Try again in a few minutes.")),
            _ => None,
        }
    }

    /// A new access token. Runs to its end even when nobody waits for it any more: the old link may no longer work after this.
    /// Only one at a time, in all windows: of two with the same refresh token, the second would be told that the link has ended.
    fn refresh(&self) -> Result<Access, String> {
        let who = self.service.name();
        let _turn = Turn::take(&self.name).ok_or_else(|| format!("Another TermiPlay window is still renewing the link with {who}. Try again in a minute."))?;
        let mut k = self.kept().ok_or_else(|| format!("{who} isn't linked yet."))?;
        for _ in 0..2 {
            let mut f = vec![("grant_type", "refresh_token"), ("client_id", &k.id), ("refresh_token", &k.refresh)];
            if !k.secret.is_empty() {
                f.push(("client_secret", &k.secret));
            }
            let a = send(&self.token, "application/x-www-form-urlencoded", form(&f), None)?;
            if let (200, Some(t)) = (a.status, a.body["access_token"].as_str()) {
                let secs = a.body["expires_in"].as_u64().unwrap_or(3600).min(86400);
                let access = Access { token: t.into(), until: Instant::now() + Duration::from_secs(secs.saturating_sub(60)) };
                if let Some(r) = a.body["refresh_token"].as_str().filter(|r| !r.is_empty() && *r != k.refresh) {
                    let _one = vault();
                    // A link that was forgotten or replaced meanwhile stays that way.
                    if self.stored().as_ref() == Some(&k) {
                        // If Windows can't store it, this access token is still good; the next save asks to link again.
                        let _ = self.store(&Kept { refresh: r.into(), ..k });
                    }
                }
                return Ok(access);
            }
            if a.body["error"] != "invalid_grant" {
                return Err(self.refused(&a).unwrap_or_else(|| format!("{who} didn't renew the link. Try again later.")));
            }
            let _one = vault();
            match self.stored() {
                // Linked again meanwhile: the refused token isn't the stored one any more.
                Some(n) if n != k => k = n,
                now => {
                    if now.is_some() {
                        wipe(&self.name);
                    }
                    break;
                }
            }
        }
        Err(format!("The link with {who} has ended. Link it again."))
    }

    // ---- saving ----

    /// Ask the service for one change, renewing the access token and waiting when it says so.
    fn call(&self, access: &mut Option<Access>, path: &str, body: &Value, adding: bool, stop: &AtomicBool) -> Result<Value, Fail> {
        let (who, youtube) = (self.service.name(), self.youtube());
        let (mut renewed, mut tries) = (false, 0);
        loop {
            if stop.load(SeqCst) {
                return Err(Fail::Stopped(false));
            }
            let token = match access {
                Some(a) if a.until > Instant::now() => a.token.clone(),
                _ => {
                    let me = self.clone();
                    let a = away(stop, move || me.refresh()).ok_or(Fail::Stopped(false))??;
                    access.insert(a).token.clone()
                }
            };
            let (url, text) = (format!("{}{path}", self.api), body.to_string());
            let a = away(stop, move || send(&url, "application/json", text, Some(&token))).ok_or(Fail::Stopped(true))?.map_err(Fail::Unsure)?;
            let says = |words: &[&str]| words.iter().any(|w| says(&a.body, w));
            let again = match a.status {
                200..=299 => return Ok(a.body),
                _ if says(&["quotaExceeded", "dailyLimitExceeded"]) => return Err(Fail::Said("YouTube's limit for today is used up. It starts again at midnight Pacific time.".into())),
                _ if says(&["QUOTA_EXCEEDED"]) => return Err(Fail::Said(format!("Your {who} app has used up its limit. Try again another day."))),
                _ if says(&["youtubeSignupRequired"]) => return Err(Fail::Said("This Google account has no YouTube channel yet. Create one on youtube.com first.".into())),
                _ if says(&["accessNotConfigured", "SERVICE_DISABLED"]) => return Err(Fail::Said("YouTube Data API v3 isn't enabled in your Google project yet.".into())),
                _ if says(&["insufficientPermissions", "ACCESS_TOKEN_SCOPE_INSUFFICIENT"]) => return Err(Fail::Said(format!("The link with {who} doesn't allow making playlists. Link it again."))),
                401 if !renewed => {
                    renewed = true;
                    *access = None;
                    continue;
                }
                401 => return Err(Fail::Said(format!("{who} doesn't accept the link. Link it again."))),
                409 if adding && says(&["videoAlreadyInPlaylist"]) => return Ok(a.body),
                // Only refusals are repeated. After any other trouble the change may have been made, and asking again would make it twice.
                429 => true,
                403 if says(&["rateLimitExceeded", "userRateLimitExceeded"]) => true,
                404 if adding && says(&["playlistNotFound"]) => true,
                _ => false,
            };
            if again {
                let wait = a.wait.unwrap_or(1 << tries);
                if wait > MAX_WAIT {
                    return Err(Fail::Said(format!("{who} asks to wait {} minutes. Try again then.", wait.div_ceil(60))));
                }
                if tries == 4 {
                    return Err(Fail::Said(format!("{who} is busy. Try again in a few minutes.")));
                }
                tries += 1;
                let end = Instant::now() + Duration::from_secs(wait);
                while Instant::now() < end && !stop.load(SeqCst) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                continue;
            }
            return Err(match a.status {
                500.. => Fail::Unsure(format!("{who} had a problem (answer {}).", a.status)),
                409 if says(&["SERVICE_UNAVAILABLE", "ABORTED"]) => Fail::Unsure(format!("{who} had a problem (answer 409).")),
                400 | 409 if adding && (youtube || a.status == 400) => Fail::Song(format!("{who} didn't accept the songs."), false),
                403 if adding && youtube => Fail::Song("YouTube didn't allow adding the songs.".into(), true),
                404 if adding && youtube => Fail::Song("YouTube doesn't have the songs any more.".into(), false),
                403 if !youtube => Fail::Said("Spotify didn't allow this. The app's owner needs Premium, and your account must be on the app's list of users.".into()),
                n => Fail::Said(format!("{who} didn't accept this (answer {n}).")),
            });
        }
    }

    fn save(&self, name: &str, ids: &[String], stop: &AtomicBool, seen: &mut dyn FnMut(usize)) -> Result<Saved, String> {
        let (who, youtube) = (self.service.name(), self.youtube());
        if youtube && ids.len() > MAX_YOUTUBE {
            return Err(format!("YouTube lets an app add about {MAX_YOUTUBE} songs a day, and this playlist has {}.", ids.len()));
        }
        let good: Vec<String> = ids.iter().filter_map(|i| self.song(i)).collect();
        if good.is_empty() {
            return Err(format!("There are no {who} songs to save."));
        }
        let title = title(name, youtube);
        const ABOUT: &str = "Saved from TermiPlay";
        const MAYBE: &str = "An empty playlist may be left in your account.";
        let (path, body) = match self.service {
            Service::Spotify => ("/me/playlists", json!({"name": title, "public": false, "description": ABOUT})),
            Service::YouTube | Service::Local | Service::Apple | Service::Podcast => ("/playlists?part=snippet,status", json!({"snippet": {"title": title, "description": ABOUT}, "status": {"privacyStatus": "private"}})),
        };
        let mut access = None;
        let list = match self.call(&mut access, path, &body, false, stop) {
            Ok(v) => v["id"].as_str().filter(|i| i.len() <= 100 && plain_id(i)).ok_or_else(|| format!("{who} sent something unexpected. {MAYBE}"))?.to_string(),
            Err(Fail::Unsure(s)) => return Err(format!("{s} {MAYBE}")),
            Err(Fail::Stopped(true)) => return Err(format!("Saving was stopped. {MAYBE}")),
            Err(Fail::Stopped(false)) => return Err("Saving was stopped.".into()),
            Err(Fail::Said(s) | Fail::Song(s, _)) => return Err(s),
        };
        let (path, address, batch) = match self.service {
            Service::Spotify => (format!("/playlists/{list}/items"), format!("https://open.spotify.com/playlist/{list}"), 100),
            Service::YouTube | Service::Local | Service::Apple | Service::Podcast => ("/playlistItems?part=snippet".into(), format!("https://www.youtube.com/playlist?list={list}"), 1),
        };
        let mut o = Saved { added: 0, failed: ids.len() - good.len(), address };
        let (mut refused, mut barred, mut reason) = (0, 0, None);
        let left = |why: String, added: usize| match added {
            0 => format!("{why} An empty playlist is left in your account."),
            n => format!("{why} The new playlist has {n} of {} songs.", ids.len()),
        };
        let mut todo: Vec<&[String]> = good.chunks(batch).rev().collect();
        while let Some(part) = todo.pop() {
            let body = match self.service {
                Service::Spotify => json!({"uris": part}),
                Service::YouTube | Service::Local | Service::Apple | Service::Podcast => json!({"snippet": {"playlistId": list, "resourceId": {"kind": "youtube#video", "videoId": part[0]}}}),
            };
            match self.call(&mut access, &path, &body, true, stop) {
                Ok(_) => {
                    o.added += part.len();
                    seen(o.added);
                }
                Err(Fail::Stopped(_)) => return Ok(o),
                // One bad song makes Spotify refuse all of them: look for it by halves.
                Err(Fail::Song(..)) if part.len() > 1 => {
                    let (a, b) = part.split_at(part.len() / 2);
                    todo.extend([b, a]);
                }
                Err(Fail::Song(why, forbidden)) => {
                    refused += 1;
                    barred += forbidden as usize;
                    o.failed += 1;
                    let why = reason.get_or_insert(why);
                    // A whole batch without one good song, or nothing but forbidden ones: it isn't about the songs.
                    if o.added == 0 && (barred == MAX_BARRED || !youtube && refused == batch) {
                        return Err(left(why.clone(), 0));
                    }
                }
                Err(Fail::Said(why)) => return Err(left(why, o.added)),
                Err(Fail::Unsure(why)) => {
                    let last = if part.len() == 1 { "the last one".into() } else { format!("the last {}", part.len()) };
                    return Err(format!("{why} Saving stopped there, so that no song is added twice. {} of {} songs are surely in the new playlist; {last} sent may be there too.", o.added, ids.len()));
                }
            }
        }
        match reason {
            Some(why) if o.added == 0 => Err(left(why, 0)),
            _ => Ok(o),
        }
    }

    /// A song as the service wants it, if it is one.
    fn song(&self, id: &str) -> Option<String> {
        match self.service {
            Service::Spotify => {
                let i = id.strip_prefix("spotify:track:").unwrap_or(id);
                (i.len() == 22 && i.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| format!("spotify:track:{i}"))
            }
            Service::YouTube | Service::Local | Service::Apple | Service::Podcast => (id.len() == 11 && plain_id(id)).then(|| id.into()),
        }
    }
}

/// Stored logins are read and changed by one thread at a time: Windows can bring a deleted one back when they overlap.
fn vault() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Forget a stored link, and look again: another program using the store at the same moment can also bring it back.
fn erase(name: &str) {
    let _one = vault();
    wipe(name);
}

/// The same for those who hold the vault already.
fn wipe(name: &str) {
    for _ in 0..5 {
        win::forget_secret(name);
        std::thread::sleep(Duration::from_millis(30));
        if win::read_secret(name).is_none() {
            break;
        }
    }
}

/// The right to renew a link, among all TermiPlay windows of this user. Stays on the thread that took it, as Windows wants.
struct Turn(HANDLE, #[allow(dead_code)] MutexGuard<'static, ()>);

impl Turn {
    /// None when another window doesn't finish.
    fn take(name: &str) -> Option<Turn> {
        static HERE: Mutex<()> = Mutex::new(());
        let wide: Vec<u16> = format!("Local\\termi-play-{name}").encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in a zero and outlives the call; the handle is closed once, here or in drop.
        let h = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        // Abandoned means that a window ended in the middle: the turn is ours, and what is stored is read afresh anyway.
        if !h.is_null() && !matches!(unsafe { WaitForSingleObject(h, TURN.as_millis() as u32) }, WAIT_OBJECT_0 | WAIT_ABANDONED) {
            unsafe { CloseHandle(h) };
            return None;
        }
        // Without a mutex from Windows, this window at least keeps its own threads apart.
        Some(Turn(h, HERE.lock().unwrap_or_else(PoisonError::into_inner)))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: taken by this thread; a raw handle keeps Turn from moving to another.
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
}

fn plain_id(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A name both services accept: YouTube allows 150 characters and no < or >, Spotify 100 characters.
fn title(name: &str, youtube: bool) -> String {
    let t: String = name.trim().chars().filter(|c| !c.is_control()).map(|c| if youtube && c == '<' { '(' } else if youtube && c == '>' { ')' } else { c }).take(if youtube { 150 } else { 100 }).collect();
    if t.is_empty() { "TermiPlay".into() } else { t }
}

/// Does an error carry this word as one of its reasons?
fn says(v: &Value, word: &str) -> bool {
    match v {
        Value::Object(o) => o.iter().any(|(k, v)| (k == "reason" || k == "status") && v == word || says(v, word)),
        Value::Array(a) => a.iter().any(|v| says(v, word)),
        _ => false,
    }
}

/// Do something slow beside this thread, so that a stop doesn't have to wait for it. None when stopped.
fn away<T: Send + 'static>(stop: &AtomicBool, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(f()));
    let mut end = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(v) => return Some(v),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if stop.load(SeqCst) => {
                if Instant::now() > *end.get_or_insert_with(|| Instant::now() + GRACE) {
                    return None;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Send something, only over https and never on to another address.
fn send(url: &str, kind: &str, body: String, token: Option<&str>) -> Result<Answer, String> {
    let mut r = net::agent().post(url).header("content-type", kind).header("accept", "application/json");
    if let Some(t) = token {
        r = r.header("authorization", format!("Bearer {t}"));
    }
    let mut r = r.config().https_only(!cfg!(test)).max_redirects(0).max_redirects_will_error(false).build().send(body).map_err(|e| net::plain(&e))?;
    let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse().ok());
    // An answer that can't be read still has a status, which says whether the change was made.
    let mut b = Vec::new();
    let whole = r.body_mut().as_reader().take(MAX_ANSWER + 1).read_to_end(&mut b).is_ok() && b.len() as u64 <= MAX_ANSWER;
    Ok(Answer { status: r.status().as_u16(), wait, body: if whole { serde_json::from_slice(&b).unwrap_or_default() } else { Value::Null } })
}

/// The first line of what the browser asks. All of it is read, because closing early can lose the answer.
fn request(s: &mut TcpStream, stop: &AtomicBool) -> String {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    let end = Instant::now() + Duration::from_secs(2);
    let (mut all, mut b) = (Vec::new(), [0u8; 2048]);
    while all.len() < 32 * 1024 && !all.windows(4).any(|w| w == b"\r\n\r\n") && Instant::now() < end && !stop.load(SeqCst) {
        match s.read(&mut b) {
            Ok(0) => break,
            Ok(n) => all.extend_from_slice(&b[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {}
            Err(_) => break,
        }
    }
    // Half a line could hold half a code.
    all.iter().position(|c| *c == b'\n').map(|n| String::from_utf8_lossy(&all[..n]).into_owned()).unwrap_or_default()
}

/// The code in the browser's answer, if the answer belongs to this sign-in.
fn code_in(line: &str, state: &str) -> Option<Result<String, ()>> {
    let query = line.strip_prefix("GET /callback?")?.split(' ').next()?;
    let value = |k: &str| query.split('&').find_map(|p| p.strip_prefix(k)?.strip_prefix('='));
    if !same(value("state")?, state) {
        return None;
    }
    let code = value("code").and_then(decode).filter(|c| !c.is_empty() && c.len() <= 4096 && c.bytes().all(|b| b.is_ascii_graphic()));
    Some(code.ok_or(()))
}

/// Compares without telling through the time it takes how much is right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && std::hint::black_box(a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b))) == 0
}

fn decode(s: &str) -> Option<String> {
    let mut parts = s.split('%');
    let mut o = parts.next()?.as_bytes().to_vec();
    for p in parts {
        let (hex, rest) = p.split_at_checked(2)?;
        o.push(u8::from_str_radix(hex, 16).ok()?);
        o.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(o).ok()
}

fn form(fields: &[(&str, &str)]) -> String {
    let escape = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    fields.iter().map(|(k, v)| format!("{k}={}", escape(v))).collect::<Vec<_>>().join("&")
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut o = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..=c.len()).for_each(|i| o.push(A[(n >> (18 - 6 * i) & 63) as usize] as char));
    }
    o
}

fn random() -> Result<String, String> {
    let mut b = [0u8; 48];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(base64(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const SPOTIFY_ID: &str = "0123456789abcdef0123456789abcdef";
    const GOOGLE_ID: &str = "1234-abc.apps.googleusercontent.com";

    /// One request the fake service got.
    #[derive(Clone)]
    struct Got {
        path: String,
        auth: String,
        body: String,
    }

    impl Got {
        fn field(&self, k: &str) -> Option<String> {
            let q = if self.body.is_empty() { self.path.split_once('?')?.1 } else { &self.body };
            q.split('&').find_map(|p| decode(p.strip_prefix(k)?.strip_prefix('=')?))
        }
        fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap()
        }
    }

    type Reply = (u16, String, String);

    fn ok(v: Value) -> Reply {
        (200, String::new(), v.to_string())
    }

    fn no(status: u16, v: Value) -> Reply {
        (status, String::new(), v.to_string())
    }

    /// A service on this PC. `special` may answer first; otherwise everything goes well.
    struct Fake {
        place: Place,
        got: Arc<Mutex<Vec<Got>>>,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            erase(&self.place.name);
        }
    }

    fn usual(g: &Got, all: &[Got]) -> Reply {
        if g.path.starts_with("/authorize?") {
            let to = format!("{}?code=4/0A%2Db&state={}", g.field("redirect_uri").unwrap(), g.field("state").unwrap());
            return (302, format!("location: {to}\r\n"), String::new());
        }
        if g.path == "/token" {
            if g.field("grant_type").unwrap() == "authorization_code" {
                let asked = all.iter().rev().find(|g| g.path.starts_with("/authorize?")).unwrap();
                let right = g.field("code").unwrap() == "4/0A-b" && g.field("redirect_uri") == asked.field("redirect_uri") && asked.field("code_challenge").unwrap() == base64(&Sha256::digest(g.field("code_verifier").unwrap()));
                return if right { ok(json!({"access_token": "first", "refresh_token": "R0", "expires_in": 3600})) } else { no(400, json!({"error": "invalid_grant"})) };
            }
            return ok(json!({"access_token": "fresh", "expires_in": 3600}));
        }
        if g.path.contains("/items") || g.path.contains("/playlistItems") { no(201, json!({"snapshot_id": "x"})) } else { no(201, json!({"id": "LIST_1-a"})) }
    }

    fn fake(service: Service, special: impl Fn(&Got, &[Got]) -> Option<Reply> + Send + Sync + 'static) -> Fake {
        static N: AtomicUsize = AtomicUsize::new(0);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let got: Arc<Mutex<Vec<Got>>> = Arc::default();
        let (all, special) = (got.clone(), Arc::new(special));
        std::thread::spawn(move || {
            for s in l.incoming() {
                let (mut s, all, special) = (s.unwrap(), all.clone(), special.clone());
                std::thread::spawn(move || {
                    let mut b = Vec::new();
                    let mut one = [0u8];
                    while !b.ends_with(b"\r\n\r\n") {
                        if s.read(&mut one).unwrap_or(0) == 0 {
                            return;
                        }
                        b.push(one[0]);
                    }
                    let head = String::from_utf8(b).unwrap();
                    let header = |k: &str| head.lines().find_map(|l| l.split_once(": ").filter(|h| h.0.eq_ignore_ascii_case(k)).map(|h| h.1.to_string())).unwrap_or_default();
                    let mut body = vec![0; header("content-length").parse().unwrap_or(0)];
                    s.read_exact(&mut body).unwrap();
                    let g = Got { path: head.split(' ').nth(1).unwrap().into(), auth: header("authorization"), body: String::from_utf8(body).unwrap() };
                    let before = {
                        let mut a = all.lock().unwrap();
                        a.push(g.clone());
                        a.clone()
                    };
                    let (status, more, text) = special(&g, &before).unwrap_or_else(|| usual(&g, &before));
                    if status == 0 {
                        return;
                    }
                    let _ = write!(s, "HTTP/1.1 {status} X\r\n{more}content-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                });
            }
        });
        let name = format!("test-link-{}-{}", std::process::id(), N.fetch_add(1, SeqCst));
        // The "browser" follows the redirect back to us, as a real one does.
        let open = |url: &str| {
            let url = url.to_string();
            std::thread::spawn(move || net::agent().get(&url).call().map(|r| r.status().as_u16()));
        };
        let place = Place { service, sign_in: format!("{base}/authorize"), token: format!("{base}/token"), api: format!("{base}/api"), name, port: 0, open: Arc::new(open) };
        Fake { place, got }
    }

    impl Fake {
        /// As if linked before.
        fn linked(self) -> Fake {
            let id = if self.place.youtube() { GOOGLE_ID } else { SPOTIFY_ID };
            self.place.keep(&Kept { id: id.into(), secret: String::new(), refresh: "R0".into() }).unwrap();
            self
        }
        fn save(&self, ids: &[String]) -> Result<Saved, String> {
            self.place.save("My list", ids, &AtomicBool::new(false), &mut |_| {})
        }
        fn to(&self, part: &str) -> Vec<Got> {
            self.got.lock().unwrap().iter().filter(|g| g.path.contains(part)).cloned().collect()
        }
        fn refresh_token(&self) -> Option<String> {
            self.place.kept().map(|k| k.refresh)
        }
    }

    fn spotify(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("spotify:track:{i:022}")).collect()
    }

    fn youtube(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("{i:011}")).collect()
    }

    fn app(id: &str, secret: &str) -> App {
        App { id: id.into(), secret: secret.into() }
    }

    fn error(r: Result<Saved, String>) -> String {
        r.err().expect("should have failed")
    }

    #[test]
    fn spotify_from_linking_to_saved() {
        let f = fake(Service::Spotify, |_, _| None);
        let go = AtomicBool::new(false);
        assert!(f.place.kept().is_none());
        f.place.connect(&app(SPOTIFY_ID, "not wanted"), &go).unwrap();
        let ask = &f.to("/authorize")[0];
        assert!(ask.field("redirect_uri").unwrap().starts_with("http://127.0.0.1:"));
        assert_eq!((ask.field("scope").unwrap(), ask.field("code_challenge_method").unwrap(), ask.field("client_id").unwrap()), ("playlist-modify-private".into(), "S256".into(), SPOTIFY_ID.into()));
        assert!(f.to("/token")[0].field("client_secret").is_none());
        assert!(f.place.kept().unwrap().secret.is_empty());

        let mut counts = Vec::new();
        let s = f.place.save("My list", &spotify(250), &go, &mut |n| counts.push(n)).unwrap();
        assert_eq!((s.added, s.failed, s.address.as_str()), (250, 0, "https://open.spotify.com/playlist/LIST_1-a"));
        assert_eq!(counts, [100, 200, 250]);
        let made = &f.to("/me/playlists")[0];
        assert_eq!((made.json()["name"].as_str(), made.json()["public"].as_bool(), made.auth.as_str()), (Some("My list"), Some(false), "Bearer fresh"));
        let sent = f.to("/playlists/LIST_1-a/items");
        assert_eq!(sent.iter().map(|g| g.json()["uris"].as_array().unwrap().len()).collect::<Vec<_>>(), [100, 100, 50]);
        let all: Vec<String> = sent.iter().flat_map(|g| serde_json::from_value::<Vec<String>>(g.json()["uris"].clone()).unwrap()).collect();
        assert_eq!(all, spotify(250));
    }

    #[test]
    fn youtube_from_linking_to_saved() {
        let f = fake(Service::YouTube, |g, _| (g.path.contains("playlistItems") && g.body.contains("00000000001")).then(|| no(404, json!({"error": {"code": 404, "errors": [{"reason": "videoNotFound"}]}}))));
        f.place.connect(&app(GOOGLE_ID, " GOCSPX-abc "), &AtomicBool::new(false)).unwrap();
        let ask = &f.to("/authorize")[0];
        assert_eq!((ask.field("access_type").unwrap(), ask.field("prompt").unwrap(), ask.field("scope").unwrap()), ("offline".into(), "consent".into(), "https://www.googleapis.com/auth/youtube.force-ssl".into()));
        assert_eq!(f.to("/token")[0].field("client_secret").unwrap(), "GOCSPX-abc");

        let mut ids = youtube(3);
        ids.push("not a song".into());
        let s = f.save(&ids).unwrap();
        assert_eq!((s.added, s.failed, s.address.as_str()), (2, 2, "https://www.youtube.com/playlist?list=LIST_1-a"));
        assert_eq!(f.to("/token")[1].field("client_secret").unwrap(), "GOCSPX-abc");
        let made = f.to("/playlists?part=snippet,status")[0].json();
        assert_eq!((made["snippet"]["title"].as_str(), made["status"]["privacyStatus"].as_str()), (Some("My list"), Some("private")));
        let item = f.to("/playlistItems?part=snippet")[2].json();
        assert_eq!((item["snippet"]["playlistId"].as_str(), item["snippet"]["resourceId"]["videoId"].as_str()), (Some("LIST_1-a"), Some("00000000002")));
    }

    #[test]
    fn a_wrong_state_is_refused() {
        let mut f = fake(Service::Spotify, |_, _| None);
        let stop = Arc::new(AtomicBool::new(false));
        let (answers, end) = (Arc::new(Mutex::new(Vec::new())), stop.clone());
        let seen = answers.clone();
        f.place.open = Arc::new(move |url| {
            let g = Got { path: url.into(), auth: String::new(), body: String::new() };
            let (back, state) = (g.field("redirect_uri").unwrap(), g.field("state").unwrap());
            let (seen, end) = (seen.clone(), end.clone());
            std::thread::spawn(move || {
                let other = back.replace("/callback", "/other");
                for u in [format!("{back}?code=x&state=wrong"), format!("{back}?code=x"), format!("{other}?code=x&state={state}")] {
                    seen.lock().unwrap().push(net::agent().get(&u).call().unwrap().status().as_u16());
                }
                end.store(true, SeqCst);
            });
        });
        assert_eq!(f.place.connect(&app(SPOTIFY_ID, ""), &stop).unwrap_err(), "Linking Spotify was stopped.");
        assert_eq!(*answers.lock().unwrap(), [404, 404, 404]);
        assert!(f.to("/token").is_empty() && f.place.kept().is_none());
    }

    #[test]
    fn answers_from_the_browser() {
        assert_eq!(code_in("GET /callback?state=good&code=4%2F0A-b&scope=x HTTP/1.1", "good"), Some(Ok("4/0A-b".into())));
        assert_eq!(code_in("GET /callback?error=access_denied&state=good HTTP/1.1", "good"), Some(Err(())));
        assert_eq!(code_in("GET /callback?code=a%0Ab&state=good HTTP/1.1", "good"), Some(Err(())));
        for bad in ["GET /callback?code=a&state=goo HTTP/1.1", "GET /callback?code=a&state=goodx HTTP/1.1", "POST /callback?code=a&state=good HTTP/1.1", "GET /callbackx?code=a&state=good HTTP/1.1", "GET /x/callback?code=a&state=good HTTP/1.1", ""] {
            assert_eq!(code_in(bad, "good"), None, "{bad}");
        }
        assert_eq!((decode("a%2"), decode("a%é"), decode("%41b")), (None, None, Some("Ab".into())));
    }

    #[test]
    fn saying_no_in_the_browser_links_nothing() {
        let f = fake(Service::YouTube, |g, _| g.path.starts_with("/authorize?").then(|| (302, format!("location: {}?error=access_denied&state={}\r\n", g.field("redirect_uri").unwrap(), g.field("state").unwrap()), String::new())));
        assert!(f.place.connect(&app(GOOGLE_ID, ""), &AtomicBool::new(false)).unwrap_err().contains("permission"));
        assert!(f.to("/token").is_empty() && f.place.kept().is_none());
    }

    #[test]
    fn a_login_without_the_permission_is_not_kept() {
        let f = fake(Service::YouTube, |g, _| (g.path == "/token").then(|| ok(json!({"access_token": "a", "refresh_token": "r", "scope": "openid"}))));
        assert!(f.place.connect(&app(GOOGLE_ID, ""), &AtomicBool::new(false)).unwrap_err().contains("without permission"));
        assert!(f.place.kept().is_none());
    }

    #[test]
    fn an_old_access_token_is_renewed() {
        // Every access token is old at once, and every renewal brings a new refresh token.
        let f = fake(Service::Spotify, |g, all| {
            let n = all.iter().filter(|g| g.path == "/token").count();
            (g.path == "/token").then(|| ok(json!({"access_token": format!("A{n}"), "refresh_token": format!("R{n}"), "expires_in": 1})))
        })
        .linked();
        assert_eq!(f.save(&spotify(1)).unwrap().added, 1);
        assert_eq!(f.to("/token").iter().map(|g| g.field("refresh_token").unwrap()).collect::<Vec<_>>(), ["R0", "R1"]);
        assert_eq!(f.to("/items")[0].auth, "Bearer A2");
        assert_eq!(f.refresh_token().as_deref(), Some("R2"));
    }

    #[test]
    fn a_refused_access_token_is_renewed_and_the_link_stays() {
        // No new refresh token comes along, so the old one is kept.
        let f = fake(Service::Spotify, |g, all| (g.path.contains("/items") && all.iter().filter(|g| g.path.contains("/items")).count() == 1).then(|| no(401, json!({"error": {"status": 401}})))).linked();
        assert_eq!(f.save(&spotify(1)).unwrap().added, 1);
        assert_eq!((f.to("/token").len(), f.to("/items").len()), (2, 2));
        assert_eq!(f.refresh_token().as_deref(), Some("R0"));
    }

    #[test]
    fn a_link_that_ended_is_forgotten() {
        for s in [Service::Spotify, Service::YouTube] {
            let f = fake(s, |g, _| (g.path == "/token").then(|| no(400, json!({"error": "invalid_grant", "error_description": "private words"})))).linked();
            let e = error(f.save(&if f.place.youtube() { youtube(1) } else { spotify(1) }));
            assert_eq!(e, format!("The link with {} has ended. Link it again.", s.name()));
            assert!(f.place.kept().is_none() && f.to("/api").is_empty());
            assert!(error(f.save(&if f.place.youtube() { youtube(1) } else { spotify(1) })).contains("isn't linked"));
        }
    }

    #[test]
    fn a_link_renewed_elsewhere_is_used_and_a_forgotten_one_stays_forgotten() {
        let name = Arc::new(Mutex::new(String::new()));
        let n = name.clone();
        let f = fake(Service::Spotify, move |g, _| {
            (g.path == "/token" && g.field("refresh_token")? == "R0").then(|| {
                let k = Kept { id: SPOTIFY_ID.into(), secret: String::new(), refresh: "other".into() };
                let _one = vault();
                win::save_secret(&n.lock().unwrap(), &serde_json::to_vec(&k).unwrap()).unwrap();
                no(400, json!({"error": "invalid_grant"}))
            })
        })
        .linked();
        *name.lock().unwrap() = f.place.name.clone();
        assert_eq!(f.save(&spotify(1)).unwrap().added, 1);
        assert_eq!(f.refresh_token().as_deref(), Some("other"));

        let name = Arc::new(Mutex::new(String::new()));
        let n = name.clone();
        let f = fake(Service::Spotify, move |g, _| {
            (g.path == "/token").then(|| {
                erase(&n.lock().unwrap());
                ok(json!({"access_token": "a", "refresh_token": "new"}))
            })
        })
        .linked();
        *name.lock().unwrap() = f.place.name.clone();
        let _ = f.save(&spotify(1));
        assert!(f.place.kept().is_none());
    }

    #[test]
    fn busy_services_are_waited_for() {
        let f = fake(Service::Spotify, |g, all| (g.path.contains("/items") && all.iter().filter(|g| g.path.contains("/items")).count() == 1).then(|| (429, "retry-after: 1\r\n".into(), String::new()))).linked();
        let t = Instant::now();
        assert_eq!(f.save(&spotify(2)).unwrap().added, 2);
        assert!(t.elapsed() >= Duration::from_secs(1));
        assert_eq!(f.to("/items").len(), 2);

        let f = fake(Service::Spotify, |g, _| g.path.contains("/me/").then(|| (429, "retry-after: 600\r\n".into(), String::new()))).linked();
        assert_eq!(error(f.save(&spotify(2))), "Spotify asks to wait 10 minutes. Try again then.");
        assert_eq!(f.to("/me/").len(), 1);
    }

    #[test]
    fn a_used_up_limit_stops_at_once() {
        let f = fake(Service::Spotify, |g, _| g.path.contains("/me/").then(|| (429, "retry-after: 1\r\n".into(), json!({"error": {"status": 429, "reason": "QUOTA_EXCEEDED"}}).to_string()))).linked();
        assert!(error(f.save(&spotify(2))).contains("used up its limit"));
        assert_eq!(f.to("/me/").len(), 1);

        let f = fake(Service::YouTube, |g, all| (g.path.contains("playlistItems") && all.iter().filter(|g| g.path.contains("playlistItems")).count() == 3).then(|| no(403, json!({"error": {"errors": [{"reason": "quotaExceeded"}]}})))).linked();
        let e = error(f.save(&youtube(5)));
        assert!(e.contains("midnight Pacific time") && e.contains("2 of 5"), "{e}");
        assert_eq!(f.to("playlistItems").len(), 3);
    }

    #[test]
    fn too_many_songs_for_one_day_are_refused_before_anything_is_made() {
        let f = fake(Service::YouTube, |_, _| None).linked();
        assert!(error(f.save(&youtube(191))).contains("190 songs a day"));
        assert!(error(f.save(&[])).contains("no YouTube songs"));
        assert!(f.got.lock().unwrap().is_empty());
        assert_eq!(f.save(&youtube(190)).unwrap().added, 190);
    }

    #[test]
    fn one_bad_spotify_song_does_not_take_the_others_along() {
        let bad = spotify(38)[37].clone();
        let f = fake(Service::Spotify, move |g, _| (g.path.contains("/items") && g.body.contains(&bad)).then(|| no(400, json!({"error": {"status": 400}})))).linked();
        let s = f.save(&spotify(120)).unwrap();
        assert_eq!((s.added, s.failed), (119, 1));
        // A refusal that isn't about the songs doesn't go on for thousands of requests.
        let f = fake(Service::Spotify, |g, _| g.path.contains("/items").then(|| no(400, Value::Null))).linked();
        assert!(error(f.save(&spotify(300))).contains("empty playlist"));
        assert!(f.to("/items").len() < 200);
    }

    #[test]
    fn spotify_says_who_may_use_the_app() {
        let f = fake(Service::Spotify, |g, _| g.path.contains("/me/").then(|| no(403, json!({"error": {"status": 403, "message": "private words"}})))).linked();
        let e = error(f.save(&spotify(1)));
        assert!(e.contains("Premium") && !e.contains("private words"));
    }

    #[test]
    fn stopping_halfway_reports_what_was_added() {
        for (f, ids, at) in [(fake(Service::Spotify, |_, _| None).linked(), spotify(250), 100), (fake(Service::YouTube, |_, _| None).linked(), youtube(5), 2)] {
            let stop = AtomicBool::new(false);
            let s = f.place.save("x", &ids, &stop, &mut |n| stop.store(n >= at, SeqCst)).unwrap();
            assert_eq!((s.added, s.failed), (at, 0));
            assert!(s.address.ends_with("LIST_1-a"));
        }
    }

    #[test]
    fn a_stop_does_not_wait_for_a_slow_service() {
        let f = fake(Service::Spotify, |g, _| {
            if g.path.contains("/items") {
                std::thread::sleep(Duration::from_secs(8));
            }
            None
        })
        .linked();
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            s2.store(true, SeqCst);
        });
        let t = Instant::now();
        assert_eq!(f.place.save("x", &spotify(3), &stop, &mut |_| {}).unwrap().added, 0);
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[test]
    fn redirects_are_not_followed_and_long_answers_are_cut() {
        let f = fake(Service::Spotify, |g, _| g.path.contains("/me/").then(|| (307, "location: /elsewhere\r\n".into(), String::new()))).linked();
        assert!(error(f.save(&spotify(1))).contains("307"));
        assert!(f.to("/elsewhere").is_empty());
        let f = fake(Service::Spotify, |g, _| g.path.contains("/me/").then(|| ok(json!({"id": "LIST", "more": "x".repeat(MAX_ANSWER as usize)})))).linked();
        assert!(error(f.save(&spotify(1))).contains("unexpected"));
    }

    #[test]
    fn a_login_too_long_for_windows_is_refused() {
        let f = fake(Service::Spotify, |_, _| None);
        let k = |n| Kept { id: SPOTIFY_ID.into(), secret: String::new(), refresh: "r".repeat(n) };
        assert!(f.place.keep(&k(2560)).unwrap_err().contains("too long"));
        let most = MAX_SECRET - serde_json::to_vec(&k(0)).unwrap().len();
        f.place.keep(&k(most)).unwrap();
        assert!(f.place.kept() == Some(k(most)));
    }

    #[test]
    fn client_ids_steps_and_addresses() {
        assert!(check(Service::Spotify, SPOTIFY_ID).is_ok() && check(Service::YouTube, GOOGLE_ID).is_ok());
        for (s, bad) in [(Service::Spotify, ""), (Service::Spotify, GOOGLE_ID), (Service::Spotify, "0123456789abcdef0123456789abcde&"), (Service::YouTube, SPOTIFY_ID), (Service::YouTube, "GOCSPX-abc"), (Service::YouTube, ".apps.googleusercontent.com"), (Service::YouTube, "1&x.apps.googleusercontent.com")] {
            assert!(check(s, bad).is_err(), "{bad}");
        }
        for s in [Service::Spotify, Service::YouTube] {
            assert!(steps(s).len() <= 7 && steps(s).iter().all(|l| l.chars().count() <= 90));
            let p = Place::real(s);
            assert!([&p.sign_in, &p.token, &p.api].iter().all(|u| u.starts_with("https://")));
        }
        assert!(steps(Service::Spotify).iter().any(|l| l.contains(&format!("http://127.0.0.1:{PORT}/callback"))));
    }

    #[test]
    fn the_secret_stays_hidden() {
        let d = format!("{:?}", app("id", "GOCSPX-abc"));
        assert!(d.contains("id") && !d.contains("abc"), "{d}");
    }

    #[test]
    fn names_fit_the_service() {
        assert_eq!((title(" a<b>\n ", true), title("a<b>", false), title("\t", true)), ("a(b)".into(), "a<b>".into(), "TermiPlay".into()));
        assert_eq!((title(&"é".repeat(200), true).chars().count(), title(&"é".repeat(200), false).chars().count()), (150, 100));
    }

    /// An answer after which nobody knows whether the songs were stored.
    #[test]
    fn songs_are_never_sent_twice_after_a_server_error() {
        for status in [500, 502, 503] {
            let f = fake(Service::Spotify, move |g, all| (g.path.contains("/items") && all.iter().filter(|g| g.path.contains("/items")).count() == 2).then(|| (status, "retry-after: 0\r\n".into(), String::new()))).linked();
            let e = error(f.save(&spotify(250)));
            assert_eq!(f.to("/items").len(), 2);
            assert!(e.contains("100 of 250") && e.contains("the last 100 sent may be there too"), "{e}");
        }
        let f = fake(Service::YouTube, |g, _| g.path.contains("playlistItems").then(|| no(503, Value::Null))).linked();
        let e = error(f.save(&youtube(3)));
        assert_eq!(f.to("playlistItems").len(), 1);
        assert!(e.contains("0 of 3") && e.contains("the last one sent may be there too"), "{e}");
    }

    #[test]
    fn songs_are_never_sent_twice_after_a_lost_connection() {
        // Status 0 makes the fake service hang up without an answer.
        let f = fake(Service::Spotify, |g, _| g.path.contains("/items").then(|| (0, String::new(), String::new()))).linked();
        let e = error(f.save(&spotify(5)));
        assert_eq!(f.to("/items").len(), 1);
        assert!(e.contains("the last 5 sent may be there too"), "{e}");
    }

    #[test]
    fn a_playlist_is_never_made_twice() {
        for status in [0, 503] {
            let f = fake(Service::Spotify, move |g, _| g.path.contains("/me/").then(|| (status, "retry-after: 0\r\n".into(), String::new()))).linked();
            let e = error(f.save(&spotify(1)));
            assert_eq!(f.to("/me/").len(), 1);
            assert!(e.contains("empty playlist may be left"), "{e}");
        }
    }

    #[test]
    fn two_saves_at_once_keep_the_link() {
        // As the real one: each refresh token works once. The new one arrives late.
        let used = Mutex::new(Vec::new());
        let f = fake(Service::Spotify, move |g, _| {
            (g.path == "/token").then(|| {
                let r = g.field("refresh_token").unwrap();
                let n = {
                    let mut u = used.lock().unwrap();
                    if u.contains(&r) {
                        return no(400, json!({"error": "invalid_grant"}));
                    }
                    u.push(r);
                    u.len()
                };
                std::thread::sleep(Duration::from_millis(400));
                ok(json!({"access_token": "a", "refresh_token": format!("R{n}"), "expires_in": 3600}))
            })
        })
        .linked();
        let all: Vec<_> = std::thread::scope(|s| {
            let t: Vec<_> = (0..3).map(|_| s.spawn(|| f.save(&spotify(1)).map(|s| s.added))).collect();
            t.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(all, [Ok(1), Ok(1), Ok(1)]);
        assert_eq!(f.refresh_token().as_deref(), Some("R3"));
    }

    /// Takes the turn as another window would, and gives it back after `hold`, or never.
    fn other_window(name: &str, hold: Option<Duration>) -> std::thread::JoinHandle<()> {
        let wide: Vec<u16> = format!("Local\\termi-play-{name}").encode_utf16().chain([0]).collect();
        let (tx, rx) = channel();
        let t = std::thread::spawn(move || unsafe {
            let h = CreateMutexW(std::ptr::null(), 1, wide.as_ptr());
            tx.send(()).unwrap();
            if let Some(d) = hold {
                std::thread::sleep(d);
                ReleaseMutex(h);
                CloseHandle(h);
            }
        });
        rx.recv().unwrap();
        t
    }

    #[test]
    fn another_window_finishes_its_renewal_first() {
        let f = fake(Service::Spotify, |_, _| None).linked();
        let t = other_window(&f.place.name, Some(Duration::from_millis(800)));
        std::thread::scope(|s| {
            let save = s.spawn(|| f.save(&spotify(1)).map(|s| s.added));
            std::thread::sleep(Duration::from_millis(300));
            f.place.keep(&Kept { id: SPOTIFY_ID.into(), secret: String::new(), refresh: "theirs".into() }).unwrap();
            assert_eq!(save.join().unwrap(), Ok(1));
        });
        t.join().unwrap();
        assert_eq!(f.to("/token").iter().map(|g| g.field("refresh_token").unwrap()).collect::<Vec<_>>(), ["theirs"]);
    }

    #[test]
    fn a_window_that_hangs_or_ended_does_not_block_or_cost_the_link() {
        let f = fake(Service::Spotify, |_, _| None).linked();
        let t = other_window(&f.place.name, Some(Duration::from_secs(5)));
        assert!(error(f.save(&spotify(1))).contains("Another TermiPlay window"));
        assert!(f.to("/token").is_empty());
        assert_eq!(f.refresh_token().as_deref(), Some("R0"));
        t.join().unwrap();

        // Its thread ends without giving the turn back.
        other_window(&f.place.name, None).join().unwrap();
        assert_eq!(f.save(&spotify(1)).unwrap().added, 1);
        assert_eq!(f.save(&spotify(1)).unwrap().added, 1);
    }

    #[test]
    fn nothing_added_is_an_error_with_the_reason() {
        let gone = fake(Service::YouTube, |g, _| g.path.contains("playlistItems").then(|| no(404, json!({"error": {"errors": [{"reason": "videoNotFound"}]}})))).linked();
        assert_eq!(error(gone.save(&youtube(5))), "YouTube doesn't have the songs any more. An empty playlist is left in your account.");
        assert_eq!(gone.to("playlistItems").len(), 5);

        // Forbidden is about the account, so the day's units aren't spent on the rest.
        let barred = fake(Service::YouTube, |g, _| g.path.contains("playlistItems").then(|| no(403, json!({"error": {"errors": [{"reason": "playlistItemsNotAccessible"}]}})))).linked();
        assert_eq!(error(barred.save(&youtube(20))), "YouTube didn't allow adding the songs. An empty playlist is left in your account.");
        assert_eq!(barred.to("playlistItems").len(), MAX_BARRED);

        let f = fake(Service::Spotify, |g, _| g.path.contains("/items").then(|| no(400, Value::Null))).linked();
        assert_eq!(error(f.save(&spotify(3))), "Spotify didn't accept the songs. An empty playlist is left in your account.");
    }

    #[test]
    fn a_song_already_in_the_playlist_has_not_failed() {
        let f = fake(Service::YouTube, |g, all| (g.path.contains("playlistItems") && all.iter().filter(|g| g.path.contains("playlistItems")).count() == 2).then(|| no(409, json!({"error": {"errors": [{"reason": "videoAlreadyInPlaylist"}]}})))).linked();
        let s = f.save(&youtube(3)).unwrap();
        assert_eq!((s.added, s.failed), (3, 0));
    }

    #[test]
    fn a_new_login_windows_cannot_store_does_not_stop_this_save() {
        let f = fake(Service::Spotify, |g, _| (g.path == "/token").then(|| ok(json!({"access_token": "a", "refresh_token": "r".repeat(3000)})))).linked();
        assert_eq!(f.save(&spotify(1)).unwrap().added, 1);
    }
}
