//! Skipping what isn't music, with the times SponsorBlock's users have marked.
use crate::net;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The player keeps its place in whole samples, so a jump can land a hair short of the end.
const SLACK: f64 = 0.05;
const API: &str = "https://sponsor.ajay.app/api/skipSegments/";
/// `categories=["music_offtopic","intro","outro","sponsor","selfpromo","interaction"]`, encoded.
const WANTED: &str = "?categories=%5B%22music_offtopic%22,%22intro%22,%22outro%22,%22sponsor%22,%22selfpromo%22,%22interaction%22%5D";

/// A stretch of a song to pass over, in seconds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Part {
    pub from: f32,
    pub to: f32,
}

/// One video of the answer. The server sends every video whose hash starts the same.
#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "videoID")]
    video: String,
    /// Read one by one, so that an odd mark does not lose the others.
    segments: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    segment: [f32; 2],
    action_type: String,
    #[serde(default)]
    votes: i32,
    /// The length of the video when it was marked, 0 when nobody noted it.
    #[serde(default)]
    video_duration: f32,
}

/// The parts of the video `id`, `secs` long (0 when unknown), that are not music. Blocks on the network.
pub fn parts(id: &str, secs: u32) -> Result<Vec<Part>, String> {
    let request = net::agent().get(address(id)).header("User-Agent", "TermiPlay");
    let mut r = request.call().map_err(|e| net::plain(&e))?;
    let body = r.body_mut().with_config().limit(4 << 20).read_to_vec().map_err(|e| net::plain(&e))?;
    choose(r.status().as_u16(), &body, id, secs)
}

/// Where to go on when `at` is inside a part: never a place that is inside another one.
/// The last moments of a part count as outside it.
pub fn jump(parts: &[Part], at: f64) -> Option<f64> {
    let mut to = at;
    // Each step goes forward to the end of a part, so this stops.
    while let Some(part) = parts.iter().find(|p| f64::from(p.from) <= to && to < f64::from(p.to) - SLACK) {
        to = f64::from(part.to);
    }
    (to > at).then_some(to)
}

/// Only four digits of the id's hash are sent, so the service never learns which video is playing.
fn address(id: &str) -> String {
    let hash = Sha256::digest(id.as_bytes());
    format!("{API}{:02x}{:02x}{WANTED}", hash[0], hash[1])
}

/// Read the server's answer. Apart from `parts` so that it is tested without a network.
fn choose(status: u16, body: &[u8], id: &str, secs: u32) -> Result<Vec<Part>, String> {
    match status {
        200 => {}
        404 => return Ok(Vec::new()),
        _ => return Err(format!("The server answered {status}.")),
    }
    let entries: Vec<Entry> = serde_json::from_slice(body).map_err(|_| "The server's answer could not be read.")?;
    // Marks made on another cut of the video would skip the wrong places.
    let same_length = |marked: f32| secs == 0 || marked == 0.0 || (marked - secs as f32).abs() <= 3.0;
    let found: Vec<Segment> = entries
        .into_iter()
        .filter(|e| e.video == id)
        .flat_map(|e| e.segments)
        .filter_map(|v| Segment::deserialize(v).ok())
        .filter(|s| s.action_type == "skip" && s.votes >= 0 && same_length(s.video_duration))
        .collect();
    // A song whose length isn't known has the one the marks were made for.
    let secs = if secs == 0 { found.iter().fold(0f32, |m, s| m.max(s.video_duration)).ceil() as u32 } else { secs };
    Ok(tidy(found.iter().map(|s| Part { from: s.segment[0], to: s.segment[1] }), secs))
}

