//! Turns a line such as "calm, no singing, 2 hours" into a list of the user's own songs. It knows words, not meanings, and says what it didn't understand.
use super::Mood;
use crate::model::{Service, Track};
use crate::playlist::{names, plain};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Songs when no length is given, and the most there can be.
const SOME: usize = 25;
const MOST: usize = 500;
const LONGEST: u32 = 24 * 3600;

#[derive(Clone, Debug, PartialEq)]
pub enum Is {
    Calm,
    Lively,
    Sad,
    Happy,
    Slow,
    Medium,
    Fast,
    Dance,
    Focus,
    Sung,
    /// Beats in a minute, from and to.
    Tempo(u32, u32),
    /// The artist, as `names` writes it, and as it is shown.
    By(String, String),
    On(Service),
}

impl Is {
    /// Songs nobody has listened to can't be judged by this.
    fn heard(&self) -> bool {
        !matches!(self, Is::By(..) | Is::On(_))
    }

    /// How it is told apart, in words.
    fn told(&self, no: bool) -> String {
        let (name, about) = match self {
            Is::Calm => ("calm", " (soft, little going on)"),
            Is::Lively => ("lively", " (loud, much going on)"),
            // Nobody can hear sadness in numbers, so it says what is taken for it.
            Is::Sad => ("sad", " (here: slow and soft)"),
            Is::Happy => ("happy", " (here: lively and not slow)"),
            Is::Slow => ("slow", " (under 95 beats a minute)"),
            Is::Medium => ("medium tempo", " (90 to 125 beats a minute)"),
            Is::Fast => ("fast", " (over 125 beats a minute)"),
            Is::Dance => ("for dancing", " (lively, over 100 beats a minute)"),
            Is::Focus => ("for working", " (not loud, little singing)"),
            Is::Sung => return if no { "no singing".into() } else { "with singing".into() },
            Is::Tempo(a, b) => return format!("{}{}", if no { "not " } else { "" }, match (*a, *b) {
                (0, b) => format!("up to {b} beats a minute"),
                (a, u32::MAX) => format!("{a} beats a minute or more"),
                (a, b) => format!("{a} to {b} beats a minute"),
            }),
            Is::By(_, name) => return format!("{} {name}", if no { "not by" } else { "by" }),
            Is::On(s) => return format!("{} {}", if no { "not" } else { "only" }, if *s == Service::Local { "on this PC" } else { s.name() }),
        };
        format!("{}{name}{about}", if no { "not " } else { "" })
    }

    /// From 0, not at all, to 1, very much so; from 0.5 on it fits.
    fn fits(&self, m: &Mood) -> f32 {
        let up = |v: f32, half: f32, wide: f32| (0.5 + (v - half) / wide).clamp(0.0, 1.0);
        let bpm = felt(m) as f32;
        // Without a clear beat a song is neither slow nor fast.
        let tempo = |v: f32| if m.bpm > 0.0 { v } else { 0.0 };
        match self {
            Is::Calm => 1.0 - up(m.energy, CALM, 0.4),
            Is::Lively => up(m.energy, LIVELY, 0.4),
            Is::Sad => (1.0 - up(m.energy, CALM + 0.05, 0.3)).min(if m.bpm > 0.0 { 1.0 - up(bpm, 110.0, 40.0) } else { 1.0 }),
            Is::Happy => up(m.energy, LIVELY - 0.1, 0.3).min(tempo(up(bpm, 98.0, 30.0))),
            Is::Slow => tempo(1.0 - up(bpm, 95.0, 30.0)),
            Is::Medium => tempo(up(bpm, 90.0, 20.0).min(1.0 - up(bpm, 125.0, 20.0))),
            Is::Fast => tempo(up(bpm, 125.0, 30.0)),
            Is::Dance => up(m.energy, LIVELY - 0.05, 0.3).min(tempo(up(bpm, 100.0, 20.0))),
            Is::Focus => (1.0 - up(m.energy, LIVELY, 0.3)).min(1.0 - up(m.voice, 0.45, 0.4)),
            Is::Sung => up(m.voice, 0.45, 0.4),
            Is::Tempo(a, b) => if bpm > 0.0 && (*a..=*b).contains(&(bpm.round() as u32)) { 1.0 } else { 0.0 },
            _ => 1.0,
        }
    }
}

const CALM: f32 = 0.64;
const LIVELY: f32 = 0.72;

