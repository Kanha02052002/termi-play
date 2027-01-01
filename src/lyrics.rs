//! Words that follow the song: reading LRC text, asking lrclib.net for it, and keeping the answers on this PC.
use crate::playlist::{self, Wanted};
use crate::{net, store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// Seconds from the start of the song.
    pub at: f32,
    /// Empty for a pause.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lyrics {
    Timed(Vec<Line>),
    Plain(Vec<String>),
    Instrumental,
    None,
}

const MAX_KEPT: usize = 2000;
// Anyone can send lyrics to the service, so what is taken from them has limits. Real songs stay far below.
const MAX_STAMPS: usize = 32;
const MAX_LINE: usize = 500;
const MAX_LINES: usize = 2000;
const MAX_TEXT: usize = 128 << 10;
/// Words that make a part of a title mean another recording, so it is not cut off.
const VERSIONS: [&str; 16] = ["remix", "mix", "live", "acoustic", "unplugged", "version", "edit", "instrumental", "karaoke", "cover", "slowed", "reverb", "sped", "lofi", "demo", "reprise"];
/// A song without lyrics today may have them next week.
const ASK_AGAIN: Duration = Duration::from_secs(7 * 24 * 3600);

/// LRC text as timed lines; text without any stamp stays as plain lines.
pub fn parse(lrc: &str) -> Lyrics {
    let (mut timed, mut plain, mut offset) = (Vec::new(), Vec::new(), 0.0);
    let (mut timed_text, mut plain_text) = (0, 0);
    for line in lrc.trim_start_matches('\u{feff}').lines() {
        let (mut rest, mut stamps, mut tag) = (line.trim(), Vec::new(), false);
        while let Some((inner, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(at) = stamp(inner) {
                if stamps.len() < MAX_STAMPS {
                    stamps.push(at);
                }
            } else if let Some((key, value)) = inner.split_once(':').filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphabetic() || c == '#')) {
                if key.eq_ignore_ascii_case("offset") {
                    // More than a minute is a mistake.
                    offset = value.trim().parse::<i32>().ok().filter(|ms| ms.unsigned_abs() <= 60_000).map_or(offset, |ms| ms as f32 / 1000.0);
                }
                tag = true;
            } else if !(inner.contains(':') && inner.starts_with(|c: char| c.is_ascii_digit() || c == ':')) {
                // "[Chorus]" and "[2x]" are part of the words; a broken stamp isn't.
                break;
            }
            rest = after.trim_start();
        }
        let text = shown(rest);
        for at in stamps {
            if timed.len() < MAX_LINES && timed_text + text.len() <= MAX_TEXT {
                timed_text += text.len();
                timed.push(Line { at, text: text.clone() });
            }
        }
        // Plain lines only matter when there is no stamp at all.
        if timed.is_empty() && !(tag && text.is_empty()) && plain.len() < MAX_LINES && plain_text + text.len() <= MAX_TEXT {
            plain_text += text.len();
            plain.push(text);
        }
    }
    if !timed.is_empty() {
        // A positive offset means the words come sooner.
        timed.iter_mut().for_each(|l| l.at = (l.at - offset).max(0.0));
        timed.sort_by(|a, b| a.at.total_cmp(&b.at));
        return Lyrics::Timed(timed);
    }
    untimed(plain)
}

