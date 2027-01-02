//! What you have played, for the lists of recent and most played songs. Kept in memory here; others save and load it.
use crate::model::Track;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// The file is written again after every song, so it has to stay small.
const SONGS: usize = 2000;
/// Of so many more songs, played longer ago, only the plays are kept.
const PAST: usize = 8000;
/// Days of each song that are counted one by one; what is older is one total.
const DAYS: usize = 90;
const DAY: u64 = 24 * 60 * 60;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct History {
    /// In the order they were last played, the latest at the end. A clock that is set back can't upset this.
    #[serde(default, deserialize_with = "songs")]
    songs: Vec<Song>,
    /// Songs that are no longer in the list: a number that stands for the song, its plays, and the day of the last one. The one played longest ago first.
    #[serde(default, deserialize_with = "past", skip_serializing_if = "Vec::is_empty")]
    past: Vec<(u64, u32, u32)>,
    /// The day from which on no play was forgotten; 0 when none ever was.
    #[serde(default)]
    since: Option<u32>,
    /// What changed here since the file was written last.
    #[serde(skip)]
    fresh: Vec<Change>,
}

#[derive(Clone)]
enum Change {
    Heard(Track, u64),
    Forget(Track),
    Clear,
}

#[derive(Clone, Serialize)]
struct Song {
    track: Track,
    /// Plays on days that are no longer kept one by one.
    older: u32,
    /// (days since 1970, plays on that day), earliest first.
    #[serde(serialize_with = "pack")]
    days: Vec<(u32, u32)>,
}

impl Song {
    fn add(&mut self, day: u32, plays: u32) {
        match self.days.binary_search_by_key(&day, |d| d.0) {
            Ok(i) => self.days[i].1 = self.days[i].1.saturating_add(plays),
            Err(i) => self.days.insert(i, (day, plays)),
        }
        if self.days.len() > DAYS {
            self.older = self.older.saturating_add(self.days.remove(0).1);
        }
    }

    /// The day of the last play.
    fn last(&self) -> u32 {
        self.days.last().map_or(0, |d| d.0)
    }

    /// Plays from this day on, or all of them.
    fn plays(&self, from: Option<u32>) -> u32 {
        let older = if from.is_none() { self.older } else { 0 };
        self.days.iter().filter(|d| from.is_none_or(|f| d.0 >= f)).fold(older, |sum, d| sum.saturating_add(d.1))
    }
}

fn day(secs: u64) -> u32 {
    u32::try_from(secs / DAY).unwrap_or(u32::MAX)
}

impl History {
    /// Count one play. `now` is in seconds since 1970.
    pub fn heard(&mut self, t: &Track, now: u64) {
        self.fresh.push(Change::Heard(t.clone(), now));
        self.count(t, now);
    }

    /// Another window wrote `theirs`: make the changes of this one there too, so nothing counts twice or gets lost.
    pub fn join(&mut self, theirs: History) {
        let fresh = std::mem::take(&mut self.fresh);
        (self.songs, self.past, self.since) = (theirs.songs, theirs.past, theirs.since.or(self.since));
        for c in &fresh {
            match c {
                Change::Heard(t, now) => self.count(t, *now),
                Change::Forget(t) => self.drop_song(t),
                Change::Clear => self.empty(),
            }
        }
        self.fresh = fresh;
    }

    /// The file holds everything now.
    pub fn written(&mut self) {
        self.fresh.clear();
    }

    fn count(&mut self, t: &Track, now: u64) {
        // Before plays were kept for more songs, those of a full list may have been lost.
        self.since.get_or_insert(if self.songs.len() >= SONGS { day(now) } else { 0 });
        let mut song = match self.songs.iter().position(|s| s.track == *t) {
            Some(i) => self.songs.remove(i),
            None => {
                let k = crate::mood::key(t);
                let older = self.past.iter().position(|p| p.0 == k).map_or(0, |i| self.past.remove(i).1);
                Song { track: t.clone(), older, days: Vec::new() }
            }
        };
        song.track = t.clone();
        song.add(day(now), 1);
        self.songs.push(song);
        let over = self.songs.len().saturating_sub(SONGS);
        self.past.extend(self.songs.drain(..over).map(|s| (crate::mood::key(&s.track), s.plays(None), s.last())));
        let over = self.past.len().saturating_sub(PAST);
        self.past.drain(..over);
    }