/// The tempo as it is felt. Where half or double could be meant as well, a soft song counts as the slow one and a loud one as the fast one.
fn felt(m: &Mood) -> f64 {
    match m.clear < 0.5 {
        true if m.bpm > 150.0 && m.energy < LIVELY => m.bpm / 2.0,
        true if m.bpm < 75.0 && m.energy >= LIVELY => m.bpm * 2.0,
        _ => m.bpm,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Word {
    /// True when the word says the opposite, as "instrumental" does of singing.
    Is(Know, bool),
    No,
    /// The next one must fit well.
    Very,
    Or,
    By,
    From,
    Hours,
    Minutes,
    Songs,
    Beats,
    Number(f64),
    Half,
    Over,
    Under,
    Between,
    /// Says nothing that is needed.
    Fill,
}

/// The same as `Is`, as far as it is only a word.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Know {
    Calm,
    Lively,
    Sad,
    Happy,
    Slow,
    Medium,
    Fast,
    Dance,
    Focus,
    Sung,
    Spotify,
    YouTube,
    Here,
}

impl Know {
    fn is(self) -> Is {
        match self {
            Know::Calm => Is::Calm,
            Know::Lively => Is::Lively,
            Know::Sad => Is::Sad,
            Know::Happy => Is::Happy,
            Know::Slow => Is::Slow,
            Know::Medium => Is::Medium,
            Know::Fast => Is::Fast,
            Know::Dance => Is::Dance,
            Know::Focus => Is::Focus,
            Know::Sung => Is::Sung,
            Know::Spotify => Is::On(Service::Spotify),
            Know::YouTube => Is::On(Service::YouTube),
            Know::Here => Is::On(Service::Local),
        }
    }
}

/// Every word it knows. Several words that belong together come first.
const KNOWN: &[(&str, Word)] = {
    use Know::*;
    use Word::*;
    const fn w(k: Know) -> Word {
        Word::Is(k, false)
    }
    &[
        ("this pc|my pc|the pc|my computer|this computer|my own files|my files|local|locally|offline|downloaded|downloads|saved here|on disk", w(Here)),
        ("low energy|little energy|laid back|easy going|wind down|calm down|slow down", w(Calm)),
        ("high energy|full of energy|lots of energy|work out|wake up", w(Lively)),
        ("mid tempo|medium tempo|middle tempo|medium speed|not too slow and not too fast", w(Medium)),
        ("feel good|good mood|good vibes", w(Happy)),
        ("beats per minute|beats a minute|bpm", Beats),
        ("calm|calming|calmer|quiet|quieter|soft|softer|gentle|relax|relaxed|relaxing|chill|chilled|chilling|chillout|mellow|peaceful|soothing|sleep|sleepy|sleeping|tranquil|still|ambient|cozy|cosy|bedtime", w(Calm)),
        ("lively|energetic|energy|energized|energizing|loud|louder|powerful|intense|wild|hard|heavy|hype|pumped|pumping|aggressive|exciting|workout|gym|running|run|jogging|training|sport|exciting|upbeat", w(Lively)),
        ("sad|sadder|melancholy|melancholic|melancholia|gloomy|heartbreak|heartbroken|blue|moody|depressing|crying|tearful|sorrowful", w(Sad)),
        ("happy|happier|cheerful|joyful|joyous|sunny|fun|bright|uplifting|positive|glad", w(Happy)),
        ("slow|slower|slowly|slowish", w(Slow)),
        ("moderate|midtempo", w(Medium)),
        ("fast|faster|quick|quicker|speedy|rapid|uptempo", w(Fast)),
        ("dance|dancing|danceable|dancey|party|partying|club|clubbing", w(Dance)),
        ("focus|focused|focusing|concentrate|concentrating|concentration|study|studying|work|working|coding|reading|homework", w(Focus)),
        ("singing|sing|sung|singer|singers|vocal|vocals|voice|voices|lyrics|lyrical|words", w(Sung)),
        ("instrumental|instrumentals|instrumentally|wordless", Word::Is(Sung, true)),
        ("spotify", w(Spotify)),
        ("youtube", w(YouTube)),
        ("no|not|non|without|none|never|dont|doesnt|isnt|arent|wont|except|excluding|exclude|minus|avoid|skip|less|nothing|neither|hardly|barely|nobody|no one", No),
        ("very|really|extremely|super|truly", Very),
        ("or|nor", Or),
        ("by", By),
        ("from", From),
        ("hours|hour|hrs|hr|h", Hours),
        ("minutes|minute|mins|min|m", Minutes),
        ("songs|song|tracks|track|tunes|tune|pieces|titles", Songs),
        ("half", Half),
        ("over|above|more than|at least|faster than|minimum|upwards of", Over),
        ("under|below|less than|at most|slower than|maximum|up to|no more than|not more than", Under),
        ("between", Between),
        ("one", Number(1.0)), ("two|couple|couple of", Number(2.0)), ("three", Number(3.0)), ("four", Number(4.0)), ("five|few", Number(5.0)), ("six", Number(6.0)), ("seven", Number(7.0)), ("eight", Number(8.0)), ("nine", Number(9.0)),
        ("ten", Number(10.0)), ("twelve|dozen", Number(12.0)), ("fifteen", Number(15.0)), ("twenty", Number(20.0)), ("thirty", Number(30.0)), ("forty", Number(40.0)), ("fifty", Number(50.0)), ("sixty", Number(60.0)), ("ninety", Number(90.0)), ("hundred", Number(100.0)),
        ("i|im|id|ill|me|my|mine|we|us|our|you|your|it|its|a|an|the|some|any|of|to|too|so|for|with|and|but|also|plus|that|this|these|those|which|who|is|are|was|be|being|been|in|on|at|as|if|do|does|can|could|would|should|will|please|want|wanna|need|like|love|lets|let|give|gimme|make|made|play|playing|put|get|find|show|hear|hearing|listen|listening|queue|playlist|mix|list|music|musical|sound|sounds|sounding|something|anything|stuff|ones|thing|things|kind|kinda|sort|type|bit|little|slightly|rather|quite|pretty|fairly|somewhat|much|many|more|most|lots|lot|just|only|all|everything|about|around|roughly|approximately|approx|circa|maybe|perhaps|long|worth|time|while|when|now|today|tonight|mood|moods|vibe|vibes|feel|feeling|tempo|speed|there|have|has|having|own|up|down|where|what|how|then|them|they|he|she|hi|hello|hey|thanks|thank|length|total|lasting|lasts|last", Fill),
    ]
};

/// Real words that only look like a typing error of one above.
const OTHERS: &[&str] = &["rock", "soul", "sand", "salad", "ballad", "ballads", "claim", "party", "metal", "swing", "string", "strings", "sings", "ring", "king", "house", "hour", "horse", "class", "classic", "glass", "calls", "fest", "fist", "feast", "lost", "lust", "past", "cast", "best", "slaw", "snow", "flow", "glow", "load", "lead", "lord", "land", "lady", "said", "sand", "dad", "bad", "mad", "had", "soft", "soap", "loft", "left", "sleet", "sheep", "steep", "word", "world", "wood", "sunday", "funk", "funky", "fund", "find", "harp", "harps", "hip", "hop", "trance", "drance", "dane", "france", "piano", "guitar", "drums", "bass", "noise", "voce", "sing", "song", "gum", "grim", "rum", "ran", "ruin", "sun", "son", "studio", "steady", "sturdy", "march", "mellon", "yellow", "fellow", "mallow", "hollow"];

/// A piece of the line: how it is compared, and how it was written. Empty where a sentence or a part of it ends.
#[derive(Clone, Debug)]
struct Bit {
    word: String,
    shown: String,
}

fn bits(line: &str) -> Vec<Bit> {
    let mut all: Vec<Bit> = Vec::new();
    let mut now = String::new();
    let c: Vec<char> = line.chars().take(400).collect();
    let mut push = |now: &mut String| {
        if !now.is_empty() {
            let shown = std::mem::take(now);
            all.push(Bit { word: plain(&shown), shown });
        }
    };
    for (i, &ch) in c.iter().enumerate() {
        let (was, next) = (now.chars().last(), c.get(i + 1));
        let point = matches!(ch, '.' | ',') && was.is_some_and(|w| w.is_ascii_digit()) && next.is_some_and(char::is_ascii_digit);
        if ch.is_alphanumeric() || matches!(ch, '\'' | '’') || point || (!ch.is_ascii() && !ch.is_whitespace() && !matches!(ch, '、' | '，' | '。' | '–' | '—')) {
            // "2hours" is two words.
            if was.is_some_and(|w| w.is_ascii_digit() && ch.is_alphabetic() || w.is_alphabetic() && ch.is_ascii_digit()) {
                push(&mut now);
            }
            now.push(if point { '.' } else { ch });
        } else {
            push(&mut now);
            match ch {
                '&' | '+' => now.push_str("and"),
                '<' => now.push_str("under"),
                '>' => now.push_str("over"),
                '-' | '–' | '—' if was.is_some_and(|w| w.is_ascii_digit()) && next.is_some_and(char::is_ascii_digit) => now.push_str("to"),
                _ => {}
            }
            push(&mut now);
            if matches!(ch, ',' | ';' | '.' | '!' | '?' | ':' | '(' | ')' | '/' | '\n' | '、' | '，' | '。' | '–' | '—') {
                now.push('\u{1}');
                push(&mut now);
            }
        }
    }
    push(&mut now);
    for b in &mut all {
        // `plain` takes the point out of a number.
        if b.shown.contains('.') && b.shown.parse::<f64>().is_ok() {
            b.word = b.shown.clone();
        } else if b.shown == "\u{1}" {
            (b.word, b.shown) = (String::new(), String::new());
        }
    }
    all
}

/// The typing errors between two words; neighbours that changed places count once.
fn errors(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            d[i][j] = if i == 0 || j == 0 { i + j } else {
                let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    v = v.min(d[i - 2][j - 2] + 1);
                }
                v
            };
        }
    }
    d[a.len()][b.len()]
}

