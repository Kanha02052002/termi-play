//! What YouTube Music suggests: new songs and albums, charts, moods, and songs that fit after one.
//! Asked without an account. Its pages change often, so whatever can't be read is left out.
use crate::model::{Service, Track};
use crate::youtube;
use serde_json::{Value, json};
use std::collections::HashSet;

/// A longer page is more than anyone scrolls through.
const SHELVES: usize = 8;
const ITEMS: usize = 12;
const MOODS_PAGE: &str = "FEmusic_moods_and_genres";

pub struct Shelf {
    pub name: String,
    pub items: Vec<Item>,
}

/// A mood or genre: what people read, and the key that `mood` takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Mood {
    pub name: String,
    pub key: String,
}

pub enum Item {
    Song(Track),
    /// An album or playlist; the id opens with `youtube::playlist`.
    List { id: String, name: String, by: String, cover: Option<String> },
}

fn browse(body: Value) -> Result<Value, String> {
    youtube::ask("browse", body, None)
}

/// New songs and albums, trending songs and the charts.
pub fn front() -> Result<Vec<Shelf>, String> {
    let mut found = Vec::new();
    let mut failed = None;
    // One page failing still leaves the other.
    for page in ["FEmusic_explore", "FEmusic_charts"] {
        match browse(json!({"browseId": page})) {
            Ok(v) => found.extend(shelves(&v)),
            Err(e) => _ = failed.get_or_insert(e),
        }
    }
    first(found, failed)
}

/// YouTube's own home page: with a login the mixes and suggestions made for that account, else what it shows everyone.
pub fn home(login: Option<&youtube::Cookies>) -> Result<Vec<Shelf>, String> {
    let mut v = youtube::ask("browse", json!({"browseId": "FEmusic_home"}), login)?;
    let mut found = shelves(&v);
    // More rows come a few at a time. What doesn't arrive is left out.
    for _ in 0..3 {
        let Some(next) = youtube::all(&v, "nextContinuationData").first().and_then(|c| c["continuation"].as_str()).map(String::from) else { break };
        if found.len() >= SHELVES || next.len() > 4000 {
            break;
        }
        let Ok(more) = youtube::ask("browse", json!({"continuation": next}), login) else { break };
        let rows = shelves(&more);
        if rows.is_empty() {
            break;
        }
        found.extend(rows);
        v = more;
    }
    if found.len() < 4 && let Ok(more) = front() {
        found.extend(more);
    }
    let mut seen = HashSet::new();
    found.retain(|s| seen.insert(s.name.clone()));
    first(found, None)
}

/// Moods and genres.
pub fn moods() -> Result<Vec<Mood>, String> {
    mood_names(&browse(json!({"browseId": MOODS_PAGE}))?)
}

pub fn mood(key: &str) -> Result<Vec<Shelf>, String> {
    first(shelves(&browse(json!({"browseId": format!("{MOODS_PAGE}_category"), "params": key}))?), None)
}

/// Songs that fit after this one, without it and without repeats.
pub fn similar(t: &Track) -> Result<Vec<Track>, String> {
    if t.service != Service::YouTube || !youtube::valid_id(&t.id) {
        return Err("Similar songs can only be found for a YouTube song.".into());
    }
    // The song's radio, as the player page fills it.
    fitting(youtube::panel(json!({"videoId": &*t.id, "playlistId": format!("RDAMVM{}", t.id)}))?, &t.id)
}

fn fitting(mut songs: Vec<Track>, seed: &str) -> Result<Vec<Track>, String> {
    let mut seen = HashSet::from([seed.into()]);
    songs.retain(|s| seen.insert(s.id.clone()));
    if songs.is_empty() { Err("YouTube has no similar songs for this one.".into()) } else { Ok(songs) }
}

/// The shelves that are shown, or why there are none.
fn first(mut found: Vec<Shelf>, failed: Option<String>) -> Result<Vec<Shelf>, String> {
    found.truncate(SHELVES);
    if found.is_empty() { Err(failed.unwrap_or_else(|| "YouTube has nothing to show here right now.".into())) } else { Ok(found) }
}

/// Every row of cards on a page that has something readable in it.
fn shelves(page: &Value) -> Vec<Shelf> {
    youtube::all(page, "musicCarouselShelfRenderer").into_iter().filter_map(|s| {
        let name = youtube::text(&s["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"]);
        let items: Vec<Item> = s["contents"].as_array()?.iter().filter_map(item).take(ITEMS).collect();
        (!name.is_empty() && !items.is_empty()).then_some(Shelf { name, items })
    }).collect()
}

