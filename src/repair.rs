//! Songs that no longer play and what can take their place, and the best copy of a song.
//! Nothing here downloads sound: YouTube is only asked whether a song is there, and what it is.
use crate::model::{Service, Track};
use crate::playlist::{self, Playlist, Wanted};
use crate::youtube;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// What is known about one song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Plays,
    /// It never plays here again, and why.
    Gone(&'static str),
    /// YouTube's answer doesn't settle it.
    Unsure,
    /// YouTube doesn't want to answer this network now. That says nothing about the song.
    Refused,
    /// No answer.
    Lost,
}

/// A song that no longer plays, and the copy that could take its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    pub was: Track,
    pub why: &'static str,
    pub now: Option<Track>,
    /// Both lengths are known and fit. Otherwise somebody has to listen first.
    pub sure: bool,
    /// A copy was looked for.
    pub searched: bool,
}

/// What a look through a playlist found. Nothing is changed yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub id: u64,
    pub swaps: Vec<Swap>,
    pub checked: usize,
    pub unsure: usize,
    /// Songs that weren't asked about, because the check ended early.
    pub left: Vec<Track>,
    /// Why it ended early.
    pub end: Option<&'static str>,
}

impl Found {
    /// What there is still to ask: about songs, or for copies of them.
    pub fn open(&self) -> usize {
        self.left.len() + self.swaps.iter().filter(|s| !s.searched).count()
    }
}

/// The ways to the services, so that the tests need none.
pub struct Web<'a> {
    pub check: &'a (dyn Fn(&str) -> Check + Sync),
    pub search: &'a (dyn Fn(&str, Service) -> Result<Vec<Track>, String> + Sync),
    pub stop: &'a AtomicBool,
    pub tell: &'a (dyn Fn(String) + Sync),
    /// The time between two questions: for the first FEW of a check, up to MANY, and after them.
    pub rest: [Duration; 3],
}

/// Songs that are asked about at the same time.
const LINES: usize = 3;
/// A short list is done quickly. A long one goes slowly, or YouTube might refuse this whole network, playing included.
pub const REST: [Duration; 3] = [Duration::from_millis(250), Duration::from_millis(1000), Duration::from_millis(4000)];
const FEW: usize = 50;
const MANY: usize = 300;

/// The pause after this many questions.
fn pause(rest: &[Duration; 3], asked: usize) -> Duration {
    rest[(asked >= FEW) as usize + (asked >= MANY) as usize]
}

/// About how long so many questions take, in words.
fn how_long(rest: &[Duration; 3], asked: usize, more: usize) -> String {
    let secs = (asked..asked + more).map(|n| pause(rest, n)).sum::<Duration>().as_secs();
    match secs.div_ceil(60) {
        0 | 1 => "about a minute".into(),
        m @ 2..=90 => format!("about {m} minutes"),
        m => format!("about {} hours", (m + 30) / 60),
    }
}
/// So many questions in a row without an answer mean the connection is gone.
const LOST: usize = 4;
/// Copies that are tried before a song counts as not found.
const TRIES: usize = 3;
/// Copies that are shown.
const SHOWN: usize = 8;

/// What a copy is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The record itself, from its label.
    Official,
    Video,
    Upload,
    Unknown,
    /// A file of the user's own.
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub track: Track,
    /// The song that was asked about.
    pub yours: bool,
    pub why: String,
}

// ---- does it still play? ----

const REFUSED: &str = "YouTube doesn't want to answer this network right now, so the check stopped. Nothing was changed. Go on with it later.";
const AWAY: &str = "YouTube couldn't be reached, so the check stopped. Nothing was changed. Go on with it later.";

const STOPPED: &str = "You stopped the check. What was found is kept, and you can go on with it.";
const PARTLY: &str = "Some searches got no answer. Go on with them later.";
const NOT_NOW: &str = "YouTube doesn't want to answer this network right now. Try again later.";

/// An error instead of an answer. Only YouTube itself can refuse; the rest is the connection, or YouTube being busy.
fn failure(e: &str) -> Check {
    if e.starts_with("YouTube answered 4") { Check::Refused } else { Check::Lost }
}

/// Everything an answer says in words. YouTube keeps the explanation in several places, and moves it now and then.
fn texts(v: &Value, out: &mut String) {
    let mut add = |s: &str| {
        out.push_str(s);
        out.push(' ');
    };
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match x {
                    Value::String(s) if ["reason", "text", "simpleText", "content"].contains(&k.as_str()) => add(s),
                    Value::Array(a) if k == "messages" && a.iter().any(Value::is_string) => a.iter().filter_map(Value::as_str).for_each(&mut add),
                    _ => {}
                }
            }
            m.values().for_each(|x| texts(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| texts(x, out)),
        _ => {}
    }
}

/// What YouTube's answer about a song means. `missing` asks another of its pages whether the song is gone.
fn verdict(answer: Result<Value, String>, missing: impl FnOnce() -> Result<bool, String>) -> Check {
    let v = match answer {
        Ok(v) => v,
        Err(e) => return failure(&e),
    };
    let p = &v["playabilityStatus"];
    let status = p["status"].as_str().unwrap_or("");
    let mut said = String::new();
    texts(p, &mut said);
    let said = said.to_lowercase().replace('\u{2019}', "'");
    let has = |signs: &[&str]| signs.iter().any(|s| said.contains(s));
    // Before anything else, whatever the status is: a refusal may look like a song that is gone.
    if has(&["not a bot", "protect our community", "try again later", "try again in", "unusual traffic", "too many requests"]) {
        return Check::Refused;
    }
    // It asks for a page to be reloaded because no player asked; a song that is gone is told before that.
    if status == "OK" || has(&["needs to be reloaded"]) {
        return Check::Plays;
    }
    for (signs, why) in [
        (&["is private", "private video"][..], "it is private now"),
        (&["confirm your age", "age-restricted", "inappropriate for some"], "YouTube wants a sign-in for it"),
        (&["country"], "it isn't available in your country"),
        (&["premium members", "members-only", "join this channel"], "it is only for paying members"),
        (&["removed", "terminated", "no longer available", "isn't available anymore", "closed their"], "YouTube no longer has it"),
    ] {
        if has(signs) {
            return Check::Gone(why);
        }
    }
    match status {
        "LOGIN_REQUIRED" => Check::Refused,
        "ERROR" if has(&["unavailable", "not available", "isn't available"]) => match missing() {
            Ok(true) => Check::Gone("YouTube no longer has it"),
            Ok(false) => Check::Unsure,
            Err(e) => failure(&e),
        },
        _ => Check::Unsure,
    }
}