    /// Of every song that is known: its plays, the day of the last one, and a number that is larger the later that was.
    pub fn plays(&self) -> HashMap<u64, (u32, u32, u32)> {
        let all = self.past.iter().copied().chain(self.songs.iter().map(|s| (crate::mood::key(&s.track), s.plays(None), s.last())));
        all.zip(1..).map(|((k, plays, last), n)| (k, (plays, last, n))).collect()
    }

    /// Plays from before this day may be missing for songs that weren't among the last ones then. None when nothing is.
    pub fn since(&self) -> Option<u32> {
        self.since.filter(|d| *d > 0)
    }

    fn drop_song(&mut self, t: &Track) {
        let k = crate::mood::key(t);
        self.songs.retain(|s| s.track != *t);
        self.past.retain(|p| p.0 != k);
    }

    fn empty(&mut self) {
        self.songs.clear();
        self.past.clear();
        self.since = Some(0);
    }

    /// The songs played last, the latest first.
    pub fn recent(&self, n: usize) -> Vec<Track> {
        self.songs.iter().rev().take(n).map(|s| s.track.clone()).collect()
    }

    /// The songs played most, with how often. `since` is in seconds since 1970 and takes in the whole of its day.
    pub fn most(&self, n: usize, since: Option<u64>) -> Vec<(Track, u32)> {
        let from = since.map(day);
        let mut all: Vec<(&Track, u32)> = self.songs.iter().rev().map(|s| (&s.track, s.plays(from))).filter(|s| s.1 > 0).collect();
        // A stable sort: of two played equally often, the one played last stays first.
        all.sort_by_key(|s| Reverse(s.1));
        all.into_iter().take(n).map(|(t, plays)| (t.clone(), plays)).collect()
    }

    pub fn forget(&mut self, t: &Track) {
        self.fresh.push(Change::Forget(t.clone()));
        self.drop_song(t);
    }

    pub fn clear(&mut self) {
        self.fresh.push(Change::Clear);
        self.empty();
    }
}

/// Whether this much listening makes a play: half the song or 4 minutes, and at least 30 s (or the whole of a shorter song).
pub fn counts(secs: u32, listened: f64) -> bool {
    let secs = f64::from(secs);
    // Lengths are whole seconds, so a short song may end up to half a second before its own. A length of 0 is one that isn't known.
    let need = if secs == 0.0 { 240.0 } else { (secs / 2.0).clamp((secs - 1.0).clamp(0.5, 30.0), 240.0) };
    listened >= need
}

/// The days as short numbers: the first day, then for each later one how many days after the one before. -n adds n more plays to the day before it.
fn pack<S: Serializer>(days: &[(u32, u32)], s: S) -> Result<S::Ok, S::Error> {
    let mut last = 0;
    s.collect_seq(days.iter().flat_map(|&(day, plays)| {
        let gap = i64::from(day - std::mem::replace(&mut last, day));
        [Some(gap), (plays > 1).then(|| 1 - i64::from(plays))].into_iter().flatten()
    }))
}

/// Read song by song and value by value, so that one wrong value doesn't lose the rest.
fn songs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Song>, D::Error> {
    // Something that isn't a list at all is an error: the file is then put aside and not written over.
    let all = Vec::<Value>::deserialize(d).map_err(D::Error::custom)?;
    let mut seen = HashSet::new();
    // From the end, so of a song that is there twice the later one stays.
    let mut songs: Vec<Song> = all.iter().rev().filter_map(song).filter(|s| seen.insert((s.track.service, s.track.id.clone()))).take(SONGS).collect();
    songs.reverse();
    Ok(songs)
}

/// What isn't three numbers costs only itself.
fn past<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(u64, u32, u32)>, D::Error> {
    let all = Vec::<Value>::deserialize(d).map_err(D::Error::custom)?;
    Ok(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).take(PAST).collect())
}

