//! All of YouTube, not only its music: the home page, subscriptions, Watch later and history of an account, and search and channels for everyone.
//! An answer is up to 2 MB. It is read piece by piece, and only its rows are kept. The sound comes from `youtube`, like that of every song.
use crate::model::{List, Service, Track};
use crate::net;
use crate::youtube::{self, Cookies, all, seconds, valid_id};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufReader, Read};
use std::time::{SystemTime, UNIX_EPOCH};

const ORIGIN: &str = "https://www.youtube.com";
/// More than any answer that was seen.
const LIMIT: u64 = 12 << 20;
/// Rows of one page. Whoever wants more searches for something narrower.
pub const MOST: usize = 600;
/// Playlists shown on a channel's own page; the rest is one step away.
const FEW: usize = 5;
const TITLE: usize = 200;
/// The tab with a channel's newest videos.
const VIDEOS: &str = "EgZ2aWRlb3PyBgQKAjoA";
const CHANGED: &str = "YouTube sent a page that TermiPlay can't read. It may have changed: run termi-play update.";

/// A page of YouTube.
#[derive(Clone, PartialEq, Debug)]
pub enum What {
    Home,
    Subscriptions,
    Later,
    History,
    Search(String),
    Channel(String),
    /// Another part of a channel: the channel, and the key of the part.
    Tab(String, String),
    /// A playlist, by its id.
    List(String),
}

impl What {
    /// Belongs to an account. Only these are asked with the login.
    pub fn mine(&self) -> bool {
        matches!(self, What::Home | What::Subscriptions | What::Later | What::History)
    }

