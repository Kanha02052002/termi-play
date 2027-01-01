//! Songs that no longer play and what can take their place, and the best copy of a song.
//! Nothing here downloads sound: YouTube is only asked whether a song is there, and what it is.
use crate::model::{Service, Track};
use crate::playlist::{self, Playlist, Wanted};
use crate::youtube;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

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
}

/// What a look through a playlist found. Nothing is changed yet.
#[derive(Clone, Debug)]
pub struct Found {
    pub id: u64,
    pub swaps: Vec<Swap>,
    pub checked: usize,
    pub unsure: usize,
}

/// The ways to the services, so that the tests need none.
pub struct Web<'a> {
    pub check: &'a (dyn Fn(&str) -> Check + Sync),
    pub search: &'a (dyn Fn(&str, Service) -> Result<Vec<Track>, String> + Sync),
    pub stop: &'a AtomicBool,
    pub tell: &'a (dyn Fn(String) + Sync),
    /// How long each line waits after a question.
    pub rest: Duration,
}

/// Songs that are asked about at the same time.
const LINES: usize = 3;
pub const REST: Duration = Duration::from_millis(250);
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

const REFUSED: &str = "YouTube doesn't want to answer this network right now, so the check stopped. Nothing was changed. Try again later.";
const AWAY: &str = "YouTube couldn't be reached, so the check stopped. Nothing was changed. Try again later.";

/// An error instead of an answer. Only YouTube itself can refuse; the rest is the connection, or YouTube being busy.
fn failure(e: &str) -> Check {
    if e.starts_with("YouTube answered 4") { Check::Refused } else { Check::Lost }
}

