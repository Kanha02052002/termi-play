//! Turns a line such as "calm, no singing, 2 hours" into a list of the user's own songs. It knows words, not meanings, and says what it didn't understand.
use super::Mood;
use crate::model::{Service, Track};
use crate::playlist::{names, plain, same};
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
    /// There is a file of it on this PC, its own or a saved one.
    Here,
    /// How long the song itself is, in seconds, from and to.
    Each(u32, u32),
}

impl Is {
    /// Songs nobody has listened to can't be judged by this.
    fn heard(&self) -> bool {
        !matches!(self, Is::By(..) | Is::On(_) | Is::Here | Is::Each(..))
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
            Is::On(s) => return format!("{} {}", if no { "not" } else { "only" }, s.name()),
            Is::Here => return format!("{} on this PC", if no { "not" } else { "only" }),
            Is::Each(a, b) => return format!("{}{}", if no { "not " } else { "" }, match (*a, *b) {
                (0, b) => format!("each song under {}", long(b)),
                (a, _) => format!("each song over {}", long(a)),
            }),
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
    /// The length before it is that of each song.
    Each,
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
    Brief,
    Lengthy,
}

/// What short and long songs are, in seconds. Anything longer than EACH is the length of the whole queue, not of a song.
const BRIEF: u32 = 180;
const LENGTHY: u32 = 360;
const EACH: u32 = 1200;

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
            Know::Here => Is::Here,
            Know::Brief => Is::Each(0, BRIEF),
            Know::Lengthy => Is::Each(LENGTHY, u32::MAX),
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
        ("short songs|short tracks|short ones", w(Brief)),
        ("long songs|long tracks|long ones", w(Lengthy)),
        ("working out|work out|worked out", w(Lively)),
        ("hard to|nothing but|what about|how about|how long|as long as", Fill),
        ("anything but|everything but|all but|cant stand|fed up with|tired of|sick of|rather not|apart from|other than", No),
        ("low tempo|slow tempo", w(Slow)),
        ("high tempo|fast tempo", w(Fast)),
        ("cheer me up|cheer up", w(Happy)),
        ("this pc|my pc|the pc|my computer|this computer|my own files|my files|local|locally|offline|downloaded|downloads|saved here|on disk", w(Here)),
        ("low energy|little energy|laid back|easy going|wind down|calm down|slow down", w(Calm)),
        ("high energy|full of energy|lots of energy|wake up", w(Lively)),
        ("mid tempo|medium tempo|middle tempo|medium speed|not too slow and not too fast", w(Medium)),
        ("feel good|good mood|good vibes", w(Happy)),
        ("beats per minute|beats a minute|bpm", Beats),
        ("calm|calming|calmer|quiet|quieter|soft|softer|gentle|relax|relaxed|relaxing|chill|chilled|chilling|chillout|mellow|peaceful|soothing|sleep|sleepy|sleeping|tranquil|still|ambient|cozy|cosy|bedtime", w(Calm)),
        ("lively|energetic|energy|energized|energizing|loud|louder|powerful|intense|wild|hard|heavy|hype|pumped|pumping|aggressive|exciting|workout|gym|running|run|jogging|training|sport|exciting|upbeat", w(Lively)),
        ("sad|sadder|melancholy|melancholic|melancholia|gloomy|heartbreak|heartbroken|cry|to cry to|blue|moody|depressing|crying|tearful|sorrowful", w(Sad)),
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
        ("no|not|non|without|none|never|dont|doesnt|isnt|arent|wont|except|excluding|exclude|minus|avoid|skip|less|nothing|neither|hardly|barely|nobody|no one|hate|hating|hates|dislike|dislikes|cannot stand", No),
        ("very|really|extremely|super|truly", Very),
        ("or|nor", Or),
        ("by|artist", By),
        ("from", From),
        ("hours|hour|hrs|hr|h", Hours),
        ("minutes|minute|mins|min|m", Minutes),
        ("songs|song|tracks|track|tunes|tune|pieces|titles", Songs),
        ("half", Half),
        ("over|above|more than|at least|faster than|longer than|minimum|upwards of", Over),
        ("under|below|less than|at most|slower than|shorter than|maximum|up to|no more than|not more than", Under),
        ("between", Between),
        ("each|per song|per track|a song|apiece", Each),
        ("one", Number(1.0)), ("two|couple|couple of", Number(2.0)), ("three", Number(3.0)), ("four", Number(4.0)), ("five|few", Number(5.0)), ("six", Number(6.0)), ("seven", Number(7.0)), ("eight", Number(8.0)), ("nine", Number(9.0)),
        ("ten", Number(10.0)), ("twelve|dozen", Number(12.0)), ("fifteen", Number(15.0)), ("twenty", Number(20.0)), ("thirty", Number(30.0)), ("forty", Number(40.0)), ("fifty", Number(50.0)), ("sixty", Number(60.0)), ("ninety", Number(90.0)), ("hundred", Number(100.0)),
        ("i|im|id|ill|me|my|mine|we|us|our|you|your|it|its|a|an|the|some|any|of|to|too|so|for|with|and|but|also|plus|that|this|these|those|which|who|is|are|was|be|being|been|in|on|at|as|if|do|does|can|could|would|should|will|please|want|wanna|need|like|love|lets|let|give|gimme|make|made|play|playing|put|get|find|show|hear|hearing|listen|listening|queue|playlist|mix|list|music|musical|sound|sounds|sounding|something|anything|stuff|ones|thing|things|kind|kinda|sort|type|bit|little|slightly|rather|quite|pretty|fairly|somewhat|much|many|more|most|lots|lot|just|only|all|everything|about|around|roughly|approximately|approx|circa|maybe|perhaps|long|worth|time|while|when|now|today|tonight|mood|moods|vibe|vibes|feel|feeling|tempo|speed|there|have|has|having|own|up|down|where|what|how|then|them|they|he|she|hi|hello|hey|thanks|thank|length|total|lasting|lasts|last|am|cant|cannot", Fill),
    ]
};