/// The word that was meant, if only one comes close enough.
fn meant<'a>(word: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let n = word.chars().count();
    if n < 4 {
        return None;
    }
    let (room, first) = (if n < 8 { 1 } else { 2 }, word.chars().next());
    let mut best: Option<(usize, usize, &str)> = None;
    for w in all.filter(|w| w.chars().count() >= 3 && w.chars().next() == first && w.len().abs_diff(word.len()) <= 2) {
        let e = (errors(word, w), w.len().abs_diff(word.len()), w);
        if e.0 <= room && best.is_none_or(|b| e < b) {
            best = Some(e);
        }
    }
    best.map(|b| b.2)
}

struct Table {
    all: HashMap<&'static str, Word>,
    /// Words in the longest entry.
    longest: usize,
}

fn table() -> &'static Table {
    static T: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
        let mut all = HashMap::new();
        for (words, what) in KNOWN {
            for w in words.split('|') {
                all.entry(w).or_insert(*what);
            }
        }
        let longest = all.keys().map(|k| k.split(' ').count()).max().unwrap_or(1);
        Table { all, longest }
    });
    &T
}

/// The artists of the user's songs.
#[derive(Default)]
pub struct Artists {
    /// From the name without spaces to the one that is shown.
    all: HashMap<String, String>,
}

impl Artists {
    fn of<'a>(songs: impl Iterator<Item = &'a Track>) -> Artists {
        let (mut all, mut seen) = (HashMap::new(), HashSet::new());
        for t in songs {
            if seen.insert(t.artist.clone()) {
                for n in names(&t.artist) {
                    let shown = if plain(&t.artist).replace(' ', "") == n { Some(t.artist.to_string()) } else {
                        t.artist.split([',', ';', '/', '&', '+', '|']).map(str::trim).find(|p| plain(p).replace(' ', "") == n).map(String::from)
                    };
                    all.entry(n.clone()).or_insert(shown.unwrap_or(n));
                }
            }
        }
        Artists { all }
    }

    /// The longest name that begins here, and how many words it has. "The" may be left out.
    fn at(&self, b: &[Bit]) -> Option<(usize, String)> {
        let n = b.iter().take(6).take_while(|b| !b.word.is_empty()).count();
        (1..=n).rev().find_map(|k| {
            let name = b[..k].iter().map(|b| b.word.replace(' ', "")).collect::<String>();
            let short = name.strip_prefix("the").filter(|_| k > 1 && b[0].word == "the");
            [Some(name.as_str()), short].into_iter().flatten().find(|n| self.all.contains_key(*n)).map(|n| (k, n.to_string()))
        })
    }

    /// The same for a name with a typing error.
    fn near(&self, b: &[Bit]) -> Option<(usize, String)> {
        let n = b.iter().take(4).take_while(|b| !b.word.is_empty()).count();
        (1..=n).rev().find_map(|k| {
            let name = b[..k].iter().map(|b| b.word.replace(' ', "")).collect::<String>();
            meant(&name, self.all.keys().map(String::as_str)).map(|n| (k, n.to_string()))
        })
    }

    fn is(&self, n: String) -> Is {
        let shown = self.all.get(&n).cloned().unwrap_or_else(|| n.clone());
        Is::By(n, shown)
    }
}