/// Ask YouTube whether this song is still there: one small question, two when it seems to be gone.
pub fn check(id: &str) -> Check {
    verdict(youtube::about(id), || youtube::missing(id))
}

// ---- repairing a playlist ----

/// Lets one question through at a time, and keeps the pause between them.
struct Gate {
    /// When the next question may go, and how many went.
    next: Mutex<(Instant, usize)>,
    rest: [Duration; 3],
}

impl Gate {
    /// Wait for a turn. False when everything was stopped meanwhile.
    fn pass(&self, stop: &dyn Fn() -> bool) -> bool {
        let at = {
            let mut next = self.next.lock().unwrap();
            let at = next.0.max(Instant::now());
            *next = (at + pause(&self.rest, next.1), next.1 + 1);
            at
        };
        loop {
            if stop() {
                return false;
            }
            let left = at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            std::thread::sleep(left.min(Duration::from_millis(50)));
        }
    }
}

/// Why a look ends early.
type End = &'static str;

/// Find the songs of this playlist that no longer play, and a copy for each. `here` are songs saved on this PC, which play whatever YouTube does.
/// With `before`, a look that ended early goes on.
pub fn repair(p: &Playlist, here: &HashSet<String>, before: Option<Found>, web: &Web) -> Found {
    // Going on is slow from the start, and as slow as it was.
    let asked = before.as_ref().map_or(0, |b| b.checked.max(FEW));
    let gate = Gate { next: Mutex::new((Instant::now(), asked)), rest: web.rest };
    let mut seen = HashSet::new();
    let all: Vec<&Track> = p.tracks.iter().filter(|t| t.service == Service::YouTube && !here.contains(&*t.id) && seen.insert(t.id.clone())).collect();
    let mut f = before.unwrap_or_else(|| Found { id: p.id, swaps: Vec::new(), checked: 0, unsure: 0, left: all.iter().map(|t| (*t).clone()).collect(), end: None });
    f.end = None;
    // The playlist may have changed since.
    f.left.retain(|t| all.contains(&t));
    f.swaps.retain(|s| all.contains(&&s.was));
    let songs = std::mem::take(&mut f.left);
    let (checks, end) = check_all(&songs, asked, &gate, web);
    for (t, c) in songs.into_iter().zip(checks) {
        match c {
            None => f.left.push(t),
            // With the connection gone, no answer means it has yet to be asked.
            Some(Check::Lost) if end.is_some() => f.left.push(t),
            Some(c) => {
                f.checked += 1;
                match c {
                    Check::Gone(why) => f.swaps.push(Swap { was: t, why, now: None, sure: false, searched: false }),
                    Check::Unsure | Check::Lost => f.unsure += 1,
                    _ => {}
                }
            }
        }
    }
    f.end = end.or_else(|| find_copies(p, &mut f.swaps, &gate, web).err());
    if f.end.is_none() && f.open() > 0 {
        f.end = Some(PARTLY);
    }
    f
}

/// Ask about every song. Songs without an answer stay None when it ends early.
fn check_all(songs: &[Track], asked: usize, gate: &Gate, web: &Web) -> (Vec<Option<Check>>, Option<End>) {
    let (next, lost) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (all, end) = (Mutex::new((vec![None; songs.len()], 0)), Mutex::new(None));
    let over = || web.stop.load(Relaxed) || end.lock().unwrap().is_some();
    let line = || {
        while !over() {
            let i = next.fetch_add(1, Relaxed);
            let Some(t) = songs.get(i) else { return };
            if !gate.pass(&over) {
                return;
            }
            let c = (web.check)(&t.id);
            if c == Check::Refused {
                *end.lock().unwrap() = Some(REFUSED);
                return;
            }
            {
                let mut all = all.lock().unwrap();
                all.0[i] = Some(c);
                all.1 += 1;
                let left = songs.len() - all.1;
                (web.tell)(format!("Checking songs: {} of {}, {left} left, {}", all.1, songs.len(), how_long(&web.rest, asked + all.1, left)));
            }
            if c != Check::Lost {
                lost.store(0, Relaxed);
            } else if lost.fetch_add(1, Relaxed) + 1 >= LOST {
                end.lock().unwrap().get_or_insert(AWAY);
            }
        }
    };
    std::thread::scope(|s| (0..LINES.min(songs.len())).for_each(|_| _ = s.spawn(&line)));
    let end = if web.stop.load(Relaxed) { Some(STOPPED) } else { end.into_inner().unwrap() };
    (all.into_inner().unwrap().0, end)
}

/// A copy for every dead song that has none yet.
fn find_copies(p: &Playlist, swaps: &mut [Swap], gate: &Gate, web: &Web) -> Result<(), End> {
    let mut taken: HashSet<String> = p.tracks.iter().chain(swaps.iter().filter_map(|s| s.now.as_ref())).map(|t| t.id.to_string()).collect();
    let (n, mut lost) = (swaps.iter().filter(|s| !s.searched).count(), 0);
    for (i, s) in swaps.iter_mut().filter(|s| !s.searched).enumerate() {
        (web.tell)(format!("Looking for other copies: {} of {n}, {} left", i + 1, n - i - 1));
        let (now, failed) = replace(&s.was, &taken, gate, web, &mut lost)?;
        // Without every answer, "no copy" isn't known.
        s.searched = now.is_some() || !failed;
        s.now = now;
        s.sure = s.now.as_ref().is_some_and(|t| t.secs > 0 && s.was.secs > 0);
        taken.extend(s.now.iter().map(|n| n.id.to_string()));
    }
    Ok(())
}