/// Real words that only look like one of those above with a typing error. They are told as not understood.
const OTHERS: &[&str] = &[
    "agent", "arena", "blow", "blues", "blur", "calf", "call", "carrying", "child", "chilly", "claiming", "climbing", "clubs", "clue", "coming", "concentrated", "copy",
    "cost", "danced", "dancer", "dances", "dane", "dangling", "doesn", "doit", "done", "drance", "energies", "fact", "feast", "fest", "fine", "fire", "fist", "form", "fort",
    "frog", "fund", "funk", "gloom", "hall", "halt", "hand", "happiest", "harm", "harp", "haste", "hats", "heard", "heartbeat", "herd", "hope", "hundreds", "instrument",
    "instruments", "intended", "legs", "lens", "likely", "load", "lord", "loss", "lovely", "lyric", "main", "mallow", "melancholies", "mellon", "menus", "mind", "mint",
    "mints", "miss", "newer", "nice", "node", "nose", "note", "noun", "once", "oven", "parity", "part", "partly", "piece", "position", "quack", "quickest", "quit", "rally",
    "reaching", "reacting", "readings", "regarding", "related", "relating", "relay", "released", "renaming", "replacing", "replayed", "rounding", "ruin", "said", "sand",
    "seen", "sheep", "ship", "short", "shower", "sign", "signer", "singed", "sings", "sink", "skill", "skin", "slaw", "sleeps", "sleet", "slip", "slowed", "slows", "snow",
    "sofa", "speeding", "speeds", "sports", "spot", "stall", "steep", "steering", "stepping", "sturdy", "sweep", "swing", "teen", "tend", "tens", "tent", "tiles", "title",
    "tone", "trace", "tracking", "trailing", "tree", "trick", "tricks", "truck", "tuna", "tuned", "vary", "verb", "vice", "voce", "went", "wind", "woods", "word", "wording",
    "works", "worm",
];

/// A piece of the line: how it is compared, and how it was written. Empty where a sentence or a part of it ends.
#[derive(Clone, Debug)]
struct Bit {
    word: String,
    shown: String,
    /// An artist of the user's, as `names` writes it.
    by: Option<String>,
}

/// The most that is read of a line.
const LINE: usize = 400;

/// A sentence, or a part of one, can end here.
fn ends(c: char) -> bool {
    matches!(c, ',' | ';' | '.' | '!' | '?' | ':' | '(' | ')' | '/' | '\n' | '、' | '，' | '。' | '–' | '—')
}