    fn question(&self) -> (&'static str, Value) {
        let page = |id: &str| ("browse", json!({"browseId": id}));
        match self {
            What::Home => page("FEwhat_to_watch"),
            What::Subscriptions => page("FEsubscriptions"),
            What::Later => page("VLWL"),
            What::History => page("FEhistory"),
            What::Search(t) => ("search", json!({"query": t})),
            What::List(id) => page(&format!("VL{id}")),
            What::Channel(id) => ("browse", json!({"browseId": id, "params": VIDEOS})),
            What::Tab(id, key) => ("browse", json!({"browseId": id, "params": key})),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    None,
    Short,
    /// These three have no sound that could be played.
    Live,
    Soon,
    Members,
}

pub struct Video {
    pub track: Track,
    /// When it came out, in YouTube's words, such as "3 weeks ago".
    pub age: String,
    pub views: String,
    pub mark: Mark,
}

impl Video {
    pub fn plays(&self) -> bool {
        matches!(self.mark, Mark::None | Mark::Short)
    }
}

pub enum Entry {
    /// What the rows after it are; empty when a group is over.
    Head(String),
    Video(Video),
    Channel { id: String, name: String, about: String },
    /// A playlist; the id opens with `youtube::playlist`.
    List { id: String, name: String, about: String },
    /// Another part of the open channel.
    Tab { key: String, name: &'static str },
}

impl Entry {
    fn id(&self) -> Option<&str> {
        match self {
            Entry::Video(v) => Some(&v.track.id),
            Entry::Channel { id, .. } | Entry::List { id, .. } => Some(id),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Answer {
    /// The channel's name.
    pub name: String,
    pub entries: Vec<Entry>,
    /// The key for what comes after these.
    pub more: Option<String>,
}

/// Put these after the ones that are there, each video only once. Returns how many were new.
pub fn join(to: &mut Vec<Entry>, new: Vec<Entry>) -> usize {
    let mut seen: HashSet<String> = to.iter().filter_map(|e| e.id().map(String::from)).collect();
    let was = to.len();
    let room = MOST.saturating_sub(was);
    to.extend(new.into_iter().filter(|e| e.id().is_none_or(|i| seen.insert(i.into()))).take(room));
    to[was..].iter().filter(|e| e.id().is_some()).count()
}

/// Pages of a playlist that are asked for at most, whatever is on them.
const PAGES: usize = 100;

/// A playlist opened from All of YouTube, and whether it goes on after what came. YouTube Music, which reads the others, finds nothing in one of Shorts.
pub fn playlist(id: &str, shorts: bool, login: Option<&Cookies>) -> Result<(List, bool), String> {
    // It also makes the mixes, and it knows the account's own lists.
    let other = || youtube::playlist(id, login).map(|l| (l, false));
    if id.starts_with("RD") {
        return other();
    }
    let what = What::List(id.into());
    let Ok(mut a) = get(&what, None, None) else { return other() };
    let name = std::mem::take(&mut a.name);
    let (mut tracks, some, cut) = gather(a, shorts, |key| get(&what, Some(key), None))?;
    if tracks.is_empty() {
        return if some && !shorts { Err("Only Shorts are in this playlist, and they are hidden. All of YouTube shows them again.".into()) } else { other() };
    }
    tracks.shrink_to_fit();
    Ok((List { from: String::new(), name: if name.is_empty() { "YouTube playlist".into() } else { name }, tracks }, cut))
}

/// Everything that can be played of a list, page by page; whether there was anything at all, and whether it goes on.
fn gather(mut a: Answer, shorts: bool, mut next: impl FnMut(&str) -> Result<Answer, String>) -> Result<(Vec<Track>, bool, bool), String> {
    let (mut some, mut tracks) = (false, Vec::new());
    for page in 1.. {
        some |= !a.entries.is_empty();
        tracks.extend(heard(a.entries, shorts));
        let Some(key) = a.more else { break };
        if tracks.len() >= youtube::MAX_LIST || page == PAGES {
            tracks.truncate(youtube::MAX_LIST);
            return Ok((tracks, some, true));
        }
        a = next(&key)?;
        if a.entries.is_empty() || a.more.as_ref() == Some(&key) {
            a.more = None;
        }
    }
    let cut = tracks.len() > youtube::MAX_LIST;
    tracks.truncate(youtube::MAX_LIST);
    Ok((tracks, some, cut))
}

/// What can be played of these. In a mixed playlist YouTube doesn't say which are Shorts; only some titles do.
fn heard(rows: Vec<Entry>, shorts: bool) -> Vec<Track> {
    let short = |v: &Video| v.mark == Mark::Short || v.track.title.split_whitespace().any(|w| ["#short", "#shorts"].iter().any(|s| w.eq_ignore_ascii_case(s)));
    rows.into_iter().filter_map(|e| if let Entry::Video(v) = e { Some(v) } else { None }).filter(|v| v.plays() && (shorts || !short(v))).map(|v| v.track).collect()
}

/// Ask for a page, or for what comes after it.
pub fn get(what: &What, more: Option<&str>, login: Option<&Cookies>) -> Result<Answer, String> {
    let login = login.filter(|_| what.mine());
    let (kind, body) = what.question();
    let v = ask(kind, if let Some(m) = more { json!({"continuation": m}) } else { body }, login)?;
    let mut a = read(&v, what, more.is_some(), login.is_some())?;
    if let (What::Channel(id), None) = (what, more) {
        let tabs = tabs(&v);
        drop(v);
        let key = |name: &str| tabs.iter().find(|t| t.0 == name).map(|t| t.1.clone());
        let lists = key("Playlists");
        // Without them the channel still has its videos, and the row that opens them all.
        let some = lists.as_ref().and_then(|k| {
            let t = What::Tab(id.clone(), k.clone());
            let (kind, body) = t.question();
            read(&ask(kind, body, None).ok()?, &t, false, false).ok()
        });
        channel(&mut a, some.map_or(Vec::new(), |s| s.entries), lists, key("Live"), key("Shorts"));
    }
    Ok(a)
}

/// A channel's page: a few playlists, the ways to the rest, then its videos.
fn channel(a: &mut Answer, lists: Vec<Entry>, every: Option<String>, live: Option<String>, shorts: Option<String>) {
    let mut top = vec![Entry::Head("Playlists".into())];
    top.extend(lists.into_iter().filter(|e| matches!(e, Entry::List { .. })).take(FEW));
    top.extend([(every, "All playlists"), (live, "Live streams"), (shorts, "Shorts")].into_iter().filter_map(|(k, name)| Some(Entry::Tab { key: k?, name })));
    if top.len() > 1 {
        top.push(Entry::Head("Videos".into()));
        top.append(&mut a.entries);
        a.entries = top;
    }
}

fn ask(kind: &str, body: Value, login: Option<&Cookies>) -> Result<Value, String> {
    let mut all = json!({"context": {"client": {"clientName": "WEB", "clientVersion": "2.20261214.01.00", "hl": "en"}}});
    if let (Some(a), Value::Object(b)) = (all.as_object_mut(), body) {
        a.extend(b);
    }
    let mut r = net::agent().post(format!("{ORIGIN}/youtubei/v1/{kind}?prettyPrint=false")).header("origin", ORIGIN);
    if let Some(c) = login {
        r = r.header("cookie", c.header()).header("authorization", c.sign_for(ORIGIN)).header("x-goog-authuser", "0");
    }
    let mut r = r.send_json(&all).map_err(|e| net::plain(&e))?;
    if let Some(e) = refusal(r.status().as_u16(), login.is_some()) {
        return Err(e);
    }
    light(r.body_mut().as_reader())
}

/// What a refusal means for the one who reads it.
fn refusal(status: u16, login: bool) -> Option<String> {
    Some(match status {
        200..300 => return None,
        401 | 403 if login => "YouTube didn't accept this login. Sign in again.".into(),
        401 | 403 => "YouTube refused this from your network. Try again later.".into(),
        404 => "YouTube no longer has this.".into(),
        429 => "YouTube wants fewer questions right now. Try again later.".into(),
        400 => CHANGED.into(),
        500.. => "YouTube is busy right now. Try again in a moment.".into(),
        n => format!("YouTube answered {n}."),
    })
}

// ---- reading ----

/// Most of an answer: menus, buttons, pictures and tracking. None of it is ever held in memory.
const LEFT_OUT: [&str; 31] = [
    "trackingParams", "clickTrackingParams", "loggingDirectives", "loggingContext", "serviceTrackingParams", "frameworkUpdates", "commandMetadata", "topbar", "microformat", "sidebar", "subMenu", "secondaryContents", "engagementPanel",
    "engagementPanels", "menu", "menuOnTap", "menuButton", "buttons", "thumbnail", "thumbnails", "image", "richThumbnail", "channelThumbnailSupportedRenderers", "inlinePlaybackEndpoint", "inlinePlayerData", "expandableMetadata",
    "themedPalette", "lottieData", "styleRuns", "watchEndpointSupportedOnesieConfig", "chipCloudRenderer",
];

/// A JSON value without the parts nobody reads.
struct Light(Value);

impl<'de> Deserialize<'de> for Light {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Light, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Value;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
                Ok(v.into())
            }
            fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
                Ok(v.into())
            }
            fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
                Ok(v.into())
            }
            fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
                Ok(v.into())
            }
            fn visit_str<E>(self, v: &str) -> Result<Value, E> {
                Ok(v.into())
            }
            fn visit_unit<E>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                let mut o = Vec::new();
                while let Some(Light(v)) = a.next_element()? {
                    o.push(v);
                }
                Ok(Value::Array(o))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
                let mut o = serde_json::Map::new();
                while let Some(k) = a.next_key::<String>()? {
                    if LEFT_OUT.contains(&k.as_str()) {
                        a.next_value::<IgnoredAny>()?;
                    } else {
                        o.insert(k, a.next_value::<Light>()?.0);
                    }
                }
                Ok(Value::Object(o))
            }
        }
        d.deserialize_any(V).map(Light)
    }
}

pub(crate) fn light(r: impl Read) -> Result<Value, String> {
    serde_json::from_reader(BufReader::with_capacity(32 << 10, r.take(LIMIT))).map(|l: Light| l.0).map_err(|e| if e.is_io() { "The connection broke off.".into() } else { CHANGED.into() })
}