/// None without the two values that say which song it is.
fn song(v: &Value) -> Option<Song> {
    let t = &v["track"];
    let text = |name: &str| t[name].as_str().unwrap_or_default().into();
    let number = |v: &Value| u32::try_from(v.as_u64().unwrap_or(0)).unwrap_or(0);
    let track = Track {
        service: Deserialize::deserialize(&t["service"]).ok()?,
        id: t["id"].as_str().filter(|id| !id.is_empty())?.into(),
        title: text("title"),
        artist: text("artist"),
        secs: number(&t["secs"]),
        cover: t["cover"].as_str().map(Into::into),
    };
    let mut song = Song { track, older: number(&v["older"]), days: Vec::new() };
    let mut day = 0u32;
    for n in v["days"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
        let (gap, plays) = if n < 0 { (0, n.unsigned_abs()) } else { (n as u64, 1) };
        day = day.saturating_add(u32::try_from(gap).unwrap_or(u32::MAX));
        song.add(day, u32::try_from(plays).unwrap_or(u32::MAX));
    }
    Some(song)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Service;

    fn t(id: &str) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: format!("Title {id}").into(), artist: "A".into(), secs: 200, cover: None }
    }

    fn ids(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| &*t.id).collect()
    }

    fn most(h: &History, since: Option<u64>) -> Vec<(String, u32)> {
        h.most(usize::MAX, since).into_iter().map(|(t, n)| (t.id.to_string(), n)).collect()
    }

    fn is(v: &[(&str, u32)]) -> Vec<(String, u32)> {
        v.iter().map(|&(id, n)| (id.into(), n)).collect()
    }

    fn read(json: &str) -> History {
        serde_json::from_str(json).unwrap()
    }

    fn back(h: &History) -> History {
        read(&serde_json::to_string(h).unwrap())
    }

    #[test]
    fn recent_is_latest_first_and_each_song_once() {
        let mut h = History::default();
        for (i, id) in ["a", "b", "c", "a"].into_iter().enumerate() {
            h.heard(&t(id), i as u64);
        }
        assert_eq!(ids(&h.recent(10)), ["a", "c", "b"]);
        assert_eq!(ids(&h.recent(2)), ["a", "c"]);
        assert!(h.recent(0).is_empty());
    }

    #[test]
    fn a_new_play_refreshes_what_is_shown() {
        let mut h = History::default();
        h.heard(&t("a"), 0);
        let new = Track { title: "New".into(), artist: "B".into(), cover: Some("c".into()), ..t("a") };
        h.heard(&new, 1);
        let got = &h.recent(9)[0];
        assert_eq!((&*got.title, &*got.artist, got.cover.as_deref()), ("New", "B", Some("c")));
        // The same id on the other service is another song.
        h.heard(&Track { service: Service::Spotify, ..t("a") }, 2);
        assert_eq!(h.recent(9).len(), 2);
    }

    #[test]
    fn most_counts_and_ties_go_to_the_latest() {
        let mut h = History::default();
        for id in ["a", "b", "b", "c", "a"] {
            h.heard(&t(id), 100);
        }
        assert_eq!(most(&h, None), is(&[("a", 2), ("b", 2), ("c", 1)]));
        assert_eq!(h.most(1, None).len(), 1);
    }

    #[test]
    fn since_counts_only_from_that_day() {
        let mut h = History::default();
        for (id, d) in [("a", 10), ("a", 10), ("a", 20), ("b", 20), ("b", 21), ("c", 9)] {
            h.heard(&t(id), d * DAY + 5);
        }
        assert_eq!(most(&h, Some(20 * DAY + DAY - 1)), is(&[("b", 2), ("a", 1)]));
        assert_eq!(most(&h, Some(10 * DAY)), is(&[("a", 3), ("b", 2)]));
        assert!(most(&h, Some(22 * DAY)).is_empty());
    }

    #[test]
    fn no_more_than_2000_songs_the_longest_ago_go() {
        let mut h = History::default();
        for i in 0..SONGS {
            h.heard(&t(&i.to_string()), i as u64);
        }
        h.heard(&t("0"), 5000);
        h.heard(&t("new"), 5001);
        let all = h.recent(usize::MAX);
        assert_eq!(all.len(), SONGS);
        assert_eq!(ids(&all[..2]), ["new", "0"]);
        assert!(!all.contains(&t("1")) && all.contains(&t("2")));
    }

    #[test]
    fn plays_of_songs_that_left_the_list_are_kept() {
        let mut h = History::default();
        let key = |id: &str| crate::mood::key(&t(id));
        (0..3).for_each(|_| h.heard(&t("first"), 7 * DAY));
        for i in 0..SONGS {
            h.heard(&t(&i.to_string()), 9 * DAY);
        }
        assert!(!h.recent(usize::MAX).contains(&t("first")) && h.since().is_none());
        let h2 = back(&h);
        assert_eq!(h2.plays()[&key("first")], (3, 7, 1));
        assert_eq!((h2.plays().len(), h2.plays()[&key("1999")].2), (SONGS + 1, SONGS as u32 + 1));
        // Played again, it goes on counting; and another window does the same.
        let mut other = back(&h);
        h.written();
        h.heard(&t("first"), 10 * DAY);
        assert_eq!((h.plays()[&key("first")].0, h.past.len()), (4, 1));
        other.written();
        other.heard(&t("first"), 11 * DAY);
        other.join(back(&h));
        assert_eq!(other.plays()[&key("first")].0, 5);
        // Who takes a song out of the history, or clears it, leaves nothing of it.
        other.forget(&t("0"));
        assert!(other.past.is_empty());
        other.clear();
        assert!(other.plays().is_empty());
        for i in 0..SONGS + PAST + 5 {
            other.count(&t(&i.to_string()), 1);
        }
        assert_eq!((other.songs.len(), other.past.len()), (SONGS, PAST));
        println!("history file, full: {} KB", serde_json::to_vec(&other).unwrap().len() / 1024);
    }

    #[test]
    fn a_full_list_of_before_says_since_when_it_counts() {
        let mut h = History::default();
        for i in 0..SONGS {
            h.heard(&t(&i.to_string()), DAY);
        }
        h.since = None;
        let mut h = back(&h);
        h.heard(&t("new"), 50 * DAY);
        assert_eq!(back(&h).since(), Some(50));
        let odd = read(r#"{"songs":[],"past":[[1,2,3],"x",[1],[-1,0,0]],"since":4}"#);
        assert_eq!((odd.past, odd.since), (vec![(1, 2, 3)], Some(4)));
    }

    #[test]
    fn old_days_are_folded_and_the_total_stays() {
        let mut h = History::default();
        for d in 0..200 {
            h.heard(&t("a"), d * DAY);
            h.heard(&t("a"), d * DAY);
        }
        assert_eq!((h.songs[0].days.len(), h.songs[0].older), (DAYS, 220));
        assert_eq!(most(&h, None), is(&[("a", 400)]));
        assert_eq!(most(&h, Some(170 * DAY)), is(&[("a", 60)]));
        assert_eq!(most(&back(&h), None), is(&[("a", 400)]));
    }

    #[test]
    fn a_clock_set_back() {
        let mut h = History::default();
        h.heard(&t("a"), 100 * DAY);
        h.heard(&t("b"), 100 * DAY);
        h.heard(&t("a"), 50 * DAY);
        h.heard(&t("c"), 0);
        assert_eq!(ids(&h.recent(9)), ["c", "a", "b"], "in the order played, whatever the clock says");
        assert_eq!(h.songs[1].days, [(50, 1), (100, 1)]);
        assert_eq!(most(&h, Some(60 * DAY)), is(&[("a", 1), ("b", 1)]));
        assert_eq!(most(&back(&h), None), most(&h, None));
        // A day before all that are kept, when no more fit, still counts in the total.
        for d in 200..290 {
            h.heard(&t("a"), d * DAY);
        }
        h.heard(&t("a"), DAY);
        assert_eq!(most(&h, None)[0], ("a".into(), 93));
    }

    #[test]
    fn round_trip() {
        let mut h = History::default();
        let full = Track { service: Service::Spotify, cover: Some("https://x/y".into()), ..t("é\"\\") };
        for d in [20000, 20000, 20000, 20001, 20400] {
            h.heard(&full, d * DAY);
        }
        h.heard(&t("b"), 0);
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.contains("[20000,-2,1,399]"), "{json}");
        let r = read(&json);
        assert_eq!(serde_json::to_string(&r).unwrap(), json);
        assert_eq!(most(&r, None), most(&h, None));
        assert_eq!(r.songs[1].days, [(0, 1)]);
    }

    #[test]
    fn damaged_entries_among_good_ones() {
        let h = read(
            r#"{"songs":[
                {"track":{"service":"YouTube","id":"a"}},
                5, null, "x", {}, {"track":7},
                {"track":{"service":"Tape","id":"t"},"days":[1]},
                {"track":{"service":"YouTube","id":""},"days":[1]},
                {"track":{"service":"YouTube","title":"no id"}},
                {"track":{"service":"YouTube","id":"b","title":9,"artist":null,"secs":-4,"cover":false},"older":"many","days":[3,"x",null,-1,2.5,2]},
                {"track":{"service":"Spotify","id":"c","title":"C","secs":99999999999},"older":4,"days":"none"},
                {"track":{"service":"YouTube","id":"d"},"days":[4294967295,9223372036854775807,-9223372036854775808]}
            ],"extra":1}"#,
        );
        assert_eq!(ids(&h.recent(99)), ["d", "c", "b", "a"]);
        assert_eq!(most(&h, None), is(&[("d", u32::MAX), ("c", 4), ("b", 3)]));
        let b = &h.recent(99)[2];
        assert_eq!((&*b.title, &*b.artist, b.secs, b.cover.is_none()), ("", "", 0, true));
    }

    #[test]
    fn a_song_twice_in_a_file_and_too_many() {
        let h = read(r#"{"songs":[{"track":{"service":"YouTube","id":"a"},"older":1},{"track":{"service":"YouTube","id":"b"}},{"track":{"service":"YouTube","id":"a"},"older":7}]}"#);
        assert_eq!(ids(&h.recent(9)), ["a", "b"]);
        assert_eq!(most(&h, None), is(&[("a", 7)]));
        let many: Vec<String> = (0..SONGS + 3).map(|i| format!(r#"{{"track":{{"service":"YouTube","id":"{i}"}}}}"#)).collect();
        let h = read(&format!(r#"{{"songs":[{}]}}"#, many.join(",")));
        assert_eq!((h.songs.len(), &*h.songs[0].track.id), (SONGS, "3"));
    }

    #[test]
    fn nothing_and_nonsense() {
        assert!(read("{}").recent(9).is_empty());
        for bad in [r#"{"songs":5}"#, r#"{"songs":{}}"#, "7", "{half"] {
            assert!(serde_json::from_str::<History>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn forget_and_clear() {
        let mut h = History::default();
        h.heard(&t("a"), 0);
        h.heard(&t("b"), 0);
        h.forget(&t("a"));
        h.forget(&t("zz"));
        assert_eq!(ids(&h.recent(9)), ["b"]);
        assert_eq!(most(&h, None), is(&[("b", 1)]));
        h.clear();
        assert!(h.recent(9).is_empty() && h.most(9, None).is_empty());
    }

    #[test]
    fn two_windows_share_one_history() {
        let mut file = History::default();
        file.heard(&t("a"), 0);
        file.heard(&t("b"), 0);
        file.written();
        let (mut one, mut two) = (file.clone(), file.clone());
        one.heard(&t("a"), 0);
        one.heard(&t("c"), 0);
        one.join(file);
        one.written();
        two.heard(&t("a"), 0);
        two.forget(&t("b"));
        two.join(one.clone());
        two.written();
        assert_eq!(two.most(9, None).iter().map(|m| (&*m.0.id, m.1)).collect::<Vec<_>>(), [("a", 3), ("c", 1)]);
        // Once written, nothing is counted again.
        let again = two.clone();
        two.join(again);
        assert_eq!(two.most(1, None)[0].1, 3);
    }

    #[test]
    fn what_counts_as_a_play() {
        // (length, just enough)
        for (secs, need) in [(0, 240.0), (1, 0.5), (20, 19.0), (29, 28.0), (30, 29.0), (45, 30.0), (60, 30.0), (61, 30.5), (200, 100.0), (480, 240.0), (3600, 240.0), (u32::MAX, 240.0)] {
            assert!(counts(secs, need), "{secs}");
            assert!(!counts(secs, need - 0.01), "{secs}");
        }
        assert!(!counts(200, f64::NAN) && !counts(1, 0.0));
    }

    /// 2,000 songs with long names, each played on 90 days.
    #[test]
    fn a_full_history_stays_small() {
        let song = |i: usize| Song {
            track: Track {
                service: Service::YouTube,
                id: format!("{i:011}").into(),
                title: "t".repeat(50).into(),
                artist: "a".repeat(20).into(),
                secs: 213,
                cover: Some(format!("https://i.ytimg.com/vi/{i:011}/mqdefault.jpg").into()),
            },
            older: 500,
            days: (0..DAYS as u32).map(|d| (20000 + d * 3, 1)).collect(),
        };
        let h = History { songs: (0..SONGS).map(song).collect(), ..History::default() };
        let len = serde_json::to_vec(&h).unwrap().len();
        println!("full history: {len} bytes");
        assert!(len < 1_100_000, "{len}");
    }
}