fn bits(line: &str, artists: &Artists, also: &mut Vec<String>) -> Vec<Bit> {
    let mut all: Vec<Bit> = Vec::new();
    let mut now = String::new();
    let mut c: Vec<char> = line.chars().take(LINE).collect();
    // Half a word at the end says nothing.
    if line.chars().nth(LINE).is_some_and(char::is_alphanumeric) {
        c.truncate(c.iter().rposition(|c| !c.is_alphanumeric()).unwrap_or(0));
    }
    let push = |all: &mut Vec<Bit>, now: &mut String| {
        if !now.is_empty() {
            let shown = std::mem::take(now);
            all.push(Bit { word: plain(&shown), shown, by: None });
        }
    };
    let digit = |i: Option<&char>| i.is_some_and(char::is_ascii_digit);
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        // An artist is looked for in the line as it was written: P!nk and R.E.M. fall apart otherwise.
        if now.is_empty() && !ch.is_whitespace() && (i == 0 || !c[i - 1].is_alphanumeric()) {
            let after = all.last().is_some_and(|b| b.by.is_none() && matches!(b.word.as_str(), "by" | "from" | "artist"));
            if let Some((to, name)) = artists.written(&c, i, after, also) {
                all.push(Bit { word: name.clone(), shown: c[i..to].iter().collect(), by: Some(name) });
                i = to;
                continue;
            }
        }
        let (was, next) = (now.chars().last(), c.get(i + 1));
        let point = matches!(ch, '.' | ',') && was.is_some_and(|w| w.is_ascii_digit()) && digit(next);
        // "1:30" is an hour and a half.
        let hour = ch == ':' && was.is_some_and(|w| w.is_ascii_digit()) && digit(next) && digit(c.get(i + 2)) && !digit(c.get(i + 3));
        if hour {
            push(&mut all, &mut now);
            all.push(Bit { word: "h".into(), shown: ":".into(), by: None });
        } else if ch.is_alphanumeric() || matches!(ch, '\'' | '’') || point || (!ch.is_ascii() && !ch.is_whitespace() && !ends(ch)) {
            // "2hours" is two words.
            if was.is_some_and(|w| w.is_ascii_digit() && ch.is_alphabetic() || w.is_alphabetic() && ch.is_ascii_digit()) {
                push(&mut all, &mut now);
            }
            now.push(if point { '.' } else { ch });
        } else {
            push(&mut all, &mut now);
            // "100-120", also with spaces.
            let between = matches!(ch, '-' | '–' | '—') && digit(c[..i].iter().rev().find(|c| !c.is_whitespace())) && digit(c[i + 1..].iter().find(|c| !c.is_whitespace()));
            match ch {
                '&' | '+' => now.push_str("and"),
                '<' => now.push_str("under"),
                '>' => now.push_str("over"),
                _ if between => now.push_str("to"),
                _ => {}
            }
            push(&mut all, &mut now);
            if ends(ch) && !between {
                all.push(Bit { word: String::new(), shown: String::new(), by: None });
            }
        }
        i += 1;
    }
    push(&mut all, &mut now);
    for b in all.iter_mut().filter(|b| b.by.is_none()) {
        // `plain` takes the point out of a number.
        if b.shown.contains('.') && b.shown.parse::<f64>().is_ok() {
            b.word = b.shown.clone();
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
                // `names` leaves the "The" away.
                let is = |p: &str, n: &str| { let p = plain(p); p.strip_prefix("the ").unwrap_or(&p).replace(' ', "") == n };
                for n in names(&t.artist) {
                    let shown = if is(&t.artist, &n) { Some(t.artist.to_string()) } else {
                        t.artist.split([',', ';', '/', '&', '+', '|']).map(str::trim).find(|p| is(p, &n)).map(String::from)
                    };
                    all.entry(n.clone()).or_insert(shown.unwrap_or(n));
                }
            }
        }
        Artists { all }
    }

    /// The longest name that is written from `i` on: where it ends, and the name. A name made of words that are known here as well counts only when nothing else can be meant; otherwise it goes into `also`.
    fn written(&self, c: &[char], i: usize, after: bool, also: &mut Vec<String>) -> Option<(usize, String)> {
        let (t, squash) = (&table().all, |c: &[char]| c.iter().filter(|c| !c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect::<String>());
        let letter = |j: usize| c.get(j).is_some_and(|c| c.is_alphanumeric() || (!c.is_ascii() && !c.is_whitespace() && !ends(*c)));
        let (mut stops, mut j) = (Vec::new(), i);
        while j < c.len() && j < i + 60 && stops.len() < 9 {
            j += 1;
            if letter(j - 1) && !letter(j) || (j == i + 1 && !letter(j)) {
                stops.push(j);
            }
        }
        for &to in stops.iter().rev() {
            let text: String = c[i..to].iter().collect();
            let said = plain(&text);
            let joined = said.replace(' ', "");
            let the = said.starts_with("the ");
            let Some((name, shown)) = [Some(joined.as_str()), joined.strip_prefix("the").filter(|_| the)].into_iter().flatten().find_map(|n| self.all.get_key_value(n)) else { continue };
            let shown_as: Vec<char> = shown.chars().collect();
            // Punctuation ends a part of the sentence, unless the name is written with it, or it stands in the middle of a word.
            let apart = (i..to).any(|k| ends(c[k]) && (k + 1 >= to || c[k + 1].is_whitespace()));
            let exact = squash(&shown_as).starts_with(&squash(&c[i..to]));
            if apart && !exact {
                continue;
            }
            let found = Some((to, name.clone()));
            let words: Vec<&str> = said.split(' ').collect();
            let number = |w: &str| w.as_bytes().first().is_some_and(u8::is_ascii_digit);
            // "90min" is no name either.
            let known = |w: &&str| t.contains_key(*w) || number(w) && { let unit = w.trim_start_matches(|c: char| c.is_ascii_digit()); unit.is_empty() || t.contains_key(unit) };
            let class = |w: &str| t.get(w).copied();
            // "The Who" and "The 1975", but not every "the music".
            let who = the && plain(shown).starts_with("the ") && words[1..].iter().all(|w| *w == "who" || number(w));
            let signs = shown_as.iter().any(|c| ends(*c)) && exact && (apart || (i..to).any(|k| ends(c[k])) || (i == 0 && squash(c) == squash(&shown_as)));
            let odd = words.len() > 1 && (words.len() > 2 || class(words[0]) == Some(Word::No) || class(words[words.len() - 1]) == Some(Word::No));
            if after || who || signs || odd || !words.iter().all(|w| known(&w)) {
                return found;
            }
            // A number that counts nothing can only be the name.
            if words.len() == 1 && number(words[0]) && words[0].len() > 2 {
                let next: String = c[to..].iter().skip_while(|c| !c.is_alphanumeric()).take_while(|c| c.is_alphanumeric()).collect();
                if c[to..].iter().find(|c| !c.is_whitespace()).is_none_or(|c| ends(*c)) || !known(&plain(&next).as_str()) {
                    return found;
                }
            } else if words.iter().any(|w| matches!(class(w), Some(Word::Is(..)))) && !also.contains(shown) {
                also.push(shown.clone());
            }
        }
        None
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
    /// The length may not be passed.
    pub most: bool,
    /// Artists whose name was taken for other words.
    pub also: Vec<String>,
    /// The line was longer than what is read of it.
    pub cut: bool,
    /// More was asked for than there can be.
    pub over: bool,
}

/// Understand a line.
pub fn read(line: &str, artists: &Artists) -> Wish {
    let mut w = Wish::default();
    let (b, t) = (bits(line, artists, &mut w.also), table());
    w.cut = line.trim_end().chars().count() > LINE;
    // `no` is for the next thing; `was` says that the last thing had one, for "not sad or slow".
    let (mut i, mut no, mut was, mut or, mut very) = (0, false, false, false, false);
    // Over or under, and the lower end of a range.
    let (mut side, mut low, mut between) = (None::<bool>, None::<f64>, false);
    // The number that waits for what it counts, and the unit before it, for "1 h 30".
    let (mut num, mut unit) = (None::<(f64, String)>, None::<Word>);
    // Songs were just named, so that "under 4 minutes" is about each of them. And what the last length was before it, for "4 minutes each".
    let (mut songs, mut before) = (false, None::<(Option<u32>, bool, Option<bool>, u32)>);
    let add = |w: &mut Wish, is: Is, no: bool, or: bool, very: bool| {
        if if no { w.no.contains(&is) } else { w.yes.iter().flatten().any(|x| x.0 == is) } {
            return;
        }
        if no {
            w.no.push(is);
        } else {
            // Nobody is two artists or two services at once, so any of them fits.
            let same = |a: &Is| matches!((a, &is), (Is::By(..), Is::By(..)) | (Is::On(_) | Is::Here, Is::On(_) | Is::Here));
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
            (songs, before) = (false, None);
            lost(&mut w, &mut num);
            low = None;
            i += 1;
            continue;
        }
        if let Some(n) = &b[i].by {
            add(&mut w, artists.is(n.clone()), no, false, false);
            (was, no, or, very, songs) = (no, false, false, false, false);
            lost(&mut w, &mut num);
            i += 1;
            continue;
        }
        let found = (1..=t.longest.min(b.len() - i)).rev().find_map(|n| {
            if b[i..i + n].iter().any(|b| b.by.is_some()) {
                return None;
            }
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
                let close = Some(b[i].word.as_str()).filter(|x| !by && !OTHERS.contains(x)).and_then(|x| {
                    let of = |fill: bool| meant(x, t.all.iter().filter(move |k| (*k.1 == Word::Fill) == fill && !k.0.contains(' ')).map(|k| *k.0));
                    // What may be a word that says nothing isn't bent into one that does.
                    of(false).filter(|k| of(true).is_none_or(|f| errors(x, f) > errors(x, k)))
                });
                match close {
                    Some(k) => {
                        w.read_as.push((b[i].shown.clone(), k.into()));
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
        if let (Some((v, _)), false) = (&num, matches!(what, Some(Word::Number(_) | Word::Hours | Word::Minutes | Word::Songs | Word::Beats | Word::Half | Word::Fill | Word::Each))) {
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
            // "Not over" is under. That is all the "not" says.
            Some(Word::Over) => (side, no, was) = (Some(!no), false, false),
            Some(Word::Under) => (side, no, was) = (Some(no), false, false),
            Some(Word::Each) => {
                if let Some((secs, most, side, each)) = before.take().filter(|b| b.3 <= EACH) {
                    (w.secs, w.most) = (secs, most);
                    add(&mut w, each_of(side, each), false, false, false);
                }
            }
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
                    let all = v * if x == Word::Hours { 3600.0 } else { 60.0 };
                    w.over |= all > LONGEST as f64;
                    let secs = all.min(LONGEST as f64) as u32;
                    if songs && side.is_some() && secs <= EACH {
                        add(&mut w, each_of(side, secs), no, false, false);
                        (low, side, no, songs) = (None, None, false, false);
                        continue;
                    }
                    before = Some((w.secs, w.most, side, secs));
                    w.most = side == Some(false);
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
                    if v >= 1.0 { (w.songs, w.over) = (Some((v as usize).min(MOST)), w.over || v > MOST as f64) } else { w.unknown.push(s) }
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
                    while let Some(x) = b.get(i).filter(|x| !x.word.is_empty() && x.by.is_none() && x.word.parse::<f64>().is_err() && !t.all.contains_key(x.word.as_str())) {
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
        songs = matches!(what, Some(Word::Songs)) || (songs && matches!(what, Some(Word::Over | Word::Under | Word::Number(_) | Word::Half | Word::Fill | Word::No)));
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

/// So long or longer, or shorter, each song for itself.
fn each_of(side: Option<bool>, secs: u32) -> Is {
    if side == Some(true) { Is::Each(secs, u32::MAX) } else { Is::Each(0, secs) }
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
        all.extend(self.secs.map(|s| format!("{}{}", if self.most { "at most " } else { "" }, long(s))));
        all.extend(self.songs.map(|n| count(n, "song")));
        all.join(", ")
    }

    /// None when the song doesn't fit, otherwise how well it does, from 0 to 1.
    fn fits(&self, t: &Track, by: &[String], m: Option<&Mood>, here: bool) -> Option<f32> {
        let one = |is: &Is| match is {
            Is::By(n, _) => by.contains(n) as u8 as f32,
            Is::On(s) => (t.service == *s) as u8 as f32,
            Is::Here => here as u8 as f32,
            Is::Each(a, b) => (t.secs > 0 && (*a..=*b).contains(&t.secs)) as u8 as f32,
            is => m.map_or(0.0, |m| is.fits(m)),
        };
        // Of a song without a length nobody knows that it isn't too long, either.
        if (self.by_ear() && m.is_none()) || (t.secs == 0 && self.no.iter().any(|n| matches!(n, Is::Each(..)))) {
            return None;
        }
        let (mut sum, mut n) = (0.0, 0.0);
        for g in &self.yes {
            sum += g.iter().map(|(is, very)| (one(is), if *very { 0.8 } else { 0.5 })).filter(|f| f.0 >= f.1).map(|f| f.0).reduce(f32::max)?;
            n += 1.0;
        }
        for is in &self.no {
            let f = one(is);
            if f >= 0.5 {
                return None;
            }
            sum += 1.0 - f;
            n += 1.0;
        }
        Some(if n > 0.0 { sum / n } else { 1.0 })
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

/// How much chance there is beside how well a song fits, so that the same words don't always give the same songs.
const CHANCE: f32 = 0.3;

/// Choose from these songs. `here` tells whether a file of a song is on this PC, and without `online` those come first. `seed` is the chance in it.
pub fn answer(line: &str, songs: &[Track], of: impl Fn(&Track) -> Option<Mood>, here: impl Fn(&Track) -> bool, online: bool, seed: u64) -> Answer {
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
        note(format!("This is a guess: \"{was}\" means {is}."), false);
    }
    if !w.unknown.is_empty() && !w.empty() {
        const TOLD: usize = 12;
        let more = w.unknown.len().saturating_sub(TOLD);
        note(format!("Not understood: {}{}.", w.unknown.iter().take(TOLD).map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }), true);
    }
    if w.cut {
        note(format!("Only the first {LINE} letters were read. The words after them are left out."), true);
    }
    if w.over {
        note(format!("There can be at most {MOST} songs, or {}.", long(LONGEST)), true);
    }
    for shown in &w.also {
        note(format!("{shown} is also an artist of yours. Write \"by {shown}\" if you mean that."), false);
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
    // Only as many names are taken apart, and files looked for, as needed.
    let asked = |f: &dyn Fn(&Is) -> bool| w.yes.iter().flatten().map(|x| &x.0).chain(&w.no).any(f);
    let (artist, file) = (asked(&|is| matches!(is, Is::By(..))), !online || asked(&|is| *is == Is::Here));
    let mut split: HashMap<Arc<str>, Vec<String>> = HashMap::new();
    let mut n = seed | 1;
    let mut fit: Vec<(f32, bool, &Track)> = songs.iter().zip(&moods).filter_map(|(t, m)| {
        let by = if artist { split.entry(t.artist.clone()).or_insert_with(|| names(&t.artist)).as_slice() } else { &[] };
        let near = file && here(t);
        n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let chance = (n >> 40) as f32 / (1 << 24) as f32 * CHANCE;
        w.fits(t, by, m.as_ref(), near).map(|f| (f + chance + if near && !online { 10.0 } else { 0.0 }, near, *t))
    }).collect();
    fit.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (all, want) = (fit.len(), w.songs.unwrap_or(if w.secs.is_some() { MOST } else { SOME }));
    let (mut sum, mut no_length, mut twice, mut near) = (0, 0, 0, 0);
    let mut titles: Vec<String> = Vec::new();
    for (_, is_near, t) in fit {
        if a.tracks.len() >= want {
            break;
        }
        if let Some(secs) = w.secs {
            // Without a length nobody knows how much it fills; one that is too long doesn't fit.
            if t.secs == 0 {
                no_length += 1;
                continue;
            }
            if sum + t.secs > secs + if w.most { 0 } else { 90 } {
                continue;
            }
        }
        // Comparing two songs takes long, so only those with titles that are alike are compared.
        let title = plain(&t.title).replace(' ', "");
        if titles.iter().zip(&a.tracks).any(|(o, u)| (o.contains(&title) || title.contains(o.as_str())) && same(t, u)) {
            twice += 1;
            continue;
        }
        sum += t.secs;
        near += is_near as usize;
        titles.push(title);
        a.tracks.push(t.clone());
    }
    a.tracks = spread(std::mem::take(&mut a.tracks), if online { usize::MAX } else { near });
    let mut note = |s: String, bad: bool| a.notes.push((s, bad));
    let (got, filled) = (a.tracks.len(), if sum > 0 { format!(", {}", long(sum)) } else { String::new() });
    let short = w.secs.is_some_and(|s| sum + 240 < s && w.songs.is_none_or(|n| got < n)) || w.songs.is_some_and(|n| got < n && w.secs.is_none());
    if got == 0 {
        note(if all == 0 { "No song fits. Try fewer words.".into() } else { "No song that fits is short enough.".into() }, true);
    } else if short {
        let of = if let Some(n) = w.songs.filter(|_| w.secs.is_none()) { format!("of the {n} you asked for") } else { format!("of {}", long(w.secs.unwrap_or(0))) };
        note(format!("Too few fit: only {}{filled}, {of}.", count(got, "song")), true);
    } else {
        note(format!("{got} of {all} that fit{filled}."), false);
    }
    if got > 0 && !online {
        note(if near == got { "There is no internet now. All of these play without it.".into() } else if near == 0 { "There is no internet now, and all of these need it.".into() } else { format!("There is no internet now. {} of these play without it and come first. The others need it.", near) }, near < got);
    }
    if twice > 0 {
        note(format!("{} there more than once, and taken once.", if twice == 1 { "1 song is".into() } else { format!("{twice} songs are") }), false);
    }
    if no_length > 0 {
        note(format!("{} without a known length left out.", count(no_length, "song")), false);
    }
    a
}

/// The same artist never twice in a row, as far as that can be, and otherwise the same order. The first `near` songs stay in front.
fn spread(mut v: Vec<Track>, near: usize) -> Vec<Track> {
    let behind = v.split_off(near.min(v.len()));
    let (mut o, mut last) = (Vec::new(), String::new());
    for part in [v, behind] {
        let lead = |t: &Track| { let n = names(&t.artist); n.get(1).or(n.first()).cloned().unwrap_or_default() };
        let mut left: Vec<(String, Track)> = part.into_iter().map(|t| (lead(&t), t)).collect();
        let mut many: HashMap<String, usize> = HashMap::new();
        left.iter().for_each(|l| *many.entry(l.0.clone()).or_default() += 1);
        while !left.is_empty() {
            // One that has more than half of what is left must come now, or it follows itself later.
            let full = many.iter().find(|m| *m.1 * 2 > left.len() && *m.0 != last).map(|m| m.0.clone());
            let i = left.iter().position(|l| full.as_ref().map_or(l.0 != last, |f| l.0 == *f)).unwrap_or(0);
            let (who, t) = left.remove(i);
            many.entry(who.clone()).and_modify(|n| *n -= 1);
            last = who;
            o.push(t);
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(i: usize, s: Service, artist: &str, secs: u32) -> Track {
        Track { service: s, id: format!("{i}").into(), title: format!("Title {i}").into(), artist: artist.into(), secs, cover: None }
    }

    fn artists() -> Artists {
        let names = ["Daft Punk", "NirvanaVEVO", "The Beatles", "Arijit Singh, Pritam", "Maroon 5", "50 Cent", "No Doubt", "YOASOBI", "Beyoncé", "Simon & Garfunkel", "Calm", "P!nk", "R.E.M.", "Dr. Dre", "AC/DC", "The Who", "Panic! At The Disco", "M83", "The 1975", "fun.", "U2", "Blue", "Muse", "Coldplay", "Imagine Dragons", "Soft Cell", "Slow Club", "Wild Nothing", "Quiet Riot", "Tyler, The Creator", "Happy Mondays", "夜の本気ダンス"];
        let t: Vec<Track> = names.iter().enumerate().map(|(i, n)| song(i, Service::YouTube, n, 200)).collect();
        Artists::of(t.iter())
    }

    /// What was understood, in short.
    fn told(line: &str) -> String {
        let w = read(line, &artists());
        let name = |is: &Is| match is {
            Is::By(n, _) => format!("by {n}"),
            Is::Tempo(a, b) => format!("{a}-{}", if *b == u32::MAX { "up".into() } else { b.to_string() }),
            Is::Here => "on this PC".into(),
            Is::Each(a, b) => format!("each {a}-{}", if *b == u32::MAX { "up".into() } else { b.to_string() }),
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
            ("by genesis", "?by genesis"), ("calm by some band 2 hours", "calm, 120 min, ?band"), ("by guns roses, loud", "lively, ?by guns roses"),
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
    fn got(line: &str, songs: &[Track], of: impl Fn(&Track) -> Option<Mood>, seed: u64) -> Answer {
        answer(line, songs, of, |t| t.service == Service::Local, true, seed)
    }
    fn ids(a: &Answer) -> Vec<usize> {
        a.tracks.iter().map(|t| t.id.parse().unwrap()).collect()
    }
    fn said(a: &Answer, s: &str, bad: bool) -> bool {
        a.notes.iter().any(|n| n.0.contains(s) && n.1 == bad)
    }

    #[test]
    fn a_line_becomes_songs_and_says_what_it_did() {
        let a = got("calm, no singing, 1 hour", &mine(), mood, 1);
        assert!(ids(&a).iter().all(|i| i % 2 == 0 && i % 3 > 0 && *i < 60 && *i != 2), "{:?}", ids(&a));
        assert!((3600 - 90..=3600 + 90).contains(&a.tracks.iter().map(|t| t.secs).sum::<u32>()));
        assert!(said(&a, "listened to 60 of your 100 songs", false) && said(&a, "15 of 20 that fit, 1 hour.", false), "{:?}", a.notes);
        assert_ne!(ids(&a), ids(&got("calm, no singing, 1 hour", &mine(), mood, 2)), "another mix");
        let a = got("calm, no singing, purple, 5 hours", &mine(), mood, 1);
        assert!(a.tracks.len() == 19 && said(&a, "Too few fit: only 19 songs, 1 hour 16 minutes, of 5 hours", true) && said(&a, "\"purple\"", true) && said(&a, "1 song without a known length left out", false), "{:?}", a.notes);
        let a = got("20 songs by nirvana", &mine(), mood, 1);
        assert!(a.tracks.len() == 10 && said(&a, "only 10 songs, 40 minutes, of the 20 you asked for", true) && said(&a, "Chosen from your 100 songs", false), "{:?}", a.notes);
        // Without a length there are some, and songs of unknown length are among them.
        assert_eq!(got("calm", &mine(), mood, 1).tracks.len(), SOME);
        let twice: Vec<Track> = mine().into_iter().chain(mine()).collect();
        assert_eq!(got("nirvana", &twice, mood, 1).tracks.len(), 10, "no song twice");
    }

    #[test]
    fn it_does_not_pretend() {
        let a = got("purple monkey", &mine(), mood, 1);
        assert!(a.tracks.is_empty() && said(&a, "Nothing of this was understood", true));
        let a = got("calm", &mine(), |_| None, 1);
        assert!(a.tracks.is_empty() && said(&a, "listened to 0 of your 100 songs", true) && said(&a, "No song fits", true), "{:?}", a.notes);
        let a = got("slow and over 200 bpm", &mine(), mood, 1);
        assert!(a.tracks.is_empty());
        assert!(got("calm", &[], mood, 1).tracks.is_empty());
        let a = got("2 minutes of nirvana", &mine(), mood, 1);
        assert!(a.tracks.is_empty() && said(&a, "short enough", true), "{:?}", a.notes);
        // A song without a beat is neither slow nor fast.
        let still = Mood { energy: 0.1, ..Mood::default() };
        assert!(Is::Slow.fits(&still) == 0.0 && Is::Fast.fits(&still) == 0.0 && Is::Calm.fits(&still) > 0.9 && Is::Sad.fits(&still) > 0.5);
    }

    fn named(i: usize, s: Service, title: &str, artist: &str) -> Track {
        Track { title: title.into(), ..song(i, s, artist, 200) }
    }

    #[test]
    fn a_guess_is_told_as_a_guess_and_limits_are_told() {
        let a = got("relaxng", &mine(), mood, 1);
        assert!(said(&a, "This is a guess: \"relaxng\" means relaxing.", false), "{:?}", a.notes);
        // Words that are words aren't bent, and one that looks like a word that says nothing isn't either.
        for w in ["live", "male", "female", "cold", "heart", "short", "shower", "musci"] {
            assert_eq!(told(w), format!("?{w}"));
        }
        let a = got(&format!("calm {}no singing", "music ".repeat(80)), &mine(), mood, 1);
        assert!(said(&a, "Only the first 400 letters were read", true) && a.tracks.iter().any(|t| t.id.parse::<usize>().unwrap() % 3 == 0), "{:?}", a.notes);
        assert!(said(&got("9999 songs", &mine(), mood, 1), "at most 500 songs", true) && said(&got("99 hours", &mine(), mood, 1), "24 hours", true));
        let many = (0..15).map(|i| format!("xq{}", (b'a' + i) as char)).collect::<Vec<_>>().join(" ");
        assert!(said(&got(&format!("calm {many}"), &mine(), mood, 1), "and 3 more", true));
        let blue = [named(1, Service::YouTube, "One Love", "Blue")];
        assert!(said(&got("blue", &blue, |_| None, 1), "Write \"by Blue\"", false));
    }

    #[test]
    fn a_song_of_two_services_comes_once_and_no_artist_twice_in_a_row() {
        let mut all: Vec<Track> = ["Red Door", "Green Sea", "Late Train", "Old House"].iter().enumerate().map(|(i, n)| named(i, Service::Spotify, n, "Nirvana")).collect();
        all.push(named(10, Service::YouTube, "Red Door (Official Video)", "Nirvana"));
        all.extend(["Cloud", "Paper Moon", "Silver"].iter().enumerate().map(|(i, n)| named(20 + i, Service::YouTube, n, "Muse")));
        for seed in 1..40 {
            let a = got("nirvana or muse", &all, |_| None, seed);
            assert!(a.tracks.len() == 7 && said(&a, "1 song is there more than once", false), "{:?}", a.notes);
            assert!(a.tracks.windows(2).all(|w| w[0].artist != w[1].artist), "{:?}", a.tracks.iter().map(|t| &t.artist).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_best_come_first_with_some_chance() {
        let all: Vec<Track> = (0..60).map(|i| song(i, Service::YouTube, &format!("Band {i}"), 200)).collect();
        let of = |t: &Track| Some(Mood { energy: if t.id.parse::<usize>().unwrap() < 30 { 0.2 } else { 0.6 }, ..Mood::default() });
        let a = got("10 songs, calm", &all, of, 1);
        assert!(ids(&a).iter().all(|i| *i < 30), "{:?}", ids(&a));
        assert_ne!(ids(&a), ids(&got("10 songs, calm", &all, of, 2)));
    }

    #[test]
    fn without_internet_what_plays_comes_first() {
        let here = |t: &Track| t.service == Service::Local || &*t.id == "4";
        let a = answer("calm, 20 songs", &mine(), mood, here, false, 1);
        let near = a.tracks.iter().take_while(|t| here(t)).count();
        assert!(near == 11 && !a.tracks[near..].iter().any(here), "{:?}", ids(&a));
        assert!(said(&a, "There is no internet now. 11 of these play without it", true), "{:?}", a.notes);
        // A song that was saved here counts as one that is here.
        let a = answer("offline", &mine(), mood, here, true, 1);
        assert!(a.tracks.iter().all(here) && answer("downloaded, 99 songs", &mine(), mood, here, true, 1).tracks.iter().any(|t| &*t.id == "4"));
    }

    #[test]
    fn short_songs_are_short_each_for_itself() {
        let mine: Vec<Track> = (0..40).map(|i| song(i, Service::YouTube, &format!("Band {i}"), i as u32 * 15)).collect();
        let a = got("songs under 4 minutes, 1 hour", &mine, mood, 1);
        assert!(a.tracks.iter().all(|t| t.secs > 0 && t.secs <= 240) && a.tracks.len() > 10, "{:?}", a.notes);
        all(&[("10 songs, 3 minutes each", "each 0-180, 10 songs"), ("long songs", "each 360-up"), ("songs over 6 minutes", "each 360-up"), ("songs under 2 hours", "120 min")]);
    }

    const PHRASES: &str = include_str!("phrases.txt");

    #[test]
    fn phrases_of_the_review() {
        let lines: Vec<(&str, &str)> = PHRASES.lines().filter_map(|l| l.split_once('\t')).collect();
        lines.iter().for_each(|l| println!("{}\t{}", l.0, told(l.0)));
        assert!(lines.len() > 120);
        all(&lines);
    }
}
