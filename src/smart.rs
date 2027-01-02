//! Smart playlists: a few rules instead of songs. Which of the user's songs fit is worked out when it is asked for; only the rules are kept,
//! and for every song the day on which it was first among the user's. Nothing here knows the screen.
use crate::model::{Service, Track};
use crate::mood::{Mood, key, words::Is};
use crate::playlist::{MAX_SONGS, names, plain};
use crate::store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

const FILE: &str = "smart.json";
const ADDED: &str = "added.json";
pub const RULES: usize = 6;
pub const DAY: u64 = 24 * 60 * 60;
/// Songs whose first day is kept: 16 letters each in the file, 16 bytes in the memory.
const DATES: usize = 100_000;
/// What a song of unknown length counts for when hours are filled.
const ABOUT: u32 = 240;

/// What a song sounds like, as `mood` judges it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Feel {
    Calm,
    Lively,
    Happy,
    Sad,
    Dance,
    Focus,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Tempo {
    Slow,
    Medium,
    Fast,
}

const FEELS: [Feel; 6] = [Feel::Calm, Feel::Lively, Feel::Happy, Feel::Sad, Feel::Dance, Feel::Focus];
const TEMPOS: [Tempo; 3] = [Tempo::Slow, Tempo::Medium, Tempo::Fast];
const SERVICES: [Service; 4] = [Service::YouTube, Service::Spotify, Service::Apple, Service::Local];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Rule {
    From(Service),
    Artist(String),
    Title(String),
    /// Played at least, and at most, so many times.
    AtLeast(u32),
    AtMost(u32),
    /// Not played for so many days; a song that never was fits too.
    Rest(u32),
    /// Came in the last so many days.
    Added(u32),
    Here(bool),
    /// Seconds.
    Longer(u32),
    Shorter(u32),
    Mood(Feel),
    Tempo(Tempo),
    Sung(bool),
}

/// Every kind of rule as it begins, with what the page says of it. Artist and title are typed first.
pub const KINDS: [(Rule, &str); 13] = [
    (Rule::AtLeast(5), "Played at least a number of times"),
    (Rule::AtMost(0), "Played at most a number of times"),
    (Rule::Rest(30), "Not played for a number of days"),
    (Rule::Added(30), "Added in the last few days"),
    (Rule::Artist(String::new()), "By this artist"),
    (Rule::Title(String::new()), "Title contains these words"),
    (Rule::From(Service::YouTube), "From one service, or your own files"),
    (Rule::Here(true), "Saved on this PC, or not"),
    (Rule::Longer(360), "Longer than a number of minutes"),
    (Rule::Shorter(180), "Shorter than a number of minutes"),
    (Rule::Mood(Feel::Calm), "Mood: calm, happy, for dancing and more"),
    (Rule::Tempo(Tempo::Slow), "Tempo: slow, medium or fast"),
    (Rule::Sung(false), "With singing, or without"),
];

/// The value after this one or before it. The ends are ends.
fn step(all: &[u32], now: u32, d: i32) -> u32 {
    let to = if d > 0 { all.iter().find(|v| **v > now) } else { all.iter().rev().find(|v| **v < now) };
    to.copied().unwrap_or(now)
}

fn turn<T: Copy + PartialEq>(all: &[T], now: T, d: i32) -> T {
    let n = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
    all[(n + d.signum()).rem_euclid(all.len() as i32) as usize]
}