/// One thing that is wanted, and whether very much so.
type Want = (Is, bool);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    /// Of each group at least one has to fit.
    pub yes: Vec<Vec<Want>>,
    pub no: Vec<Is>,
    pub secs: Option<u32>,
    pub songs: Option<usize>,
    pub unknown: Vec<String>,
    /// Typing errors: what was written and what was read.
    pub read_as: Vec<(String, String)>,
}

/// Understand a line.
pub fn read(line: &str, artists: &Artists) -> Wish {
    let (b, t) = (bits(line), table());
    let mut w = Wish::default();
    // `no` is for the next thing; `was` says that the last thing had one, for "not sad or slow".
    let (mut i, mut no, mut was, mut or, mut very) = (0, false, false, false, false);
    // Over or under, and the lower end of a range.
    let (mut side, mut low, mut between) = (None::<bool>, None::<f64>, false);
    // The number that waits for what it counts, and the unit before it, for "1 h 30".
    let (mut num, mut unit) = (None::<(f64, String)>, None::<Word>);
    let add = |w: &mut Wish, is: Is, no: bool, or: bool, very: bool| {
        if if no { w.no.contains(&is) } else { w.yes.iter().flatten().any(|x| x.0 == is) } {
            return;
        }
        if no {
            w.no.push(is);
        } else {
            // Nobody is two artists or two services at once, so any of them fits.
            let same = |a: &Is| matches!((a, &is), (Is::By(..), Is::By(..)) | (Is::On(_), Is::On(_)));
            let group = w.yes.iter().rposition(|g| g.iter().any(|x| same(&x.0))).or_else(|| (or && is.heard()).then(|| w.yes.len().checked_sub(1)).flatten());
            match group {
                Some(g) => w.yes[g].push((is, very)),
                None => w.yes.push(vec![(is, very)]),
            }
        }
    };
    let lost = |w: &mut Wish, n: &mut Option<(f64, String)>| {
        if let Some((_, s)) = n.take() {
            w.unknown.push(s);
        }
    };
    while i < b.len() {
        if b[i].word.is_empty() {
            (no, was, or, very, side, between, unit) = (false, false, false, false, None, false, None);
            lost(&mut w, &mut num);
            low = None;
            i += 1;
            continue;
        }
        // An artist of several words, or after "by", goes before the words it is made of.
        let after = i > 0 && matches!(t.all.get(b[i - 1].word.as_str()), Some(Word::By | Word::From));
        if let Some((n, name)) = artists.at(&b[i..]) {
            let single = b[i].word.as_str();
            let free = !t.all.contains_key(single) && single.parse::<f64>().is_err();
            let words = b[i..i + n].iter().all(|b| t.all.contains_key(b.word.as_str()) || b.word.parse::<f64>().is_ok());
            if after || (n == 1 && free) || (n > 1 && (!words || n > 2 || matches!(t.all.get(single), Some(Word::No)))) {
                let shown = artists.is(name);
                add(&mut w, shown, no, false, false);
                (was, no, or, very) = (no, false, false, false);
                lost(&mut w, &mut num);
                i += n;
                continue;
            }
        }
        let found = (1..=t.longest.min(b.len() - i)).rev().find_map(|n| {
            let s = b[i..i + n].iter().map(|b| b.word.as_str()).collect::<Vec<_>>().join(" ");
            t.all.get(s.as_str()).map(|x| (n, *x))
        });
        let digits = b[i].word.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0 && b[i].word.as_bytes()[0].is_ascii_digit());
        let (n, what) = match (digits, found) {
            (Some(d), _) => (1, Some(Word::Number(d))),
            (_, Some((n, x))) => (n, Some(x)),
            _ => {
                let by = i > 0 && t.all.get(b[i - 1].word.as_str()) == Some(&Word::By);
                if let Some((n, name)) = by.then(|| artists.near(&b[i..])).flatten() {
                    let is = artists.is(name);
                    if let Is::By(_, shown) = &is {
                        w.read_as.push((b[i..i + n].iter().map(|b| b.shown.as_str()).collect::<Vec<_>>().join(" "), shown.clone()));
                    }
                    add(&mut w, is, no, false, false);
                    (was, no, or, very) = (no, false, false, false);
                    i += n;
                    continue;
                }
                let close = Some(b[i].word.as_str()).filter(|x| !by && !OTHERS.contains(x)).and_then(|x| meant(x, t.all.keys().copied().filter(|k| !k.contains(' '))));
                match close {
                    Some(k) => {
                        if t.all[k] != Word::Fill {
                            w.read_as.push((b[i].shown.clone(), k.into()));
                        }
                        (1, Some(t.all[k]))
                    }
                    None => (1, None),
                }
            }
        };
        // "h" and "m" alone are only units behind a number.
        let what = if num.is_none() && matches!(b[i].word.as_str(), "h" | "m") { None } else { what };
        let shown = b[i..i + n].iter().map(|b| b.shown.as_str()).collect::<Vec<_>>().join(" ");
        let article = i > 0 && matches!(b[i - 1].word.as_str(), "a" | "an" | "per" | "another");
        i += n;
        // A number that nothing followed: "1 h 30" means minutes.
        if let (Some((v, _)), false) = (&num, matches!(what, Some(Word::Number(_) | Word::Hours | Word::Minutes | Word::Songs | Word::Beats | Word::Half | Word::Fill))) {
            if unit == Some(Word::Hours) && *v < 60.0 {
                w.secs = w.secs.map(|s| s + (*v * 60.0) as u32);
                num = None;
            } else {
                lost(&mut w, &mut num);
            }
        }
        match what {
            Some(Word::Is(k, turned)) => {
                // "Little singing" is hardly any, but "a little slow" is slow.
                let few = k == Know::Sung && i >= 2 + n - 1 && b[i - n - 1].word == "little";
                let not = (no || few) != turned;
                add(&mut w, k.is(), not, or && !was, very && !not);
                (was, no, or, very) = (no, false, false, false);
            }
            Some(Word::No) => (no, was) = (true, false),
            Some(Word::Very) => very = true,
            Some(Word::Or) => {
                or = true;
                no = no || was;
            }
            Some(Word::Over) => side = Some(!no),
            Some(Word::Under) => side = Some(no),
            Some(Word::Between) => between = true,
            Some(Word::Half) => {
                // "Half an hour", "one and a half hours", "an hour and a half".
                let behind = num.is_none() && unit == Some(Word::Hours) && w.secs.is_some();
                if behind {
                    w.secs = w.secs.map(|s| s + 1800);
                    unit = None;
                } else {
                    num = Some((num.map_or(0.0, |n| n.0) + 0.5, shown));
                }
            }
            Some(Word::Number(v)) => {
                let to = b[..i - n].last().is_some_and(|b| b.word == "to" || b.word == "and") && num.is_some();
                match num.take() {
                    Some((a, _)) if to && (between || a < v) => low = Some(a),
                    // "Two hundred".
                    Some((a, s)) if v == 100.0 && digits.is_none() => {
                        num = Some((a * 100.0, format!("{s} {shown}")));
                        continue;
                    }
                    Some((_, s)) => w.unknown.push(s),
                    None => {}
                }
                num = Some((v, shown));
            }
            Some(x @ (Word::Hours | Word::Minutes)) => {
                let v = match (num.take(), article) {
                    (Some((v, _)), _) => Some(v),
                    (None, true) => Some(1.0),
                    _ => None,
                };
                if let Some(v) = v.filter(|v| *v > 0.0) {
                    let secs = (v * if x == Word::Hours { 3600.0 } else { 60.0 }).min(LONGEST as f64) as u32;
                    // "1 hour 30 minutes" is one length.
                    w.secs = Some(if x == Word::Minutes && unit == Some(Word::Hours) { w.secs.unwrap_or(0) + secs } else { secs }.min(LONGEST));
                    unit = Some(x);
                } else {
                    w.unknown.push(shown);
                }
                (low, side, no) = (None, None, false);
            }
            Some(Word::Songs) => {
                if let Some((v, s)) = num.take() {
                    if v >= 1.0 { w.songs = Some((v as usize).min(MOST)) } else { w.unknown.push(s) }
                    (low, side, no) = (None, None, false);
                }
            }
            Some(Word::Beats) => {
                if let Some((v, s)) = num.take() {
                    let v = v.min(999.0) as u32;
                    let range = match (low.take(), side.take()) {
                        _ if v < 20 => None,
                        (Some(a), _) => Some((a as u32, v)),
                        (_, Some(true)) => Some((v, u32::MAX)),
                        (_, Some(false)) => Some((0, v)),
                        _ => Some((v.saturating_sub(4), v + 4)),
                    };
                    match range {
                        Some((a, b)) => add(&mut w, Is::Tempo(a, b), no, or, false),
                        None => w.unknown.push(format!("{s} {shown}")),
                    }
                    (was, no, or) = (no, false, false);
                }
            }
            Some(Word::By | Word::From | Word::Fill) => {
                // Between two things, "and" ends what "not" began.
                if b[i - 1].word == "and" && !no {
                    was = false;
                }
            }
            None => {
                // It goes with the word nobody knows: "no drums, calm" and "no drums calm" are both calm.
                let mut s = if no { format!("no {shown}") } else { shown };
                let by = i >= 2 && t.all.get(b[i - 2].word.as_str()) == Some(&Word::By);
                if by {
                    // The whole of a name that isn't there.
                    while let Some(x) = b.get(i).filter(|x| !x.word.is_empty() && x.word.parse::<f64>().is_err() && !t.all.contains_key(x.word.as_str())) {
                        s = format!("{s} {}", x.shown);
                        i += 1;
                    }
                    s = format!("by {s}");
                }
                w.unknown.push(s);
                (was, no, or, very) = (false, false, false, false);
            }
        }
        if !matches!(what, Some(Word::Hours | Word::Minutes | Word::Number(_) | Word::Half | Word::Fill)) {
            unit = None;
        }
    }
    if let (Some((v, _)), Some(Word::Hours)) = (&num, unit) {
        if *v < 60.0 {
            w.secs = w.secs.map(|s| s + (*v * 60.0) as u32);
            num = None;
        }
    }
    lost(&mut w, &mut num);
    let mut seen = HashSet::new();
    w.unknown.retain(|u| seen.insert(u.to_lowercase()));
    w.secs = w.secs.map(|s| s.min(LONGEST));
    w
}