/// What YouTube's answer about a song means. `missing` asks another of its pages whether the song is gone.
fn verdict(answer: Result<Value, String>, missing: impl FnOnce() -> Result<bool, String>) -> Check {
    let v = match answer {
        Ok(v) => v,
        Err(e) => return failure(&e),
    };
    let p = &v["playabilityStatus"];
    let (status, reason) = (p["status"].as_str().unwrap_or(""), p["reason"].as_str().unwrap_or(""));
    let more: String = youtube::all(&p["errorScreen"], "subreason").into_iter().map(|s| format!(" {} {}", youtube::text(s), s["simpleText"].as_str().unwrap_or(""))).collect();
    let said = format!("{reason}{more}").to_lowercase();
    let has = |signs: &[&str]| signs.iter().any(|s| said.contains(s));
    if has(&["not a bot", "protect our community", "try again later", "unusual traffic", "too many requests"]) {
        return Check::Refused;
    }
    // It asks for a page to be reloaded because no player asked; a song that is gone is told before that.
    if status == "OK" || has(&["needs to be reloaded"]) {
        return Check::Plays;
    }
    for (signs, why) in [
        (&["private"][..], "it is private now"),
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

/// Find the songs of this playlist that no longer play, and a copy for each. `here` are songs saved on this PC, which play whatever YouTube does.
pub fn repair(p: &Playlist, here: &HashSet<String>, web: &Web) -> Result<Found, String> {
    let songs: Vec<&Track> = p.tracks.iter().filter(|t| t.service == Service::YouTube && !here.contains(&*t.id)).collect();
    let checks = check_all(&songs, web)?;
    let unsure = checks.iter().filter(|c| matches!(c, Check::Unsure | Check::Lost)).count();
    let dead: Vec<(&Track, &'static str)> = songs.iter().zip(&checks).filter_map(|(t, c)| if let Check::Gone(why) = c { Some((*t, *why)) } else { None }).collect();
    let mut taken: HashSet<String> = p.tracks.iter().map(|t| t.id.to_string()).collect();
    let (mut swaps, mut lost) = (Vec::new(), 0);
    for (i, (t, why)) in dead.iter().enumerate() {
        (web.tell)(format!("Looking for other copies: {} of {}", i + 1, dead.len()));
        let now = replace(t, &taken, web, &mut lost)?;
        taken.extend(now.iter().map(|n| n.id.to_string()));
        swaps.push(Swap { was: (*t).clone(), why, now });
    }
    Ok(Found { id: p.id, swaps, checked: songs.len(), unsure })
}

/// Ask about every song, a few at a time. Ends early, without a result, when YouTube refuses or can't be reached.
fn check_all(songs: &[&Track], web: &Web) -> Result<Vec<Check>, String> {
    let (next, lost) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (all, end) = (Mutex::new(Vec::with_capacity(songs.len())), Mutex::new(None));
    let line = || {
        while !web.stop.load(Relaxed) && end.lock().unwrap().is_none() {
            let i = next.fetch_add(1, Relaxed);
            let Some(t) = songs.get(i) else { return };
            let c = (web.check)(&t.id);
            let misses = if c == Check::Lost { lost.fetch_add(1, Relaxed) + 1 } else {
                lost.store(0, Relaxed);
                0
            };
            if c == Check::Refused || misses >= LOST {
                end.lock().unwrap().get_or_insert(if c == Check::Refused { REFUSED } else { AWAY });
                return;
            }
            {
                let mut all = all.lock().unwrap();
                all.push((i, c));
                (web.tell)(format!("Checking songs: {} of {}", all.len(), songs.len()));
            }
            std::thread::sleep(web.rest);
        }
    };
    std::thread::scope(|s| (0..LINES.min(songs.len())).for_each(|_| _ = s.spawn(&line)));
    if web.stop.load(Relaxed) {
        return Err("Stopped.".into());
    }
    if let Some(e) = end.into_inner().unwrap() {
        return Err(e.into());
    }
    let mut all = all.into_inner().unwrap();
    all.sort_by_key(|c| c.0);
    Ok(all.into_iter().map(|c| c.1).collect())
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

/// A copy of this song that plays, from YouTube if there is one.
fn replace(t: &Track, taken: &HashSet<String>, web: &Web, lost: &mut usize) -> Result<Option<Track>, String> {
    let w = Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: Some(t.clone()) };
    let words = queries(&w);
    for (s, words) in [Service::YouTube, Service::Spotify].into_iter().flat_map(|s| words.iter().map(move |q| (s, q))) {
        if web.stop.load(Relaxed) {
            return Err("Stopped.".into());
        }
        let mut found = match (web.search)(words, s) {
            Ok(v) => v,
            Err(e) if failure(&e) == Check::Refused => return Err(REFUSED.into()),
            Err(_) => {
                *lost += 1;
                if *lost >= LOST {
                    return Err(AWAY.into());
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
                return Ok(Some(one));
            }
            std::thread::sleep(web.rest);
            match (web.check)(&one.id) {
                Check::Plays => return Ok(Some(one)),
                Check::Refused => return Err(REFUSED.into()),
                _ => {}
            }
            if web.stop.load(Relaxed) {
                return Err("Stopped.".into());
            }
        }
        std::thread::sleep(web.rest);
    }
    Ok(None)
}

/// Put the second song of each pair where the first one is. Gives back the pairs that changed; turned around, they undo it.
pub fn swap(tracks: &mut [Track], pairs: &[(Track, Track)]) -> Vec<(Track, Track)> {
    let mut done = Vec::new();
    for (was, now) in pairs {
        if let Some(i) = tracks.iter().position(|t| t == was).filter(|_| !tracks.contains(now)) {
            done.push((std::mem::replace(&mut tracks[i], now.clone()), now.clone()));
        }
    }
    done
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
pub fn rank(t: &Track, own: Kind, found: Vec<(Track, Kind)>, premium: bool) -> Vec<Copy> {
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
        let (good, name) = sound(&c, premium);
        ((source, near, good), Copy { track: c, yours, why: format!("{what}, {length}{name}") })
    }).collect();
    // Equals stay as they were found, with yours before them.
    all.sort_by(|a, b| b.0.cmp(&a.0));
    if let Some(i) = all.iter().position(|c| c.1.yours).filter(|i| *i >= SHOWN) {
        all.swap(i, SHOWN - 1);
    }
    all.truncate(SHOWN);
    all.into_iter().map(|c| c.1).collect()
}

/// Look for other copies of this song. `spotify` searches there, and gives None without Premium.
pub fn copies(t: &Track, spotify: &dyn Fn(&str) -> Option<Vec<Track>>) -> Result<Vec<Copy>, String> {
    let w = Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None };
    let own = match t.service {
        Service::Local => Kind::File,
        Service::Spotify => Kind::Official,
        Service::YouTube => youtube::about(&t.id).ok().and_then(|v| v["videoDetails"]["musicVideoType"].as_str().map(kind)).unwrap_or(Kind::Unknown),
    };
    let mut words = queries(&w);
    let words = if matches!(own, Kind::Upload | Kind::Unknown) { words.pop() } else { words.into_iter().next() }.unwrap_or_default();
    let mut found: Vec<(Track, Kind)> = youtube::copies(&words)?.into_iter().map(|(t, k)| (t, kind(&k))).collect();
    let theirs = spotify(&words);
    let premium = theirs.is_some();
    found.extend(theirs.unwrap_or_default().into_iter().map(|t| (t, Kind::Official)));
    Ok(rank(t, own, found, premium))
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
        Playlist { id: 7, name: "Mine".into(), tracks: (0..n).map(|i| yt(&format!("song{i}"), &format!("Title {i}"), 200)).collect() }
    }

    /// Look through `p` with made-up services. Gives back the result, how many were asked at once at most, and how many in all.
    fn look(p: &Playlist, check: impl Fn(&str) -> Check + Sync, search: impl Fn(&str, Service) -> Result<Vec<Track>, String> + Sync) -> (Result<Found, String>, usize, usize) {
        let (now, most, all) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        let check = |id: &str| {
            most.fetch_max(now.fetch_add(1, Relaxed) + 1, Relaxed);
            all.fetch_add(1, Relaxed);
            std::thread::sleep(Duration::from_millis(2));
            now.fetch_sub(1, Relaxed);
            check(id)
        };
        let r = repair(p, &HashSet::from(["saved".to_string()]), &Web { check: &check, search: &search, stop: &AtomicBool::new(false), tell: &|_| (), rest: Duration::ZERO });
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
        let r = r.unwrap();
        assert_eq!((r.id, r.checked, r.unsure, r.swaps.len()), (7, 6, 0, 2));
        assert_eq!(r.swaps[0], Swap { was: p.tracks[1].clone(), why: "it is private", now: Some(yt("copy", "", 0)) });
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
        assert_eq!(r.unwrap().swaps[0].now, Some(yt("record", "", 0)));
    }

    #[test]
    fn a_song_youtube_has_lost_can_come_from_spotify() {
        let (r, ..) = look(&list(1), |_| Check::Gone("x"), |_, s| Ok(if s == Service::Spotify { vec![t(s, "spotify:track:1", "Title 0", 200)] } else { Vec::new() }));
        assert_eq!(r.unwrap().swaps[0].now.as_ref().unwrap().service, Service::Spotify);
    }

    #[test]
    fn two_dead_songs_never_get_the_same_copy_nor_one_that_is_there() {
        let mut p = list(3);
        p.tracks[1].title = "Title 0".into();
        p.tracks[2].title = "Title 0".into();
        let (r, ..) = look(&p, |id| if id == "song0" || id == "song1" { Check::Gone("x") } else { Check::Plays }, |_, s| Ok(if s == Service::YouTube { vec![yt("song2", "Title 0", 200), yt("copy", "Title 0", 200)] } else { Vec::new() }));
        let now: Vec<_> = r.unwrap().swaps.into_iter().map(|s| s.now).collect();
        assert_eq!(now, [Some(yt("copy", "", 0)), None]);
    }

    #[test]
    fn a_refusal_stops_everything_at_once() {
        let (r, _, all) = look(&list(200), |id| if id == "song5" { Check::Refused } else { Check::Plays }, |_, _| panic!("no search after a refusal"));
        assert!(r.unwrap_err().contains("doesn't want to answer"));
        assert!(all < 15, "{all} were asked");
        let (r, ..) = look(&list(3), |_| Check::Gone("x"), |_, _| Err("YouTube answered 429.".into()));
        assert!(r.unwrap_err().contains("doesn't want to answer"));
        // Also when it begins while the copies are tried.
        let (r, ..) = look(&list(1), |id| if id == "song0" { Check::Gone("x") } else { Check::Refused }, |_, _| Ok(vec![yt("copy", "Title 0", 200)]));
        assert!(r.is_err());
    }

    #[test]
    fn a_lost_connection_stops_and_single_misses_are_told() {
        let (r, _, all) = look(&list(200), |_| Check::Lost, |_, _| Ok(Vec::new()));
        assert!(r.unwrap_err().contains("couldn't be reached") && all < 10, "{all}");
        let (r, ..) = look(&list(20), |id| if id == "song9" { Check::Lost } else if id == "song3" { Check::Unsure } else { Check::Plays }, |_, _| Ok(Vec::new()));
        let r = r.unwrap();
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
        let r = repair(&list(100), &HashSet::new(), &Web { check: &check, search: &|_, _| panic!("no search after a stop"), stop: &stop, tell: &|_| (), rest: Duration::ZERO });
        assert_eq!(r.unwrap_err(), "Stopped.");
        assert!(n.load(Relaxed) < 10);
    }

    #[test]
    fn songs_change_places_and_back() {
        let was = list(4).tracks;
        let mut now = was.clone();
        let pairs = [(was[1].clone(), yt("a", "A", 1)), (was[3].clone(), was[0].clone()), (yt("gone", "", 0), yt("b", "B", 1))];
        let done = swap(&mut now, &pairs);
        assert_eq!(done.len(), 1, "one that is there already isn't put in twice");
        assert_eq!(&*now[1].id, "a");
        let back: Vec<_> = done.into_iter().map(|(a, b)| (b, a)).collect();
        swap(&mut now, &back);
        assert_eq!((now.clone(), &*now[1].title), (was, "Title 1"));
    }

    fn order(t: &Track, own: Kind, found: Vec<(Track, Kind)>, premium: bool) -> Vec<String> {
        rank(t, own, found, premium).iter().map(|c| c.track.id.to_string()).collect()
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
        let r = rank(&me, Kind::Unknown, vec![(yt("twin", "Lithium", 257), Kind::Official), (me.clone(), Kind::Official), (yt("twin", "Lithium", 257), Kind::Official)], false);
        assert_eq!(r.iter().map(|c| (&*c.track.id, c.yours)).collect::<Vec<_>>(), [("me", true), ("twin", false)]);
        assert_eq!(rank(&me, Kind::Upload, Vec::new(), false).len(), 1);
        // Your own stays in sight, however many are better.
        let many = (0..30).map(|i| (yt(&format!("c{i}"), "Lithium", 257), Kind::Official)).collect();
        let r = rank(&me, Kind::Upload, many, false);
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
        let why = |t: Track, k, premium| rank(&me, Kind::Upload, vec![(t, k)], premium).into_iter().find(|c| !c.yours).unwrap().why;
        assert_eq!(why(yt("a", "Lithium", 257), Kind::Official, false), "official audio, same length, AAC 128 kbps");
        assert_eq!(why(yt("a", "Lithium", 260), Kind::Video, false), "official video, 3 s longer, AAC 128 kbps");
        assert_eq!(why(yt("a", "Lithium", 0), Kind::Upload, false), "someone's upload, length not known, AAC 128 kbps");
        assert_eq!(why(t(Service::Spotify, "s", "Lithium", 250), Kind::Official, true), "official audio, 7 s shorter, Ogg 320 kbps");
        let own = |t: &Track, k| rank(t, k, Vec::new(), false).remove(0).why;
        assert_eq!(own(&me, Kind::Upload), "someone's upload, AAC 128 kbps");
        // Without Premium a Spotify song comes from YouTube, and nothing else may be promised.
        assert_eq!(own(&t(Service::Spotify, "s", "Lithium", 250), Kind::Official), "plays from YouTube, AAC 128 kbps");
        assert_eq!(own(&t(Service::Local, "C:\\m\\a.flac", "Lithium", 250), Kind::File), "your own file, FLAC");
    }

    /// Needs the network, and asks YouTube about ten small questions: cargo test -- --ignored live_repair --nocapture
    #[test]
    #[ignore]
    fn live_repair() {
        let from = std::time::Instant::now();
        for id in ["dQw4w9WgXcQ", "NJAv_7lHUIU", "aaaaaaaaaaa"] {
            println!("{id}: {:?}", check(id));
        }
        println!("three checks: {} ms", from.elapsed().as_millis());
        assert_eq!((check("NJAv_7lHUIU"), check("aaaaaaaaaaa")), (Check::Plays, Check::Gone("YouTube no longer has it")));
        let me = Track { service: Service::YouTube, id: "H0EWR-ZZmG4".into(), title: "Rick Astley - Never Gonna Give You Up (lyrics)".into(), artist: "Wind Music".into(), secs: 212, cover: None };
        let from = std::time::Instant::now();
        let r = copies(&me, &|_| None).unwrap();
        println!("copies: {} ms", from.elapsed().as_millis());
        r.iter().for_each(|c| println!("{} {} by {}: {}", if c.yours { "*" } else { " " }, c.track.title, c.track.artist, c.why));
        assert!(!r[0].yours && r[0].why.starts_with("official audio"));
    }
}