/// A line as it may be drawn or written: no signs that steer a terminal, and not endless.
fn shown(s: &str) -> String {
    let turns = |c: &char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    s.chars().filter(|c| !turns(c)).take(MAX_LINE).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Words without times, less the empty lines at both ends.
fn untimed(mut plain: Vec<String>) -> Lyrics {
    let from = plain.iter().position(|l| !l.is_empty()).unwrap_or(plain.len());
    plain.drain(..from);
    while plain.last().is_some_and(String::is_empty) {
        plain.pop();
    }
    if plain.is_empty() { Lyrics::None } else { Lyrics::Plain(plain) }
}

/// "mm:ss", with or without a fraction of a second.
fn stamp(s: &str) -> Option<f32> {
    let (min, sec) = s.split_once(':')?;
    // Some files write "00:05:50" or "00:05,50".
    let sec = sec.replacen([':', ','], ".", 1);
    let digit = |c: char| c.is_ascii_digit();
    if min.len() > 3 || !min.chars().all(digit) || !sec.starts_with(digit) || !sec.chars().all(|c| digit(c) || c == '.') {
        return None;
    }
    let (min, sec) = (min.parse::<u16>().ok()?, sec.parse::<f32>().ok()?);
    (sec < 60.0).then(|| f32::from(min) * 60.0 + sec)
}

/// The line being sung at this many seconds; None before the first one.
pub fn current(l: &[Line], at: f64) -> Option<usize> {
    // Compared as f32, so that a line starts exactly at its own stamp.
    l.partition_point(|x| x.at <= at as f32).checked_sub(1)
}

/// The text of a lyrics file; None when there are no words to write.
pub fn lrc(l: &Lyrics) -> Option<String> {
    match l {
        Lyrics::Timed(l) => Some(l.iter().map(|l| {
            let c = (f64::from(l.at) * 100.0).round() as u64;
            format!("[{:02}:{:02}.{:02}]{}\n", c / 6000, c / 100 % 60, c % 100, l.text)
        }).collect()),
        Lyrics::Plain(l) => Some(l.iter().map(|l| format!("{l}\n")).collect()),
        Lyrics::Instrumental | Lyrics::None => None,
    }
}

/// The words of a song, from this PC or else from lrclib.net. `secs` is 0 when the length is unknown. Waits on disk and network.
pub fn find(title: &str, artist: &str, secs: u32) -> Result<Lyrics, String> {
    find_in(&store::data_dir().join("lyrics"), title, artist, secs, &web)
}

/// One question to the service: None when it has nothing under that address.
type Ask<'a> = dyn Fn(&str, &[(&str, &str)]) -> Result<Option<Value>, String> + 'a;

fn web(path: &str, query: &[(&str, &str)]) -> Result<Option<Value>, String> {
    let mut r = net::agent()
        .get(format!("https://lrclib.net/api/{path}"))
        .header("User-Agent", "TermiPlay")
        .query_pairs(query.iter().copied())
        .call()
        .map_err(|e| net::plain(&e))?;
    match r.status().as_u16() {
        404 => Ok(None),
        200 => r.body_mut().with_config().limit(2 << 20).read_json().map(Some).map_err(|_| "The lyrics service's answer couldn't be read.".into()),
        n => Err(format!("The lyrics service answered {n}.")),
    }
}

/// Title and first artist without "(Official Video)", " - Topic" and the like.
fn clean(title: &str, artist: &str) -> (String, String) {
    // `words` stops at 200 characters, and the artist has to fit behind the title.
    let words = |title: &str| playlist::words(&Wanted { title: title.chars().take(150).collect(), artist: artist.into(), secs: 0, track: None });
    // `words` gives both in one; without a title it gives the artist alone.
    let (all, artist) = (words(title), words(""));
    (all.strip_suffix(&artist).unwrap_or(&all).trim_end().to_string(), artist)
}

/// The song alone from "Song - Film" or "Artist - Song | Film"; None when nothing can safely be cut off.
fn shorter(title: &str, artist: &str) -> Option<String> {
    let title = title.replace(" – ", " - ").replace(" — ", " - ").replace('|', " - ").replace(" From \"", " - From \"");
    let ours = key(artist);
    let parts: Vec<&str> = title.split(" - ").map(str::trim).filter(|p| !p.is_empty() && key(&clean("", p).1) != ours).collect();
    let (song, rest) = parts.split_first()?;
    let version = rest.iter().any(|p| p.split(|c: char| !c.is_alphanumeric()).any(|w| VERSIONS.contains(&w.to_lowercase().as_str())));
    (!rest.is_empty() && !version).then(|| clean(song, artist).0).filter(|s| !s.is_empty())
}

/// For telling whether two names are the same, whatever their capitals, spaces and punctuation.
fn key(s: &str) -> String {
    // Marks such as Thai tones and the sign in "C#" tell names apart, so they stay.
    let punctuation = |c: char| "'’‘\"“”.,!?:;-–—_/|()[]{}…".contains(c);
    let k: String = s.chars().filter(|c| !c.is_whitespace() && !punctuation(*c)).flat_map(char::to_lowercase).collect();
    if k.is_empty() { s.trim().to_lowercase() } else { k }
}

/// `find` with the folder and the service named, so that tests touch neither the user's data nor the network.
fn find_in(dir: &Path, title: &str, artist: &str, secs: u32, ask: &Ask) -> Result<Lyrics, String> {
    let full = title;
    let (title, artist) = clean(title, artist);
    if title.is_empty() || artist.is_empty() {
        return Ok(Lyrics::None);
    }
    let hash = Sha1::digest(format!("{}\0{}\0{secs}", key(&title), key(&artist)));
    let name = hash.iter().map(|b| format!("{b:02x}")).collect::<String>() + ".json";
    if let Some(l) = kept(&dir.join(&name)) {
        return Ok(l);
    }
    let mut l = look_up(&title, &artist, secs, ask)?;
    // A film's name and the like may be in the way. The length shows that it is still the same recording.
    if l == Lyrics::None && secs > 0 && let Some(song) = shorter(full, &artist).filter(|s| key(s) != key(&title)) {
        l = look_up(&song, &artist, secs, ask)?;
    }
    // Without a length, the times may belong to another recording.
    if secs == 0 && let Lyrics::Timed(lines) = l {
        l = untimed(lines.into_iter().map(|l| l.text).collect());
    }
    keep(dir, &name, &l);
    Ok(l)
}

/// The answer on disk, unless it is damaged, or "none" and old.
fn kept(path: &Path) -> Option<Lyrics> {
    let l = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let fresh = || std::fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < ASK_AGAIN));
    (l != Lyrics::None || fresh()).then_some(l)
}