/// Keep inside the song, sort and join what overlaps or touches. Marks that would leave out
/// more than half the song are not trusted.
fn tidy(found: impl IntoIterator<Item = Part>, secs: u32) -> Vec<Part> {
    let end = if secs == 0 { f32::MAX } else { secs as f32 };
    let mut inside: Vec<Part> = found
        .into_iter()
        .filter(|p| p.from.is_finite() && p.to.is_finite())
        .map(|p| Part { from: p.from.max(0.0), to: p.to.min(end) })
        .filter(|p| p.from < p.to)
        .collect();
    inside.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut joined: Vec<Part> = Vec::new();
    for part in inside {
        match joined.last_mut() {
            Some(last) if part.from <= last.to => last.to = last.to.max(part.to),
            _ => joined.push(part),
        }
    }
    joined.retain(|p| p.to - p.from >= 1.0);
    let skipped: f32 = joined.iter().map(|p| p.to - p.from).sum();
    if secs != 0 && skipped > end / 2.0 {
        joined.clear();
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "abcdefghijk";

    fn p(from: f32, to: f32) -> Part {
        Part { from, to }
    }

    fn segment(from: f32, to: f32) -> String {
        format!(r#"{{"segment":[{from},{to}],"actionType":"skip","votes":0,"videoDuration":200,"category":"intro"}}"#)
    }

    fn entry(id: &str, segments: &[String]) -> String {
        format!(r#"{{"videoID":"{id}","segments":[{}]}}"#, segments.join(","))
    }

    /// What `choose` makes of these segments of our own video, 200 s long.
    fn got(segments: &[String]) -> Vec<Part> {
        choose(200, format!("[{}]", entry(ID, segments)).as_bytes(), ID, 200).unwrap()
    }

    #[test]
    fn asks_with_only_the_start_of_the_hash() {
        // SHA-256 of "abc" begins ba7816bf.
        let a = address("abc");
        assert!(a.starts_with("https://sponsor.ajay.app/api/skipSegments/ba78?categories="), "{a}");
        assert!(!a.contains("abc"));
        for c in ["music_offtopic", "intro", "outro", "sponsor", "selfpromo", "interaction"] {
            assert!(a.contains(&format!("%22{c}%22")), "{c}");
        }
    }

    #[test]
    fn takes_only_its_own_video() {
        let body = format!("[{},{}]", entry("zzzzzzzzzzz", &[segment(50.0, 60.0)]), entry(ID, &[segment(1.0, 9.0)]));
        assert_eq!(choose(200, body.as_bytes(), ID, 200), Ok(vec![p(1.0, 9.0)]));
        let other = format!("[{}]", entry("zzzzzzzzzzz", &[segment(50.0, 60.0)]));
        assert_eq!(choose(200, other.as_bytes(), ID, 200), Ok(vec![]));
    }

    #[test]
    fn joins_overlapping_and_touching_parts() {
        let s = [segment(40.0, 50.0), segment(10.0, 20.0), segment(15.0, 25.0), segment(25.0, 30.0), segment(12.0, 14.0)];
        assert_eq!(got(&s), [p(10.0, 30.0), p(40.0, 50.0)]);
    }

    #[test]
    fn keeps_inside_the_song() {
        let s = [segment(-5.0, 4.0), segment(190.0, 230.0), segment(210.0, 220.0), segment(200.0, 205.0)];
        assert_eq!(got(&s), [p(0.0, 4.0), p(190.0, 200.0)]);
    }

    #[test]
    fn drops_what_is_shorter_than_a_second() {
        assert_eq!(got(&[segment(10.0, 10.5), segment(199.5, 220.0)]), []);
        assert_eq!(got(&[segment(10.0, 10.6), segment(10.6, 11.2)]), [p(10.0, 11.2)]);
    }

    #[test]
    fn drops_bad_times() {
        let bad = [p(f32::NAN, 9.0), p(1.0, f32::NAN), p(1.0, f32::INFINITY), p(30.0, 20.0), p(40.0, 40.0)];
        assert_eq!(tidy(bad, 200), []);
        // Too large for an f32, so it arrives as infinity.
        let endless = segment(1.0, 2.0).replace("[1,2]", "[1,1e39]");
        assert_eq!(got(&[segment(30.0, 20.0), endless]), []);
    }

    #[test]
    fn drops_negative_votes_and_other_actions() {
        let down = segment(10.0, 20.0).replace(r#""votes":0"#, r#""votes":-1"#);
        let mute = segment(30.0, 40.0).replace(r#""skip""#, r#""mute""#);
        let up = segment(50.0, 60.0).replace(r#""votes":0"#, r#""votes":7"#);
        assert_eq!(got(&[down, mute, up]), [p(50.0, 60.0)]);
    }

    #[test]
    fn drops_marks_made_on_a_different_length() {
        let long = |from, to, d| segment(from, to).replace(r#""videoDuration":200"#, &format!(r#""videoDuration":{d}"#));
        let s = [long(10.0, 20.0, "203.1"), long(30.0, 40.0, "196.9"), long(50.0, 60.0, "203"), long(70.0, 80.0, "197"), long(90.0, 95.0, "0")];
        assert_eq!(got(&s), [p(50.0, 60.0), p(70.0, 80.0), p(90.0, 95.0)]);
    }

    #[test]
    fn an_unknown_length_is_taken_from_the_marks() {
        let ask = |s: &str| choose(200, format!("[{}]", entry(ID, &[s.to_string()])).as_bytes(), ID, 0);
        assert_eq!(ask(&segment(10.0, 60.0)), Ok(vec![p(10.0, 60.0)]));
        assert_eq!(ask(&segment(10.0, 190.0)), Ok(vec![]), "more than half of it");
        let bare = segment(10.0, 190.0).replace(r#""videoDuration":200"#, r#""videoDuration":0"#);
        assert_eq!(ask(&bare), Ok(vec![p(10.0, 190.0)]), "nothing says how long it is");
    }

    #[test]
    fn gives_up_on_more_than_half_the_song() {
        assert_eq!(got(&[segment(0.0, 100.0)]), [p(0.0, 100.0)]);
        assert_eq!(got(&[segment(0.0, 60.0), segment(100.0, 141.0)]), []);
        // Overlaps count once.
        assert_eq!(got(&[segment(0.0, 90.0), segment(10.0, 90.0)]), [p(0.0, 90.0)]);
    }

    #[test]
    fn answers_other_than_marks() {
        assert_eq!(choose(404, b"Not Found", ID, 200), Ok(vec![]));
        assert_eq!(choose(429, b"", ID, 200), Err("The server answered 429.".into()));
        assert_eq!(choose(200, b"<html>", ID, 200), Err("The server's answer could not be read.".into()));
    }

    #[test]
    fn jumps_to_the_end_of_a_part() {
        let parts = [p(0.0, 10.0), p(20.0, 30.0)];
        assert_eq!(jump(&parts, 0.0), Some(10.0));
        assert_eq!(jump(&parts, 25.5), Some(30.0));
        for at in [10.0, 15.0, 30.0, 31.0, -1.0, f64::NAN] {
            assert_eq!(jump(&parts, at), None, "{at}");
        }
    }

    #[test]
    fn a_landed_jump_is_not_repeated() {
        // The way the player keeps its place: whole samples, cut short.
        let landed = |to: f64| (to * 44100.0) as u64 as f64 / 44100.0;
        for to in std::iter::once(21.808434).chain((1..2000).map(|i| i as f32 * 0.137_931)) {
            let parts = [p(0.0, to)];
            let target = jump(&parts, 0.0).unwrap_or(f64::from(to));
            assert_eq!(jump(&parts, landed(target)), None, "{to}");
        }
    }

    #[test]
    fn a_mark_it_cannot_read_costs_only_itself() {
        let odd = segment(30.0, 40.0).replace(r#""videoDuration":200"#, r#""videoDuration":null"#);
        let body = format!("[{},{}]", entry("zzzzzzzzzzz", std::slice::from_ref(&odd)), entry(ID, &[odd.clone(), segment(1.0, 9.0)]));
        assert_eq!(choose(200, body.as_bytes(), ID, 200), Ok(vec![p(1.0, 9.0)]));
    }

    #[test]
    fn never_jumps_into_another_part() {
        // Not what `parts` gives, but a jump must not lead to another one whatever it is handed.
        let parts = [p(20.0, 30.0), p(0.0, 10.0), p(10.0, 22.0), p(5.0, 8.0)];
        assert_eq!(jump(&parts, 6.0), Some(30.0));
        for at in 0..400 {
            if let Some(to) = jump(&parts, f64::from(at) / 10.0) {
                assert_eq!(jump(&parts, to), None);
            }
        }
    }

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_marks() {
        let found = parts("kJQP7kiw5Fk", 282);
        println!("{found:?}");
        assert!(found.is_ok_and(|f| !f.is_empty()));
    }
}