/// A row is a song; a square card is a video, an album or a playlist. Artists, podcasts and buttons are none of these.
fn item(v: &Value) -> Option<Item> {
    let row = &v["musicResponsiveListItemRenderer"];
    if row.is_object() {
        let mut t = youtube::song(row)?;
        t.artist = artist(&youtube::text(&row["flexColumns"][1]["musicResponsiveListItemFlexColumnRenderer"]["text"])).into();
        return Some(Item::Song(t));
    }
    card(&v["musicTwoRowItemRenderer"])
}

fn card(r: &Value) -> Option<Item> {
    let name = youtube::text(&r["title"]);
    if name.is_empty() {
        return None;
    }
    let by = youtube::text(&r["subtitle"]);
    let cover = youtube::all(&r["thumbnailRenderer"], "thumbnails").first().and_then(|t| t.as_array()?.last()?["url"].as_str()).filter(|u| youtube::cover_host(u)).map(String::from);
    let go = &r["navigationEndpoint"];
    if let Some(id) = go["watchEndpoint"]["videoId"].as_str().filter(|i| youtube::valid_id(i)) {
        return Some(Item::Song(Track { service: Service::YouTube, id: id.into(), title: name.into(), artist: artist(&by).into(), secs: 0, cover: cover.map(Into::into) }));
    }
    let page = go["browseEndpoint"]["browseId"].as_str()?;
    let id = if let Some(list) = page.strip_prefix("VL") {
        list
    } else if page.starts_with("MPRE") {
        // An album's page has another id; its play button names the playlist that holds the songs.
        youtube::all(&r["thumbnailOverlay"], "watchPlaylistEndpoint").first()?["playlistId"].as_str()?
    } else {
        return None;
    };
    let usable = (2..80).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    usable.then(|| Item::List { id: id.into(), name, by, cover })
}

/// The artist in a line such as "Song • Nirvana • 12M views", or nothing when it names none.
fn artist(line: &str) -> &str {
    line.split(" • ").find(|p| {
        let count = [" view", " views", " play", " plays"].iter().any(|u| p.ends_with(u)) && p.starts_with(|c: char| c.is_ascii_digit());
        let clock = p.contains(':') && p.chars().all(|c| c.is_ascii_digit() || c == ':');
        let length = p.starts_with(|c: char| c.is_ascii_digit()) && [" sec", " min", " hour", " hours"].iter().any(|u| p.ends_with(u));
        !count && !length && !clock && !matches!(*p, "Song" | "Video")
    }).unwrap_or("")
}

