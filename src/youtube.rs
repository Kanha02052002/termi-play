//! YouTube: search and playlists from YouTube Music's web pages, audio links from yt-dlp.
//! The account, if there is one, is only used to read the user's own playlists. Songs are always looked up without it.
use crate::model::{List, Service, Track};
use crate::{net, win};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ORIGIN: &str = "https://music.youtube.com";
const SONGS_ONLY: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA==";
const VIDEOS_ONLY: &str = "EgWKAQIQAWoKEAkQChAFEAMQBA==";
/// Longest list that is loaded.
pub(crate) const MAX_LIST: usize = 5000;
/// Physical memory yt-dlp may use.
const LOOKUP_MB: usize = 30;


// ---- search and lists ----

pub(crate) fn ask(what: &str, body: Value, cookies: Option<&Cookies>) -> Result<Value, String> {
    send(what, body, cookies)?.body_mut().with_config().limit(12 << 20).read_json().map_err(|_| "YouTube sent something unexpected.".into())
}

/// The same without an account, and without the parts nobody reads: pictures, menus and tracking are never held in memory.
pub(crate) fn lean(what: &str, body: Value) -> Result<Value, String> {
    crate::tube::light(send(what, body, None)?.body_mut().as_reader())
}

fn send(what: &str, body: Value, cookies: Option<&Cookies>) -> Result<ureq::http::Response<ureq::Body>, String> {
    let mut all = json!({"context": {"client": {"clientName": "WEB_REMIX", "clientVersion": "1.20261214.01.00", "hl": "en"}}});
    if let (Some(a), Value::Object(b)) = (all.as_object_mut(), body) {
        a.extend(b);
    }
    let mut r = net::agent().post(format!("{ORIGIN}/youtubei/v1/{what}?prettyPrint=false")).header("origin", ORIGIN);
    if let Some(c) = cookies {
        r = r.header("cookie", &c.header).header("authorization", c.sign()).header("x-goog-authuser", "0");
    }
    let r = r.send_json(&all).map_err(|e| net::plain(&e))?;
    if r.status().is_success() { Ok(r) } else { Err(format!("YouTube answered {}.", r.status().as_u16())) }
}

/// Every value stored under `key`, at any depth.
fn find<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if k == key {
                    out.push(x);
                }
                find(x, key, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| find(x, key, out)),
        _ => {}
    }
}

pub(crate) fn all<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    let mut o = Vec::new();
    find(v, key, &mut o);
    o
}

pub(crate) fn text(v: &Value) -> String {
    v["runs"].as_array().map(|r| r.iter().filter_map(|x| x["text"].as_str()).collect()).unwrap_or_default()
}

pub(crate) fn seconds(s: &str) -> Option<u32> {
    let p: Vec<&str> = s.split(':').collect();
    if !(2..=3).contains(&p.len()) {
        return None;
    }
    p.iter().try_fold(0u32, |n, x| Some(n.checked_mul(60)? + x.parse::<u32>().ok()?))
}

pub(crate) fn song(r: &Value) -> Option<Track> {
    let id = r["playlistItemData"]["videoId"].as_str().filter(|i| valid_id(i))?;
    let column = |i: usize| &r["flexColumns"][i]["musicResponsiveListItemFlexColumnRenderer"]["text"];
    let title = text(column(0));
    if title.is_empty() {
        return None;
    }
    let runs = text(column(1));
    let parts: Vec<&str> = runs.split(" • ").collect();
    let fixed = text(&r["fixedColumns"][0]["musicResponsiveListItemFixedColumnRenderer"]["text"]);
    let secs = seconds(&fixed).or_else(|| parts.iter().rev().find_map(|p| seconds(p))).unwrap_or(0);
    let cover = all(&r["thumbnail"], "thumbnails").first().and_then(|t| t.as_array()?.last()?["url"].as_str()).filter(|u| cover_host(u)).map(Into::into);
    Some(Track { service: Service::YouTube, id: id.into(), title: title.into(), artist: parts[0].into(), secs, cover })
}

pub(crate) use crate::playlist::cover_host;