/// Keeping is a help only, so a full disk is no error.
fn keep(dir: &Path, name: &str, l: &Lyrics) {
    let Ok(bytes) = serde_json::to_vec(l) else { return };
    if store::replace(&dir.join(name), &bytes).is_err() {
        return;
    }
    let Ok(list) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = list.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if files.len() > MAX_KEPT {
        files.sort();
        for (_, p) in &files[..files.len() - MAX_KEPT] {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Ask for exactly this song first, then search.
fn look_up(title: &str, artist: &str, secs: u32, ask: &Ask) -> Result<Lyrics, String> {
    let length = secs.to_string();
    let mut query = vec![("track_name", title), ("artist_name", artist)];
    // The exact address needs the length.
    if secs > 0 {
        query.push(("duration", &length));
        if let Some(a) = ask("get", &query)? {
            return Ok(answer(&a));
        }
        query.pop();
    }
    let found = ask("search", &query)?;
    let (ours, by) = (key(title), key(artist));
    let best = found.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(|a| {
        let (t, who) = clean(a["trackName"].as_str()?, a["artistName"].as_str()?);
        let apart = if secs > 0 { (a["duration"].as_f64()? - f64::from(secs)).abs() } else { 0.0 };
        if key(&t) != ours || key(&who) != by || apart > 4.0 {
            return None;
        }
        let l = answer(a);
        let rank = match l {
            Lyrics::Timed(_) => 0,
            Lyrics::Plain(_) => 1,
            Lyrics::Instrumental => 2,
            Lyrics::None => return None,
        };
        Some((rank, apart, l))
    });
    Ok(best.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))).map_or(Lyrics::None, |b| b.2))
}