impl Wish {
    fn empty(&self) -> bool {
        self.yes.is_empty() && self.no.is_empty() && self.secs.is_none() && self.songs.is_none()
    }

    /// It is about how songs sound, so only songs that were listened to can be judged.
    fn by_ear(&self) -> bool {
        self.yes.iter().flatten().any(|w| w.0.heard()) || self.no.iter().any(Is::heard)
    }

    fn told(&self) -> String {
        let mut all: Vec<String> = self.yes.iter().map(|g| g.iter().map(|(is, very)| format!("{}{}", if *very { "very " } else { "" }, is.told(false))).collect::<Vec<_>>().join(" or ")).collect();
        all.extend(self.no.iter().map(|n| n.told(true)));
        all.extend(self.secs.map(long));
        all.extend(self.songs.map(|n| count(n, "song")));
        all.join(", ")
    }

    fn fits(&self, t: &Track, by: &[String], m: Option<&Mood>) -> bool {
        let one = |is: &Is, least: f32| match is {
            Is::By(n, _) => by.contains(n),
            Is::On(s) => t.service == *s,
            is => m.is_some_and(|m| is.fits(m) >= least),
        };
        (!self.by_ear() || m.is_some()) && self.yes.iter().all(|g| g.iter().any(|(is, very)| one(is, if *very { 0.8 } else { 0.5 }))) && !self.no.iter().any(|is| one(is, 0.5))
    }
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn long(secs: u32) -> String {
    let (h, m) = (secs / 3600, secs % 3600 / 60);
    match (h, m) {
        (0, 0) => format!("{secs} seconds"),
        (0, m) => count(m as usize, "minute"),
        (h, 0) => count(h as usize, "hour"),
        (h, m) => format!("{} {}", count(h as usize, "hour"), count(m as usize, "minute")),
    }
}

/// What came of a line.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub line: String,
    /// What was understood, and how many songs it was chosen from. True for what went wrong.
    pub notes: Vec<(String, bool)>,
    pub tracks: Vec<Track>,
}