pub(crate) fn valid_id(s: &str) -> bool {
    s.len() == 11 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn songs(v: &Value) -> Vec<Track> {
    all(v, "musicResponsiveListItemRenderer").into_iter().filter_map(song).collect()
}

fn next_page(v: &Value) -> Option<String> {
    all(v, "continuationCommand").iter().find_map(|c| c["token"].as_str().map(String::from))
}

/// What YouTube Music shows while you type: a few songs, much sooner than a search. They have no length yet.
pub fn instant(words: &str) -> Result<Vec<Track>, String> {
    let v = ask("music/get_search_suggestions", json!({"input": words}), None)?;
    Ok(all(&v, "musicResponsiveListItemRenderer").into_iter().filter_map(|r| {
        let mut t = song(r)?;
        // "Song • Nirvana • 1.2B plays"; without an artist it is someone's upload.
        let about = text(&r["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
        let parts: Vec<&str> = about.split(" • ").collect();
        t.artist = parts.get(1).filter(|_| parts.len() > 2 && matches!(parts[0], "Song" | "Video"))?.to_string().into();
        Some(t)
    }).collect())
}

/// Songs as the player page lists them.
pub(crate) fn panel(body: Value) -> Result<Vec<Track>, String> {
    Ok(panel_songs(&ask("next", body, None)?))
}

fn panel_songs(v: &Value) -> Vec<Track> {
    // A song may come with its video as a "counterpart": the same song, not another one.
    let twins: Vec<&Value> = all(v, "counterpart").into_iter().flat_map(|c| all(c, "playlistPanelVideoRenderer")).collect();
    let mut all = all(v, "playlistPanelVideoRenderer");
    all.retain(|r| !twins.iter().any(|t| std::ptr::eq(*t, *r)));
    all.into_iter().filter_map(|r| {
        let id = r["videoId"].as_str().filter(|i| valid_id(i))?;
        let (title, by) = (text(&r["title"]), text(&r["longBylineText"]));
        let cover = r["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()?["url"].as_str()).filter(|u| cover_host(u)).map(Into::into);
        (!title.is_empty()).then(|| Track { service: Service::YouTube, id: id.into(), title: title.into(), artist: by.split(" • ").next().unwrap_or("").into(), secs: seconds(&text(&r["lengthText"])).unwrap_or(0), cover })
    }).collect()
}

/// The one song with this id, whatever kind of video it is.
pub fn one(id: &str) -> Result<Vec<Track>, String> {
    let mut v = panel(json!({"videoId": id}))?;
    v.retain(|t| *t.id == *id);
    v.truncate(1);
    if v.is_empty() { Err("YouTube doesn't have this song, or it is private.".into()) } else { Ok(v) }
}

/// Connect ahead of the first search, and get the lookup helper going.
pub fn warm() {
    let _ = net::agent().get(format!("{ORIGIN}/generate_204")).call().map(|mut r| r.body_mut().read_to_vec());
    if let (Ok(_one), Some(Tool::Python(python, zip))) = (crate::engine::HELPER.try_lock(), Tool::find()) {
        let mut w = worker();
        if w.is_none() {
            *w = Worker::start(&python, &zip).ok();
        }
    }
}

pub fn search(words: &str) -> Result<Vec<Track>, String> {
    Ok(songs(&ask("search", json!({"query": words, "params": SONGS_ONLY}), None)?))
}

/// What YouTube says about this song: whether it plays, and what kind of video it is. No sound is asked for.
pub(crate) fn about(id: &str) -> Result<Value, String> {
    ask("player", json!({"videoId": id}), None)
}

/// Whether YouTube's page for showing a video elsewhere doesn't know this one. False also when that isn't certain.
pub(crate) fn missing(id: &str) -> Result<bool, String> {
    if !valid_id(id) {
        return Ok(false);
    }
    let r = net::agent().get(format!("https://www.youtube.com/oembed?format=json&url=https://www.youtube.com/watch?v={id}")).call().map_err(|e| net::plain(&e))?;
    no_page(r.status().as_u16())
}

/// Whether this answer means that there is no such video.
fn no_page(status: u16) -> Result<bool, String> {
    match status {
        404 => Ok(true),
        // 401 and 403 are also for songs that play, when their owner forbids showing them elsewhere.
        200 | 400 | 401 | 403 => Ok(false),
        n => Err(format!("YouTube answered {n}.")),
    }
}

/// Songs, or videos, that match, each with YouTube's word for what it is.
pub(crate) fn copies(words: &str, videos: bool) -> Result<Vec<(Track, String)>, String> {
    Ok(kinds(&ask("search", json!({"query": words, "params": if videos { VIDEOS_ONLY } else { SONGS_ONLY }}), None)?))
}

fn kinds(v: &Value) -> Vec<(Track, String)> {
    all(v, "musicResponsiveListItemRenderer").into_iter().filter_map(|r| Some((song(r)?, all(r, "musicVideoType").first().and_then(|k| k.as_str()).unwrap_or("").to_string()))).collect()
}

/// Host and the rest of a YouTube address. Addresses copied without https:// count too.
fn address(url: &str) -> Option<(&str, &str)> {
    let u = url.trim();
    let rest = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).unwrap_or(u);
    let (host, path) = rest.split_once('/')?;
    ["www.youtube.com", "youtube.com", "m.youtube.com", "music.youtube.com", "youtu.be", "www.youtube-nocookie.com"].contains(&host).then_some((host, path))
}

pub fn is_address(url: &str) -> bool {
    address(url).is_some()
}

/// The playlist named in an address, or None if it isn't one.
pub fn list_id(url: &str) -> Option<String> {
    let id = address(url)?.1.split(['?', '&', '#']).find_map(|p| p.strip_prefix("list="))?;
    (id.len() > 1 && id.len() < 80 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| id.to_string())
}

/// The single song named in an address.
pub fn song_id(url: &str) -> Option<String> {
    let (host, path) = address(url)?;
    let first = |p: &str| p.split(['?', '#', '/', '&']).next().unwrap_or("").to_string();
    let id = if host == "youtu.be" {
        first(path)
    } else if let Some(p) = ["shorts/", "live/", "embed/", "v/"].iter().find_map(|k| path.strip_prefix(k)) {
        first(p)
    } else {
        path.split(['?', '&', '#']).find_map(|p| p.strip_prefix("v="))?.to_string()
    };
    valid_id(&id).then_some(id)
}

/// YouTube's own lists also begin like a mix, but they are ordinary playlists.
pub fn made_by_hand(id: &str) -> bool {
    id.starts_with("RDCLAK") || id.starts_with("RDTMAK")
}

pub fn playlist(id: &str, cookies: Option<&Cookies>) -> Result<List, String> {
    // A mix is made on the spot and has no page of its own.
    if let Some(seed) = id.strip_prefix("RD").filter(|_| !made_by_hand(id)) {
        let seed = &seed[seed.len().saturating_sub(11)..];
        let body = if valid_id(seed) { json!({"videoId": seed, "playlistId": id}) } else { json!({"playlistId": id}) };
        let tracks = panel(body)?;
        return if tracks.is_empty() { Err("YouTube couldn't make this mix.".into()) } else { Ok(List { from: String::new(), name: "YouTube mix".into(), tracks }) };
    }
    let v = ask("browse", json!({"browseId": format!("VL{id}")}), cookies)?;
    let (name, tracks, cut) = whole(v, |t| ask("browse", json!({"continuation": t}), cookies))?;
    Ok(List { from: if !cut { "" } else if tracks.len() >= MAX_LIST { LONG } else { CUT }.into(), name, tracks })
}

/// Stands in `from` of a playlist that may have more songs than came.
pub const CUT: &str = "cut short";
/// The same for one that has more songs than are ever read.
pub const LONG: &str = "too long";

/// How many songs the head of a playlist speaks of, such as "120 songs".
fn told(v: &Value) -> Option<usize> {
    ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"].iter().flat_map(|k| all(v, k)).find_map(|h| {
        let says = text(&h["secondSubtitle"]);
        says.split(" \u{2022} ").find_map(|p| p.strip_suffix(" songs").or(p.strip_suffix(" song")).or(p.strip_suffix(" tracks")).or(p.strip_suffix(" track"))?.replace(',', "").parse().ok())
    })
}

/// The name and the songs of a playlist, page after page, and whether some may be missing. `more` gets the page behind a token.
fn whole(mut v: Value, mut more: impl FnMut(&str) -> Result<Value, String>) -> Result<(String, Vec<Track>, bool), String> {
    let name = ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"].iter().find_map(|k| all(&v, k).first().map(|h| text(&h["title"]))).filter(|n| !n.is_empty()).unwrap_or_else(|| "YouTube playlist".into());
    let (all_of_it, mut cut) = (told(&v), false);
    let mut tracks = songs(&v);
    while let Some(t) = next_page(&v).filter(|_| tracks.len() < MAX_LIST) {
        v = more(&t)?;
        let new = songs(&v);
        if new.is_empty() {
            // After the last song this is usual. Otherwise a page is missing.
            cut = all_of_it.is_none();
            break;
        }
        tracks.extend(new);
    }
    if tracks.is_empty() {
        return Err("This playlist is empty, private or doesn't exist.".into());
    }
    // YouTube also counts songs that can't be played, so this alone doesn't say that a page is missing.
    cut |= all_of_it.is_some_and(|n| tracks.len() < n) || tracks.len() > MAX_LIST || tracks.len() == MAX_LIST && all_of_it.is_none() && next_page(&v).is_some();
    tracks.truncate(MAX_LIST);
    tracks.shrink_to_fit();
    Ok((name, tracks, cut))
}

/// The account's playlists: (id, name). Liked music comes first.
pub fn library(c: &Cookies) -> Result<Vec<(String, String)>, String> {
    let v = ask("browse", json!({"browseId": "FEmusic_liked_playlists"}), Some(c))?;
    if !all(&v, "signInEndpoint").is_empty() && all(&v, "musicTwoRowItemRenderer").is_empty() {
        return Err("YouTube didn't accept this login. Sign in again.".into());
    }
    let mut o = vec![("LM".to_string(), "Liked music".to_string())];
    for r in all(&v, "musicTwoRowItemRenderer") {
        let id = r["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().and_then(|b| b.strip_prefix("VL"));
        if let Some(id) = id.filter(|i| *i != "LM" && *i != "SE") {
            o.push((id.to_string(), text(&r["title"])));
        }
    }
    Ok(o)
}

// ---- account ----

/// Where the login comes from.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Login {
    /// Signed in through the default browser; the login is kept encrypted.
    Browser,
    /// Read from Firefox each time.
    Firefox,
    File(PathBuf),
}

pub struct Cookies {
    header: String,
    key: String,
}

impl Cookies {
    #[cfg(test)]
    pub fn made() -> Cookies {
        Cookies { header: "SAPISID=a".into(), key: "a".into() }
    }

    fn parse(file: &str) -> Result<Cookies, String> {
        let mut jar: Vec<(&str, &str)> = Vec::new();
        for l in file.lines() {
            let l = l.strip_prefix("#HttpOnly_").unwrap_or(l);
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() == 7 && (f[0] == ".youtube.com" || f[0] == "music.youtube.com") && !f[6].contains(['\r', '\n', ';']) {
                jar.retain(|(n, _)| *n != f[5]);
                jar.push((f[5], f[6]));
            }
        }
        let key = ["SAPISID", "__Secure-3PAPISID"].iter().find_map(|k| jar.iter().find(|(n, _)| n == k)).map(|(_, v)| v.to_string()).ok_or("No YouTube login was found there. Sign in to YouTube first, then try again.")?;
        Ok(Cookies { header: jar.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "), key })
    }
    pub(crate) fn header(&self) -> &str {
        &self.header
    }
    fn sign(&self) -> String {
        self.sign_for(ORIGIN)
    }
    /// The signature is only good for one of YouTube's addresses.
    pub(crate) fn sign_for(&self, origin: &str) -> String {
        let t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let h: String = Sha1::digest(format!("{t} {} {origin}", self.key)).iter().map(|b| format!("{b:02x}")).collect();
        format!("SAPISIDHASH {t}_{h}")
    }
}

/// Sign in through the default browser. Returns where the login is from now on.
pub fn sign_in(stop: &AtomicBool) -> Result<Login, String> {
    use crate::browser::{self, Kind};
    match browser::default() {
        Kind::Firefox => Ok(Login::Firefox),
        Kind::Chrome(exe) => {
            let l = browser::sign_in(&exe, stop)?;
            Cookies::parse(&l)?;
            browser::keep(&l, stop)?;
            Ok(Login::Browser)
        }
        Kind::Other(n) => {
            crate::store::log(&format!("unsupported default browser: {n}"));
            Err("This works with Chrome, Edge, Brave, Vivaldi and Firefox. With another browser, use a cookies file.".into())
        }
    }
}

/// Read the login when it is needed. For Firefox, yt-dlp writes it to a temporary file that is deleted at once.
pub fn cookies(login: &Login) -> Result<Cookies, String> {
    match login {
        Login::File(p) => Cookies::parse(&std::fs::read_to_string(p).map_err(|_| "The cookies file can't be read.")?),
        Login::Browser => Cookies::parse(&crate::browser::read().ok_or("The saved YouTube login is gone. Sign in again.")?),
        Login::Firefox => firefox("firefox"),
    }
}

fn firefox(profile: &str) -> Result<Cookies, String> {
    let dir = crate::browser::private("firefox");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("login.txt");
    let child = Tool::find().ok_or(MISSING)?.command().args(["--ignore-config", "--cookies-from-browser", profile, "--cookies"]).arg(&file).arg("--cache-dir").arg(dir.join("cache")).arg("--rm-cache-dir").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    // It ends with TermiPlay, so that it can't leave the login behind later.
    let run = child.map(|mut c| {
        let _job = win::Job::unlimited(&c);
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end && c.try_wait().is_ok_and(|s| s.is_none()) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = c.kill();
        let _ = c.wait();
    });
    let read = std::fs::read_to_string(&file);
    let _ = std::fs::remove_dir_all(&dir);
    run.map_err(|_| MISSING)?;
    Cookies::parse(&read.map_err(|_| "Firefox's login couldn't be read. Is Firefox installed and signed in?")?)
}

// ---- audio links ----

pub const MISSING: &str = "yt-dlp is missing, so YouTube songs can't play. Run: termi-play update";

enum Tool {
    /// The small edition, run by an installed Python: the least memory.
    Python(PathBuf, PathBuf),
    Program(PathBuf),
}

fn on_path(name: &str) -> Option<PathBuf> {
    // The Python in WindowsApps is only a link to the store.
    std::env::split_paths(&std::env::var_os("PATH")?).filter(|d| d.is_absolute() && !d.to_string_lossy().contains("WindowsApps")).map(|d| d.join(name)).find(|p| p.is_file())
}

impl Tool {
    fn find() -> Option<Tool> {
        let here = crate::store::tools_dir();
        if let (py, Some(python)) = (here.join("yt-dlp.pyz"), on_path("python.exe")) {
            if py.is_file() {
                return Some(Tool::Python(python, py));
            }
        }
        let own = here.join("yt-dlp.exe");
        if own.is_file() { Some(Tool::Program(own)) } else { on_path("yt-dlp.exe").map(Tool::Program) }
    }
    fn command(&self) -> Command {
        let mut c = match self {
            Tool::Python(python, zip) => {
                let mut c = Command::new(python);
                c.args(["-I", "-OO"]).arg(zip);
                c
            }
            Tool::Program(p) => Command::new(p),
        };
        win::no_window(&mut c);
        c
    }
}

pub fn has_tool() -> bool {
    Tool::find().is_some()
}

#[derive(Clone, Debug)]
pub struct Link {
    pub url: String,
    pub len: u64,
    pub born: Instant,
    /// Length of the song in seconds, 0 when unknown.
    pub secs: u32,
    /// When it starts to work, in seconds since 1970. YouTube refuses it sooner.
    from: f64,
    /// It works up to the song's end.
    whole: bool,
}

#[cfg(test)]
impl Link {
    pub fn made_up(len: u64) -> Link {
        Link { url: "x".into(), len, born: Instant::now(), secs: 0, from: 0.0, whole: true }
    }
}

impl Link {
    fn new(from: f64, url: String) -> Result<Link, String> {
        let part = |k: &str| url.split(['?', '&']).find_map(|p| p.strip_prefix(k)).map(String::from);
        let len = part("clen=").and_then(|v| v.parse().ok()).ok_or("YouTube's link has no length.")?;
        let secs = part("dur=").and_then(|v| v.parse::<f64>().ok()).map_or(0, |s| s.round() as u32);
        Ok(Link { url, len, born: Instant::now(), secs, from, whole: false })
    }
    /// Links stop working after some hours.
    pub fn fresh(&self) -> bool {
        self.born.elapsed() < Duration::from_secs(4 * 3600)
    }
}

/// The newest links, so going back to a song needs no lookup.
static LINKS: Mutex<Vec<(String, Link)>> = Mutex::new(Vec::new());

fn known(id: &str) -> Option<Link> {
    LINKS.lock().unwrap().iter().find(|(i, l)| i == id && l.fresh()).map(|(_, l)| l.clone())
}

fn remember(id: &str, l: &Link) {
    let mut all = LINKS.lock().unwrap();
    all.retain(|(i, _)| i != id);
    if all.len() >= 16 {
        all.remove(0);
    }
    all.push((id.into(), l.clone()));
}

/// This song's link stopped working.
pub fn forget_link(id: &str) {
    LINKS.lock().unwrap().retain(|(i, _)| i != id);
}

/// Find the address of a song's audio: a second or two, or at once when it is known. Setting `cancel` ends it at once.
pub fn lookup(id: &str, cancel: &AtomicBool) -> Result<Link, String> {
    if !valid_id(id) {
        return Err("This isn't a YouTube song.".into());
    }
    let mut last = String::new();
    // About every third link only holds the start of the song, whatever one does. Another one may be whole.
    for _ in 0..5 {
        let mut l = match known(id) {
            Some(l) => l,
            None => match Tool::find().ok_or(MISSING)? {
                Tool::Python(python, zip) => ask_worker(&python, &zip, id, cancel)?,
                tool => run(&tool, id, cancel)?,
            },
        };
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
        let until = (l.from + 0.3).min(now() + 12.0);
        while now() < until && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(40));
        }
        if cancel.load(Ordering::Relaxed) {
            remember(id, &l);
            return Err("Cancelled.".into());
        }
        if l.whole {
            return Ok(l);
        }
        match probe(&l) {
            Ok(()) => {
                l.whole = true;
                remember(id, &l);
                return Ok(l);
            }
            Err(e) => {
                forget_link(id);
                // All links of one yt-dlp session are alike in this, so the next one comes from a new session.
                AGAIN.store(true, Ordering::Relaxed);
                last = if e.contains("refused") { "YouTube only gave the start of this song. Try again in a moment.".into() } else { e };
            }
        }
    }
    Err(last)
}

// ---- the lookup helper ----

/// yt-dlp kept running between lookups: starting it is most of the time a lookup takes.
/// It reads "number id" lines and answers each with a line of JSON.
const SCRIPT: &str = r#"import sys, json
sys.path.insert(0, sys.argv[1])
import yt_dlp
class Quiet:
    debug = info = warning = error = lambda *a: None
def new():
    y = yt_dlp.YoutubeDL({"quiet": True, "no_warnings": True, "logger": Quiet(), "format": "140", "cachedir": False, "socket_timeout": 10, "noplaylist": True, "js_runtimes": {}}, auto_init=False)
    y.add_info_extractor(yt_dlp.extractor.get_info_extractor("Youtube")())
    return y
y = new()
for line in sys.stdin:
    n, i, *again = line.split()
    if again:
        y = new()
    try:
        r = y.extract_info("https://www.youtube.com/watch?v=" + i, download=False)
        o = {"n": int(n), "at": r.get("available_at") or 0, "url": r["url"]}
    except Exception as e:
        o = {"n": int(n), "error": str(e)}
    print(json.dumps(o), flush=True)
"#;

struct Worker {
    child: Child,
    _job: win::Job,
    to: ChildStdin,
    from: Receiver<String>,
    /// Number and song of the question it is working on.
    busy: Option<(u64, String)>,
    n: u64,
    used: Instant,
    resting: bool,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
/// The next question needs a new yt-dlp session.
static AGAIN: AtomicBool = AtomicBool::new(false);

fn worker() -> std::sync::MutexGuard<'static, Option<Worker>> {
    WORKER.lock().unwrap_or_else(|e| e.into_inner())
}

impl Worker {
    fn start(python: &Path, zip: &Path) -> Result<Worker, String> {
        let mut c = Command::new(python);
        c.args(["-I", "-OO", "-c", SCRIPT]).arg(zip).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        win::no_window(&mut c);
        let mut child = c.spawn().map_err(|_| MISSING)?;
        let job = win::Job::new(&child, LOOKUP_MB);
        let (to, out) = (child.stdin.take().ok_or(MISSING)?, child.stdout.take().ok_or(MISSING)?);
        let (tx, from) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for l in std::io::BufRead::lines(std::io::BufReader::new(out)).map_while(Result::ok) {
                if tx.send(l).is_err() {
                    return;
                }
            }
        });
        Ok(Worker { child, _job: job, to, from, busy: None, n: 0, used: Instant::now(), resting: false })
    }

    /// Take an answer in. Gives back the song it is about.
    fn take(&mut self, line: &str) -> Option<(String, Result<Link, String>)> {
        let v: Value = serde_json::from_str(line).ok()?;
        let (_, id) = self.busy.take_if(|b| v["n"].as_u64() == Some(b.0))?;
        self.used = Instant::now();
        let r = match v["url"].as_str().filter(|u| u.starts_with("https://")) {
            Some(u) => Link::new(v["at"].as_f64().unwrap_or(0.0), u.into()),
            None => {
                let (e, why) = (v["error"].as_str().unwrap_or(""), explain(v["error"].as_str().unwrap_or("")));
                if why == explain("") {
                    crate::store::log(&format!("yt-dlp: {}", reason(e, &id)));
                }
                Err(why)
            }
        };
        if let Ok(l) = &r {
            remember(&id, l);
        }
        Some((id, r))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn ask_worker(python: &Path, zip: &Path, id: &str, cancel: &AtomicBool) -> Result<Link, String> {
    let mut slot = worker();
    let end = Instant::now() + Duration::from_secs(40);
    for fresh in [false, true] {
        if slot.is_none() {
            *slot = Some(Worker::start(python, zip)?);
        }
        let Some(w) = slot.as_mut() else { break };
        // A question nobody waits for any more may still be open; its answer is kept for later.
        let broke = loop {
            if w.busy.is_none() {
                w.n += 1;
                w.resting = false;
                w.used = Instant::now();
                if writeln!(w.to, "{} {id}{}", w.n, if AGAIN.swap(false, Ordering::Relaxed) { " new" } else { "" }).and_then(|_| w.to.flush()).is_err() {
                    break true;
                }
                w.busy = Some((w.n, id.into()));
            }
            match w.from.recv_timeout(Duration::from_millis(30)) {
                Ok(l) => {
                    if let Some((_, r)) = w.take(&l).filter(|(i, _)| i == id) {
                        // A helper that is confused or has grown old makes room for a new one.
                        let odd = r.as_ref().is_err_and(|e| *e == explain(""));
                        if odd && !fresh {
                            break true;
                        }
                        if odd || w.n >= 200 {
                            *slot = None;
                        }
                        return r;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break true,
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled.".into());
            }
            if Instant::now() > end {
                break false;
            }
        };
        *slot = None;
        if !broke {
            return Err("YouTube took too long to answer.".into());
        }
        if fresh {
            break;
        }
    }
    Err(explain(""))
}

/// Called now and then: the helper gives its memory back right after use, and ends after a few quiet minutes.
pub fn rest() {
    let Ok(mut slot) = WORKER.try_lock() else { return };
    let Some(w) = slot.as_mut() else { return };
    while let Ok(l) = w.from.try_recv() {
        w.take(&l);
    }
    let idle = w.used.elapsed();
    if idle > Duration::from_secs(300) {
        *slot = None;
    } else if !w.resting && w.busy.is_none() && idle > Duration::from_secs(3) {
        w.resting = true;
        win::trim_child(&w.child);
    }
}

fn run(tool: &Tool, id: &str, cancel: &AtomicBool) -> Result<Link, String> {
    let mut child = tool
        .command()
        .args(["--ignore-config", "--no-js-runtimes", "--no-playlist", "--no-warnings", "--no-cache-dir", "--ies", "youtube", "--socket-timeout", "10", "-f", "140", "--print", "%(available_at)s %(urls)s", "--"])
        .arg(format!("https://www.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| MISSING)?;
    // Everything yt-dlp starts shares the limit, and ends with this guard.
    let job = win::Job::new(&child, LOOKUP_MB);
    let end = Instant::now() + Duration::from_secs(40);
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if matches!(tool, Tool::Program(_)) {
            job.limit_children(&child, LOOKUP_MB); // its .exe starts a second process
        }
        if cancel.load(Ordering::Relaxed) || Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if Instant::now() > end { "YouTube took too long to answer." } else { "Cancelled." }.into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    let Some((at, url)) = link_line(&String::from_utf8_lossy(&o.stdout)) else { return Err(explain(&String::from_utf8_lossy(&o.stderr))) };
    Link::new(at, url)
}

/// From when the link works (0 when that isn't known), and the link.
fn link_line(out: &str) -> Option<(f64, String)> {
    out.lines().filter_map(|l| l.trim().split_once(' ')).find(|(_, u)| u.starts_with("https://")).map(|(t, u)| (t.parse().unwrap_or(0.0), u.to_string()))
}

/// Read the song's last bytes: some links only work for its first part.
fn probe(l: &Link) -> Result<(), String> {
    piece(&l.url, l.len.saturating_sub(1024), l.len.saturating_sub(1)).map(|_| ())
}

pub fn piece(url: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
    let mut r = net::agent().get(url).header("range", format!("bytes={from}-{to}")).call().map_err(|e| net::plain(&e))?;
    if r.status().as_u16() != 206 {
        return Err(format!("YouTube refused the audio ({}).", r.status().as_u16()));
    }
    r.body_mut().with_config().limit(to - from + 1).read_to_vec().map_err(|_| "No connection.".into())
}

/// The start of an error for the log, without links and without the song it is about.
fn reason(e: &str, id: &str) -> String {
    e.split_whitespace().filter(|w| !w.contains("://") && !w.contains(id)).collect::<Vec<_>>().join(" ").chars().take(160).collect()
}

/// yt-dlp's error as one plain sentence.
pub fn explain(err: &str) -> String {
    let e = err.to_lowercase();
    for (sign, say) in [
        ("join this channel", "This video is only for paying members of the channel."),
        ("live event will begin", "This video isn't out yet."),
        ("premieres in", "This video isn't out yet."),
        ("private video", "This song is private."),
        ("confirm your age", "YouTube wants a sign-in for this song. Choose another version."),
        ("not a bot", "YouTube is asking for a sign-in from this network right now. Try again later."),
        ("protect our community", "YouTube wants a sign-in for this song. Choose another version."),
        ("not available in your country", "This song isn't available in your country."),
        ("service unavailable", "YouTube is busy right now. Try again in a moment."),
        ("http error 5", "YouTube is busy right now. Try again in a moment."),
        ("unavailable", "YouTube no longer has this song."),
        ("removed", "YouTube no longer has this song."),
        ("requested format is not available", "This song has no audio TermiPlay can play."),
        ("getaddrinfo", "No connection."),
        ("timed out", "YouTube took too long to answer."),
    ] {
        if e.contains(sign) {
            return say.into();
        }
    }
    "YouTube songs can't be looked up right now. If this keeps happening, run: termi-play update".into()
}

pub fn has_python() -> bool {
    on_path("python.exe").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_page_that_is_missing_means_a_missing_song() {
        assert_eq!(no_page(404), Ok(true));
        for status in [200, 400, 401, 403] {
            assert_eq!(no_page(status), Ok(false), "{status}");
        }
        assert!(no_page(429).is_err() && no_page(503).is_err());
    }

    #[test]
    fn a_playlist_that_was_cut_short_is_not_taken_for_whole() {
        let song = |id: &str| json!({"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": id}, "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "T"}]}}}, {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "A"}]}}}]}});
        let page = |says: &str| json!({"musicResponsiveHeaderRenderer": {"title": {"runs": [{"text": "L"}]}, "secondSubtitle": {"runs": [{"text": says}, {"text": " \u{2022} "}, {"text": "1 hour"}]}}, "all": [song("aaaaaaaaaaa"), song("bbbbbbbbbbb")], "continuationCommand": {"token": "x"}});
        let end = |first, next: Value| whole(first, |_| Ok(next.clone())).map(|(_, t, cut)| (t.len(), cut));
        assert_eq!(end(page("3 songs"), json!({})), Ok((2, true)), "an empty page where a song was to come");
        assert_eq!(end(page(""), json!({})), Ok((2, true)));
        assert_eq!(end(page("2 songs"), json!({})), Ok((2, false)), "what comes after the last song may be empty");
        assert_eq!(end(page("3 songs"), json!({"all": [song("ccccccccccc")]})), Ok((3, false)));
        let last = |says| {
            let mut p = page(says);
            p.as_object_mut().unwrap().remove("continuationCommand");
            whole(p, |_| panic!("there is no other page")).map(|(_, t, cut)| (t.len(), cut))
        };
        assert_eq!(last("300 songs"), Ok((2, true)), "fewer than YouTube names");
        assert_eq!((last("2 songs"), last("")), (Ok((2, false)), Ok((2, false))));
        assert!(whole(page("3 songs"), |_| Err("No connection.".into())).is_err());
    }

    #[test]
    fn a_song_and_its_video_are_one_song() {
        let e = |id: &str| json!({"playlistPanelVideoRenderer": {"videoId": id, "title": {"runs": [{"text": "T"}]}}});
        let v = json!({"contents": [e("aaaaaaaaaaa"), {"wrapper": {"primaryRenderer": e("bbbbbbbbbbb"), "counterpart": [{"counterpartRenderer": e("ccccccccccc")}]}}]});
        let ids: Vec<String> = panel_songs(&v).iter().map(|t| t.id.to_string()).collect();
        assert_eq!(ids, ["aaaaaaaaaaa", "bbbbbbbbbbb"]);
    }

    #[test]
    fn covers_come_only_from_the_picture_servers() {
        assert!(cover_host("https://i.ytimg.com/vi/x.jpg") && cover_host("https://lh3.googleusercontent.com/a"));
        for bad in ["https://evil.example?.ytimg.com", "https://evil.example#.ytimg.com", "https://evil.example\\.ytimg.com", "https://a@evil.example/.ytimg.com", "http://i.ytimg.com/a"] {
            assert!(!cover_host(bad), "{bad}");
        }
        assert!(made_by_hand("RDCLAK5uy_x") && !made_by_hand("RDAMPLOLAK5uy_x"));
    }

    #[test]
    fn reads_search_results() {
        let v: Value = serde_json::from_str(include_str!("../tests/data/search.json")).unwrap();
        let s = songs(&v);
        assert_eq!(s.len(), 4);
        assert_eq!((&*s[0].title, &*s[0].artist, s[0].secs, &*s[0].id), ("Kesariya (From \"Brahmastra\")", "Arijit Singh", 269, "NJAv_7lHUIU"));
        assert!(s[0].cover.as_ref().unwrap().contains("w120"));
        assert!(kinds(&v).iter().all(|k| k.1.starts_with("MUSIC_VIDEO_TYPE_")), "{:?}", kinds(&v)[0].1);
    }

    #[test]
    fn reads_a_playlist() {
        let v: Value = serde_json::from_str(include_str!("../tests/data/playlist.json")).unwrap();
        let s = songs(&v);
        assert_eq!((&*s[0].title, &*s[0].artist, s[0].secs), ("BELLAKEO", "Peso Pluma & Anitta", 235));
    }

    #[test]
    fn skips_incomplete_entries() {
        let v = json!([{"musicResponsiveListItemRenderer": {}}, {"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": "x"}}}]);
        assert!(songs(&v).is_empty());
    }

    #[test]
    fn reads_addresses() {
        assert_eq!(list_id("https://music.youtube.com/playlist?list=PLabc_-9&si=x").as_deref(), Some("PLabc_-9"));
        assert_eq!(list_id("https://evil.example/playlist?list=PLabc"), None);
        assert_eq!(list_id("https://www.youtube.com/playlist?list=a%22b"), None);
        assert_eq!(song_id("https://youtu.be/NJAv_7lHUIU?t=3").as_deref(), Some("NJAv_7lHUIU"));
        assert_eq!(song_id("https://www.youtube.com/watch?v=short"), None);
        for u in ["youtu.be/NJAv_7lHUIU?si=abc", "https://www.youtube.com/watch?app=desktop&v=NJAv_7lHUIU&list=RDNJAv_7lHUIU&start_radio=1", "https://youtube.com/shorts/NJAv_7lHUIU?feature=share", "https://www.youtube.com/live/NJAv_7lHUIU", "music.youtube.com/watch?v=NJAv_7lHUIU&si=x", " http://m.youtube.com/watch?v=NJAv_7lHUIU#t=3 "] {
            assert_eq!(song_id(u).as_deref(), Some("NJAv_7lHUIU"), "{u}");
        }
        assert_eq!(song_id("https://notyoutube.com/watch?v=NJAv_7lHUIU"), None);
    }

    #[test]
    fn times() {
        assert_eq!((seconds("4:29"), seconds("1:02:03"), seconds("2022"), seconds("a:b")), (Some(269), Some(3723), None, None));
    }

    #[test]
    fn the_log_gets_the_reason_but_not_the_song() {
        assert_eq!(reason("ERROR: [youtube] abc123: Odd thing; see https://x.y/z?v=abc123 now", "abc123"), "ERROR: [youtube] Odd thing; see now");
    }

    #[test]
    fn explains_errors() {
        assert_eq!(explain("ERROR: [youtube] x: Private video. Sign in"), "This song is private.");
        assert!(explain("ERROR: [youtube] x: Please sign in. This helps protect our community. Use --cookies").contains("for this song"));
        assert!(explain("something new").contains("termi-play update"));
        assert_eq!(explain("ERROR: [youtube] x: Join this channel to get access to members-only content like this video, and other exclusive perks."), "This video is only for paying members of the channel.");
        for e in ["This live event will begin in a few moments.", "ERROR: [youtube] x: Premieres in 2 days"] {
            assert_eq!(explain(e), "This video isn't out yet.");
        }
    }

    #[test]
    fn cookies_need_a_login_and_stay_out_of_other_sites() {
        let f = "# x\n.youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tabc\n.example.com\tTRUE\t/\tTRUE\t0\tother\tzzz\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tq\n";
        let c = Cookies::parse(f).unwrap();
        assert_eq!(c.header, "SAPISID=abc; SID=q");
        assert!(c.sign().starts_with("SAPISIDHASH "));
        assert!(Cookies::parse("nothing").is_err());
    }

    #[test]
    fn links_come_with_their_starting_time() {
        assert_eq!(link_line("x\n1767.5 https://a/b\r\n"), Some((1767.5, "https://a/b".into())));
        assert_eq!(link_line("NA https://a/b"), Some((0.0, "https://a/b".into())));
        assert_eq!(link_line("NA NA"), None);
    }

    /// Needs the network and yt-dlp: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_search_and_lookup() {
        let s = search("come as you are nirvana").unwrap();
        assert!(s.len() > 5, "{}", s.len());
        let l = lookup(&s[0].id, &AtomicBool::new(false)).unwrap();
        assert!(piece(&l.url, l.len / 2, l.len / 2 + 4095).unwrap().len() == 4096);
    }

    /// How long each step takes: cargo test -- --ignored live_speed
    #[test]
    #[ignore]
    fn live_speed() {
        let go = AtomicBool::new(false);
        let took = |t: Instant| t.elapsed().as_millis();
        let t = Instant::now();
        warm();
        println!("warm up {} ms", took(t));
        for w in ["come as", "come as you are", "kesariya", "blinding li"] {
            let t = Instant::now();
            let quick = instant(w).unwrap();
            let a = took(t);
            let t = Instant::now();
            let n = search(w).unwrap().len();
            println!("{w}: quick {a} ms ({} songs), full {} ms ({n} songs)", quick.len(), took(t));
            assert!(quick.iter().all(|t| !t.artist.is_empty()));
        }
        for id in ["dQw4w9WgXcQ", "vabnZ9-ex7o"] {
            let t = Instant::now();
            let s = one(id).unwrap();
            println!("song from a link {} ms: {} by {}, {} s", took(t), s[0].title, s[0].artist, s[0].secs);
        }
        println!("mix: {} songs", playlist("RDdQw4w9WgXcQ", None).unwrap().tracks.len());
        for id in ["ZEMBDKMtHqM", "vabnZ9-ex7o", "hTWKbfoikeg", "ZEMBDKMtHqM"] {
            let t = Instant::now();
            let l = lookup(id, &go);
            println!("audio link {} ms: {:?}", took(t), l.map(|l| l.secs));
        }
        std::thread::sleep(Duration::from_millis(3200));
        rest();
        let t = Instant::now();
        println!("after resting {} ms {:?}", took(t), lookup("fJ9rUzIMcZQ", &go).map(|l| l.secs));
        println!("  took {} ms, helper and test together {} MB", took(t), win::memory_mb());
        // A lookup nobody waits for must not block the next one.
        let stop = AtomicBool::new(true);
        assert!(lookup("JGwWNGJdvx8", &stop).is_err());
        let t = Instant::now();
        println!("after a cancelled one {} ms {}", { let ok = lookup("CevxZvSJLk8", &go).is_ok(); assert!(ok); took(t) }, "ok");
    }
}