/// One song as lrclib.net describes it.
fn answer(a: &Value) -> Lyrics {
    if a["instrumental"].as_bool() == Some(true) {
        return Lyrics::Instrumental;
    }
    let read = |field: &str| a[field].as_str().map(parse).filter(|l| *l != Lyrics::None);
    let synced = read("syncedLyrics").filter(|l| matches!(l, Lyrics::Timed(l) if l.iter().any(|l| !l.text.is_empty())));
    synced.or_else(|| read("plainLyrics")).unwrap_or(Lyrics::None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::time::SystemTime;

    fn line(at: f32, text: &str) -> Line {
        Line { at, text: text.into() }
    }
    fn timed(lrc: &str) -> Vec<Line> {
        match parse(lrc) {
            Lyrics::Timed(l) => l,
            other => panic!("not timed: {other:?}"),
        }
    }

    /// A folder of the test's own, removed afterwards.
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let d = std::env::temp_dir().join(format!("tp-lyrics-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Temp(d)
        }
        fn files(&self) -> Vec<PathBuf> {
            std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().path()).collect()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn age(p: &Path, secs: u64) {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap();
    }
    fn song(title: &str, artist: &str, secs: f64, synced: Option<&str>, plain: Option<&str>) -> Value {
        json!({"trackName": title, "artistName": artist, "duration": secs, "instrumental": false, "syncedLyrics": synced, "plainLyrics": plain})
    }

    #[test]
    fn stamps_offset_order_pauses_and_line_ends() {
        let got = timed("\u{feff}[ar: Someone]\r\n[ti:Song]\r\n[length: 03:00]\r\n[00:12.50]second\r\n[01:00.00][00:05]again\r\n[00:20.000]\r\n");
        assert_eq!(got, [line(5.0, "again"), line(12.5, "second"), line(20.0, ""), line(60.0, "again")]);
        // A positive offset shows the words sooner, wherever it stands; nothing goes before the start.
        assert_eq!(timed("[00:00.10]a\n[00:10.00]b\n[offset:+500]"), [line(0.0, "a"), line(9.5, "b")]);
        assert_eq!(timed("[offset: -1500]\n[00:10.00]b"), [line(11.5, "b")]);
    }

    #[test]
    fn broken_stamps_and_plain_text() {
        assert_eq!(timed("[00:xx]no\n[0:75.00]no\n[:05]no\n[00:05\n[00:07.00]yes\n[99999999999:00]no"), [line(7.0, "yes")]);
        assert_eq!(parse("[ar:x]\n[Chorus]\r\n la la \n\n[00:xx]oh\n"), Lyrics::Plain(vec!["[Chorus]".into(), "la la".into(), "".into(), "oh".into()]));
        assert_eq!(parse(""), Lyrics::None);
        assert_eq!(parse("[ar:x]\n\n"), Lyrics::None);
    }

    #[test]
    fn the_current_line() {
        let l = [line(5.0, "a"), line(12.3, "b"), line(20.0, "c")];
        assert_eq!([0.0, 4.99, 5.0, 12.3, 19.9, 500.0].map(|t| current(&l, t)), [None, None, Some(0), Some(1), Some(1), Some(2)]);
        assert_eq!(current(&[], 3.0), None);
    }

    #[test]
    fn writing_lrc_text() {
        let l = vec![line(5.0, "a"), line(65.25, ""), line(6000.999, "z")];
        let text = lrc(&Lyrics::Timed(l)).unwrap();
        assert_eq!(text, "[00:05.00]a\n[01:05.25]\n[100:01.00]z\n");
        assert_eq!(timed(&text).len(), 3);
        assert_eq!(lrc(&Lyrics::Plain(vec!["a".into(), "b".into()])).unwrap(), "a\nb\n");
        assert_eq!((lrc(&Lyrics::Instrumental), lrc(&Lyrics::None)), (None, None));
    }

    #[test]
    fn asks_with_clean_names_and_keeps_the_answer() {
        let d = Temp::new("keep");
        let asked = RefCell::new(Vec::new());
        let ask = |path: &str, q: &[(&str, &str)]| {
            asked.borrow_mut().push(format!("{path} {q:?}"));
            Ok(Some(song("Song", "Band", 200.0, Some("[00:01.00]hi"), Some("hi"))))
        };
        let got = find_in(&d.0, "Band - Song (Official Video)", "Band - Topic", 200, &ask).unwrap();
        assert_eq!(got, Lyrics::Timed(vec![line(1.0, "hi")]));
        assert_eq!(*asked.borrow(), [r#"get [("track_name", "Song"), ("artist_name", "Band"), ("duration", "200")]"#]);
        // The same song under another upload's name comes from the disk, however old.
        age(&d.files()[0], 400 * 24 * 3600);
        assert_eq!(find_in(&d.0, "song", "BandVEVO", 200, &|_, _| panic!("asked")).unwrap(), got);
        // Nothing to go by, nothing asked.
        assert_eq!(find_in(&d.0, " ", "Band", 200, &|_, _| panic!("asked")).unwrap(), Lyrics::None);
        assert_eq!(find_in(&d.0, "Song", "", 200, &|_, _| panic!("asked")).unwrap(), Lyrics::None);
    }

    #[test]
    fn none_is_believed_for_a_week_and_errors_are_not_kept() {
        let d = Temp::new("none");
        let calls = std::cell::Cell::new(0);
        let nothing = |path: &str, _: &[(&str, &str)]| {
            calls.set(calls.get() + 1);
            Ok((path == "search").then(|| json!([])))
        };
        assert!(find_in(&d.0, "Song", "Band", 200, &|_, _| Err("No connection.".into())).is_err());
        assert!(d.files().is_empty());
        assert_eq!(find_in(&d.0, "Song", "Band", 200, &nothing).unwrap(), Lyrics::None);
        assert_eq!(calls.get(), 2);
        age(&d.files()[0], 6 * 24 * 3600);
        assert_eq!(find_in(&d.0, "Song", "Band", 200, &nothing).unwrap(), Lyrics::None);
        assert_eq!(calls.get(), 2);
        age(&d.files()[0], 8 * 24 * 3600);
        assert_eq!(find_in(&d.0, "Song", "Band", 200, &nothing).unwrap(), Lyrics::None);
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn a_damaged_file_is_asked_for_again() {
        let d = Temp::new("damaged");
        let ask = |_: &str, _: &[(&str, &str)]| Ok(Some(song("Song", "Band", 200.0, None, Some("words"))));
        let want = Lyrics::Plain(vec!["words".into()]);
        assert_eq!(find_in(&d.0, "Song", "Band", 200, &ask).unwrap(), want);
        std::fs::write(&d.files()[0], b"{half").unwrap();
        assert_eq!(find_in(&d.0, "Song", "Band", 200, &ask).unwrap(), want);
        assert_eq!(find_in(&d.0, "Song", "Band", 200, &|_, _| panic!("asked")).unwrap(), want);
    }

    #[test]
    fn chooses_among_search_answers() {
        let d = Temp::new("search");
        let find = |secs: u32, found: Vec<Value>| {
            let _ = std::fs::remove_dir_all(&d.0);
            find_in(&d.0, "Song", "Band", secs, &|path, q| {
                assert!(path == "get" || q == [("track_name", "Song"), ("artist_name", "Band")]);
                Ok((path == "search").then(|| Value::Array(found.clone())))
            })
            .unwrap()
        };
        let words = |t: &str| Lyrics::Plain(vec![t.into()]);
        let found = vec![
            song("Other", "Band", 200.0, Some("[00:01]other title"), None),
            song("Song", "Cover Band", 200.0, Some("[00:01]other artist"), None),
            song("Song (Live)", "Band", 200.0, Some("[00:01]live"), None),
            song("Song", "Band", 205.0, Some("[00:01]too long"), None),
            song("Song", "Band", 200.0, None, Some("plain")),
            song("Song", "Band", 200.0, None, None),
            song("Song (Official Audio)", "Band", 204.0, Some("[00:01]far"), None),
            song("SONG", "band", 198.0, Some("[00:01]near"), None),
        ];
        assert_eq!(find(200, found.clone()), Lyrics::Timed(vec![line(1.0, "near")]));
        assert_eq!(find(200, found[..6].to_vec()), words("plain"));
        assert_eq!(find(200, found[..4].to_vec()), Lyrics::None);
        // An unknown length rules nothing out.
        assert_eq!(find(0, found[3..4].to_vec()), words("too long"));
        let mut quiet = song("Song", "Band", 200.0, None, None);
        quiet["instrumental"] = json!(true);
        assert_eq!(find(200, vec![quiet.clone()]), Lyrics::Instrumental);
        assert_eq!(find(200, vec![quiet, found[4].clone()]), words("plain"));
    }

    #[test]
    fn at_most_2000_files_the_oldest_go_first() {
        let d = Temp::new("limit");
        for i in 0..MAX_KEPT {
            let p = d.0.join(format!("{i}.json"));
            std::fs::write(&p, b"\"None\"").unwrap();
            if i < 2 {
                age(&p, 1000 - i as u64);
            }
        }
        keep(&d.0, "one.json", &Lyrics::Instrumental);
        assert_eq!(d.files().len(), MAX_KEPT);
        assert!(!d.0.join("0.json").exists() && d.0.join("1.json").exists() && d.0.join("one.json").exists());
        keep(&d.0, "two.json", &Lyrics::Instrumental);
        assert!(!d.0.join("1.json").exists() && d.0.join("one.json").exists() && d.0.join("two.json").exists());
    }

    /// Bytes a parsed answer holds.
    fn held(l: &Lyrics) -> usize {
        match l {
            Lyrics::Timed(l) => l.iter().map(|l| size_of::<Line>() + l.text.len()).sum(),
            Lyrics::Plain(l) => l.iter().map(|l| size_of::<String>() + l.len()).sum(),
            _ => 0,
        }
    }

    #[test]
    fn hostile_text_stays_small() {
        // One line with very many stamps and a long tail.
        let l = timed(&("[0:0]".repeat(100_000) + &"x".repeat(1_000_000)));
        assert!(l.len() <= 32 && l.iter().all(|l| l.text.len() <= 500));
        let wide = "é".repeat(600);
        for text in [format!("{}{wide}\n", "[00:01]".repeat(32)).repeat(500), format!("{wide}\n").repeat(2000), "[00:01]a\n".repeat(100_000), "a\n".repeat(500_000), "\n".repeat(500_000) + "a"] {
            let got = parse(&text);
            assert!(held(&got) < 300 << 10, "{}", held(&got));
        }
    }

    #[test]
    fn signs_that_steer_a_terminal_are_taken_out() {
        assert_eq!(timed("[00:01]a\tb\u{1b}[31m\u{202e}c\rd\u{2066}"), [line(1.0, "a b [31mc d")]);
        assert_eq!(parse("a\u{7}b\u{202a}"), Lyrics::Plain(vec!["a b".into()]));
    }

    #[test]
    fn odd_stamps_brackets_and_offsets() {
        assert_eq!(timed("[00:05:50]a\n[00:06,25]b"), [line(5.5, "a"), line(6.25, "b")]);
        assert_eq!(parse("[2x] la la"), Lyrics::Plain(vec!["[2x] la la".into()]));
        assert_eq!(timed("[offset:99999999]\n[00:10]a"), [line(10.0, "a")]);
    }

    #[test]
    fn blank_timed_lines_give_way_to_plain_words() {
        let a = song("Song", "Band", 200.0, Some("[00:00.00]"), Some("words"));
        assert_eq!(answer(&a), Lyrics::Plain(vec!["words".into()]));
    }

    #[test]
    fn titles_that_differ_in_marks_stay_apart() {
        assert!(key("C") != key("C#") && key("C#") != key("C++"));
        assert!(key("ก่า") != key("ก้า") && key("क्त") != key("कत"));
        assert_eq!(key("Don't Stop!"), key("dont - stop"));
    }

    #[test]
    fn a_very_long_title_leaves_the_artist_out() {
        let (title, artist) = clean(&"la ".repeat(100), "Band");
        assert!(artist == "Band" && !title.contains("Band") && !title.ends_with('B'), "{title}");
    }

    #[test]
    fn a_film_name_is_cut_off_when_the_whole_title_finds_nothing() {
        let d = Temp::new("film");
        let asked = RefCell::new(Vec::new());
        let find = |title: &str, secs: u32, length: f64| {
            let _ = std::fs::remove_dir_all(&d.0);
            asked.borrow_mut().clear();
            find_in(&d.0, title, "Singer", secs, &|path, q| {
                if path == "get" {
                    return Ok(None);
                }
                asked.borrow_mut().push(q[0].1.to_string());
                Ok(Some(json!([song("Song (From \"Film\")", "Singer", length, None, Some("words"))])))
            })
            .unwrap()
        };
        let words = Lyrics::Plain(vec!["words".into()]);
        for title in ["Song - Film", "Singer - Song - Film", "Song | Film | Someone", "Song From \"Film\"", "Song - From \"Film\""] {
            assert_eq!(find(title, 200, 203.0), words, "{title}");
            assert_eq!(asked.borrow().last().unwrap(), "Song", "{title}");
            assert_eq!(asked.borrow().len(), 2, "{title}");
        }
        assert_eq!(find("Song (From \"Film\")", 200, 200.0), words);
        assert_eq!(*asked.borrow(), ["Song"]);
        assert_eq!(find("Song - Film", 200, 205.0), Lyrics::None);
        // Another recording is not given the original's words, and nothing is cut without a length to check.
        for (title, secs) in [("Song - Remix", 200), ("Song - Live at Home", 200), ("Singer - Song", 200), ("Song - Film", 0)] {
            find(title, secs, 400.0);
            assert_eq!(asked.borrow().len(), 1, "{title}");
        }
    }

    #[test]
    fn with_an_unknown_length_the_words_come_untimed() {
        let d = Temp::new("untimed");
        let ask = |_: &str, _: &[(&str, &str)]| Ok(Some(json!([song("Song", "Band", 300.0, Some("[00:01]a\n[00:02]\n[00:03]b\n[00:09]"), None)])));
        let want = Lyrics::Plain(vec!["a".into(), "".into(), "b".into()]);
        assert_eq!(find_in(&d.0, "Song", "Band", 0, &ask).unwrap(), want);
        assert_eq!(find_in(&d.0, "Song", "Band", 0, &|_, _| panic!("asked")).unwrap(), want);
    }

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_lyrics() {
        let d = Temp::new("live");
        let t = std::time::Instant::now();
        let got = find_in(&d.0, "Queen - Bohemian Rhapsody (Official Video)", "Queen - Topic", 355, &web).unwrap();
        let Lyrics::Timed(l) = got else { panic!("not timed: {got:?}") };
        println!("{} timed lines in {:?}", l.len(), t.elapsed());
        // A length the exact address refuses goes through the search.
        let got = find_in(&d.0, "Bohemian Rhapsody", "Queen", 358, &web).unwrap();
        println!("by search: {:?}", std::mem::discriminant(&got));
        assert!(got != Lyrics::None);
        assert_eq!(find_in(&d.0, "qzxv no such song qzxv", "qzxv nobody", 100, &web).unwrap(), Lyrics::None);
    }
}