fn mood_names(page: &Value) -> Result<Vec<Mood>, String> {
    let mut seen = HashSet::new();
    let found: Vec<Mood> = youtube::all(page, "musicNavigationButtonRenderer").into_iter().filter_map(|b| {
        let go = &b["clickCommand"]["browseEndpoint"];
        let key = go["params"].as_str().filter(|_| go["browseId"].as_str().and_then(|i| i.strip_prefix(MOODS_PAGE)) == Some("_category"))?;
        let name = youtube::text(&b["buttonText"]);
        (!name.is_empty() && seen.insert(key)).then(|| Mood { name, key: key.into() })
    }).collect();
    if found.is_empty() { Err("YouTube didn't list any moods.".into()) } else { Ok(found) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Trimmed from real answers of January 2027.
    const ALBUM: &str = r#"{"musicTwoRowItemRenderer":{
        "thumbnailRenderer":{"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://yt3.googleusercontent.com/a=w226"},{"url":"https://yt3.googleusercontent.com/a=w544"}]}}},
        "title":{"runs":[{"text":"Roj Roj Moke Gariyaisla"}]},
        "subtitle":{"runs":[{"text":"Album"},{"text":" • "},{"text":"Aunix Beats"}]},
        "navigationEndpoint":{"browseEndpoint":{"browseId":"MPREb_hRrYyWd2VoZ"}},
        "thumbnailOverlay":{"musicItemThumbnailOverlayRenderer":{"content":{"musicPlayButtonRenderer":{"playNavigationEndpoint":{"watchPlaylistEndpoint":{"playlistId":"OLAK5uy_mZiYf4Q-EzCDPe8VJ3wyyGqsVdA_N2A3I"}}}}}}}}"#;
    const PLAYLIST: &str = r#"{"musicTwoRowItemRenderer":{
        "thumbnailRenderer":{"musicThumbnailRenderer":{"thumbnail":{"thumbnails":[{"url":"https://music.youtube.com/image/mixart?r=ENgE"}]}}},
        "title":{"runs":[{"text":"New Release Mix"}]},
        "subtitle":{"runs":[{"text":"Mix"},{"text":" • "},{"text":"YouTube Music"}]},
        "navigationEndpoint":{"browseEndpoint":{"browseId":"VLRDTMAK5uy_lr0LWzGrq6FU9GIxWvFHTRPQD2LHMqlFA"}}}}"#;
    const VIDEO: &str = r#"{"musicTwoRowItemRenderer":{
        "title":{"runs":[{"text":"lost demos yule log"}]},
        "subtitle":{"runs":[{"text":"Phoebe Bridgers"},{"text":" • "},{"text":"52K views"}]},
        "navigationEndpoint":{"watchEndpoint":{"videoId":"flSkZ95XJ3E"}}}}"#;
    const ROW: &str = r#"{"musicResponsiveListItemRenderer":{
        "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"FA FA FA"}]}}},
            {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Sai Abhyankkar"},{"text":" & "},{"text":"Thamizh Aadhavan"},{"text":" • "},{"text":"30M views"}]}}}],
        "playlistItemData":{"videoId":"OZsEX6C9djo"}}}"#;
    const ARTIST: &str = r#"{"musicResponsiveListItemRenderer":{
        "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Arijit Singh"}]}}}],
        "navigationEndpoint":{"browseEndpoint":{"browseId":"UCDxKh1gFWeYsqePvgVzmPoQ"}}}}"#;
    const PODCAST: &str = r#"{"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"An episode"}]},"navigationEndpoint":{"browseEndpoint":{"browseId":"MPEDflSkZ95XJ3E"}}}}"#;
    const MOOD: &str = r#"{"musicNavigationButtonRenderer":{"buttonText":{"runs":[{"text":"Chill"}]},"clickCommand":{"browseEndpoint":{"browseId":"FEmusic_moods_and_genres_category","params":"ggMPOg1uX1JOQWZFeDByc2Jm"}}}}"#;

    fn json_of(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn shelf(name: &str, cards: &[&str]) -> Value {
        let contents: Vec<Value> = cards.iter().map(|c| json_of(c)).collect();
        json!({"musicCarouselShelfRenderer": {"header": {"musicCarouselShelfBasicHeaderRenderer": {"title": {"runs": [{"text": name}]}}}, "contents": contents}})
    }

    fn page(shelves: Vec<Value>) -> Value {
        json!({"contents": {"sectionListRenderer": {"contents": shelves}}})
    }

    #[test]
    fn reads_every_kind_of_card() {
        let found = shelves(&page(vec![shelf("Mixed", &[ALBUM, PLAYLIST, VIDEO, ROW])]));
        assert_eq!(found[0].name, "Mixed");
        let [Item::List { id, name, by, cover }, Item::List { id: mix, cover: none, .. }, Item::Song(video), Item::Song(row)] = &found[0].items[..] else { panic!("wrong kinds") };
        assert_eq!((id.as_str(), name.as_str(), by.as_str()), ("OLAK5uy_mZiYf4Q-EzCDPe8VJ3wyyGqsVdA_N2A3I", "Roj Roj Moke Gariyaisla", "Album • Aunix Beats"));
        assert_eq!(cover.as_deref(), Some("https://yt3.googleusercontent.com/a=w544"));
        assert_eq!((mix.as_str(), none), ("RDTMAK5uy_lr0LWzGrq6FU9GIxWvFHTRPQD2LHMqlFA", &None));
        assert_eq!((&*video.id, &*video.artist, video.secs), ("flSkZ95XJ3E", "Phoebe Bridgers", 0));
        assert_eq!((&*row.title, &*row.artist, row.secs), ("FA FA FA", "Sai Abhyankkar & Thamizh Aadhavan", 0));
    }

    #[test]
    fn songs_without_an_artist_have_none() {
        assert_eq!(artist("12M views"), "");
        assert_eq!(artist(""), "");
        assert_eq!(artist("1 view • 3:45 • Nirvana"), "Nirvana");
        assert_eq!(artist("Song • Nirvana • 1.2B plays"), "Nirvana");
        assert_eq!(artist("4 min 33 sec • Arijit Singh"), "Arijit Singh");
        assert_eq!(artist("50 Cent"), "50 Cent");
        let bare = r#"{"musicTwoRowItemRenderer":{"title":{"runs":[{"text":"x"}]},"navigationEndpoint":{"watchEndpoint":{"videoId":"flSkZ95XJ3E"}}}}"#;
        let Some(Item::Song(t)) = item(&json_of(bare)) else { panic!("no song") };
        assert_eq!(&*t.artist, "");
    }

    #[test]
    fn leaves_out_what_it_cannot_read() {
        let found = shelves(&page(vec![shelf("Top artists", &[ARTIST, PODCAST, MOOD, "{}", "7"]), shelf("", &[VIDEO]), shelf("Videos", &[PODCAST, VIDEO])]));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].name.as_str(), found[0].items.len()), ("Videos", 1));
    }

    #[test]
    fn keeps_eight_shelves_of_twelve() {
        let cards = [VIDEO; 20];
        let found = first(shelves(&page(vec![shelf("Videos", &cards); 11])), None).unwrap();
        assert_eq!(found.len(), 8);
        assert!(found.iter().all(|s| s.items.len() == 12));
    }

    #[test]
    fn odd_answers_are_errors_and_never_panic() {
        // An answer that isn't JSON at all is already refused by `youtube::ask`.
        let odd = ["null", "{}", "[]", "3", r#""<html></html>""#, r#"{"musicCarouselShelfRenderer":null,"musicNavigationButtonRenderer":[1]}"#, r#"{"musicCarouselShelfRenderer":{"header":[],"contents":{}}}"#, r#"{"musicCarouselShelfRenderer":{"contents":[null,{"musicTwoRowItemRenderer":{"title":{"runs":1}}},{"musicResponsiveListItemRenderer":{"flexColumns":5}}]}}"#];
        for v in odd.map(json_of) {
            assert!(first(shelves(&v), None).is_err());
            assert!(mood_names(&v).is_err());
        }
        assert_eq!(first(Vec::new(), Some("No connection.".into())).err().unwrap(), "No connection.");
    }

    #[test]
    fn reads_moods_once_each() {
        let elsewhere = r#"{"musicNavigationButtonRenderer":{"buttonText":{"runs":[{"text":"Charts"}]},"clickCommand":{"browseEndpoint":{"browseId":"FEmusic_charts"}}}}"#;
        let found = mood_names(&json!([json_of(MOOD), json_of(elsewhere), json_of(MOOD)])).unwrap();
        assert_eq!(found, [Mood { name: "Chill".into(), key: "ggMPOg1uX1JOQWZFeDByc2Jm".into() }]);
    }

    fn track(service: Service, id: &str) -> Track {
        Track { service, id: id.into(), title: "t".into(), artist: "".into(), secs: 0, cover: None }
    }

    #[test]
    fn similar_songs_have_no_repeats() {
        let radio = ["dQw4w9WgXcQ", "yPYZpwSpKmA", "dCfYh10G1BA", "yPYZpwSpKmA", "dQw4w9WgXcQ"].map(|i| track(Service::YouTube, i));
        let found = fitting(radio.to_vec(), "dQw4w9WgXcQ").unwrap();
        assert_eq!(found.iter().map(|t| &*t.id).collect::<Vec<_>>(), ["yPYZpwSpKmA", "dCfYh10G1BA"]);
        assert!(fitting(vec![track(Service::YouTube, "dQw4w9WgXcQ")], "dQw4w9WgXcQ").is_err());
        assert!(fitting(Vec::new(), "dQw4w9WgXcQ").is_err());
        assert!(similar(&track(Service::Spotify, "4cOdK2wGLETKBW3PvgPWqT")).is_err());
    }

    fn opens(found: &[Shelf]) {
        let ids: Vec<&str> = found.iter().flat_map(|s| &s.items).filter_map(|i| if let Item::List { id, .. } = i { Some(id.as_str()) } else { None }).collect();
        // One of each kind of playlist id.
        for kind in ["OLAK", "RDCLAK", "RDTMAK", "PL"] {
            if let Some(id) = ids.iter().find(|i| i.starts_with(kind)) {
                let list = youtube::playlist(id, None);
                println!("{kind}: {:?}", list.as_ref().map(|l| l.tracks.len()));
                assert!(list.is_ok(), "{kind} does not open");
            }
        }
    }

    fn print(found: &[Shelf]) {
        for s in found {
            let songs = s.items.iter().filter(|i| matches!(i, Item::Song(_))).count();
            println!("{}: {songs} songs, {} lists", s.name, s.items.len() - songs);
        }
    }

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_front() {
        let found = front().unwrap();
        print(&found);
        opens(&found);
    }

    #[test]
    #[ignore]
    fn live_moods() {
        let all = moods().unwrap();
        println!("{} moods", all.len());
        let key = &all.iter().find(|m| m.name == "Chill").unwrap_or(&all[0]).key;
        let found = mood(key).unwrap();
        print(&found);
        opens(&found);
    }

    #[test]
    #[ignore]
    fn live_similar() {
        let found = similar(&track(Service::YouTube, "dQw4w9WgXcQ")).unwrap();
        println!("{} songs", found.len());
        assert!(found.len() > 10 && found.iter().all(|t| &*t.id != "dQw4w9WgXcQ" && !t.title.is_empty()));
    }

    /// Asks YouTube: cargo test real_home -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_home() {
        for s in home(None).unwrap() {
            println!("{}: {}", s.name, s.items.len());
        }
    }
}