/// What to search for. "Artist - Title" from somebody's channel is found by its title alone; the channel's name only leads astray.
fn queries(w: &Wanted) -> Vec<String> {
    let mut all = vec![playlist::words(w)];
    let named = w.title.to_lowercase().contains(w.artist.trim_end_matches(" - Topic").trim_end_matches("VEVO").to_lowercase().as_str());
    if !named && [" - ", " – ", " — ", " | "].iter().any(|d| w.title.contains(d)) {
        all.push(playlist::words(&Wanted { artist: String::new(), ..w.clone() }));
    }
    all
}

/// A copy of this song that plays, from YouTube if there is one, and whether some question about it got no answer.
fn replace(t: &Track, taken: &HashSet<String>, gate: &Gate, web: &Web, lost: &mut usize) -> Result<(Option<Track>, bool), End> {
    let mut failed = false;
    let w = Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: Some(t.clone()) };
    let words = queries(&w);
    let turn = || if gate.pass(&|| web.stop.load(Relaxed)) { Ok(()) } else { Err(STOPPED) };
    for (s, words) in [Service::YouTube, Service::Spotify].into_iter().flat_map(|s| words.iter().map(move |q| (s, q))) {
        turn()?;
        let mut found = match (web.search)(words, s) {
            Ok(v) => v,
            Err(e) if failure(&e) == Check::Refused => return Err(REFUSED),
            Err(_) => {
                failed = true;
                *lost += 1;
                if *lost >= LOST {
                    return Err(AWAY);
                }
                continue;
            }
        };
        *lost = 0;
        found.retain(|f| !taken.contains(&*f.id));
        for _ in 0..TRIES {
            let Some(i) = playlist::best(&w, &found) else { break };
            let one = found.swap_remove(i);
            if s == Service::Spotify {
                return Ok((Some(one), false));
            }
            turn()?;
            match (web.check)(&one.id) {
                Check::Plays => return Ok((Some(one), false)),
                Check::Lost => failed = true,
                Check::Refused => return Err(REFUSED),
                _ => {}
            }
        }
    }
    Ok((None, failed))
}

/// A song that gave way to another copy, and where that was.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    at: usize,
    pub was: Track,
    now: Track,
}

/// Put the second song of each pair everywhere the first one is, unless it is there already.
pub fn swap(tracks: &mut [Track], pairs: &[(Track, Track)]) -> Vec<Change> {
    let mut done = Vec::new();
    for (was, now) in pairs {
        if tracks.contains(now) {
            continue;
        }
        for (at, t) in tracks.iter_mut().enumerate().filter(|t| t.1 == was) {
            done.push(Change { at, was: std::mem::replace(t, now.clone()), now: now.clone() });
        }
    }
    done
}

/// Undo a `swap`. Gives back how many songs are back, and how many were there already because somebody put them back by hand.
pub fn restore(tracks: &mut [Track], done: &[Change]) -> (usize, usize) {
    let by_hand: Vec<bool> = done.iter().map(|c| tracks.contains(&c.was)).collect();
    let (mut back, mut there) = (0, 0);
    for (c, by_hand) in done.iter().zip(by_hand) {
        // At its old place, or wherever it was moved to since.
        let at = Some(c.at).filter(|i| tracks.get(*i) == Some(&c.now)).or_else(|| tracks.iter().position(|t| *t == c.now));
        if by_hand {
            there += 1;
        } else if let Some(i) = at {
            tracks[i] = c.was.clone();
            back += 1;
        }
    }
    (back, there)
}

// ---- the best copy ----

/// YouTube's own word for what a video is.
fn kind(word: &str) -> Kind {
    match word {
        "MUSIC_VIDEO_TYPE_ATV" => Kind::Official,
        "MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC" => Kind::Video,
        "MUSIC_VIDEO_TYPE_UGC" => Kind::Upload,
        _ => Kind::Unknown,
    }
}

/// How it sounds, with a number that is higher the better. TermiPlay always takes YouTube's AAC sound, and Spotify's best with Premium.
fn sound(t: &Track, premium: bool) -> (u8, String) {
    match t.service {
        Service::Spotify if premium => (2, "Ogg 320 kbps".into()),
        Service::Local => {
            let kind = t.id.rsplit('.').next().unwrap_or("").to_uppercase();
            (if ["FLAC", "WAV", "AIFF", "AIF"].contains(&kind.as_str()) { 3 } else { 1 }, kind)
        }
        _ => (1, "AAC 128 kbps".into()),
    }
}

/// The copies of this song among `found`, best first: what it is counts most, then how close its length is, then the sound. Other recordings are left out.
/// `heard` is where a song of Apple Music plays from, if that is known.
pub fn rank(t: &Track, own: Kind, found: Vec<(Track, Kind)>, premium: bool, heard: Option<Service>) -> Vec<Copy> {
    let own = found.iter().find(|f| f.0 == *t).map_or(own, |f| f.1);
    let w = Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: Some(t.clone()) };
    let any = Wanted { secs: 0, ..w.clone() };
    let mut all: Vec<(Track, Kind)> = vec![(t.clone(), own)];
    for (f, k) in found {
        let fits = |w: &Wanted| playlist::best(w, std::slice::from_ref(&f)).is_some();
        // A video often has a scene before or after the song, so its record may be shorter.
        let record = own == Kind::Video && k == Kind::Official && f.secs.abs_diff(t.secs) <= 90;
        if !all.iter().any(|a| a.0 == f) && (fits(&w) || (record && fits(&any))) {
            all.push((f, k));
        }
    }
    let mut all: Vec<((u8, u8, u8), Copy)> = all.into_iter().map(|(c, k)| {
        let yours = c == *t;
        let borrowed = c.service == Service::Spotify && !premium;
        let (source, what) = match k {
            _ if c.service == Service::Apple => (1, match heard {
                Some(Service::Spotify) => "plays from Spotify",
                Some(_) => "plays from YouTube",
                None => "from Apple Music's list",
            }),
            _ if borrowed => (1, "plays from YouTube"),
            Kind::Official => (3, "official audio"),
            Kind::File => (3, "your own file"),
            Kind::Video => (2, "official video"),
            Kind::Unknown => (1, "source not known"),
            Kind::Upload => (0, "someone's upload"),
        };
        let apart = c.secs.abs_diff(t.secs);
        let (near, length) = match apart {
            _ if yours => (3, String::new()),
            _ if c.secs == 0 || t.secs == 0 => (1, "length not known, ".into()),
            0..=2 => (3, "same length, ".into()),
            _ => (if apart <= 7 { 2 } else { 0 }, format!("{apart} s {}, ", if c.secs > t.secs { "longer" } else { "shorter" })),
        };
        let (good, name) = match (c.service, heard) {
            (Service::Apple, None) => (1, String::new()),
            (Service::Apple, Some(s)) => sound(&Track { service: s, ..c.clone() }, premium),
            _ => sound(&c, premium),
        };
        ((source, near, good), Copy { track: c, yours, why: format!("{what}, {length}{name}").trim_end_matches(", ").into() })
    }).collect();
    // Equals stay as they were found, with yours before them.
    all.sort_by(|a, b| b.0.cmp(&a.0));
    if let Some(i) = all.iter().position(|c| c.1.yours).filter(|i| *i >= SHOWN) {
        all.swap(i, SHOWN - 1);
    }
    all.truncate(SHOWN);
    all.into_iter().map(|c| c.1).collect()
}

