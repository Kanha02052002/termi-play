//! Reads a podcast's feed: XML from anybody, as it comes in. Of everything in it only a few short texts are ever held.
//! It knows no more of XML than feeds need. Entities beyond the five of XML itself, and files it points to, don't exist for it.
use super::guard;
use crate::together::clean;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{ErrorKind, Read};

/// Open bytes of one feed.
pub const OPEN: u64 = 20 << 20;
/// Episodes that are kept: the newest.
pub const EPISODES: usize = 300;
const NAME: usize = 128;
const VALUE: usize = 4096;
const VALUES: usize = 32;
const TEXT: usize = 8192;
const DEEP: usize = 64;
pub const NOT: &str = "No podcast was found at this address.";
const ODD: &str = "This podcast is written in a way that can't be read here.";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feed {
    pub title: String,
    pub by: String,
    pub cover: Option<String>,
    /// Newest first.
    pub episodes: Vec<Episode>,
    /// Episodes that are left out because they have no sound: videos, mostly.
    pub silent: u32,
    /// It was too large, so only the episodes of its first part are here.
    pub cut: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Episode {
    pub id: String,
    pub title: String,
    /// Seconds since 1970, 0 when unknown.
    pub date: i64,
    pub url: String,
    pub secs: u32,
    pub about: String,
}

/// Why no more is read.
#[derive(Debug, PartialEq)]
enum Stop {
    End,
    /// Larger than allowed.
    Over,
    Broken,
    Odd,
    Not,
}

struct Bytes<R> {
    r: R,
    buf: Box<[u8]>,
    at: usize,
    len: usize,
    left: u64,
}

impl<R: Read> Bytes<R> {
    fn fill(&mut self) -> Result<(), Stop> {
        while self.at == self.len {
            if self.left == 0 {
                return Err(Stop::Over);
            }
            let most = (self.left as usize).min(self.buf.len());
            match self.r.read(&mut self.buf[..most]) {
                Ok(0) => return Err(Stop::End),
                Ok(n) => (self.at, self.len, self.left) = (0, n, self.left - n as u64),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(Stop::Broken),
            }
        }
        Ok(())
    }

    fn peek(&mut self) -> Result<u8, Stop> {
        self.fill()?;
        Ok(self.buf[self.at])
    }

    fn next(&mut self) -> Result<u8, Stop> {
        let b = self.peek()?;
        self.at += 1;
        Ok(b)
    }

    /// Everything before this byte; at most `most` of it is kept. The byte itself stays.
    fn until(&mut self, end: u8, most: usize, out: &mut Vec<u8>) -> Result<(), Stop> {
        loop {
            self.fill()?;
            let part = &self.buf[self.at..self.len];
            let n = part.iter().position(|b| *b == end);
            let part = &part[..n.unwrap_or(part.len())];
            out.extend(&part[..part.len().min(most.saturating_sub(out.len()))]);
            self.at += part.len();
            if n.is_some() {
                return Ok(());
            }
        }
    }

    /// Goes past this end mark.
    fn past(&mut self, end: &[u8], most: usize, out: &mut Vec<u8>) -> Result<(), Stop> {
        let mut last = Vec::with_capacity(end.len());
        loop {
            last.push(self.next()?);
            if last == end {
                return Ok(());
            }
            if last.len() == end.len() {
                let b = last.remove(0);
                if out.len() < most {
                    out.push(b);
                }
            }
        }
    }

    fn space(&mut self) -> Result<(), Stop> {
        while self.peek()?.is_ascii_whitespace() {
            self.at += 1;
        }
        Ok(())
    }

    /// The name of a tag or a value, in small letters. A longer one is none that a feed has.
    fn name(&mut self) -> Result<String, Stop> {
        let mut o = String::new();
        while !matches!(self.peek()?, b'>' | b'/' | b'=' | b'<') && !self.buf[self.at].is_ascii_whitespace() {
            let b = self.next()?;
            if o.len() > NAME {
                return Err(Stop::Odd);
            }
            o.push(b.to_ascii_lowercase() as char);
        }
        Ok(o)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Title,
    By,
    Cover,
    Name,
    Id,
    Date,
    Long,
    About,
    Summary,
    Short,
}

#[derive(Default)]
struct Item {
    title: String,
    id: String,
    date: String,
    long: String,
    about: [String; 3],
    url: Option<String>,
    silent: bool,
}

struct State {
    feed: Feed,
    path: Vec<String>,
    item: Option<Item>,
    /// Which text is being collected, and how deep the tag that began it lies.
    field: Option<(Field, usize)>,
    text: String,
    latin: bool,
    found: bool,
    now: i64,
}

/// Read a feed that is at most `most` bytes long, opened. What was whole before that stays. `now` is the time in seconds.
pub fn read(r: impl Read, most: u64, now: i64) -> Result<Feed, String> {
    let mut b = Bytes { r, buf: vec![0; 16 * 1024].into(), at: 0, len: 0, left: most };
    let mut s = State { feed: Feed::default(), path: Vec::new(), item: None, field: None, text: String::new(), latin: false, found: false, now };
    let end = loop {
        if let Err(e) = s.step(&mut b) {
            break e;
        }
    };
    s.tidy();
    match end {
        Stop::Not => return Err(NOT.into()),
        Stop::Odd => return Err(ODD.into()),
        Stop::Broken => return Err("The connection broke off.".into()),
        Stop::Over if s.feed.episodes.is_empty() => return Err("This podcast is too large to be read.".into()),
        Stop::Over => s.feed.cut = true,
        Stop::End => {}
    }
    if !s.found {
        return Err(NOT.into());
    }
    if s.feed.title.is_empty() {
        s.feed.title = "Podcast without a name".into();
    }
    Ok(s.feed)
}

impl State {
    fn step(&mut self, b: &mut Bytes<impl Read>) -> Result<(), Stop> {
        let mut raw = Vec::new();
        let most = if self.field.is_some() { TEXT } else { 0 };
        b.until(b'<', most, &mut raw)?;
        // The other kind of letters, two bytes each: they all hold zeros here.
        if self.path.is_empty() && b.at > 0 && b.buf[..b.at].contains(&0) {
            return Err(Stop::Odd);
        }
        self.add(&raw, true);
        b.next()?;
        match b.peek()? {
            b'?' => {
                let mut o = Vec::new();
                b.past(b"?>", 256, &mut o)?;
                let o = String::from_utf8_lossy(&o).to_lowercase();
                if self.path.is_empty() && o.starts_with("?xml") {
                    let kind = o.split("encoding").nth(1).unwrap_or("").trim_matches(['=', ' ', '"', '\'']);
                    if kind.starts_with("utf-16") || kind.starts_with("ucs") {
                        return Err(Stop::Odd);
                    }
                    self.latin = ["iso-8859-1", "windows-1252", "latin1", "us-ascii"].iter().any(|k| kind.starts_with(k));
                }
            }
            b'!' => self.mark(b)?,
            b'/' => {
                b.next()?;
                let name = b.name()?;
                b.past(b">", 0, &mut Vec::new())?;
                self.close(&name);
            }
            _ => self.open(b)?,
        }
        Ok(())
    }

    /// A comment, a part without markup, or the kind of document.
    fn mark(&mut self, b: &mut Bytes<impl Read>) -> Result<(), Stop> {
        b.next()?;
        let mut none = Vec::new();
        match b.peek()? {
            b'-' => {
                b.next()?;
                b.next()?;
                b.past(b"-->", 0, &mut none)
            }
            b'[' => {
                let mut head = Vec::new();
                b.past(b"CDATA[", 8, &mut head)?;
                let mut o = Vec::new();
                b.past(b"]]>", if self.field.is_some() { TEXT } else { 0 }, &mut o)?;
                self.add(&o, false);
                Ok(())
            }
            _ => {
                // It may hold words of its own. They are passed over, and mean nothing later.
                let (mut inside, mut quote) = (false, None);
                loop {
                    let c = b.next()?;
                    match (c, quote) {
                        (c, Some(q)) => {
                            if c == q {
                                quote = None;
                            }
                        }
                        (b'"' | b'\'', _) => quote = Some(c),
                        (b'[', _) => inside = true,
                        (b']', _) => inside = false,
                        (b'>', _) if !inside => return Ok(()),
                        _ => {}
                    }
                }
            }
        }
    }

    fn open(&mut self, b: &mut Bytes<impl Read>) -> Result<(), Stop> {
        let name = b.name()?;
        let mut values: Vec<(String, String)> = Vec::new();
        let whole = loop {
            b.space()?;
            match b.peek()? {
                b'>' => {
                    b.next()?;
                    break false;
                }
                b'/' => {
                    b.next()?;
                    if b.peek()? == b'>' {
                        b.next()?;
                        break true;
                    }
                }
                b'<' => return Err(Stop::Odd),
                b'=' => {
                    b.next()?;
                }
                _ => {
                    let key = b.name()?;
                    b.space()?;
                    if b.peek()? != b'=' {
                        continue;
                    }
                    b.next()?;
                    b.space()?;
                    let q = b.next()?;
                    if q != b'"' && q != b'\'' {
                        return Err(Stop::Odd);
                    }
                    let mut v = Vec::new();
                    b.until(q, VALUE + 1, &mut v)?;
                    b.next()?;
                    // Half an address would be another one.
                    if v.len() <= VALUE && values.len() < VALUES {
                        values.push((key, entities(&self.letters(&v), false)));
                    }
                }
            }
        };
        if self.path.is_empty() {
            // A web page is told by its first word, so nothing more of it is fetched.
            if self.found || !matches!(name.as_str(), "rss" | "rdf:rdf") {
                return if self.found { Err(Stop::End) } else { Err(Stop::Not) };
            }
        }
        self.begin(&name, &values);
        if !whole {
            if self.path.len() >= DEEP {
                return Err(Stop::Odd);
            }
            self.path.push(name);
        } else if name == "item" {
            self.finish();
        }
        Ok(())
    }

    fn begin(&mut self, name: &str, values: &[(String, String)]) {
        let parent = self.path.last().map_or("", String::as_str);
        let value = |k: &str| values.iter().find(|v| v.0 == k).map(|v| v.1.as_str()).filter(|v| !v.trim().is_empty());
        if name == "channel" && self.path.len() == 1 {
            self.found = true;
        }
        if name == "item" && matches!(parent, "channel" | "rdf:rdf") {
            (self.item, self.field) = (Some(Item::default()), None);
            return;
        }
        if self.field.is_some() {
            return;
        }
        let field = match (&mut self.item, parent, name) {
            (Some(i), "item", "enclosure") => {
                if let Some(u) = value("url") {
                    match guard::fine(u) {
                        Ok(u) if i.url.is_none() && sounds(value("type").unwrap_or(""), &u) => i.url = Some(u),
                        _ => i.silent = true,
                    }
                }
                None
            }
            (Some(_), "item", n) => match n {
                "title" => Some(Field::Title),
                "guid" => Some(Field::Id),
                "pubdate" | "dc:date" => Some(Field::Date),
                "itunes:duration" => Some(Field::Long),
                "description" => Some(Field::About),
                "itunes:summary" => Some(Field::Summary),
                "itunes:subtitle" => Some(Field::Short),
                _ => None,
            },
            (None, "channel", "itunes:image") => {
                if let Some(u) = value("href").and_then(|u| guard::fine(u).ok()) {
                    self.feed.cover = Some(u);
                }
                None
            }
            (None, "channel", "title") => Some(Field::Name),
            (None, "channel", "itunes:author") => Some(Field::By),
            (None, "image", "url") if self.feed.cover.is_none() && self.path.len() == 3 => Some(Field::Cover),
            _ => None,
        };
        if let Some(f) = field {
            self.field = Some((f, self.path.len()));
            self.text.clear();
        }
    }

    fn close(&mut self, name: &str) {
        // One that was never opened means nothing. One left open ends with what it lies in.
        let Some(at) = self.path.iter().rposition(|n| n == name) else { return };
        // A tag that ends the episode from within a text would take half of everything with it.
        self.path.truncate(at);
        if let Some((f, deep)) = self.field
            && at <= deep
        {
            self.field = None;
            let t = std::mem::take(&mut self.text);
            self.keep(f, t);
        }
        if name == "item" || name == "channel" {
            self.finish();
        }
    }

    fn keep(&mut self, f: Field, t: String) {
        let i = self.item.as_mut();
        let first = |to: &mut String, t: String| {
            if to.is_empty() {
                *to = t;
            }
        };
        match (f, i) {
            (Field::Name, _) => first(&mut self.feed.title, plain(&t, 120)),
            (Field::By, _) => first(&mut self.feed.by, plain(&t, 120)),
            (Field::Cover, _) => self.feed.cover = guard::fine(&t).ok(),
            (Field::Title, Some(i)) => first(&mut i.title, plain(&t, 200)),
            (Field::Id, Some(i)) => first(&mut i.id, t.trim().into()),
            (Field::Date, Some(i)) => first(&mut i.date, t),
            (Field::Long, Some(i)) => first(&mut i.long, t),
            (Field::About, Some(i)) => i.about[0] = plain(&t, 200),
            (Field::Summary, Some(i)) => i.about[1] = plain(&t, 200),
            (Field::Short, Some(i)) => i.about[2] = plain(&t, 200),
            (_, None) => {}
        }
    }

    /// The episode is whole.
    fn finish(&mut self) {
        let Some(i) = self.item.take() else { return };
        let Some(url) = i.url else {
            self.feed.silent = self.feed.silent.saturating_add(i.silent as u32);
            return;
        };
        let id = super::short(if i.id.is_empty() { &url } else { &i.id });
        let about = i.about.into_iter().find(|a| !a.is_empty()).unwrap_or_default();
        let title = if i.title.is_empty() { "Episode without a name".into() } else { i.title };
        self.feed.episodes.push(Episode { id, title, date: date(&i.date).min(self.now), url, secs: long(&i.long), about });
        if self.feed.episodes.len() >= 2 * EPISODES {
            self.tidy();
        }
    }

    /// The newest first, each once, and no more than are kept.
    fn tidy(&mut self) {
        let e = &mut self.feed.episodes;
        e.sort_by_key(|e| std::cmp::Reverse(e.date));
        let mut seen = HashSet::new();
        e.retain(|e| seen.insert(e.id.clone()));
        e.truncate(EPISODES);
    }

    fn letters(&self, b: &[u8]) -> String {
        if !self.latin {
            return String::from_utf8_lossy(b).trim_end_matches('\u{fffd}').into();
        }
        const MORE: [char; 32] = ['€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ'];
        b.iter().map(|b| if (0x80..0xa0).contains(b) { MORE[*b as usize - 0x80] } else { *b as char }).collect()
    }

    fn add(&mut self, raw: &[u8], coded: bool) {
        if self.field.is_none() || raw.is_empty() || self.text.len() >= TEXT {
            return;
        }
        let s = self.letters(raw);
        self.text += &if coded { entities(&s, false) } else { s };
    }
}

/// Whether this is sound that can be played. Some servers only say "a file".
fn sounds(kind: &str, url: &str) -> bool {
    let path = url.split('?').next().unwrap_or_default().to_ascii_lowercase();
    let ends = |e: &[&str]| e.iter().any(|e| path.ends_with(e));
    let kind = kind.trim().to_ascii_lowercase();
    if kind.starts_with("video/") || ends(&[".mp4", ".m4v", ".mov", ".webm", ".pdf", ".epub"]) && !kind.starts_with("audio/") {
        return false;
    }
    kind.starts_with("audio/") || ends(&[".mp3", ".m4a", ".m4b", ".aac", ".ogg", ".oga"])
}

/// What `&…;` stands for: the five of XML and numbers. In the text of a web page (`page`) also the most usual ones of those.
fn entities(s: &str, page: bool) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o += &rest[..i];
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let sign = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with('#') => {
                let n = &n[1..];
                let n = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                char::from_u32(n).filter(|c| *c != '\0')
            }
            n if page => Some(match n {
                "nbsp" => ' ',
                "rsquo" => '’',
                "lsquo" => '‘',
                "ldquo" => '“',
                "rdquo" => '”',
                "ndash" => '–',
                "mdash" => '—',
                "hellip" => '…',
                _ => return None,
            }),
            _ => None,
        });
        match (sign, end) {
            (Some(c), Some(e)) => {
                o.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                o.push('&');
                rest = &rest[1..];
            }
        }
    }
    o + rest
}