/// Text from outside on one line: no control signs, and none that hide or turn letters.
pub(crate) fn clean(s: &str) -> String {
    let odd = |c: char| matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
    let s: String = s.chars().take(TITLE * 4).filter(|c| !odd(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE).collect()
}

/// YouTube writes its texts in three ways.
pub(crate) fn text(v: &Value) -> String {
    clean(&v["simpleText"].as_str().or(v["content"].as_str()).map_or_else(|| youtube::text(v), String::from))
}

/// The first of these that says something.
fn first(r: &Value, keys: &[&str]) -> String {
    keys.iter().map(|k| text(&r[*k])).find(|t| !t.is_empty()).unwrap_or_default()
}

pub(crate) fn channel_id(s: &str) -> bool {
    s.len() == 24 && s.starts_with("UC") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn list_id(s: &str) -> bool {
    (2..80).contains(&s.len()) && !s.starts_with("MPRE") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// "3,823,856 views" as "3.8M views": that fits into a row.
fn count(s: &str) -> String {
    let Some((n, what)) = s.split_once(' ') else { return s.into() };
    let Ok(n) = n.replace(',', "").parse::<u64>() else { return s.into() };
    let short = |of: u64, sign: &str| if n / of < 10 { format!("{}.{}{sign}", n / of, n % of / (of / 10)).replace(".0", "") } else { format!("{}{sign}", n / of) };
    let n = match n {
        1_000_000_000.. => short(1_000_000_000, "B"),
        1_000_000.. => short(1_000_000, "M"),
        1000.. => short(1000, "K"),
        _ => n.to_string(),
    };
    format!("{n} {what}")
}

/// How long until this moment, in seconds since 1970.
fn until(at: u64, now: u64) -> String {
    let (n, one) = match at.saturating_sub(now) {
        0..3600 => return "starts soon".into(),
        s @ 3600..172_800 => (s / 3600, "hour"),
        s => (s / 86_400, "day"),
    };
    format!("starts in {n} {one}{}", if n == 1 { "" } else { "s" })
}

fn track(id: &str, title: String, by: String, secs: u32) -> Track {
    // Every video has this picture, and its address needs no keys.
    Track { service: Service::YouTube, id: id.into(), title: title.into(), artist: by.into(), secs, cover: Some(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg").into()) }
}

/// A video as search, playlists and older pages list it.
fn video(r: &Value, by: &str) -> Option<Entry> {
    let id = r["videoId"].as_str().filter(|i| valid_id(i))?;
    let title = first(r, &["title", "headline"]);
    if title.is_empty() || r["isPlayable"].as_bool() == Some(false) && r["upcomingEventData"].is_null() {
        return None; // deleted or private, and still in a playlist
    }
    let status = all(&r["thumbnailOverlays"], "thumbnailOverlayTimeStatusRenderer");
    let style = |s: &str| status.iter().any(|o| o["style"].as_str() == Some(s));
    let badge = |s: &str| all(&r["badges"], "style").iter().any(|b| b.as_str().is_some_and(|b| b.contains(s)));
    let mark = if badge("MEMBERS") {
        Mark::Members
    } else if r["upcomingEventData"].is_object() || style("UPCOMING") {
        Mark::Soon
    } else if badge("LIVE_NOW") || style("LIVE") {
        Mark::Live
    } else if style("SHORTS") || r["navigationEndpoint"]["reelWatchEndpoint"].is_object() {
        Mark::Short
    } else {
        Mark::None
    };
    let secs = seconds(&text(&r["lengthText"])).or_else(|| r["lengthSeconds"].as_str()?.parse().ok()).or_else(|| status.iter().find_map(|o| seconds(&text(&o["text"])))).unwrap_or(0);
    // A playlist has both in one text.
    let info = text(&r["videoInfo"]);
    let part = |f: &dyn Fn(&str) -> bool| info.split(" • ").find(|p| f(p)).unwrap_or("").to_string();
    let views = Some(first(r, &["viewCountText", "shortViewCountText"])).filter(|v| !v.is_empty()).unwrap_or_else(|| part(&is_count));
    let mut age = Some(text(&r["publishedTimeText"])).filter(|v| !v.is_empty()).unwrap_or_else(|| part(&is_age));
    if let (Mark::Soon, Some(at)) = (mark, r["upcomingEventData"]["startTime"].as_str().and_then(|t| t.parse().ok())) {
        age = until(at, SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    }
    let who = first(r, &["ownerText", "longBylineText", "shortBylineText"]);
    Some(Entry::Video(Video { track: track(id, title, if who.is_empty() { by.into() } else { who }, secs), age, views: count(&views), mark }))
}

fn is_count(s: &str) -> bool {
    [" view", " views", " watching", " waiting"].iter().any(|e| s.ends_with(e))
}

fn is_age(s: &str) -> bool {
    s.ends_with(" ago") || ["Scheduled", "Premieres"].iter().any(|w| s.starts_with(w))
}

/// The newer form of everything: videos, playlists and mixes.
fn lockup(r: &Value, by: &str) -> Option<Entry> {
    let id = r["contentId"].as_str()?;
    let kind = r["contentType"].as_str().unwrap_or("");
    let about = &r["metadata"]["lockupMetadataViewModel"];
    let name = text(&about["title"]);
    if name.is_empty() {
        return None;
    }
    let parts: Vec<String> = all(&about["metadata"], "metadataParts").iter().filter_map(|p| p.as_array()).flatten().map(|p| text(&p["text"])).filter(|t| !t.is_empty()).collect();
    let signs: Vec<(String, &str)> = all(&r["contentImage"], "thumbnailBadgeViewModel").iter().map(|b| (clean(b["text"].as_str().unwrap_or("")), b["badgeStyle"].as_str().unwrap_or(""))).collect();
    if ["PLAYLIST", "ALBUM", "PODCAST", "MIX"].iter().any(|k| kind.contains(k)) {
        let id = id.strip_prefix("VL").unwrap_or(id);
        let fixed = |p: &str| matches!(p, "Playlist" | "Podcast" | "Album" | "Mix" | "View full playlist" | "View full podcast") || p.starts_with("Updated ");
        let who = parts.first().filter(|p| !fixed(p)).cloned();
        let n = signs.iter().map(|s| s.0.clone()).find(|s| s.starts_with(|c: char| c.is_ascii_digit()) || s == "Mix");
        return list_id(id).then(|| Entry::List { id: id.into(), name, about: who.into_iter().chain(n).collect::<Vec<_>>().join(" · ") });
    }
    if kind.contains("CHANNEL") {
        return channel_id(id).then(|| Entry::Channel { id: id.into(), name, about: parts.into_iter().find(|p| p.contains("subscriber")).unwrap_or_default() });
    }
    if !valid_id(id) {
        return None;
    }
    let sign = |t: &str, style: &str| signs.iter().any(|s| s.0.eq_ignore_ascii_case(t) || s.1.ends_with(style));
    let members = all(&about["metadata"], "badgeViewModel").iter().any(|b| b["badgeText"].as_str().or(b["text"].as_str()).is_some_and(|t| t.starts_with("Members")));
    let age = parts.iter().find(|p| is_age(p)).cloned().unwrap_or_default();
    let mark = if members {
        Mark::Members
    } else if sign("Upcoming", "_UPCOMING") || sign("Premiere", "_UPCOMING") || age.starts_with("Scheduled") || age.starts_with("Premieres") {
        Mark::Soon
    } else if sign("Live", "_LIVE") {
        Mark::Live
    } else if kind.ends_with("_SHORT") || sign("Shorts", "_SHORTS") {
        Mark::Short
    } else {
        Mark::None
    };
    let views = parts.iter().find(|p| is_count(p)).map(|p| count(p)).unwrap_or_default();
    let who = parts.into_iter().next().filter(|p| !is_count(p) && !is_age(p)).unwrap_or_else(|| by.into());
    let secs = signs.iter().find_map(|s| seconds(&s.0)).unwrap_or(0);
    Some(Entry::Video(Video { track: track(id, name, who, secs), age, views, mark }))
}

/// A Short on its shelf: no length, and everything else in one text such as "481K views · 4w ago".
fn short(r: &Value, by: &str) -> Option<Entry> {
    let id = r["onTap"]["innertubeCommand"]["reelWatchEndpoint"]["videoId"].as_str().filter(|i| valid_id(i))?;
    let about = &r["overlayMetadata"];
    let title = text(&about["primaryText"]);
    let info: Vec<String> = [&about["secondaryText"], &about["secondRow"]].iter().flat_map(|v| all(v, "content")).filter_map(|c| c.as_str()).flat_map(|c| c.split(" · ")).map(clean).collect();
    let part = |f: fn(&str) -> bool| info.iter().find(|p| f(p)).cloned().unwrap_or_default();
    (!title.is_empty()).then(|| Entry::Video(Video { track: track(id, title, by.into(), 0), age: part(is_age), views: part(is_count), mark: Mark::Short }))
}

fn channel_row(r: &Value) -> Option<Entry> {
    let id = r["channelId"].as_str().filter(|i| channel_id(i))?;
    let name = text(&r["title"]);
    // These two change places: one holds the handle, the other the subscribers.
    let about = ["videoCountText", "subscriberCountText"].map(|k| text(&r[k]));
    let about = about.iter().find(|t| t.contains("subscriber")).or(about.iter().find(|t| !t.is_empty())).cloned().unwrap_or_default();
    (!name.is_empty()).then(|| Entry::Channel { id: id.into(), name, about })
}

fn list_row(r: &Value) -> Option<Entry> {
    let id = r["playlistId"].as_str().filter(|i| list_id(i))?;
    let name = text(&r["title"]);
    let n = Some(first(r, &["videoCountText", "videoCount"])).filter(|n| !n.is_empty()).or_else(|| Some(format!("{} videos", r["videoCount"].as_str()?.parse::<u32>().ok()?)));
    let who = Some(first(r, &["longBylineText", "shortBylineText"])).filter(|w| !w.is_empty());
    (!name.is_empty()).then(|| Entry::List { id: id.into(), name, about: who.into_iter().chain(n).collect::<Vec<_>>().join(" · ") })
}

struct Walk<'a> {
    /// Whose page it is, for rows that don't say so.
    by: &'a str,
    heads: bool,
    out: Vec<Entry>,
    more: Option<String>,
    /// In a section, or on a later page: that one has no sections.
    inside: bool,
}

impl Walk<'_> {
    fn go(&mut self, v: &Value) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| self.go(x)),
            Value::Object(m) => m.iter().for_each(|(k, x)| self.key(k, x)),
            _ => {}
        }
    }

    fn key(&mut self, k: &str, x: &Value) {
        let found = match k {
            "videoRenderer" | "gridVideoRenderer" | "compactVideoRenderer" | "playlistVideoRenderer" | "reelItemRenderer" => video(x, self.by),
            "lockupViewModel" => lockup(x, self.by),
            "shortsLockupViewModel" => short(x, self.by),
            "channelRenderer" | "gridChannelRenderer" => channel_row(x),
            "playlistRenderer" | "gridPlaylistRenderer" => list_row(x),
            // Beside a section this one leads away from the list, to suggestions.
            "continuationItemViewModel" if !self.inside => return,
            "continuationItemRenderer" | "continuationItemViewModel" => {
                // The last one on the page goes on with the page itself.
                let token = all(x, "continuationCommand").iter().find_map(|c| c["token"].as_str()).filter(|t| t.len() < 16_000).map(String::from);
                self.more = token.or(self.more.take());
                return;
            }
            // The choices above a list also ask for more, but for another list.
            "header" | "chipBarViewModel" | "chipViewModel" => return,
            "shelfRenderer" | "richShelfRenderer" | "itemSectionRenderer" | "gridShelfViewModel" | "horizontalShelfViewModel" => {
                let name = Some(text(&x["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| text(&x["header"]["itemSectionHeaderRenderer"]["title"]));
                let named = self.heads && !name.is_empty();
                if named {
                    self.out.push(Entry::Head(name));
                }
                let was = std::mem::replace(&mut self.inside, true);
                self.go(x);
                self.inside = was;
                if named {
                    self.out.push(Entry::Head(String::new()));
                }
                return;
            }
            _ => return self.go(x),
        };
        self.out.extend(found);
    }
}

/// The parts of a channel: name and key.
fn tabs(v: &Value) -> Vec<(String, String)> {
    all(v, "tabRenderer").iter().filter_map(|t| {
        let key = t["endpoint"]["browseEndpoint"]["params"].as_str().filter(|k| k.len() < 400)?;
        Some((t["title"].as_str()?.into(), key.into()))
    }).collect()
}

fn read(v: &Value, what: &What, more: bool, login: bool) -> Result<Answer, String> {
    if login && v["responseContext"]["mainAppWebResponseContext"]["loggedOut"].as_bool() == Some(true) {
        return Err("YouTube didn't accept this login. Sign in again.".into());
    }
    let name = clean(["channelMetadataRenderer", "playlistMetadataRenderer"].iter().find_map(|k| v["metadata"][k]["title"].as_str()).unwrap_or(""));
    let mut w = Walk { by: if matches!(what, What::List(_)) { "" } else { &name }, heads: !matches!(what, What::Search(_) | What::Later | What::List(_)), out: Vec::new(), more: None, inside: more };
    w.go(v);
    let Walk { out, more: next, .. } = w;
    let mut a = Answer { more: next, ..Answer::default() };
    if join(&mut a.entries, out) == 0 {
        a.entries.clear();
        let has = |k: &str| !all(v, k).is_empty();
        if let Some(why) = all(v, "alertRenderer").iter().filter(|a| a["type"].as_str() == Some("ERROR")).map(|a| text(&a["text"])).find(|t| !t.is_empty()) {
            return Err(why);
        }
        let over = more && ["onResponseReceivedCommands", "onResponseReceivedActions", "onResponseReceivedEndpoints"].iter().any(|k| v[*k].is_array());
        let empty = ["messageRenderer", "feedNudgeRenderer", "backgroundPromoRenderer"].iter().any(|k| has(k));
        if !over && !empty && a.more.is_none() {
            return Err(CHANGED.into());
        }
    }
    a.name = name;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    // Real answers of January 2027, shortened and without anything that tells who asked.
    fn kept(s: &str) -> Value {
        light(s.as_bytes()).unwrap()
    }
    fn search() -> Value {
        kept(include_str!("../tests/data/tube_search.json"))
    }
    fn words(what: &str) -> What {
        What::Search(what.into())
    }
    fn chan() -> What {
        What::Channel("UCHnyfMqiRRG1u-2MsSQLbXA".into())
    }
    fn videos(a: &Answer) -> Vec<&Video> {
        a.entries.iter().filter_map(|e| if let Entry::Video(v) = e { Some(v) } else { None }).collect()
    }
    fn line(v: &Video) -> String {
        format!("{} | {} | {} | {} | {} | {:?}", v.track.title, v.track.artist, v.track.secs, v.age, v.views, v.mark)
    }
    fn heads(a: &Answer) -> Vec<&str> {
        a.entries.iter().filter_map(|e| if let Entry::Head(h) = e { Some(h.as_str()) } else { None }).collect()
    }

    #[test]
    fn a_search_finds_videos_channels_and_playlists() {
        let a = read(&search(), &words("veritasium"), false, false).unwrap();
        let v = videos(&a);
        assert_eq!(line(v[0]), "The Most Dangerous Gas You’ve Probably Never Heard Of | Veritasium | 2475 | 1 day ago | 3.8M views | None");
        assert_eq!(v[0].track.cover.as_deref(), Some("https://i.ytimg.com/vi/_lvztttSpS8/mqdefault.jpg"));
        assert!(a.entries.iter().any(|e| matches!(e, Entry::Channel { id, name, about } if id == "UCHnyfMqiRRG1u-2MsSQLbXA" && name == "Veritasium" && about == "21.5M subscribers")));
        assert!(a.entries.iter().any(|e| matches!(e, Entry::List { id, name, about } if id == "PLkahZjV5wKe_Yh-7VFrP1bxJOtkVzdqeB" && name == "Fascinating Stories" && about == "Veritasium · 24 videos")));
        assert_eq!(a.more.as_deref(), Some("TOKEN624"));
        assert!(heads(&a).is_empty());
    }

    #[test]
    fn live_streams_shorts_and_very_long_videos_are_told_apart() {
        let a = read(&search(), &words("x"), false, false).unwrap();
        let v = videos(&a);
        let of = |id: &str| v.iter().find(|v| &*v.track.id == id).unwrap();
        let live = of("rFZHOHl-L8A");
        assert_eq!((live.mark, live.views.as_str(), live.plays(), live.track.secs), (Mark::Live, "8.7K watching", false, 0));
        // As a row with a length, and on the shelf of Shorts.
        let (row, shelf) = (of("QazQbr7aFWo"), of("Cg6ROOBmBOk"));
        assert_eq!((row.mark, row.track.secs, shelf.mark, shelf.age.as_str()), (Mark::Short, 65, Mark::Short, "4w ago"));
        assert_eq!((of("zW5wpJY1rgQ").track.secs, of("zW5wpJY1rgQ").mark), (24 * 3600 + 37 * 60 + 3, Mark::None));
        assert_eq!(of("9Uw9Z4phRhU").age, "Streamed 7 years ago");
    }

    /// YouTube marks Shorts only in lists of nothing else; in the others the title may tell.
    #[test]
    fn a_playlist_leaves_out_the_shorts_it_knows() {
        let page = || read(&kept(include_str!("../tests/data/tube_playlist.json")), &What::List("PLx".into()), false, false).unwrap();
        let a = page();
        assert_eq!((a.name.as_str(), a.more.as_deref()), ("Physics", Some("TOKEN4")), "the other key leads away from the list");
        assert_eq!(heard(page().entries, true).len(), 4);
        let t = heard(page().entries, false);
        assert!(t.len() == 3 && &*t[0].artist == "Veritasium" && t[0].secs == 2025);
        let one = |title: &str| heard(vec![Entry::Video(Video { track: track("aaaaaaaaaaa", title.into(), "A".into(), 50), age: String::new(), views: String::new(), mark: Mark::None })], false).len();
        assert_eq!((one("Wow #Shorts"), one("A short film"), one("#shortstory")), (0, 1, 1));
    }

    /// A later page is bare: its rows and the key for the next one stand directly in the list that is appended.
    fn later(from: usize, n: usize, key: Option<&str>, mark: &str) -> Value {
        let row = |i: usize| json!({"lockupViewModel": {"contentId": format!("v{i:010}"), "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
            "contentImage": {"thumbnailViewModel": {"overlays": [{"thumbnailBottomOverlayViewModel": {"badges": [{"thumbnailBadgeViewModel": {"text": if mark.is_empty() { "3:05" } else { "LIVE" }, "badgeStyle": format!("THUMBNAIL_OVERLAY_BADGE_STYLE_{}", if mark.is_empty() { "DEFAULT" } else { mark })}}]}}]}},
            "metadata": {"lockupMetadataViewModel": {"title": {"content": format!("Song {i}")}, "metadata": {"contentMetadataViewModel": {"metadataRows": [{"metadataParts": [{"text": {"content": "Someone"}}]}]}}}}}});
        let mut rows: Vec<Value> = (from..from + n).map(row).collect();
        rows.extend(key.map(|k| json!({"continuationItemViewModel": {"trigger": "CONTINUATION_TRIGGER_ON_ITEM_SHOWN", "continuationCommand": {"innertubeCommand": {"continuationCommand": {"token": k, "request": "CONTINUATION_REQUEST_TYPE_BROWSE"}}}}})));
        json!({"onResponseReceivedActions": [{"appendContinuationItemsAction": {"continuationItems": rows}}]})
    }

    #[test]
    fn a_long_playlist_comes_whole_or_says_that_it_does_not() {
        let what = What::List("PLx".into());
        let page = |v: Value| read(&v, &what, true, false).unwrap();
        let first = || read(&kept(include_str!("../tests/data/tube_playlist.json")), &what, false, false).unwrap();
        let mut asked = Vec::new();
        let (t, some, cut) = gather(first(), false, |key| {
            asked.push(key.to_string());
            Ok(page(match key {
                "TOKEN4" => later(0, 100, Some("third"), ""),
                "third" => later(100, 40, None, ""),
                _ => panic!("{key}"),
            }))
        }).unwrap();
        assert_eq!((t.len(), some, cut, &asked[..]), (143, true, false, &["TOKEN4".to_string(), "third".into()][..]));
        // Pages without anything that plays, and always another key.
        let mut n = 0;
        let (t, some, cut) = gather(first(), false, |_| {
            n += 1;
            assert!(n < 300, "it never ends");
            Ok(page(later(n * 5, 5, Some(&format!("key {n}")), "LIVE")))
        }).unwrap();
        assert!(t.len() == 3 && some && cut && n == PAGES - 1, "{n}");
        // More than a list holds.
        let (t, _, cut) = gather(first(), false, |k| Ok(page(later(t.len(), 1000, Some(&format!("{k}x")), "")))).unwrap();
        assert!(t.len() == youtube::MAX_LIST && cut);
    }

    #[test]
    fn more_results_follow_without_repeats() {
        let mut a = read(&search(), &words("x"), false, false).unwrap();
        let b = read(&kept(include_str!("../tests/data/tube_more.json")), &words("x"), true, false).unwrap();
        assert_eq!((videos(&b).len(), b.more.as_deref()), (3, Some("TOKEN590")));
        let n = a.entries.len();
        let again = a.entries.iter().filter_map(Entry::id).filter(|i| ["XeSu9fBJ2sI", "A_5xGnBny0k", "tpQZLCel_kg"].contains(i)).count();
        assert_eq!((again, join(&mut a.entries, b.entries)), (1, 2));
        assert_eq!(a.entries.len(), n + 2);
        // The end: an answer with nothing in it is no mistake.
        let end = json!({"onResponseReceivedCommands": [{"appendContinuationItemsAction": {"continuationItems": []}}]});
        let end = read(&end, &words("x"), true, false).unwrap();
        assert!(end.entries.is_empty() && end.more.is_none());
    }

    #[test]
    fn a_page_never_grows_without_end() {
        let many = |from: usize| (from..from + 500).map(|i| Entry::Channel { id: i.to_string(), name: "x".into(), about: String::new() }).collect::<Vec<_>>();
        let mut all = many(0);
        assert_eq!(join(&mut all, many(400)), 100);
        assert_eq!((all.len(), join(&mut all, many(5000))), (MOST, 0));
    }

    #[test]
    fn a_channel_has_its_playlists_and_videos() {
        let v = kept(include_str!("../tests/data/tube_videos.json"));
        let mut a = read(&v, &chan(), false, false).unwrap();
        assert_eq!((a.name.as_str(), a.more.as_deref()), ("Veritasium", Some("TOKEN1958")), "not the keys of the choices above the list");
        assert_eq!(line(videos(&a)[0]), "Radon is a bigger problem than we thought | Veritasium | 2475 | 1 day ago | 3.8M views | None");
        let t = tabs(&v);
        let key = |n: &str| t.iter().find(|t| t.0 == n).map(|t| t.1.clone());
        assert_eq!(key("Videos").as_deref(), Some(VIDEOS));
        let lists = read(&kept(include_str!("../tests/data/tube_lists.json")), &What::Tab("UCx".into(), "k".into()), false, false).unwrap();
        assert!(matches!(&lists.entries[0], Entry::List { name, about, .. } if name == "Computing" && about == "5 videos"));
        let n = lists.entries.len();
        assert!(n > FEW);
        channel(&mut a, lists.entries, key("Playlists"), key("Live"), key("Shorts"));
        assert_eq!(heads(&a), ["Playlists", "Videos"]);
        assert_eq!(a.entries.iter().filter(|e| matches!(e, Entry::List { .. })).count(), FEW);
        let ways: Vec<&str> = a.entries.iter().filter_map(|e| if let Entry::Tab { name, .. } = e { Some(*name) } else { None }).collect();
        assert_eq!(ways, ["All playlists", "Shorts"], "this one has no live streams");
    }

    #[test]
    fn shelves_keep_their_names() {
        // A channel without the asked tab gets its front page.
        let a = read(&kept(include_str!("../tests/data/tube_channel.json")), &chan(), false, false).unwrap();
        assert_eq!(heads(&a)[..3], ["Videos", "", "New Here? Try These!"]);
        assert!(videos(&a).iter().all(|v| v.track.artist.contains("Veritasium")));
        assert!(videos(&a).iter().any(|v| v.mark == Mark::Short));
    }

    #[test]
    fn an_empty_home_a_lost_channel_and_a_changed_page() {
        let home = kept(include_str!("../tests/data/tube_home.json"));
        let a = read(&home, &What::Home, false, false).unwrap();
        assert!(a.entries.is_empty() && a.more.is_none());
        assert!(read(&home, &What::Home, false, true).err().unwrap().contains("Sign in again"), "asked with a login, answered as a guest");
        let gone = read(&kept(include_str!("../tests/data/tube_gone.json")), &chan(), false, false);
        assert_eq!(gone.err().as_deref(), Some("This channel does not exist."));
        for odd in [json!({}), json!([]), json!({"contents": {"newRenderer": {"items": [{"newVideo": {"id": "aaaaaaaaaaa"}}]}}}), json!({"contents": [{"videoRenderer": {"videoId": "../../x", "title": {"simpleText": "T"}}}]})] {
            assert_eq!(read(&odd, &words("x"), false, false).err().as_deref(), Some(CHANGED), "{odd}");
        }
        assert_eq!(light(&b"<html>Before you continue</html>"[..]).err().as_deref(), Some(CHANGED));
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::ConnectionReset.into())
            }
        }
        assert_eq!(light(Broken).err().as_deref(), Some("The connection broke off."));
    }

    /// Made up in the known form: there was no account to ask with.
    #[test]
    fn pages_of_an_account_made_up() {
        let card = |id: &str, badge: Value, rows: Value| json!({"richItemRenderer": {"content": {"lockupViewModel": {"contentId": id, "contentType": "LOCKUP_CONTENT_TYPE_VIDEO",
            "contentImage": {"thumbnailViewModel": {"overlays": [{"thumbnailBottomOverlayViewModel": {"badges": [{"thumbnailBadgeViewModel": badge}]}}]}},
            "metadata": {"lockupMetadataViewModel": {"title": {"content": "T"}, "metadata": {"contentMetadataViewModel": {"metadataRows": rows}}}}}}}});
        let by = json!({"metadataParts": [{"text": {"content": "Someone"}}]});
        let said = |a: &str, b: &str| json!({"metadataParts": [{"text": {"content": a}}, {"text": {"content": b}}]});
        let next = json!({"continuationItemRenderer": {"continuationEndpoint": {"continuationCommand": {"token": "NEXT"}}}});
        let feed = json!({"responseContext": {"mainAppWebResponseContext": {"loggedOut": false}}, "contents": {"twoColumnBrowseResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"richGridRenderer": {
            "header": {"feedFilterChipBarRenderer": {"contents": [{"chipCloudChipRenderer": {"navigationEndpoint": {"continuationCommand": {"token": "CHIP"}}}}]}},
            "contents": [
                card("aaaaaaaaaaa", json!({"text": "12:01"}), json!([by, said("1.2K views", "2 hours ago")])),
                card("bbbbbbbbbbb", json!({"text": "LIVE", "badgeStyle": "THUMBNAIL_OVERLAY_BADGE_STYLE_LIVE"}), json!([by, said("900 watching", "")])),
                card("ccccccccccc", json!({"text": "Upcoming"}), json!([by, said("3 waiting", "Scheduled for 1/3/27, 5:00 PM")])),
                card("ddddddddddd", json!({"text": "5:00"}), json!([by, said("10 views", "1 day ago"), {"badges": [{"badgeViewModel": {"badgeText": "Members only"}}]}])),
                next,
            ]}}}}]}}});
        for what in [What::Home, What::Subscriptions] {
            let a = read(&feed, &what, false, true).unwrap();
            let v: Vec<String> = videos(&a).iter().map(|v| line(v)).collect();
            assert_eq!(v, ["T | Someone | 721 | 2 hours ago | 1.2K views | None", "T | Someone | 0 |  | 900 watching | Live", "T | Someone | 0 | Scheduled for 1/3/27, 5:00 PM | 3 waiting | Soon", "T | Someone | 300 | 1 day ago | 10 views | Members"]);
            assert_eq!(a.more.as_deref(), Some("NEXT"));
        }
        let item = |id: &str, more: Value| {
            let mut v = json!({"videoId": id, "title": {"runs": [{"text": "T"}]}, "shortBylineText": {"runs": [{"text": "Someone"}]}, "lengthSeconds": "61", "isPlayable": true, "videoInfo": {"runs": [{"text": "2M views"}, {"text": " • "}, {"text": "3 years ago"}]}});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({"playlistVideoRenderer": v})
        };
        let later = json!({"contents": [{"itemSectionRenderer": {"contents": [{"playlistVideoListRenderer": {"contents": [item("aaaaaaaaaaa", json!({})), item("bbbbbbbbbbb", json!({"isPlayable": false, "title": {"simpleText": "[Private video]"}}))]}}]}}]});
        let a = read(&later, &What::Later, false, true).unwrap();
        assert_eq!(videos(&a).iter().map(|v| line(v)).collect::<Vec<_>>(), ["T | Someone | 61 | 3 years ago | 2M views | None"]);
        let day = |name: &str, id: &str| json!({"itemSectionRenderer": {"header": {"itemSectionHeaderRenderer": {"title": {"runs": [{"text": name}]}}}, "contents": [{"videoRenderer": {"videoId": id, "title": {"simpleText": "T"}}}]}});
        let a = read(&json!({"contents": [day("Today", "aaaaaaaaaaa"), day("Yesterday", "bbbbbbbbbbb")]}), &What::History, false, true).unwrap();
        assert_eq!(heads(&a), ["Today", "", "Yesterday", ""]);
        let off = json!({"contents": [{"messageRenderer": {"text": {"simpleText": "This list has no videos."}}}]});
        assert!(read(&off, &What::History, false, true).unwrap().entries.is_empty());
    }

    #[test]
    fn members_only_and_upcoming_rows_of_the_older_form() {
        let v = |more: Value| {
            let mut v = json!({"videoId": "aaaaaaaaaaa", "title": {"simpleText": "T"}});
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            match video(&v, "By") { Some(Entry::Video(v)) => v, _ => panic!() }
        };
        assert_eq!(v(json!({"badges": [{"metadataBadgeRenderer": {"style": "BADGE_STYLE_TYPE_MEMBERS_ONLY"}}]})).mark, Mark::Members);
        let soon = v(json!({"upcomingEventData": {"startTime": "1"}}));
        assert_eq!((soon.mark, soon.age.as_str(), &*soon.track.artist), (Mark::Soon, "starts soon", "By"));
        assert_eq!((until(7200, 0), until(90_000, 0), until(200_000, 0)), ("starts in 2 hours".into(), "starts in 25 hours".into(), "starts in 2 days".into()));
    }

    #[test]
    fn texts_from_outside_are_harmless() {
        let v = json!({"videoId": "aaaaaaaaaaa", "title": {"simpleText": format!("\x1b[2J\u{202e}evil\r\n\u{200b}{}", "x".repeat(900))}, "publishedTimeText": {"simpleText": "1 day\x07 ago"}, "ownerText": {"simpleText": "\u{2066}Who\x1b]0;"}});
        let Some(Entry::Video(v)) = video(&v, "") else { panic!() };
        assert!(v.track.title.starts_with("[2Jevil x") && v.track.title.chars().count() == TITLE);
        assert_eq!((v.age.as_str(), &*v.track.artist), ("1 day ago", "Who ]0;"));
        for id in ["", "UC", "UC/../../../../../../../..", "FEwhat_to_watch"] {
            assert!(channel_row(&json!({"channelId": id, "title": {"simpleText": "N"}})).is_none());
        }
        assert!(list_row(&json!({"playlistId": "PL\"}", "title": {"simpleText": "N"}})).is_none());
    }

    #[test]
    fn numbers_are_short() {
        for (long, s) in [("3,823,856 views", "3.8M views"), ("11,534,296 views", "11M views"), ("1,000 views", "1K views"), ("999 views", "999 views"), ("1 view", "1 view"), ("No views", "No views"), ("2,100,000,000 views", "2.1B views"), ("3.8M views", "3.8M views"), ("", "")] {
            assert_eq!(count(long), s);
        }
    }

    #[test]
    fn refusals_are_said_plainly() {
        assert_eq!(refusal(200, true), None);
        assert!(refusal(403, true).unwrap().contains("Sign in again") && refusal(403, false).unwrap().contains("network"));
        assert!(refusal(429, false).unwrap().contains("fewer") && refusal(503, false).unwrap().contains("busy") && refusal(400, false).unwrap() == CHANGED);
    }

    #[test]
    fn what_nobody_reads_is_not_kept() {
        let v = light(&br#"{"a":[1,-2,1.5,null,true,{"trackingParams":"x","menu":{"deep":[1]},"b":"c"}]}"#[..]).unwrap();
        assert_eq!(v, json!({"a": [1, -2, 1.5, null, true, {"b": "c"}]}));
    }

    /// Needs the network: cargo test -- --ignored live_tube
    #[test]
    #[ignore]
    fn live_tube() {
        let mem = || crate::win::memory_mb();
        let _ = net::agent().get(format!("{ORIGIN}/generate_204")).call();
        println!("before {} MB", mem());
        let s = words("veritasium");
        let t = Instant::now();
        let a = get(&s, None, None).unwrap();
        println!("search {} rows in {:?}, {} MB", a.entries.len(), t.elapsed(), mem());
        let t = Instant::now();
        let b = get(&s, a.more.as_deref(), None).unwrap();
        println!("more {} rows in {:?}, {} MB", b.entries.len(), t.elapsed(), mem());
        assert!(videos(&a).len() > 5 && videos(&b).len() > 5);
        let t = Instant::now();
        let c = get(&chan(), None, None).unwrap();
        println!("channel {}: {} rows, heads {:?}, in {:?}, {} MB", c.name, c.entries.len(), heads(&c), t.elapsed(), mem());
        assert!(videos(&c).len() > 10 && c.entries.iter().any(|e| matches!(e, Entry::List { .. })));
        let d = get(&chan(), c.more.as_deref(), None).unwrap();
        println!("more of it: {} rows, {} MB", d.entries.len(), mem());
        assert!(videos(&d).len() > 10);
        assert!(get(&What::Home, None, None).unwrap().entries.is_empty());
        println!("{:?}", get(&What::Channel("UCaaaaaaaaaaaaaaaaaaaaaa".into()), None, None).err());
    }

    /// Needs the network and yt-dlp, and makes no sound: cargo test -- --ignored live_long
    #[test]
    #[ignore]
    fn live_long() {
        use std::sync::{Arc, atomic::AtomicBool};
        let go = Arc::new(AtomicBool::new(false));
        for id in ["zW5wpJY1rgQ"] {
            let l = youtube::lookup(id, &go).unwrap();
            let (secs, before, t) = (l.secs, crate::win::memory_mb(), Instant::now());
            let mut s = crate::stream::Song::open(id, l, go.clone()).unwrap();
            println!("{id}: {secs} s, opened in {:?}, {before} to {} MB", t.elapsed(), crate::win::memory_mb());
            for at in [0.25, 0.9, 0.1] {
                let t = Instant::now();
                s.seek(secs as f64 * at).unwrap();
                assert!(s.next().unwrap());
                println!("  to {at}: in {:?}, {} MB", t.elapsed(), crate::win::memory_mb());
                assert!(t.elapsed().as_secs() < 10);
            }
            // It is the right place when what is left is as long as it should be.
            s.seek(secs as f64 - 20.0).unwrap();
            let mut left = 0;
            while s.next().unwrap() {
                left += s.out.len();
            }
            println!("  the last 20 s are {:.2} s, {} MB", left as f64 / 88200.0, crate::win::memory_mb());
            assert!((left as f64 / 88200.0 - 20.0).abs() < 1.5);
        }
    }
}