fn many(n: u32, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl Rule {
    /// It is typed, not stepped through.
    pub fn typed(&self) -> bool {
        matches!(self, Rule::Artist(_) | Rule::Title(_))
    }

    /// Songs nobody has listened to can't be judged by this.
    pub fn by_ear(&self) -> bool {
        self.sound().is_some()
    }

    fn sound(&self) -> Option<Is> {
        Some(match self {
            Rule::Mood(f) => match f {
                Feel::Calm => Is::Calm,
                Feel::Lively => Is::Lively,
                Feel::Happy => Is::Happy,
                Feel::Sad => Is::Sad,
                Feel::Dance => Is::Dance,
                Feel::Focus => Is::Focus,
            },
            Rule::Tempo(t) => match t {
                Tempo::Slow => Is::Slow,
                Tempo::Medium => Is::Medium,
                Tempo::Fast => Is::Fast,
            },
            Rule::Sung(_) => Is::Sung,
            _ => return None,
        })
    }

    /// Another value, one step on or back.
    pub fn change(&mut self, d: i32) {
        const PLAYS: [u32; 18] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 20, 30, 50, 100, 200, 500];
        const DAYS: [u32; 15] = [1, 2, 3, 5, 7, 14, 21, 30, 60, 90, 120, 180, 365, 730, 1095];
        const LENGTHS: [u32; 24] = [30, 60, 90, 120, 150, 180, 210, 240, 270, 300, 330, 360, 420, 480, 540, 600, 720, 900, 1200, 1800, 2700, 3600, 5400, 7200];
        match self {
            Rule::From(s) => *s = turn(&SERVICES, *s, d),
            Rule::Artist(_) | Rule::Title(_) => {}
            Rule::AtLeast(n) => *n = step(&PLAYS[1..], *n, d),
            Rule::AtMost(n) => *n = step(&PLAYS, *n, d),
            Rule::Rest(n) | Rule::Added(n) => *n = step(&DAYS, *n, d),
            Rule::Here(b) | Rule::Sung(b) => *b = !*b,
            Rule::Longer(n) | Rule::Shorter(n) => *n = step(&LENGTHS, *n, d),
            Rule::Mood(f) => *f = turn(&FEELS, *f, d),
            Rule::Tempo(t) => *t = turn(&TEMPOS, *t, d),
        }
    }

    /// Name, value and explanation.
    pub fn told(&self) -> (&'static str, String, &'static str) {
        let heard = |name| {
            let (value, about) = self.sound().and_then(|s| s.called()).unwrap_or_default();
            (name, value.to_string(), about)
        };
        match self {
            Rule::From(Service::Local) => ("From", "your files".into(), "music from your own folders"),
            Rule::From(s) => ("From", s.name().into(), ""),
            Rule::Artist(a) => ("Artist", a.clone(), ""),
            Rule::Title(t) => ("Title contains", t.clone(), ""),
            Rule::AtLeast(n) => ("Plays at least", many(*n, "play"), "half a song or 4 minutes make a play"),
            Rule::AtMost(0) => ("Plays at most", "none".into(), "songs you never played here"),
            Rule::AtMost(n) => ("Plays at most", many(*n, "play"), "half a song or 4 minutes make a play"),
            Rule::Rest(n) => ("Not played for", many(*n, "day"), "songs you never played fit too"),
            Rule::Added(n) => ("Added in last", many(*n, "day"), "to Saved songs, a playlist, Downloads or your folders"),
            Rule::Here(b) => ("On this PC", if *b { "yes" } else { "no" }.into(), "downloads and your own files"),
            Rule::Longer(n) => ("Longer than", crate::model::clock(*n), ""),
            Rule::Shorter(n) => ("Shorter than", crate::model::clock(*n), ""),
            Rule::Mood(_) => heard("Mood"),
            Rule::Tempo(_) => heard("Tempo"),
            Rule::Sung(b) => ("Singing", if *b { "with" } else { "without" }.into(), ""),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order {
    Newest,
    Most,
    Longest,
    Chance,
}

impl Order {
    pub fn change(&mut self, d: i32) {
        *self = turn(&[Order::Newest, Order::Most, Order::Longest, Order::Chance], *self, d);
    }

    pub fn told(self) -> (&'static str, &'static str) {
        match self {
            Order::Newest => ("newest", "what you added last comes first"),
            Order::Most => ("most played", "what you played most comes first"),
            Order::Longest => ("longest ago", "never played first, then what you haven't played for longest"),
            Order::Chance => ("by chance", "stays the same for the day"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Limit {
    All,
    Songs(u32),
    Hours(u32),
}

impl Limit {
    pub fn change(&mut self, d: i32) {
        use Limit::*;
        const LIMITS: [Limit; 16] = [Songs(10), Songs(25), Songs(50), Songs(100), Songs(200), Songs(500), Songs(1000), Hours(1), Hours(2), Hours(3), Hours(4), Hours(6), Hours(8), Hours(12), Hours(24), All];
        let n = LIMITS.iter().position(|x| x == self).unwrap_or(2);
        *self = LIMITS[n.saturating_add_signed(d.signum() as isize).min(LIMITS.len() - 1)];
    }

    pub fn told(self) -> String {
        match self {
            Limit::All => "no limit".into(),
            Limit::Songs(n) => many(n, "song"),
            Limit::Hours(n) => many(n, "hour"),
        }
    }
}

/// A list with anything in it that this version doesn't know is never half understood: see `Lists`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Smart {
    pub id: u64,
    pub name: String,
    pub rules: Vec<Rule>,
    /// One rule that fits is enough.
    pub any: bool,
    pub order: Order,
    pub limit: Limit,
}

/// The ready ones to start from: name, and what the page says.
pub const READY: [(&str, &str); 3] = [("Most played", "the songs you play most"), ("Long not heard", "not in the last 60 days"), ("Added lately", "new in the last 30 days")];

/// One of the ready ones; with any other number a list without rules.
pub fn ready(i: usize) -> Smart {
    let (rules, order, limit) = match i {
        0 => (vec![Rule::AtLeast(1)], Order::Most, Limit::Songs(50)),
        1 => (vec![Rule::AtLeast(1), Rule::Rest(60)], Order::Longest, Limit::Songs(50)),
        2 => (vec![Rule::Added(30)], Order::Newest, Limit::Songs(100)),
        _ => (Vec::new(), Order::Newest, Limit::Songs(100)),
    };
    Smart { id: 0, name: READY.get(i).map_or("Smart playlist", |r| r.0).into(), rules, any: false, order, limit }
}

// ---- which songs fit ----

/// How often a song was played, on which day last, and a number that is larger the later that was.
pub type Plays = HashMap<u64, (u32, u32, u32)>;

/// What is known about the songs.
pub struct Facts<'a> {
    pub plays: &'a Plays,
    pub added: &'a Dates,
    pub here: &'a dyn Fn(&Track) -> bool,
    pub mood: &'a dyn Fn(&Track) -> Option<Mood>,
    /// Days since 1970, as the plays are counted.
    pub today: u32,
    /// Another one each day.
    pub seed: u64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Sorted {
    pub tracks: Vec<Track>,
    /// Songs that fit, also those beyond the limit.
    pub fit: usize,
    /// Songs left out because nobody has listened to them yet, and because their length isn't known.
    pub unheard: usize,
    pub no_length: usize,
}

/// A rule with its words taken apart once.
enum Ready<'a> {
    Artist(Vec<String>, String),
    Title(String, String),
    Other(&'a Rule),
}

/// Why it can't be said.
#[derive(Clone, Copy)]
enum Unknown {
    Sound,
    Length,
}

/// Sort the songs out. Each comes once; the first of two counts.
pub fn sort_out(l: &Smart, songs: impl Iterator<Item = Track>, f: &Facts) -> Sorted {
    let mut rules: Vec<Ready> = l.rules.iter().map(|r| match r {
        Rule::Artist(a) => Ready::Artist(names(a), a.trim().to_lowercase()),
        Rule::Title(t) => Ready::Title(plain(t), t.trim().to_lowercase()),
        r => Ready::Other(r),
    }).collect();
    // Words take longest, so they come last: another rule may have settled it by then.
    rules.sort_by_key(|r| !matches!(r, Ready::Other(_)));
    let by_ear = l.rules.iter().any(Rule::by_ear);
    // The same artist comes again and again, and taking a name apart takes time.
    let mut by: HashMap<Arc<str>, Vec<String>> = HashMap::new();
    let (mut seen, mut o) = (HashSet::new(), Sorted::default());
    let mut fit: Vec<(u64, u32, Track)> = Vec::new();
    for t in songs {
        let k = key(&t);
        if !seen.insert(k) {
            continue;
        }
        let (plays, last, turn) = f.plays.get(&k).copied().unwrap_or_default();
        let mood = by_ear.then(|| (f.mood)(&t)).flatten();
        let mut fits = |r: &Ready| -> Result<bool, Unknown> {
            Ok(match r {
                Ready::Artist(want, raw) if want.is_empty() => t.artist.to_lowercase() == *raw,
                Ready::Artist(want, _) => {
                    let has = by.entry(t.artist.clone()).or_insert_with(|| names(&t.artist));
                    // The whole name, or everybody in it: "Jay-Z & Beyoncé" are also "Beyoncé, Jay-Z".
                    has.contains(&want[0]) || (want.len() > 1 && want[1..].iter().all(|w| has.contains(w)))
                }
                Ready::Title(want, raw) if want.is_empty() => t.title.to_lowercase().contains(raw.as_str()),
                Ready::Title(want, _) => may_have(&t.title, want) && plain(&t.title).contains(want.as_str()),
                Ready::Other(r) => match r {
                    Rule::From(s) => t.service == *s,
                    Rule::AtLeast(n) => plays >= *n,
                    Rule::AtMost(n) => plays <= *n,
                    Rule::Rest(n) => plays == 0 || last.saturating_add(*n) <= f.today,
                    Rule::Added(n) => f.added.songs.get(&k).is_some_and(|a| a.0 > 0 && a.0.saturating_add(*n) > f.today),
                    Rule::Here(b) => (t.service == Service::Local || (f.here)(&t)) == *b,
                    Rule::Longer(_) | Rule::Shorter(_) if t.secs == 0 => return Err(Unknown::Length),
                    Rule::Longer(n) => t.secs > *n,
                    Rule::Shorter(n) => t.secs < *n,
                    r => {
                        let (Some(m), Some(is)) = (&mood, r.sound()) else { return Err(Unknown::Sound) };
                        is.suits(m) != matches!(r, Rule::Sung(false))
                    }
                },
            })
        };
        // What one rule settles doesn't need the others, whatever isn't known.
        let (mut settled, mut unknown) = (false, None);
        for r in &rules {
            match fits(r) {
                Ok(b) if b == l.any => {
                    settled = true;
                    unknown = None;
                    break;
                }
                Ok(_) => {}
                Err(u) => unknown = Some(u),
            }
        }
        match unknown {
            Some(Unknown::Sound) => o.unheard += 1,
            Some(Unknown::Length) => o.no_length += 1,
            None if rules.is_empty() || settled == l.any => {
                let came = f.added.songs.get(&k).map_or(0, |a| a.1);
                let at = match l.order {
                    Order::Newest => (0, u32::MAX - came),
                    Order::Most => ((u32::MAX - plays) as u64, u32::MAX - turn),
                    Order::Longest => (0, turn),
                    Order::Chance => (mix(k ^ f.seed), 0),
                };
                fit.push((at.0, at.1, t));
            }
            None => {}
        }
    }
    // A stable sort: what is equal stays as it came.
    fit.sort_by_key(|x| (x.0, x.1));
    o.fit = fit.len();
    let (most, hours) = match l.limit {
        Limit::All => (MAX_SONGS, None),
        Limit::Songs(n) => ((n as usize).min(MAX_SONGS), None),
        Limit::Hours(h) => (MAX_SONGS, Some(h.saturating_mul(3600))),
    };
    let mut sum = 0u32;
    for (_, _, t) in fit {
        if o.tracks.len() >= most {
            break;
        }
        if let Some(all) = hours {
            // One that is too long makes room for those after it.
            let with = sum.saturating_add(if t.secs > 0 { t.secs } else { ABOUT });
            if with > all {
                continue;
            }
            sum = with;
        }
        o.tracks.push(t);
    }
    o
}

/// False when this title can't have these words. Folding every title takes long, and most of them show at once that they don't fit.
fn may_have(title: &str, want: &str) -> bool {
    let t = title.as_bytes();
    // Folding takes these signs out of a word, or makes one of them.
    let odd = !title.is_ascii() || t.iter().any(|c| matches!(c, b'\'' | b'`' | b'&'));
    odd || want.split(' ').filter(|w| !w.is_empty()).all(|w| t.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w.as_bytes())))
}

/// Numbers that lie side by side come far apart.
fn mix(x: u64) -> u64 {
    let x = (x ^ (x >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    let x = (x ^ (x >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

// ---- the lists, and their file ----

impl Smart {
    /// Take in what another window changed in this list since both had `was`. Where both changed the same thing, mine stays. True when rules were left out because there were too many.
    fn join(&mut self, was: &Smart, theirs: &Smart) -> bool {
        fn one<T: PartialEq + Clone>(mine: &mut T, was: &T, theirs: &T) {
            if mine == was {
                mine.clone_from(theirs);
            }
        }
        one(&mut self.name, &was.name, &theirs.name);
        one(&mut self.any, &was.any, &theirs.any);
        one(&mut self.order, &was.order, &theirs.order);
        one(&mut self.limit, &was.limit, &theirs.limit);
        self.rules = join_rules(&self.rules, &was.rules, &theirs.rules);
        let over = self.rules.len() > RULES;
        self.rules.truncate(RULES);
        over
    }
}

/// Where each rule of before is now. One that isn't there as it was is the next of the same kind, changed; None when it was taken out.
fn places(was: &[Rule], now: &[Rule]) -> Vec<Option<usize>> {
    let (mut at, mut used) = (vec![None; was.len()], vec![false; now.len()]);
    for exact in [true, false] {
        for (w, at) in was.iter().zip(&mut at).filter(|x| x.1.is_none()) {
            *at = (0..now.len()).find(|i| !used[*i] && if exact { now[*i] == *w } else { std::mem::discriminant(&now[*i]) == std::mem::discriminant(w) });
            at.iter().for_each(|i| used[*i] = true);
        }
    }
    at
}

/// The rules with the changes of both, maybe more than a list can have. A rule that one window took out and the other changed stays.
fn join_rules(mine: &[Rule], was: &[Rule], theirs: &[Rule]) -> Vec<Rule> {
    let (here, there) = (places(was, mine), places(was, theirs));
    let mut o: Vec<Rule> = Vec::new();
    for (w, at) in was.iter().zip(here.iter().zip(&there)) {
        match (at.0.map(|i| &mine[i]), at.1.map(|i| &theirs[i])) {
            (Some(m), Some(t)) => o.push(if m == w { t } else { m }.clone()),
            (Some(r), None) | (None, Some(r)) if r != w => o.push(r.clone()),
            _ => {}
        }
    }
    let new = |all: &[Rule], at: &[Option<usize>]| -> Vec<Rule> { all.iter().enumerate().filter(|(i, _)| !at.contains(&Some(*i))).map(|(_, r)| r.clone()).collect() };
    let added = new(mine, &here);
    let more: Vec<Rule> = new(theirs, &there).into_iter().filter(|r| !added.contains(r)).collect();
    o.extend(added);
    o.extend(more);
    o
}

/// The smart playlists. What a later version wrote and this one doesn't know stays in the file as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written", into = "Written")]
pub struct Lists {
    pub all: Vec<Smart>,
    pub others: Vec<Value>,
    /// What it wrote beside the lists.
    rest: serde_json::Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct Written {
    lists: Vec<Value>,
    #[serde(flatten)]
    rest: serde_json::Map<String, Value>,
}

impl From<Written> for Lists {
    fn from(w: Written) -> Lists {
        let mut l = Lists { rest: w.rest, ..Lists::default() };
        for v in w.lists {
            match Smart::deserialize(&v) {
                Ok(s) if s.rules.len() <= RULES => l.all.push(s),
                _ => l.others.push(v),
            }
        }
        l
    }
}

impl From<Lists> for Written {
    fn from(l: Lists) -> Written {
        Written { lists: l.all.iter().filter_map(|s| serde_json::to_value(s).ok()).chain(l.others).collect(), rest: l.rest }
    }
}

impl Lists {
    pub fn get(&self, id: u64) -> Option<&Smart> {
        self.all.iter().find(|s| s.id == id)
    }

    /// Put it back as it was: in its own place, or here when it is gone.
    pub fn put(&mut self, at: usize, s: Smart) {
        match self.all.iter_mut().find(|x| x.id == s.id) {
            Some(x) => *x = s,
            None => self.all.insert(at.min(self.all.len()), s),
        }
    }

    pub fn load() -> Lists {
        store::load(FILE)
    }

    /// Write them. What another window changed since `base` comes in. Gives the name of a list that would have had too many rules then, so some were left out.
    pub fn save(&mut self, base: &mut Lists) -> Result<Option<String>, String> {
        let mut over = None;
        if let Some(file) = store::current::<Lists>(FILE)? {
            for m in &mut self.all {
                if let (Some(was), Some(theirs)) = (base.get(m.id), file.get(m.id)) {
                    if m.join(was, theirs) {
                        over = Some(m.name.clone());
                    }
                }
            }
            store::merge(&mut self.all, &base.all, file.all, |a, b| a.id == b.id, |a, b| a == b);
            (self.others, self.rest) = (file.others, file.rest);
        }
        store::save(FILE, self)?;
        *base = self.clone();
        Ok(over)
    }
}

// ---- when a song came ----

/// The day a song was first among the user's, and a number that is larger the later it came. Day 0 is a song that was there before days were noted.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "Days", into = "Days")]
pub struct Dates {
    /// The day on which noting began.
    pub since: Option<u32>,
    pub songs: HashMap<u64, (u32, u32)>,
    last: u32,
}

/// The same in the file, the last that came at the end: each day with its songs, 16 letters for each. No titles and no addresses.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Days {
    since: Option<u32>,
    days: Vec<(u32, String)>,
}

impl From<Dates> for Days {
    fn from(d: Dates) -> Days {
        use std::fmt::Write;
        let mut v: Vec<(u32, u32, u64)> = d.songs.iter().map(|(k, (day, n))| (*n, *day, *k)).collect();
        v.sort_unstable();
        let mut days: Vec<(u32, String)> = Vec::new();
        for (_, day, k) in v {
            if days.last().is_none_or(|l| l.0 != day) {
                days.push((day, String::new()));
            }
            if let Some(l) = days.last_mut() {
                let _ = write!(l.1, "{k:016x}");
            }
        }
        Days { since: d.since, days }
    }
}

impl From<Days> for Dates {
    fn from(d: Days) -> Dates {
        let mut o = Dates { since: d.since, ..Dates::default() };
        for (day, songs) in d.days {
            for k in songs.as_bytes().chunks_exact(16).filter_map(|k| u64::from_str_radix(std::str::from_utf8(k).ok()?, 16).ok()) {
                o.put(k, day);
            }
        }
        o
    }
}

impl Dates {
    fn put(&mut self, k: u64, day: u32) -> bool {
        if self.songs.len() >= DATES || self.songs.contains_key(&k) {
            return false;
        }
        self.last += 1;
        self.songs.insert(k, (day, self.last));
        true
    }
}

#[derive(Default)]
struct Inner {
    dates: Dates,
    /// Came since the file was written.
    fresh: Vec<u64>,
    dirty: bool,
}

/// Shared with the thread that writes the file.
#[derive(Clone, Default)]
pub struct Added(Arc<Mutex<Inner>>);

impl Added {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn load(&self) {
        *self.lock() = Inner { dates: store::load(ADDED), ..Inner::default() };
    }

    pub fn with<T>(&self, f: impl FnOnce(&Dates) -> T) -> T {
        f(&self.lock().dates)
    }

    /// Note which of these songs are new. Of those that come together, the first counts as the latest. The first time all were there before.
    pub fn note(&self, songs: impl Iterator<Item = u64>, today: u32) {
        let mut i = self.lock();
        let new: Vec<u64> = songs.filter(|k| !i.dates.songs.contains_key(k)).collect();
        let first = i.dates.since.is_none();
        if first {
            (i.dates.since, i.dirty) = (Some(today), true);
        }
        let day = if first { 0 } else { today };
        for k in new.into_iter().rev() {
            if i.dates.put(k, day) {
                i.fresh.push(k);
                i.dirty = true;
            }
        }
    }

    pub fn dirty(&self) -> bool {
        self.lock().dirty
    }

    /// Write what is new to the file, and take in what another window noted. One that is on its way already is waited for.
    pub fn save(&self) {
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, fresh) = {
            let mut i = self.lock();
            if !std::mem::take(&mut i.dirty) {
                return;
            }
            (i.dates.clone(), i.fresh.clone())
        };
        let all = store::current::<Dates>(ADDED).map(|file| joined(mine, &fresh, file));
        let all = all.and_then(|d| store::save(ADDED, &d).map(|_| d));
        let mut i = self.lock();
        match all {
            Ok(mut d) => {
                // What came while it was written.
                let more: Vec<u64> = i.fresh[fresh.len()..].to_vec();
                for k in &more {
                    let day = i.dates.songs.get(k).map_or(0, |s| s.0);
                    d.put(*k, day);
                }
                (i.dates, i.fresh) = (d, more);
            }
            // The next time something comes, or at the end.
            Err(_) => i.dirty = !i.fresh.is_empty(),
        }
    }
}

/// Whichever window saw a song first is right.
fn joined(mine: Dates, fresh: &[u64], file: Option<Dates>) -> Dates {
    let Some(mut d) = file else { return mine };
    d.since = d.since.into_iter().chain(mine.since).min();
    for k in fresh {
        if let Some((day, _)) = mine.songs.get(k) {
            match d.songs.get_mut(k) {
                Some(s) => s.0 = s.0.min(*day),
                None => _ = d.put(*k, *day),
            }
        }
    }
    d
}

// ---- days ----

/// Tests that write the file take turns.
#[cfg(test)]
pub static FILES: Mutex<()> = Mutex::new(());

#[cfg(test)]
thread_local! {
    /// Seconds by which the wall is ahead of world time, for a test. They don't depend on where the PC stands.
    pub static AHEAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Seconds since 1970 as the clock on the wall shows them.
pub fn local(secs: u64) -> u64 {
    #[cfg(test)]
    return secs + AHEAD.get();
    #[cfg(not(test))]
    wall(secs)
}

fn wall(secs: u64) -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    // Windows counts tenths of a microsecond from the year 1601.
    const FROM: u64 = 11_644_473_600;
    let t = (secs + FROM) * 10_000_000;
    let (from, mut to) = (FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }, FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 });
    if unsafe { FileTimeToLocalFileTime(&from, &mut to) } == 0 {
        return secs;
    }
    ((u64::from(to.dwHighDateTime) << 32 | u64::from(to.dwLowDateTime)) / 10_000_000).saturating_sub(FROM)
}

/// "2 January 2027", from days since 1970.
pub fn date(day: u32) -> String {
    const NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    // Counted from a first of March, so that the leap day is the last of its year.
    let z = u64::from(day) + 719_468;
    let (era, d) = (z / 146_097, z % 146_097);
    let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
    let d = d - (365 * y + y / 4 - y / 100);
    let m = (5 * d + 2) / 153;
    let month = (m + 2) % 12;
    format!("{} {} {}", d - (153 * m + 2) / 5 + 1, NAMES[month as usize], y + era * 400 + u64::from(month < 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str) -> Track {
        Track { service: Service::YouTube, id: id.into(), title: format!("Title {id}").into(), artist: "A".into(), secs: 200, cover: None }
    }

    fn list(rules: &[Rule]) -> Smart {
        Smart { rules: rules.to_vec(), limit: Limit::All, ..ready(9) }
    }

    const TODAY: u32 = 20_000;

    #[derive(Default)]
    struct World {
        plays: Plays,
        added: Dates,
        moods: HashMap<String, Mood>,
        seed: u64,
    }

    impl World {
        fn sort(&self, l: &Smart, songs: &[Track]) -> Sorted {
            sort_out(l, songs.iter().cloned(), &Facts { plays: &self.plays, added: &self.added, here: &|t| t.id.starts_with("saved"), mood: &|t| self.moods.get(&*t.id).copied(), today: TODAY, seed: self.seed })
        }
        fn ids(&self, l: &Smart, songs: &[Track]) -> Vec<String> {
            self.sort(l, songs).tracks.iter().map(|t| t.id.to_string()).collect()
        }
    }

    #[test]
    fn each_rule_finds_its_songs() {
        let w = World {
            plays: [("five", (5, TODAY, 9)), ("old", (2, TODAY - 30, 3)), ("late", (1, TODAY - 29, 4))].map(|(k, v)| (key(&t(k)), v)).into(),
            added: Dates { since: Some(1), songs: [("five", (0, 1)), ("old", (TODAY - 7, 2)), ("late", (TODAY - 6, 3))].map(|(k, v)| (key(&t(k)), v)).into(), last: 3 },
            moods: [("five", Mood { bpm: 80.0, energy: 0.2, voice: 0.0, clear: 1.0, ..Mood::default() }), ("old", Mood { bpm: 140.0, energy: 0.95, voice: 0.9, clear: 1.0, ..Mood::default() })].map(|(k, v)| (k.to_string(), v)).into(),
            seed: 1,
        };
        let songs = [
            Track { artist: "The Beatles".into(), secs: 100, ..t("five") },
            Track { title: "Déjà Vu (Live)".into(), artist: "Beyoncé, Jay-Z".into(), secs: 400, ..t("old") },
            Track { service: Service::YouTube, secs: 0, ..t("late") },
            t("saved"),
            Track { service: Service::Spotify, ..t("sp") },
            Track { service: Service::Local, ..t("C:\\a.mp3") },
        ];
        let text = |s: &str| s.to_string();
        for (r, want) in [
            (Rule::From(Service::Spotify), &["sp"][..]),
            (Rule::From(Service::Local), &["C:\\a.mp3"]),
            (Rule::Artist(text("beatles")), &["five"]),
            (Rule::Artist(text("jay-z")), &["old"]),
            (Rule::Artist(text("beyonce")), &["old"]),
            (Rule::Artist(text("beat")), &[]),
            (Rule::Artist(text("Jay-Z & Beyoncé")), &["old"]),
            (Rule::Title(text("deja vu")), &["old"]),
            (Rule::Title(text("VU live")), &["old"]),
            (Rule::Title(text("title five")), &["five"]),
            (Rule::AtLeast(2), &["five", "old"]),
            (Rule::AtMost(1), &["late", "saved", "sp", "C:\\a.mp3"]),
            (Rule::AtMost(0), &["saved", "sp", "C:\\a.mp3"]),
            (Rule::Rest(30), &["old", "saved", "sp", "C:\\a.mp3"]),
            (Rule::Added(7), &["late"]),
            (Rule::Added(8), &["old", "late"]),
            (Rule::Here(true), &["saved", "C:\\a.mp3"]),
            (Rule::Here(false), &["five", "old", "late", "sp"]),
            (Rule::Longer(200), &["old"]),
            (Rule::Shorter(200), &["five"]),
            (Rule::Mood(Feel::Calm), &["five"]),
            (Rule::Mood(Feel::Lively), &["old"]),
            (Rule::Tempo(Tempo::Fast), &["old"]),
            (Rule::Tempo(Tempo::Slow), &["five"]),
            (Rule::Sung(true), &["old"]),
            (Rule::Sung(false), &["five"]),
        ] {
            let mut l = list(&[r.clone()]);
            l.order = Order::Chance;
            let mut got = w.ids(&l, &songs);
            let mut want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            (got.sort(), want.sort());
            assert_eq!(got, want, "{r:?}");
        }
        // Those nobody knows are counted, and only those.
        assert_eq!(w.sort(&list(&[Rule::Mood(Feel::Calm)]), &songs).unheard, 4);
        assert_eq!(w.sort(&list(&[Rule::Longer(1)]), &songs).no_length, 1);
    }

    #[test]
    fn all_rules_or_any_and_what_is_not_known() {
        let mut w = World::default();
        w.plays.insert(key(&t("a")), (3, TODAY, 1));
        w.moods.insert("b".into(), Mood { energy: 0.1, ..Mood::default() });
        let songs = [t("a"), t("b"), t("c")];
        let mut l = list(&[Rule::Mood(Feel::Calm), Rule::AtLeast(1)]);
        let s = w.sort(&l, &songs);
        // "c" was never played, so nobody needs to hear it to know that it doesn't fit.
        assert_eq!((s.fit, s.unheard), (0, 1));
        l.any = true;
        let s = w.sort(&l, &songs);
        assert_eq!((s.tracks.iter().map(|t| &*t.id).collect::<Vec<_>>(), s.unheard), (vec!["a", "b"], 1));
        // Without a rule every song fits, and each comes once.
        for any in [false, true] {
            l = Smart { any, ..list(&[]) };
            assert_eq!(w.ids(&l, &[t("a"), t("b"), t("a")]), ["a", "b"]);
        }
    }

    #[test]
    fn the_orders_and_the_limits() {
        let mut w = World::default();
        for (i, (id, plays, turn)) in [("a", 2, 5), ("b", 7, 1), ("c", 2, 9)].into_iter().enumerate() {
            w.plays.insert(key(&t(id)), (plays, 100, turn));
            w.added.songs.insert(key(&t(id)), (1, i as u32 + 1));
        }
        let songs = [t("a"), t("b"), t("new"), t("c")];
        let mut l = list(&[]);
        assert_eq!(w.ids(&l, &songs), ["c", "b", "a", "new"]);
        l.order = Order::Most;
        assert_eq!(w.ids(&l, &songs), ["b", "c", "a", "new"]);
        l.order = Order::Longest;
        assert_eq!(w.ids(&l, &songs), ["new", "b", "a", "c"]);
        l.limit = Limit::Songs(2);
        assert_eq!((w.ids(&l, &songs), w.sort(&l, &songs).fit), (vec!["new".into(), "b".into()], 4));
        // By chance: the same for the day, another one the next day.
        let many: Vec<Track> = (0..100).map(|i| t(&i.to_string())).collect();
        l = Smart { order: Order::Chance, ..list(&[]) };
        let one = w.ids(&l, &many);
        assert_eq!(one, w.ids(&l, &many));
        w.seed = 2;
        assert_ne!(one, w.ids(&l, &many));
        // An hour holds what fits: the long one is left out, those after it aren't.
        l = Smart { limit: Limit::Hours(1), ..list(&[]) };
        let long = [Track { secs: 3000, ..t("x") }, Track { secs: 5000, ..t("y") }, Track { secs: 0, ..t("z") }, Track { secs: 400, ..t("v") }, Track { secs: 300, ..t("w") }];
        assert_eq!(w.ids(&l, &long), ["x", "z", "w"]);
        l.limit = Limit::Hours(u32::MAX);
        assert_eq!(w.ids(&l, &long).len(), 5);
    }

    #[test]
    fn values_stop_at_their_ends_and_survive_odd_ones() {
        for (mut r, _) in KINDS {
            for d in [-1, 1] {
                for _ in 0..40 {
                    r.change(d);
                    let (name, value, _) = r.told();
                    assert!(name.len() <= 14 && value.len() <= 13 && (r.typed() || !value.is_empty()), "{name}: {value}");
                }
            }
        }
        let mut r = Rule::Rest(u32::MAX);
        r.change(1);
        assert_eq!(r, Rule::Rest(u32::MAX));
        r.change(-1);
        assert_eq!(r, Rule::Rest(1095));
        let w = World::default();
        for r in [Rule::Rest(u32::MAX), Rule::Added(u32::MAX), Rule::Title(String::new()), Rule::Artist("!!!".into())] {
            w.sort(&list(&[r]), &[t("a")]);
        }
        let mut l = Limit::Songs(10);
        l.change(-1);
        assert_eq!(l, Limit::Songs(10));
        (0..40).for_each(|_| l.change(1));
        assert_eq!(l, Limit::All);
    }

    #[test]
    fn what_a_later_version_wrote_stays() {
        let mine = Smart { id: 1, rules: KINDS.iter().take(6).map(|k| k.0.clone()).collect(), ..ready(0) };
        let text = serde_json::to_string(&Lists { all: vec![mine.clone()], ..Lists::default() }).unwrap();
        let (one, later) = (text.strip_prefix("{\"lists\":[").unwrap().strip_suffix("]}").unwrap(), r#"{"id":2,"name":"N","rules":[{"Genre":"Jazz"}],"any":false,"order":"Newest","limit":"All"}"#);
        let extra = one.replacen("\"id\":1", "\"id\":3,\"cover\":\"x\"", 1);
        let l: Lists = serde_json::from_str(&format!("{{\"lists\":[{later},{one},{extra},7]}}")).unwrap();
        assert_eq!((l.all.clone(), l.others.len()), (vec![mine], 3));
        let back: Lists = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back, l);
        assert!(serde_json::to_string(&l).unwrap().contains("Genre"));
    }

    #[test]
    fn days_are_noted_from_the_first_time_on() {
        let a = Added::default();
        a.note([1, 2].into_iter(), 50);
        assert!(a.with(|d| d.since == Some(50) && d.songs[&1].0 == 0 && d.songs[&2].0 == 0));
        a.note([4, 3, 1].into_iter(), 51);
        a.note([4, 3, 1].into_iter(), 99);
        let d = a.with(|d| d.clone());
        assert_eq!((d.songs[&3].0, d.songs[&4].0, d.songs[&1].0), (51, 51, 0));
        assert!(d.songs[&4].1 > d.songs[&3].1 && d.songs[&3].1 > d.songs[&1].1);
        let back: Dates = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        assert_eq!((back.since, &back.songs), (d.since, &d.songs));
        // Nonsense in the file costs only itself.
        let odd: Dates = serde_json::from_str(r#"{"since":5,"days":[[7,"000000000000000aZZZZZZZZZZZZZZZZ00"],[8,"é00000000000000000000000000000b"]]}"#).unwrap();
        assert_eq!(odd.songs.get(&10), Some(&(7, 1)));
    }

    #[test]
    fn two_windows_note_together() {
        let of = |v: &[(u64, u32)]| {
            let mut d = Dates { since: Some(v[0].1), ..Dates::default() };
            v.iter().for_each(|(k, day)| _ = d.put(*k, *day));
            d
        };
        let d = joined(of(&[(1, 9), (2, 9), (3, 9)]), &[2, 3], Some(of(&[(2, 8), (5, 8)])));
        assert_eq!((d.since, d.songs.get(&1), d.songs[&2].0, d.songs[&3].0, d.songs[&5].0), (Some(8), None, 8, 9, 8));
    }

    /// Both windows begin with the same list, change it, and write it one after the other.
    fn both(start: Smart, a: impl Fn(&mut Smart), b: impl Fn(&mut Smart)) -> Smart {
        let _one = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let p = crate::store::data_dir().join(FILE);
        let _ = std::fs::remove_file(&p);
        Lists { all: vec![start], ..Lists::default() }.save(&mut Lists::default()).unwrap();
        let (mut x, mut y) = (Lists::load(), Lists::load());
        let (mut x0, mut y0) = (x.clone(), y.clone());
        a(&mut x.all[0]);
        x.save(&mut x0).unwrap();
        b(&mut y.all[0]);
        y.save(&mut y0).unwrap();
        let l = Lists::load();
        assert_eq!((l.all.len(), &l.all, l.others.len()), (1, &y.all, 0));
        let _ = std::fs::remove_file(&p);
        l.all[0].clone()
    }

    #[test]
    fn a_list_changed_in_two_windows_keeps_both_changes() {
        use Rule::*;
        let start = || Smart { id: 1, ..list(&[AtLeast(1), Rest(30)]) };
        let r = both(start(), |s| s.rules.push(Here(true)), |s| s.name = "New name".into());
        assert_eq!((r.name.as_str(), r.rules), ("New name", vec![AtLeast(1), Rest(30), Here(true)]));
        let r = both(start(), |s| (s.any, s.order) = (true, Order::Chance), |s| s.limit = Limit::Hours(2));
        assert_eq!((r.any, r.order, r.limit), (true, Order::Chance, Limit::Hours(2)));
        for (a, b, want) in [
            // Both add; each changes another one; one takes out what the other leaves.
            (vec![AtLeast(1), Rest(30), Here(true)], vec![AtLeast(1), Rest(30), Sung(true)], vec![AtLeast(1), Rest(30), Sung(true), Here(true)]),
            (vec![AtLeast(5), Rest(30)], vec![AtLeast(1), Rest(60)], vec![AtLeast(5), Rest(60)]),
            (vec![Rest(30)], vec![AtLeast(1), Rest(60)], vec![Rest(60)]),
            (vec![AtLeast(1)], vec![Rest(30)], vec![]),
            // Both changed the same one: the later window is right. Both did the same: once.
            (vec![AtLeast(1), Rest(60)], vec![AtLeast(1), Rest(90)], vec![AtLeast(1), Rest(90)]),
            (vec![AtLeast(1), Rest(30), Here(true)], vec![AtLeast(1), Rest(30), Here(true)], vec![AtLeast(1), Rest(30), Here(true)]),
            // Taken out here, changed there: the change stays.
            (vec![AtLeast(1), Rest(60)], vec![AtLeast(1)], vec![AtLeast(1), Rest(60)]),
        ] {
            assert_eq!(both(start(), |s| s.rules = a.clone(), |s| s.rules = b.clone()).rules, want, "{a:?} {b:?}");
        }
        // Together they never make more rules than a list can have.
        let r = both(start(), |s| s.rules.extend([Here(true), Here(true), Here(true)]), |s| s.rules.extend([Sung(true), Sung(true), Sung(true)]));
        assert!(r.rules.len() == RULES && r.rules.iter().filter(|r| **r == Sung(true)).count() == 3);
    }

    #[test]
    fn what_a_later_version_wrote_beside_the_lists_stays() {
        let _one = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let p = crate::store::data_dir().join(FILE);
        let _ = std::fs::create_dir_all(crate::store::data_dir());
        std::fs::write(&p, r#"{"version":3,"lists":[],"folders":{"a":[1,2]}}"#).unwrap();
        let mut l = Lists::load();
        l.all.push(ready(0));
        l.save(&mut Lists::default()).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        let _ = std::fs::remove_file(&p);
        assert!(v["version"] == 3 && v["folders"]["a"][1] == 2 && v["lists"].as_array().is_some_and(|l| l.len() == 1), "{v}");
    }

    #[test]
    fn files_of_two_windows_join() {
        let _one = FILES.lock().unwrap_or_else(|e| e.into_inner());
        let p = crate::store::data_dir().join(FILE);
        let _ = std::fs::remove_file(&p);
        let named = |id: u64, n: &str| Smart { id, name: n.into(), ..ready(0) };
        let (mut a, mut a0) = (Lists { all: vec![named(1, "one"), named(2, "two")], ..Lists::default() }, Lists::default());
        a.save(&mut a0).unwrap();
        let (mut b, mut b0) = (Lists::load(), Lists::load());
        assert_eq!(a, b);
        // One renames and adds, the other deletes and adds.
        a.all[0].name = "eins".into();
        a.all.push(named(3, "three"));
        a.save(&mut a0).unwrap();
        b.all.remove(1);
        b.all.push(named(4, "four"));
        b.save(&mut b0).unwrap();
        let mut got: Vec<String> = Lists::load().all.into_iter().map(|s| s.name).collect();
        got.sort();
        assert_eq!(got, ["eins", "four", "three"]);
        let _ = std::fs::remove_file(&p);

        let p = crate::store::data_dir().join(ADDED);
        let _ = std::fs::remove_file(&p);
        let (x, y) = (Added::default(), Added::default());
        x.note([1].into_iter(), 10);
        x.save();
        y.load();
        y.note([2].into_iter(), 11);
        x.note([3].into_iter(), 12);
        x.save();
        y.save();
        assert!(!y.dirty() && y.with(|d| (d.songs[&1].0, d.songs[&2].0, d.songs[&3].0)) == (0, 11, 12));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn dates_are_written_as_people_do() {
        for (d, s) in [(0, "1 January 1970"), (59, "1 March 1970"), (11_016, "29 February 2000"), (20_820, "2 January 2027"), (20_819, "1 January 2027"), (20_818, "31 December 2026")] {
            assert_eq!(date(d), s);
        }
        assert!(wall(1_800_000_000).abs_diff(1_800_000_000) <= 14 * 3600);
    }

    /// The promise: 5,000 songs in under 20 ms, with the dearest rules.
    #[test]
    fn five_thousand_songs_are_quick() {
        let songs: Vec<Track> = (0..5000).map(|i| Track { title: format!("Some Title of a Song, Number {i} (Live at Wembley)").into(), artist: format!("Artist {} feat. Somebody Else", i % 900).into(), ..t(&format!("song-{i}")) }).collect();
        let mut w = World::default();
        for (i, s) in songs.iter().enumerate() {
            w.plays.insert(key(s), (i as u32 % 9, TODAY - i as u32 % 300, i as u32));
            w.added.put(key(s), TODAY - i as u32 % 90);
            w.moods.insert(s.id.to_string(), Mood { energy: i as f32 / 5000.0, bpm: 100.0, clear: 1.0, ..Mood::default() });
        }
        let l = Smart { any: true, ..list(&[Rule::Artist("Artist 77".into()), Rule::Title("number 4999".into()), Rule::Mood(Feel::Calm), Rule::Longer(900), Rule::AtLeast(8), Rule::Added(3)]) };
        let best = (0..8).map(|_| {
            let at = std::time::Instant::now();
            assert!(w.sort(&l, &songs).fit > 1000);
            at.elapsed()
        }).min().unwrap();
        println!("5000 songs, 6 rules: {best:?}");
        for r in std::iter::once(None).chain(l.rules.iter().map(Some)) {
            let one = list(&r.cloned().into_iter().collect::<Vec<_>>());
            let best = (0..8).map(|_| { let at = std::time::Instant::now(); w.sort(&one, &songs); at.elapsed() }).min().unwrap();
            println!("5000 songs, {r:?}: {best:?}");
        }
        // GitHub's machines are slower and shared.
        assert!(best.as_millis() < 20 * if std::env::var_os("CI").is_some() { 5 } else { 1 }, "{best:?}");
    }
}