/// Text as it can be shown: no markup of web pages, nothing that steers a terminal.
fn plain(s: &str, most: usize) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('<') {
        o += &rest[..i];
        rest = &rest[i..];
        if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            o.push(' ');
            // One that was cut off takes the rest with it.
            rest = rest.find('>').map_or("", |e| &rest[e + 1..]);
        } else {
            o.push('<');
            rest = &rest[1..];
        }
    }
    clean(&entities(&(o + rest), true), most)
}

/// `3246`, `54:06` or `1:02:03`, in seconds. 0 when it is something else.
fn long(s: &str) -> u32 {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if parts.len() > 3 {
        return 0;
    }
    let n = parts.iter().try_fold(0u32, |n, p| {
        let p = p.trim().split('.').next().unwrap_or_default();
        n.checked_mul(60)?.checked_add(p.parse().ok()?)
    });
    n.filter(|n| *n <= 360_000).unwrap_or(0)
}

/// Days since 1970.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, doy) = (y.div_euclid(400), (153 * ((m + 9) % 12) + 2) / 5 + d - 1);
    let yoe = y.rem_euclid(400);
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// `Fri, 02 Jan 2027 06:00:00 +0100` or `2027-01-02T06:00:00Z`, in seconds since 1970. 0 when it is something else.
fn date(s: &str) -> i64 {
    let s: String = s.trim().chars().take(64).collect();
    parse_date(&s).filter(|d| *d > 0).unwrap_or(0)
}