/// Copies of a song, best first, and what couldn't be looked through.
#[derive(Clone, Debug, PartialEq)]
pub struct Copies {
    pub all: Vec<Copy>,
    pub note: Option<String>,
}

/// Look for other copies of this song. `spotify` searches there, and gives None without Premium.
pub fn copies(t: &Track, heard: Option<Service>, spotify: &dyn Fn(&str) -> Option<Vec<Track>>) -> Result<Copies, String> {
    copies_from(t, heard, &youtube::about, &youtube::copies, spotify)
}

/// `about` asks what a song is; `search` finds songs, or videos when its bool is true.
fn copies_from(t: &Track, heard: Option<Service>, about: &dyn Fn(&str) -> Result<Value, String>, search: &dyn Fn(&str, bool) -> Result<Vec<(Track, String)>, String>, spotify: &dyn Fn(&str) -> Option<Vec<Track>>) -> Result<Copies, String> {
    let w = Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None };
    let own = match t.service {
        Service::Local => Kind::File,
        Service::Spotify | Service::Apple | Service::Podcast => Kind::Official,
        Service::YouTube => {
            let r = about(&t.id);
            let word = r.as_ref().ok().and_then(|v| v["videoDetails"]["musicVideoType"].as_str()).unwrap_or("").to_string();
            if verdict(r, || Ok(false)) == Check::Refused {
                return Err(NOT_NOW.into());
            }
            kind(&word)
        }
    };
    let mut words = queries(&w);
    let words = if matches!(own, Kind::Upload | Kind::Unknown) { words.pop() } else { words.into_iter().next() }.unwrap_or_default();
    let plain = |e: String| if failure(&e) == Check::Refused { NOT_NOW.to_string() } else { e };
    let mut found = search(&words, false).map_err(plain)?;
    let note = match search(&words, true) {
        Ok(v) => {
            found.extend(v);
            None
        }
        // The official songs are the better half, but it has to be said that the rest is missing.
        Err(e) => Some(format!("Videos are missing here. {}", plain(e))),
    };
    let mut found: Vec<(Track, Kind)> = found.into_iter().map(|(t, k)| (t, kind(&k))).collect();
    let theirs = spotify(&words);
    let premium = theirs.is_some();
    found.extend(theirs.unwrap_or_default().into_iter().map(|t| (t, Kind::Official)));
    Ok(Copies { all: rank(t, own, found, premium, heard), note })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(service: Service, id: &str, title: &str, secs: u32) -> Track {
        Track { service, id: id.into(), title: title.into(), artist: "Nirvana".into(), secs, cover: None }
    }
    fn yt(id: &str, title: &str, secs: u32) -> Track {
        t(Service::YouTube, id, title, secs)
    }
    fn says(status: &str, reason: &str, more: &str) -> Result<Value, String> {
        Ok(json!({"playabilityStatus": {"status": status, "reason": reason, "errorScreen": {"playerErrorMessageRenderer": {"subreason": {"runs": [{"text": more}]}}}}}))
    }
    fn judge(r: Result<Value, String>, missing: Result<bool, String>) -> Check {
        verdict(r, || missing)
    }
    fn list(n: usize) -> Playlist {
        Playlist { id: 7, name: "Mine".into(), tracks: (0..n).map(|i| yt(&format!("song{i}"), &format!("Title {i}"), 200)).collect(), from: None }
    }

    /// Look through `p` with made-up services. Gives back the result, how many were asked at once at most, and how many in all.
    fn look(p: &Playlist, check: impl Fn(&str) -> Check + Sync, search: impl Fn(&str, Service) -> Result<Vec<Track>, String> + Sync) -> (Found, usize, usize) {
        let (now, most, all) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        let check = |id: &str| {
            most.fetch_max(now.fetch_add(1, Relaxed) + 1, Relaxed);
            all.fetch_add(1, Relaxed);
            std::thread::sleep(Duration::from_millis(2));
            now.fetch_sub(1, Relaxed);
            check(id)
        };
        let r = repair(p, &HashSet::from(["saved".to_string()]), None, &Web { check: &check, search: &search, stop: &AtomicBool::new(false), tell: &|_| (), rest: [Duration::ZERO; 3] });
        (r, most.load(Relaxed), all.load(Relaxed))
    }

    #[test]
    fn only_a_clear_answer_makes_a_song_gone() {
        let no = || Ok(false);
        assert_eq!(judge(says("OK", "", ""), no()), Check::Plays);
        // What YouTube says to a question without a player; the song is there.
        assert_eq!(judge(says("UNPLAYABLE", "The page needs to be reloaded.", ""), no()), Check::Plays);
        for (status, reason, more) in [
            ("LOGIN_REQUIRED", "This video is private", ""),
            ("ERROR", "Video unavailable", "This video has been removed by the uploader"),
            ("ERROR", "Video unavailable", "This video is no longer available because the YouTube account associated with this video has been terminated."),
            ("UNPLAYABLE", "Video unavailable", "The uploader has not made this video available in your country"),
            ("LOGIN_REQUIRED", "Sign in to confirm your age", "This video may be inappropriate for some users."),
            ("UNPLAYABLE", "This video is only available to Music Premium members", ""),
        ] {
            assert!(matches!(judge(says(status, reason, more), no()), Check::Gone(_)), "{reason} {more}");
        }
        // Without a reason, another page of YouTube has to agree.
        assert!(matches!(judge(says("ERROR", "Video unavailable", ""), Ok(true)), Check::Gone(_)));
        assert_eq!(judge(says("ERROR", "Video unavailable", ""), no()), Check::Unsure);
        assert_eq!(judge(says("ERROR", "Video unavailable", ""), Err("No connection.".into())), Check::Lost);
        assert_eq!(judge(says("UNPLAYABLE", "Something new", ""), Ok(true)), Check::Unsure);
        assert_eq!(judge(Ok(json!({})), Ok(true)), Check::Unsure);
    }

    #[test]
    fn a_refusal_or_a_lost_connection_is_never_about_the_song() {
        for (reason, more) in [("Sign in to confirm you’re not a bot", "This helps protect our community."), ("Video unavailable", "This content isn't available, try again later."), ("Please sign in", "")] {
            assert_eq!(judge(says("LOGIN_REQUIRED", reason, more), Ok(true)), Check::Refused, "{reason}");
            assert_eq!(judge(says("ERROR", if reason == "Please sign in" { "Our systems have detected unusual traffic" } else { reason }, more), Ok(true)), Check::Refused, "{reason}");
        }
        assert_eq!(judge(Err("YouTube answered 429.".into()), Ok(true)), Check::Refused);
        assert_eq!(judge(Err("YouTube answered 403.".into()), Ok(true)), Check::Refused);
        for e in ["YouTube answered 503.", "No connection.", "The connection timed out.", "YouTube sent something unexpected."] {
            assert_eq!(judge(Err(e.into()), Ok(true)), Check::Lost, "{e}");
        }
    }

    #[test]
    fn dead_songs_get_the_same_song_from_elsewhere() {
        let mut p = list(6);
        p.tracks.extend([t(Service::Spotify, "sp", "Title 1", 200), yt("saved", "Saved", 200), t(Service::Local, "C:\\a.mp3", "File", 200)]);
        let dead = |id: &str| if ["song1", "song4", "deadcopy"].contains(&id) { Check::Gone("it is private") } else { Check::Plays };
        let (r, most, all) = look(&p, dead, |w, s| {
            Ok(match (w, s) {
                // The first copy no longer plays either, and the song itself is no answer.
                ("Title 1 Nirvana", Service::YouTube) => vec![yt("song1", "Title 1", 200), yt("deadcopy", "Title 1", 200), yt("copy", "Title 1", 201), yt("other", "Title 1 (Live)", 200)],
                _ => Vec::new(),
            })
        });
        assert_eq!((r.id, r.checked, r.unsure, r.swaps.len()), (7, 6, 0, 2));
        assert_eq!(r.swaps[0], Swap { was: p.tracks[1].clone(), why: "it is private", now: Some(yt("copy", "", 0)), sure: true, searched: true });
        assert_eq!(r.swaps[1].now, None);
        assert!(most <= LINES, "{most} at once");
        assert_eq!(all, 6 + 2, "a song with a saved copy and songs from elsewhere aren't asked about");
    }

    #[test]
    fn a_channels_name_does_not_spoil_the_search() {
        let q = |title: &str, artist: &str| queries(&Wanted { title: title.into(), artist: artist.into(), secs: 0, track: None });
        assert_eq!(q("Lithium", "Nirvana"), ["Lithium Nirvana"]);
        assert_eq!(q("Nirvana - Lithium", "NirvanaVEVO").len(), 1);
        assert_eq!(q("Nirvana - Lithium (lyrics)", "Wind Music"), ["Nirvana Lithium Wind Music", "Nirvana Lithium"]);
        let mut p = list(1);
        p.tracks[0].title = "Nirvana - Lithium".into();
        p.tracks[0].artist = "Wind Music".into();
        let (r, ..) = look(&p, |id| if id == "song0" { Check::Gone("x") } else { Check::Plays }, |w, _| Ok(if w.contains("Wind") { Vec::new() } else { vec![yt("record", "Lithium", 200)] }));
        assert_eq!(r.swaps[0].now, Some(yt("record", "", 0)));
    }

    #[test]
    fn a_song_youtube_has_lost_can_come_from_spotify() {
        let (r, ..) = look(&list(1), |_| Check::Gone("x"), |_, s| Ok(if s == Service::Spotify { vec![t(s, "spotify:track:1", "Title 0", 200)] } else { Vec::new() }));
        assert_eq!(r.swaps[0].now.as_ref().unwrap().service, Service::Spotify);
    }

    #[test]
    fn two_dead_songs_never_get_the_same_copy_nor_one_that_is_there() {
        let mut p = list(3);
        p.tracks[1].title = "Title 0".into();
        p.tracks[2].title = "Title 0".into();
        let (r, ..) = look(&p, |id| if id == "song0" || id == "song1" { Check::Gone("x") } else { Check::Plays }, |_, s| Ok(if s == Service::YouTube { vec![yt("song2", "Title 0", 200), yt("copy", "Title 0", 200)] } else { Vec::new() }));
        let now: Vec<_> = r.swaps.into_iter().map(|s| s.now).collect();
        assert_eq!(now, [Some(yt("copy", "", 0)), None]);
    }

    #[test]
    fn a_refusal_stops_everything_at_once() {
        let (r, _, all) = look(&list(200), |id| if id == "song5" { Check::Refused } else { Check::Plays }, |_, _| panic!("no search after a refusal"));
        assert!(r.end == Some(REFUSED) && r.checked + r.left.len() == 200 && r.left.contains(&yt("song5", "", 0)));
        assert!(all < 15, "{all} were asked");
        let (r, ..) = look(&list(3), |_| Check::Gone("x"), |_, _| Err("YouTube answered 429.".into()));
        assert!(r.end == Some(REFUSED) && r.swaps.len() == 3 && r.open() == 3);
        // Also when it begins while the copies are tried.
        let (r, ..) = look(&list(1), |id| if id == "song0" { Check::Gone("x") } else { Check::Refused }, |_, _| Ok(vec![yt("copy", "Title 0", 200)]));
        assert!(r.end == Some(REFUSED));
    }

    #[test]
    fn a_lost_connection_stops_and_single_misses_are_told() {
        let (r, _, all) = look(&list(200), |_| Check::Lost, |_, _| Ok(Vec::new()));
        assert!(r.end == Some(AWAY) && r.left.len() == 200 && r.unsure == 0 && all < 10, "{all}");
        let (r, ..) = look(&list(20), |id| if id == "song9" { Check::Lost } else if id == "song3" { Check::Unsure } else { Check::Plays }, |_, _| Ok(Vec::new()));
        assert_eq!((r.checked, r.unsure, r.swaps.len()), (20, 2, 0));
    }

    #[test]
    fn it_can_be_stopped() {
        let (stop, n) = (AtomicBool::new(false), AtomicUsize::new(0));
        let check = |_: &str| {
            if n.fetch_add(1, Relaxed) == 4 {
                stop.store(true, Relaxed);
            }
            Check::Gone("x")
        };
        let r = repair(&list(100), &HashSet::new(), None, &Web { check: &check, search: &|_, _| panic!("no search after a stop"), stop: &stop, tell: &|_| (), rest: [Duration::ZERO; 3] });
        assert!(r.end == Some(STOPPED) && r.checked > 0 && r.swaps.len() == r.checked && r.checked + r.left.len() == 100, "what was found stays");
        assert!(n.load(Relaxed) < 10);
    }

    #[test]
    fn songs_change_places_and_back() {
        let was = list(4).tracks;
        let mut now = was.clone();
        let done = swap(&mut now, &[(was[1].clone(), yt("a", "A", 1)), (was[3].clone(), was[0].clone()), (yt("gone", "", 0), yt("b", "B", 1))]);
        assert_eq!(done.len(), 1, "one that is there already isn't put in twice");
        assert_eq!(&*now[1].id, "a");
        assert_eq!(restore(&mut now, &done), (1, 0));
        assert_eq!((now.clone(), &*now[1].title), (was, "Title 1"));
    }

    #[test]
    fn a_song_that_is_there_twice_changes_and_comes_back_in_both_places() {
        let mut p = list(4);
        p.tracks.insert(3, p.tracks[1].clone());
        let (r, _, all) = look(&p, |id| if id == "song1" { Check::Gone("x") } else { Check::Plays }, |w, s| Ok(if w.starts_with("Title 1") && s == Service::YouTube { vec![yt("a", "Title 1", 200), yt("b", "Title 1", 200)] } else { Vec::new() }));
        assert_eq!((r.swaps.len(), all), (1, 5), "one song, one question");
        let mut now = p.tracks.clone();
        let done = swap(&mut now, &[(r.swaps[0].was.clone(), r.swaps[0].now.clone().unwrap())]);
        let ids = |v: &[Track]| v.iter().map(|t| t.id.to_string()).collect::<Vec<_>>();
        assert_eq!(ids(&now), ["song0", "a", "song2", "a", "song3"]);
        assert_eq!(restore(&mut now, &done), (2, 0));
        assert_eq!(ids(&now), ids(&p.tracks));
    }

    #[test]
    fn what_was_put_back_by_hand_is_not_doubled() {
        let mut now = list(3).tracks;
        let old = now[1].clone();
        let done = swap(&mut now, &[(old.clone(), yt("a", "A", 1))]);
        now.push(old);
        let was = now.clone();
        assert_eq!((restore(&mut now, &done), now), ((0, 1), was));
        assert_eq!(restore(&mut [], &done), (0, 0));
    }

    /// An answer of music.youtube.com, as the program gets it (sJL6WA-aGkQ).
    fn remix(status: &str, more: &str) -> Value {
        json!({"playabilityStatus": {"status": status, "reason": "Video unavailable", "errorScreen": {"playerErrorMessageRenderer": {"subreason": {"runs": [{"text": more}]}, "reason": {"runs": [{"text": "Video unavailable"}]}, "icon": {"iconType": "ERROR_OUTLINE"}}}, "contextParams": "Q0FFU0FnZ0I="}})
    }
    /// An answer of the ordinary pages.
    fn page(status: &str, more: &str) -> Value {
        json!({"playabilityStatus": {"status": status, "reason": "Video unavailable", "errorScreen": {"playerInterstitialRenderer": {"content": {"interstitialViewModel": {"title": {"content": "Video unavailable"}, "description": {"content": more}}}}}, "contextParams": "Q0FFU0FnZ0I="}})
    }
    fn messages(status: &str, more: &str) -> Value {
        json!({"playabilityStatus": {"status": status, "reason": "Video unavailable", "messages": [more]}})
    }

    #[test]
    fn the_explanation_is_read_wherever_it_stands() {
        for form in [remix, page, messages] {
            assert_eq!(judge(Ok(form("UNPLAYABLE", "The uploader has not made this video available in your country")), Ok(false)), Check::Gone("it isn't available in your country"));
            for status in ["ERROR", "UNPLAYABLE", "LOGIN_REQUIRED"] {
                for refusal in ["This content isn\u{2019}t available, try again later.", "Sign in to confirm you\u{2019}re not a bot", "Our systems have detected unusual traffic from your computer network."] {
                    assert_eq!(judge(Ok(form(status, refusal)), Ok(true)), Check::Refused, "{status} {refusal}");
                }
            }
            // Both at once: the refusal counts.
            assert_eq!(judge(Ok(form("ERROR", "This video is no longer available. Please try again later.")), Ok(true)), Check::Refused);
        }
    }

    #[test]
    fn a_dead_song_of_unknown_length_waits_for_an_ear() {
        let mut p = list(2);
        p.tracks[0].secs = 0;
        let (r, ..) = look(&p, |id| if id.starts_with("song") { Check::Gone("x") } else { Check::Plays }, |w, _| Ok(if w.starts_with("Title 0") { vec![yt("long", "Title 0", 3000)] } else { vec![yt("good", "Title 1", 200)] }));
        assert_eq!(r.swaps.iter().map(|s| (s.now.is_some(), s.sure)).collect::<Vec<_>>(), [(true, false), (true, true)]);
    }

    #[test]
    fn long_lists_are_asked_slowly() {
        let took = |n: usize, before: Option<Found>| {
            let from = Instant::now();
            let told = Mutex::new(Vec::new());
            repair(&list(n), &HashSet::new(), before, &Web { check: &|_| Check::Plays, search: &|_, _| panic!(), stop: &AtomicBool::new(false), tell: &|s| told.lock().unwrap().push(s), rest: [Duration::ZERO, Duration::from_millis(30), Duration::from_millis(120)] });
            (from.elapsed(), told.into_inner().unwrap())
        };
        let (long, told) = took(FEW + 10, None);
        assert!(long >= Duration::from_millis(260), "{long:?}");
        assert!(told[0].contains("1 of 60, 59 left"), "{}", told[0]);
        // Going on after a refusal has no quick start.
        let before = Found { id: 7, swaps: Vec::new(), checked: 3, unsure: 0, left: list(10).tracks, end: Some(REFUSED) };
        assert!(took(10, Some(before)).0 >= Duration::from_millis(260));
        assert!(REST[1] >= Duration::from_secs(1));
        // After hundreds of questions it is slower still, also when it goes on.
        let before = Found { id: 7, swaps: Vec::new(), checked: MANY, unsure: 0, left: list(4).tracks, end: Some(STOPPED) };
        assert!(took(4, Some(before)).0 >= Duration::from_millis(350));
        assert_eq!([MANY - 1, MANY].map(|n| pause(&REST, n).as_secs()), [1, 4]);
        assert_eq!([(0, 20), (0, 110), (0, 400), (300, 2000)].map(|(n, more)| how_long(&REST, n, more)), ["about a minute", "about 2 minutes", "about 12 minutes", "about 2 hours"]);
    }

    #[test]
    fn a_refused_check_keeps_what_it_found_and_goes_on_later() {
        let mut p = list(30);
        let dead = |id: &str| id == "song1" || id == "song20";
        let find = |w: &str, s: Service| Ok(if s == Service::YouTube { let n = w.split(' ').nth(1).unwrap(); vec![yt(&format!("copy{n}"), &format!("Title {n}"), 200)] } else { Vec::new() });
        let (r, ..) = look(&p, |id| if id == "song10" { Check::Refused } else if dead(id) { Check::Gone("x") } else { Check::Plays }, |_, _| panic!("no search after a refusal"));
        assert!(r.swaps.len() == 1 && !r.swaps[0].searched && r.open() == r.left.len() + 1);
        // One of the songs left was taken out meanwhile.
        p.tracks.pop();
        let asked = Mutex::new(Vec::new());
        let check = |id: &str| {
            asked.lock().unwrap().push(id.to_string());
            if dead(id) { Check::Gone("x") } else { Check::Plays }
        };
        let (first, left) = (r.checked, r.left.len());
        let r = repair(&p, &HashSet::new(), Some(r), &Web { check: &check, search: &find, stop: &AtomicBool::new(false), tell: &|_| (), rest: [Duration::ZERO; 3] });
        assert!(r.end.is_none() && r.open() == 0 && r.swaps.iter().all(|s| s.now.is_some()) && r.swaps.len() == 2);
        assert_eq!((r.checked, asked.into_inner().unwrap().len()), (first + left - 1, left - 1 + 2), "nothing is asked twice");
    }

    #[test]
    fn a_song_whose_search_failed_is_tried_again_later() {
        let p = list(2);
        let dead = |id: &str| if id.starts_with("song") { Check::Gone("x") } else { Check::Plays };
        let find = |w: &str, s: Service| match s {
            Service::YouTube if w.starts_with("Title 1") => Ok(vec![yt("copy", "Title 1", 200)]),
            Service::YouTube => Err("No connection.".into()),
            _ => Ok(Vec::new()),
        };
        let (r, ..) = look(&p, dead, find);
        assert!(!r.swaps[0].searched && r.swaps[1].now.is_some() && r.open() == 1 && r.end == Some(PARTLY));
        // The same when only the question whether the copy plays got none.
        let (r, ..) = look(&list(1), |id| if id == "song0" { Check::Gone("x") } else { Check::Lost }, |_, s| Ok(if s == Service::YouTube { vec![yt("copy", "Title 0", 200)] } else { Vec::new() }));
        assert!(r.open() == 1 && r.end == Some(PARTLY));
    }

    #[test]
    fn the_best_copy_says_when_youtube_refuses() {
        let me = yt("me", "Lithium", 257);
        let none = |_: &str| None;
        let fine = || Ok(json!({"videoDetails": {"musicVideoType": "MUSIC_VIDEO_TYPE_UGC"}, "playabilityStatus": {"status": "OK"}}));
        let never = |_: &str, _: bool| -> Result<Vec<(Track, String)>, String> { panic!("no search after a refusal") };
        for no in [Err("YouTube answered 429.".to_string()), Ok(remix("ERROR", "This content isn't available, try again later."))] {
            assert_eq!(copies_from(&me, None, &|_| no.clone(), &never, &none), Err(NOT_NOW.into()));
        }
        assert_eq!(copies_from(&me, None, &|_| fine(), &|_, _| Err("YouTube answered 403.".into()), &none), Err(NOT_NOW.into()));
        let half = copies_from(&me, None, &|_| fine(), &|_, videos| if videos { Err("YouTube answered 429.".into()) } else { Ok(vec![(yt("a", "Lithium", 257), "MUSIC_VIDEO_TYPE_ATV".into())]) }, &none).unwrap();
        assert!(half.all.len() == 2 && half.note.unwrap().contains("doesn't want to answer"));
        let whole = copies_from(&me, None, &|_| fine(), &|_, _| Ok(Vec::new()), &none).unwrap();
        assert!(whole.note.is_none());
    }

    fn order(t: &Track, own: Kind, found: Vec<(Track, Kind)>, premium: bool) -> Vec<String> {
        rank(t, own, found, premium, None).iter().map(|c| c.track.id.to_string()).collect()
    }

    #[test]
    fn copies_stand_by_source_then_length_then_sound() {
        let me = yt("me", "Lithium", 257);
        let sp = t(Service::Spotify, "sp", "Lithium", 257);
        let found = vec![(yt("upload", "Lithium", 257), Kind::Upload), (yt("video", "Lithium (Official Video)", 257), Kind::Video), (yt("far", "Lithium", 262), Kind::Official), (yt("near", "Lithium", 256), Kind::Official), (sp, Kind::Official), (yt("live", "Lithium (Live)", 257), Kind::Official), (yt("other", "Polly", 257), Kind::Official)];
        assert_eq!(order(&me, Kind::Upload, found, true), ["sp", "near", "far", "video", "me", "upload"]);
    }

    #[test]
    fn nothing_better_leaves_yours_first() {
        let me = yt("me", "Lithium", 257);
        let r = rank(&me, Kind::Unknown, vec![(yt("twin", "Lithium", 257), Kind::Official), (me.clone(), Kind::Official), (yt("twin", "Lithium", 257), Kind::Official)], false, None);
        assert_eq!(r.iter().map(|c| (&*c.track.id, c.yours)).collect::<Vec<_>>(), [("me", true), ("twin", false)]);
        assert_eq!(rank(&me, Kind::Upload, Vec::new(), false, None).len(), 1);
        // Your own stays in sight, however many are better.
        let many = (0..30).map(|i| (yt(&format!("c{i}"), "Lithium", 257), Kind::Official)).collect();
        let r = rank(&me, Kind::Upload, many, false, None);
        assert!(r.len() == SHOWN && r.iter().any(|c| c.yours));
    }

    #[test]
    fn the_record_of_a_longer_video_is_found() {
        let me = yt("me", "Lithium (Official Video)", 300);
        let found = |k| vec![(yt("record", "Lithium", 257), k), (yt("long", "Lithium", 500), Kind::Official)];
        assert_eq!(order(&me, Kind::Video, found(Kind::Official), false), ["record", "me"]);
        assert_eq!(order(&me, Kind::Video, found(Kind::Upload), false), ["me"]);
        assert_eq!(order(&me, Kind::Upload, found(Kind::Official), false), ["me"]);
    }

    #[test]
    fn the_reasons_are_short_and_true() {
        let me = yt("me", "Lithium", 257);
        let why = |t: Track, k, premium| rank(&me, Kind::Upload, vec![(t, k)], premium, None).into_iter().find(|c| !c.yours).unwrap().why;
        assert_eq!(why(yt("a", "Lithium", 257), Kind::Official, false), "official audio, same length, AAC 128 kbps");
        assert_eq!(why(yt("a", "Lithium", 260), Kind::Video, false), "official video, 3 s longer, AAC 128 kbps");
        assert_eq!(why(yt("a", "Lithium", 0), Kind::Upload, false), "someone's upload, length not known, AAC 128 kbps");
        assert_eq!(why(t(Service::Spotify, "s", "Lithium", 250), Kind::Official, true), "official audio, 7 s shorter, Ogg 320 kbps");
        let own = |t: &Track, k| rank(t, k, Vec::new(), false, None).remove(0).why;
        assert_eq!(own(&me, Kind::Upload), "someone's upload, AAC 128 kbps");
        // Without Premium a Spotify song comes from YouTube, and nothing else may be promised.
        assert_eq!(own(&t(Service::Spotify, "s", "Lithium", 250), Kind::Official), "plays from YouTube, AAC 128 kbps");
        assert_eq!(own(&t(Service::Local, "C:\\m\\a.flac", "Lithium", 250), Kind::File), "your own file, FLAC");
        // A song of Apple Music comes from wherever it was found, and before that nothing is named.
        let apple = |heard, premium| rank(&t(Service::Apple, "apple:1", "Lithium", 250), Kind::Official, Vec::new(), premium, heard).remove(0).why;
        assert_eq!(apple(None, true), "from Apple Music's list");
        assert_eq!(apple(Some(Service::YouTube), true), "plays from YouTube, AAC 128 kbps");
        assert_eq!(apple(Some(Service::Spotify), true), "plays from Spotify, Ogg 320 kbps");
    }

    /// Needs the network, and asks YouTube seven small questions: cargo test -- --ignored live_repair --nocapture
    #[test]
    #[ignore]
    fn live_repair() {
        // The owner of the first forbids showing it elsewhere, and the last is blocked in some countries.
        for id in ["MeJVWBSsPAY", "NJAv_7lHUIU", "sJL6WA-aGkQ"] {
            println!("{id}: {:?}", check(id));
            std::thread::sleep(REST[0]);
        }
        println!("its page elsewhere: {:?}", youtube::missing("MeJVWBSsPAY"));
        let me = Track { service: Service::YouTube, id: "H0EWR-ZZmG4".into(), title: "Rick Astley - Never Gonna Give You Up (lyrics)".into(), artist: "Wind Music".into(), secs: 212, cover: None };
        let r = copies(&me, None, &|_| None).unwrap();
        r.all.iter().for_each(|c| println!("{} {} by {}: {}", if c.yours { "*" } else { " " }, c.track.title, c.track.artist, c.why));
        assert!(!r.all[0].yours && r.all[0].why.starts_with("official audio") && r.note.is_none());
    }
}