/// Choose from these songs. `seed` mixes them, so that the same words don't always give the same songs.
pub fn answer(line: &str, songs: &[Track], of: impl Fn(&Track) -> Option<Mood>, seed: u64) -> Answer {
    let mut seen = HashSet::new();
    let songs: Vec<&Track> = songs.iter().filter(|t| seen.insert((t.service, t.id.clone()))).collect();
    let w = read(line, &Artists::of(songs.iter().copied()));
    let mut a = Answer { line: line.trim().into(), ..Answer::default() };
    let mut note = |s: String, bad: bool| a.notes.push((s, bad));
    if w.empty() {
        note("Nothing of this was understood.".into(), true);
    } else {
        note(format!("Understood: {}.", w.told()), false);
    }
    for (was, is) in &w.read_as {
        note(format!("Read \"{was}\" as {is}."), false);
    }
    if !w.unknown.is_empty() && !w.empty() {
        note(format!("Not understood: {}.", w.unknown.iter().take(12).map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(", ")), true);
    }
    if w.empty() {
        return a;
    }
    let moods: Vec<Option<Mood>> = songs.iter().map(|t| of(t)).collect();
    let known = moods.iter().flatten().count();
    if w.by_ear() {
        note(format!("TermiPlay has listened to {known} of your {}, and can only judge those.{}", count(songs.len(), "song"), if known < 100 { " It learns with every song you play." } else { "" }), known == 0);
    } else {
        note(format!("Chosen from your {}.", count(songs.len(), "song")), false);
    }
    // Only as many names are taken apart as needed.
    let artist = w.yes.iter().flatten().map(|x| &x.0).chain(&w.no).any(|is| matches!(is, Is::By(..)));
    let mut split: HashMap<Arc<str>, Vec<String>> = HashMap::new();
    let mut fit: Vec<&Track> = songs.iter().zip(&moods).filter(|(t, m)| {
        let by = if artist { split.entry(t.artist.clone()).or_insert_with(|| names(&t.artist)).as_slice() } else { &[] };
        w.fits(t, by, m.as_ref())
    }).map(|(t, _)| *t).collect();
    let mut n = seed | 1;
    for i in (1..fit.len()).rev() {
        n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        fit.swap(i, (n >> 33) as usize % (i + 1));
    }
    let (all, want) = (fit.len(), w.songs.unwrap_or(if w.secs.is_some() { MOST } else { SOME }));
    let mut sum = 0;
    let mut no_length = 0;
    for t in fit {
        if a.tracks.len() >= want {
            break;
        }
        if let Some(secs) = w.secs {
            // Without a length nobody knows how much it fills; one that is too long doesn't fit.
            if t.secs == 0 {
                no_length += 1;
                continue;
            }
            if sum + t.secs > secs + 90 {
                continue;
            }
        }
        sum += t.secs;
        a.tracks.push(t.clone());
    }
    let mut note = |s: String, bad: bool| a.notes.push((s, bad));
    let (got, here) = (a.tracks.len(), if sum > 0 { format!(", {}", long(sum)) } else { String::new() });
    let short = w.secs.is_some_and(|s| sum + 240 < s && w.songs.is_none_or(|n| got < n)) || w.songs.is_some_and(|n| got < n && w.secs.is_none());
    if got == 0 {
        note(if all == 0 { "No song fits. Try fewer words.".into() } else { "No song that fits is short enough.".into() }, true);
    } else if short {
        let of = if let Some(n) = w.songs.filter(|_| w.secs.is_none()) { format!("of the {n} you asked for") } else { format!("of {}", long(w.secs.unwrap_or(0))) };
        note(format!("Too few fit: only {}{here}, {of}.", count(got, "song")), true);
    } else {
        note(format!("{} of {} that fit{here}.", got, all), false);
    }
    if no_length > 0 {
        note(format!("{} without a known length left out.", count(no_length, "song")), false);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(i: usize, s: Service, artist: &str, secs: u32) -> Track {
        Track { service: s, id: format!("{i}").into(), title: format!("Title {i}").into(), artist: artist.into(), secs, cover: None }
    }

    fn artists() -> Artists {
        let names = ["Daft Punk", "NirvanaVEVO", "The Beatles", "Arijit Singh, Pritam", "Maroon 5", "50 Cent", "No Doubt", "YOASOBI", "Beyoncé", "Simon & Garfunkel", "Calm", "Happy Mondays", "夜の本気ダンス"];
        let t: Vec<Track> = names.iter().enumerate().map(|(i, n)| song(i, Service::YouTube, n, 200)).collect();
        Artists::of(t.iter())
    }

    /// What was understood, in short.
    fn told(line: &str) -> String {
        let w = read(line, &artists());
        let name = |is: &Is| match is {
            Is::By(n, _) => format!("by {n}"),
            Is::Tempo(a, b) => format!("{a}-{}", if *b == u32::MAX { "up".into() } else { b.to_string() }),
            Is::On(s) => format!("on {}", s.name()),
            is => format!("{is:?}").to_lowercase(),
        };
        let mut o: Vec<String> = w.yes.iter().map(|g| g.iter().map(|(is, very)| format!("{}{}", if *very { "very " } else { "" }, name(is))).collect::<Vec<_>>().join("|")).collect();
        o.extend(w.no.iter().map(|n| format!("no {}", name(n))));
        o.sort();
        o.extend(w.secs.map(|s| format!("{} min", s / 60)));
        o.extend(w.songs.map(|n| format!("{n} songs")));
        o.extend(w.unknown.iter().map(|u| format!("?{u}")));
        o.join(", ")
    }

    fn all(v: &[(&str, &str)]) {
        let wrong: Vec<String> = v.iter().map(|(line, want)| (line, want, told(line))).filter(|(_, want, got)| *want != got).map(|(l, w, g)| format!("{l}\n    want {w}\n    got  {g}")).collect();
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn the_order_of_the_words_does_not_matter() {
        for l in ["calm, no singing, 2 hours", "2 hours, calm, no singing", "no singing, 2 hours, calm", "2 hours of calm music without singing", "calm music for 2 hours with no singing", "I want two hours of something calm, without vocals please", "instrumental calm 2h", "Calm. Instrumental. 2 HOURS!", "no singing calm 2hours", "play me 2 hours calm instrumental songs"] {
            assert_eq!(told(l), "calm, no sung, 120 min", "{l}");
        }
        all(&[
            ("something fast and happy by daft punk from spotify", "by daftpunk, fast, happy, on Spotify"),
            ("from spotify, daft punk, happy and fast", "by daftpunk, fast, happy, on Spotify"),
            ("calm or sad", "calm|sad"),
            ("very calm music with singing", "sung, very calm"),
            ("focus", "focus"),
            ("music for studying on my pc", "focus, on this PC"),
            ("songs from this PC for a party", "dance, on this PC"),
            ("low energy", "calm"),
            ("high energy workout", "lively"),
            ("with lyrics", "sung"),
            ("", ""),
            (" , . !", ""),
        ]);
    }

    #[test]
    fn lengths_and_tempos() {
        all(&[
            ("90 minutes", "90 min"), ("90min", "90 min"), ("20 songs", "20 songs"), ("twenty tracks", "20 songs"), ("half an hour", "30 min"), ("an hour", "60 min"), ("one hour", "60 min"),
            ("an hour and a half", "90 min"), ("one and a half hours", "90 min"), ("2 and a half hours", "150 min"), ("1.5 hours", "90 min"), ("1,5 hours", "90 min"), ("1h30", "90 min"), ("1 h 30 calm", "calm, 90 min"), ("1 hour 30 minutes", "90 min"), ("1 hour and 15 minutes", "75 min"),
            ("a couple of hours", "120 min"), ("a few songs", "5 songs"), ("a dozen songs", "12 songs"), ("about 45 minutes", "45 min"), ("two hundred songs", "200 songs"), ("9999 songs", "500 songs"), ("99999999999 hours", "1440 min"),
            ("120 bpm", "116-124"), ("around 120 bpm", "116-124"), ("over 140 bpm", "140-up"), ("more than 140 bpm", "140-up"), ("under 90 bpm", "0-90"), ("less than 90 bpm", "0-90"), ("no more than 90 bpm", "0-90"), ("between 100 and 120 bpm", "100-120"), ("100-120 bpm", "100-120"), ("100 to 120 bpm for 30 minutes", "100-120, 30 min"), ("> 140 bpm", "140-up"),
            ("mid tempo", "medium"), ("120", "?120"), ("0 songs", "?0"), ("calm 7", "calm, ?7"), ("5 bpm", "?5 bpm"), ("3 songs by maroon 5", "by maroon5, 3 songs"), ("maroon 5, 20 songs", "by maroon5, 20 songs"), ("20 songs by 50 cent", "by 50cent, 20 songs"),
        ]);
    }

    #[test]
    fn not_turns_things_around() {
        all(&[
            ("not sad", "no sad"), ("no singing", "no sung"), ("without singing", "no sung"), ("not instrumental", "sung"), ("don't want singing", "no sung"), ("don’t play anything loud", "no lively"),
            ("not sad or slow", "no sad, no slow"), ("neither sad nor slow", "no sad, no slow"), ("not sad, slow", "no sad, slow"), ("not sad and slow", "no sad, slow"), ("not too fast", "no fast"), ("not very loud", "no lively"), ("not sad but calm", "calm, no sad"),
            ("no singing calm", "calm, no sung"), ("calm not sad no singing", "calm, no sad, no sung"), ("happy without nirvana", "happy, no by nirvana"), ("not by daft punk", "no by daftpunk"), ("not from youtube", "no on YouTube"), ("less singing", "no sung"), ("little singing", "no sung"), ("not much singing", "no sung"), ("a little slow", "slow"),
            ("no drums, calm", "calm, ?no drums"), ("no drums calm", "calm, ?no drums"), ("no doubt", "by nodoubt"),
        ]);
    }

    #[test]
    fn artists_are_found_among_the_users_songs() {
        all(&[
            ("nirvana", "by nirvana"), ("daft punk or nirvana", "by daftpunk|by nirvana"), ("the beatles", "by beatles"), ("beatles", "by beatles"), ("arijit singh slow", "by arijitsingh, slow"), ("beyonce", "by beyonce"), ("simon and garfunkel", "by simonandgarfunkel"), ("yoasobi fast", "by yoasobi, fast"),
            ("by nirvanna", "by nirvana"), ("by daft pnk", "by daftpunk"), ("calm", "calm"), ("by calm", "by calm"), ("happy mondays", "by happymondays"), ("夜の本気ダンス", "by 夜の本気ダンス"),
            ("by coldplay", "?by coldplay"), ("calm by some band 2 hours", "calm, 120 min, ?band"), ("by guns roses, loud", "lively, ?by guns roses"),
        ]);
    }

    #[test]
    fn typing_errors_are_read_and_said() {
        all(&[("clam down music", "calm"), ("camlm", "calm"), ("clalm 2 huors", "calm, 120 min"), ("instumental", "no sung"), ("enregtic", "lively"), ("energtic", "lively"), ("without signing", "no sung"), ("relaxng", "calm"), ("spotfy", "on Spotify"), ("melancoly", "sad"), ("20 sonsg", "20 songs")]);
        let w = read("instumental by nirvanna", &artists());
        assert_eq!(w.read_as, [("instumental".to_string(), "instrumental".to_string()), ("nirvanna".into(), "nirvana".into())]);
        // Other words are not bent into ones it knows.
        all(&[("rock", "?rock"), ("jazz piano", "?jazz, ?piano"), ("sand", "?sand"), ("ballads", "?ballads")]);
    }

    #[test]
    fn nonsense_is_said_to_be_nonsense() {
        all(&[("purple monkey dishwasher", "?purple, ?monkey, ?dishwasher"), ("asdf qwer", "?asdf, ?qwer"), ("calm purple 2 hours", "calm, 120 min, ?purple"), ("🎵🎵", "?🎵🎵"), ("no no no not", ""), ("or or and", ""), ("hours", "?hours"), ("half", "?half")]);
        // Anything typed gives some answer.
        let mut n = 5u64;
        let bits = ["calm", "no", "not", "2", "1.5", "hours", "h", "songs", ",", ".", "or", "and", "by", "nirvana", "half", "a", "bpm", "to", "between", "over", "the", "xyz", "é", "100", "-", "夜", "\u{1}", "little", "singing", "from"];
        for _ in 0..3000 {
            let line: Vec<&str> = (0..8).map(|_| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); bits[(n >> 33) as usize % bits.len()] }).collect();
            let w = read(&line.join(" "), &artists());
            assert!(w.secs.is_none_or(|s| s <= LONGEST) && w.songs.is_none_or(|s| s <= MOST), "{line:?}");
        }
    }

    /// Songs 0 to 59 were listened to: every other one is calm, every third one is sung. 60 to 99 are unknown.
    fn mine() -> Vec<Track> {
        (0..100).map(|i| song(i, [Service::Spotify, Service::YouTube, Service::Local][i % 3], if i % 10 == 0 { "Nirvana" } else { "Somebody" }, if i == 2 { 0 } else { 240 })).collect()
    }
    #[test]
    fn half_and_double_are_weighed_by_how_lively_it_is() {
        let m = |bpm, energy, clear| felt(&Mood { bpm, energy, clear, ..Mood::default() });
        assert_eq!([m(176.0, 0.5, 0.4), m(176.0, 0.9, 0.4), m(176.0, 0.5, 0.9), m(70.0, 0.9, 0.2), m(70.0, 0.3, 0.2), m(0.0, 0.9, 0.0)], [88.0, 176.0, 176.0, 140.0, 70.0, 0.0]);
    }

    fn mood(t: &Track) -> Option<Mood> {
        let i: usize = t.id.parse().unwrap();
        (i < 60).then(|| Mood { bpm: 70.0 + i as f64, energy: if i % 2 == 0 { 0.2 } else { 0.9 }, voice: if i % 3 == 0 { 0.9 } else { 0.0 }, ..Mood::default() })
    }
    fn ids(a: &Answer) -> Vec<usize> {
        a.tracks.iter().map(|t| t.id.parse().unwrap()).collect()
    }
    fn said(a: &Answer, s: &str, bad: bool) -> bool {
        a.notes.iter().any(|n| n.0.contains(s) && n.1 == bad)
    }

    #[test]
    fn a_line_becomes_songs_and_says_what_it_did() {
        let a = answer("calm, no singing, 1 hour", &mine(), mood, 1);
        assert!(ids(&a).iter().all(|i| i % 2 == 0 && i % 3 > 0 && *i < 60 && *i != 2), "{:?}", ids(&a));
        assert!((3600 - 90..=3600 + 90).contains(&a.tracks.iter().map(|t| t.secs).sum::<u32>()));
        assert!(said(&a, "listened to 60 of your 100 songs", false) && said(&a, "15 of 20 that fit, 1 hour.", false), "{:?}", a.notes);
        assert_ne!(ids(&a), ids(&answer("calm, no singing, 1 hour", &mine(), mood, 2)), "another mix");
        let a = answer("calm, no singing, purple, 5 hours", &mine(), mood, 1);
        assert!(a.tracks.len() == 19 && said(&a, "Too few fit: only 19 songs, 1 hour 16 minutes, of 5 hours", true) && said(&a, "\"purple\"", true) && said(&a, "1 song without a known length left out", false), "{:?}", a.notes);
        let a = answer("20 songs by nirvana", &mine(), mood, 1);
        assert!(a.tracks.len() == 10 && said(&a, "only 10 songs, 40 minutes, of the 20 you asked for", true) && said(&a, "Chosen from your 100 songs", false), "{:?}", a.notes);
        // Without a length there are some, and songs of unknown length are among them.
        assert_eq!(answer("calm", &mine(), mood, 1).tracks.len(), SOME);
        let twice: Vec<Track> = mine().into_iter().chain(mine()).collect();
        assert_eq!(answer("nirvana", &twice, mood, 1).tracks.len(), 10, "no song twice");
    }

    #[test]
    fn it_does_not_pretend() {
        let a = answer("purple monkey", &mine(), mood, 1);
        assert!(a.tracks.is_empty() && said(&a, "Nothing of this was understood", true));
        let a = answer("calm", &mine(), |_| None, 1);
        assert!(a.tracks.is_empty() && said(&a, "listened to 0 of your 100 songs", true) && said(&a, "No song fits", true), "{:?}", a.notes);
        let a = answer("slow and over 200 bpm", &mine(), mood, 1);
        assert!(a.tracks.is_empty());
        assert!(answer("calm", &[], mood, 1).tracks.is_empty());
        let a = answer("2 minutes of nirvana", &mine(), mood, 1);
        assert!(a.tracks.is_empty() && said(&a, "short enough", true), "{:?}", a.notes);
        // A song without a beat is neither slow nor fast.
        let still = Mood { energy: 0.1, ..Mood::default() };
        assert!(Is::Slow.fits(&still) == 0.0 && Is::Fast.fits(&still) == 0.0 && Is::Calm.fits(&still) > 0.9 && Is::Sad.fits(&still) > 0.5);
    }
}