fn parse_date(s: &str) -> Option<i64> {
    let clock = |t: &str| {
        let mut p = t.split(':').map(|p| p.split('.').next().unwrap_or("").parse::<i64>().ok().filter(|n| (0..=60).contains(n)));
        Some(p.next()?? * 3600 + p.next()?? * 60 + p.next().flatten().unwrap_or(0))
    };
    let shift = |z: &str| {
        let sign = match z.as_bytes().first() { Some(b'+') => 1, Some(b'-') => -1, _ => return None };
        let n: i64 = z[1..].replace(':', "").parse().ok().filter(|n| (0..=1400).contains(n))?;
        Some(sign * (n / 100 * 3600 + n % 100 * 60))
    };
    let put = |y: i64, m: i64, d: i64, t: i64, z: i64| ((1970..3000).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days(y, m, d) * 86400 + t - z);
    if s.as_bytes().get(4) == Some(&b'-') && s.is_ascii() {
        let mut d = s.get(..10)?.split('-').map(|n| n.parse::<i64>().ok());
        let t = s.get(11..).unwrap_or("");
        let end = t.find(['Z', '+', '-']).unwrap_or(t.len());
        return put(d.next()??, d.next()??, d.next()??, clock(&t[..end]).unwrap_or(0), shift(&t[end..]).unwrap_or(0));
    }
    // The name of the day may be there or not.
    let s = s.split_once(',').map_or(s, |p| p.1);
    let mut w = s.split_whitespace();
    let d = w.next()?.parse().ok()?;
    let m = w.next()?.get(..3)?.to_ascii_lowercase();
    let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|n| *n == m)? as i64 + 1;
    let y: i64 = w.next()?.parse().ok()?;
    let y = if y < 70 { y + 2000 } else if y < 100 { y + 1900 } else { y };
    let t = w.next().and_then(clock).unwrap_or(0);
    let z = w.next().unwrap_or("");
    let z = shift(z).unwrap_or(3600 * match z { "EST" | "CDT" => -5, "EDT" => -4, "CST" | "MDT" => -6, "MST" | "PDT" => -7, "PST" => -8, _ => 0 });
    put(y, m, d, t, z)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const NOW: i64 = 1_798_900_000;

    fn all(s: &str) -> Result<Feed, String> {
        read(s.as_bytes(), OPEN, NOW)
    }

    pub fn wrap(items: &str) -> String {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\" xmlns:itunes=\"x\"><channel><title>A show</title>{items}</channel></rss>")
    }

    pub fn item(n: usize, url: &str) -> String {
        format!("<item><title>Episode {n}</title><guid>g{n}</guid><pubDate>{:02} Jan 2020 06:{:02}:{:02} GMT</pubDate><enclosure url=\"{url}\" type=\"audio/mpeg\"/></item>", 1 + n / 3600, n / 60 % 60, n % 60)
    }

    #[test]
    fn a_feed_as_most_are() {
        let f = all("\u{feff}<?xml version='1.0' encoding='utf-8'?><!-- <rss> --><?style x?><rss><channel>
            <title><![CDATA[Tea & <b>Talk</b>]]></title><itunes:author>Ann &amp; Bob</itunes:author><link>https://a.test</link>
            <image><url>https://a.test/small.jpg</url><title>Other</title></image>
            <itunes:image href=\"https://a.test/big.jpg?a=1&amp;b=2\" />
            <itunes:owner><itunes:name>x</itunes:name><title>no</title></itunes:owner>
            <item><title>Old</title><guid isPermaLink='false'> one </guid><pubDate>Thu, 31 Dec 2026 23:30:00 -0100</pubDate>
              <itunes:duration>1:02:03</itunes:duration><itunes:summary>second</itunes:summary>
              <description>&lt;p&gt;Hello&amp;nbsp;&lt;a href=\"x\"&gt;you&lt;/a&gt; &amp;amp; me&amp;#8230;&lt;/p&gt;</description>
              <enclosure length='5' type='audio/mpeg' url='https://a.test/1.mp3?x=1&amp;y=2'/></item>
            <item><title>New</title><enclosure url=\"http://b.test/2.m4a\"></enclosure><pubDate>2027-01-02T06:00:00+01:00</pubDate></item>
            <item><title>Video</title><enclosure url=\"http://b.test/3.mp4\" type=\"video/mp4\"/></item>
            <item><title>News without sound</title></item>
            </channel></rss>").unwrap();
        assert_eq!((f.title.as_str(), f.by.as_str(), f.cover.as_deref()), ("Tea & Talk", "Ann & Bob", Some("https://a.test/big.jpg?a=1&b=2")));
        assert_eq!((f.episodes.len(), f.silent, f.cut), (2, 1, false));
        let (new, old) = (&f.episodes[0], &f.episodes[1]);
        assert_eq!((new.title.as_str(), new.url.as_str(), new.date), ("New", "http://b.test/2.m4a", 1_798_866_000));
        assert_eq!((old.date, old.secs, old.about.as_str(), old.url.as_str()), (1_798_763_400, 3723, "Hello you & me…", "https://a.test/1.mp3?x=1&y=2"));
        assert_eq!(old.id, crate::podcast::short("one"));
        assert_eq!(new.id, crate::podcast::short("http://b.test/2.m4a"));
    }

    #[test]
    fn what_is_no_feed_is_told_at_once() {
        for s in ["", "   ", "hello", "{\"a\":1}", "<!DOCTYPE html><html><head></head></html>", "<html><rss><channel></channel></rss></html>", "<rss></rss>", "<rss><item></item></rss>", "<feed><entry/></feed>"] {
            assert_eq!(all(s).unwrap_err(), NOT, "{s}");
        }
        // Nothing after the first word is read.
        struct Once(bool);
        impl Read for Once {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                assert!(!self.0, "read on");
                self.0 = true;
                b[..6].copy_from_slice(b"<html>");
                Ok(6)
            }
        }
        assert!(read(Once(false), OPEN, NOW).is_err());
        let wide: Vec<u8> = "<?xml version=\"1.0\"?><rss><channel>".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(read(&wide[..], OPEN, NOW).unwrap_err(), ODD);
    }

    /// "Billion laughs", files of this PC and the like: words of its own are just text.
    #[test]
    fn entities_of_its_own_and_files_mean_nothing() {
        let s = format!("<!DOCTYPE rss [<!ENTITY a \"aaaaaaaaaa>\"><!ENTITY b \"&a;&a;&a;\"><!ENTITY f SYSTEM \"file:///C:/Windows/win.ini\">]>{}", wrap("<item><title>&b;&f; &#x1b;[31m&#0;&#xD800;&#99999999;</title><enclosure url=\"https://a.test/&f;.mp3\" type=\"audio/mpeg\"/></item>").split_once("?>").unwrap().1);
        let f = all(&s).unwrap();
        assert_eq!(f.episodes[0].title, "&b;&f; [31m&#0;&#xD800;&#99999999;");
        assert_eq!(f.episodes[0].url, "https://a.test/&f;.mp3");
    }

    #[test]
    fn texts_are_short_and_steer_nothing() {
        let f = all(&wrap(&format!("<item><title>a\u{202e}b\u{1b}]0;x\u{7}\u{200b}c\n\td</title><description>{}</description><enclosure url='https://a.test/1' type='audio/mpeg'/></item>", "ä ".repeat(100_000)))).unwrap();
        let e = &f.episodes[0];
        assert_eq!(e.title, "ab ]0;x c d");
        assert!(e.about.chars().count() <= 200 && e.about.starts_with("ä ä"));
        assert_eq!(plain("5 < 6 <3 <br/>x <unfinished", 99), "5 < 6 <3 x");
    }

    #[test]
    fn sound_from_odd_addresses_is_left_out() {
        let bad = ["file:///C:/a.mp3", "ftp://a.test/a.mp3", "https://u:p@a.test/a.mp3", "http://a.test:22/a.mp3", "\\\\a.test\\a.mp3", "a.mp3"];
        let s: String = bad.iter().enumerate().map(|(n, u)| item(n, u)).collect();
        let f = all(&wrap(&s)).unwrap();
        assert_eq!((f.episodes.len(), f.silent), (0, bad.len() as u32));
        // An address that is too long isn't half an address.
        assert!(all(&wrap(&item(1, &format!("https://a.test/{}.mp3", "x".repeat(VALUE))))).unwrap().episodes.is_empty());
    }

    #[test]
    fn only_the_newest_are_kept_and_each_once() {
        // The oldest first, as some feeds have it, and every one twice.
        let s: String = (0..3000).map(|n| item(n, &format!("https://a.test/{n}.mp3")).repeat(2)).collect();
        let f = all(&wrap(&s)).unwrap();
        assert_eq!(f.episodes.len(), EPISODES);
        assert!(f.episodes.iter().enumerate().all(|(i, e)| e.title == format!("Episode {}", 2999 - i)));
        // One from the future doesn't stay on top for ever.
        let f = all(&wrap("<item><pubDate>01 Jan 2999 00:00:00 GMT</pubDate><enclosure url='https://a.test/1' type='audio/mpeg'/></item>")).unwrap();
        assert_eq!(f.episodes[0].date, NOW);
    }

    #[test]
    fn a_feed_that_is_too_large_keeps_what_was_whole() {
        let s = wrap(&(0..400).map(|n| item(n, "https://a.test/1.mp3")).collect::<String>());
        let f = read(s.as_bytes(), 2000, NOW).unwrap();
        assert!(f.cut && (5..15).contains(&f.episodes.len()), "{}", f.episodes.len());
        assert!(read(s.as_bytes(), 120, NOW).is_err());
        // One without an end: nothing of it is held.
        struct Endless(u64);
        impl Read for Endless {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let head = b"<rss><channel><item><title>";
                if self.0 == 0 { b[..head.len()].copy_from_slice(head); self.0 = head.len() as u64; return Ok(head.len()); }
                b.fill(b'x');
                self.0 += b.len() as u64;
                assert!(self.0 <= OPEN);
                Ok(b.len())
            }
        }
        assert!(read(Endless(0), OPEN, NOW).is_err());
    }

    #[test]
    fn a_broken_connection_is_no_shorter_podcast() {
        struct Breaks(Vec<u8>);
        impl Read for Breaks {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() { return Err(ErrorKind::ConnectionReset.into()); }
                let n = self.0.len().min(b.len());
                b[..n].copy_from_slice(&self.0[..n]);
                self.0.drain(..n);
                Ok(n)
            }
        }
        assert!(read(Breaks(b"<rss><channel><item><enclosure url='https://a.test/1' type='audio/mpeg'/></item>".to_vec()), OPEN, NOW).is_err());
    }

    #[test]
    fn deep_wide_and_crooked_ones_do_no_harm() {
        assert!(all(&wrap(&"<a>".repeat(100_000))).is_err());
        assert!(all(&wrap(&format!("<{}/>", "a".repeat(1 << 20)))).is_err());
        let many: String = (0..50_000).map(|n| format!(" a{n}=\"1\"")).collect();
        assert!(all(&wrap(&format!("<x{many}/>{}", item(1, "https://a.test/1.mp3")))).unwrap().episodes.len() == 1);
        // Ends that were never begun, and beginnings without an end.
        let f = all(&wrap(&format!("</b></item></title><item><title>A<br>B</title><p><enclosure url='https://a.test/0.mp3'/></p><enclosure url='https://a.test/1.mp3'/></item>{}", item(2, "https://a.test/2.mp3")))).unwrap();
        assert_eq!(f.episodes.len(), 2);
        assert!(f.episodes.iter().any(|e| e.title == "AB" && e.url.ends_with("/1.mp3")));
        // Every beginning of a feed, and every one with a byte changed: an answer, never a crash.
        let s = wrap(&format!("<![CDATA[x]]><!-- y -->{}", item(1, "https://a.test/1.mp3"))).into_bytes();
        for n in 0..s.len() {
            let _ = read(&s[..n], OPEN, NOW);
            for c in [0, b'<', b'>', b'&', b'"', b'/', b'!', 0xff] {
                let mut t = s.clone();
                t[n] = c;
                let _ = read(&t[..], OPEN, NOW);
            }
        }
    }

    #[test]
    fn older_letters_are_read_too() {
        let b = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><rss><channel><title>Caf\xe9 \x96 \x80</title></channel></rss>";
        assert_eq!(read(&b[..], OPEN, NOW).unwrap().title, "Café – €");
    }

    #[test]
    fn lengths_and_dates_in_all_their_kinds() {
        for (s, n) in [("3246", 3246), (" 54:06 ", 3246), ("00:35:27", 2127), ("1:44:02", 6242), ("12.5", 12), ("", 0), ("-5", 0), ("1:2:3:4", 0), ("99999999999", 0), ("4000000000:59:59", 0), ("x", 0)] {
            assert_eq!(long(s), n, "{s}");
        }
        for (s, n) in [("Fri, 02 Jan 2027 06:00:00 +0000", 1_798_869_600), ("2 Jan 2027 06:00 GMT", 1_798_869_600), ("Fri, 02 January 27 01:00:00 EST", 1_798_869_600), ("2027-01-02", 1_798_848_000), ("2027-01-02T06:00:00.5Z", 1_798_869_600), ("Thu, 29 Feb 2024 00:00:00 GMT", 1_709_164_800),
            ("", 0), ("yesterday", 0), ("99 Foo 2027", 0), ("1 Jan 999999999999999999", 0), ("2027-ää-02", 0), ("1 Jän 2027", 0), ("01 Jan 1960 00:00:00 GMT", 0)] {
            assert_eq!(date(s), n, "{s}");
        }
    }

    /// The feeds in this folder, fetched by hand: TP_FEEDS=folder cargo test real_feeds -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_feeds() {
        for p in std::fs::read_dir(std::env::var("TP_FEEDS").unwrap()).unwrap().flatten().filter(|p| p.path().extension().is_some_and(|e| e == "xml")) {
            let (t, b) = (std::time::Instant::now(), std::fs::File::open(p.path()).unwrap());
            let f = read(b, OPEN, NOW);
            println!("{:?} {:?}", p.file_name(), t.elapsed());
            match f {
                Ok(f) => {
                    println!("  {} | {} | cover {} | {} episodes, silent {}, cut {}", f.title, f.by, f.cover.is_some(), f.episodes.len(), f.silent, f.cut);
                    f.episodes.iter().take(2).for_each(|e| println!("    {} {}s {} | {}", e.date, e.secs, e.title, e.about));
                    println!("    without length {}, without date {}", f.episodes.iter().filter(|e| e.secs == 0).count(), f.episodes.iter().filter(|e| e.date == 0).count());
                }
                Err(e) => println!("  {e}"),
            }
        }
    }
}
