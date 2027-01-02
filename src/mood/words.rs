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

    /// What it is called, and what is taken for it.
    pub fn called(&self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Is::Calm => ("calm", "soft, little going on"),
            Is::Lively => ("lively", "loud, much going on"),
            // Nobody can hear sadness in numbers, so it says what is taken for it.
            Is::Sad => ("sad", "here: slow and soft"),
            Is::Happy => ("happy", "here: lively and not slow"),
            Is::Slow => ("slow", "under 95 beats a minute"),
            Is::Medium => ("medium tempo", "90 to 125 beats a minute"),
            Is::Fast => ("fast", "over 125 beats a minute"),
            Is::Dance => ("for dancing", "lively, over 100 beats a minute"),
            Is::Focus => ("for working", "not loud, little singing"),
            _ => return None,
        })
    }

    /// How it is told apart, in words.
    fn told(&self, no: bool) -> String {
        if let Some((name, about)) = self.called() {
            return format!("{}{name} ({about})", if no { "not " } else { "" });
        }
        match self {
            Is::Tempo(a, b) => format!("{}{}", if no { "not " } else { "" }, match (*a, *b) {
                (0, b) => format!("up to {b} beats a minute"),
                (a, u32::MAX) => format!("{a} beats a minute or more"),
                (a, b) => format!("{a} to {b} beats a minute"),
            }),
            Is::By(_, name) => format!("{} {name}", if no { "not by" } else { "by" }),
            Is::On(s) => format!("{} {}", if no { "not" } else { "only" }, s.name()),
            Is::Here => format!("{} on this PC", if no { "not" } else { "only" }),
            Is::Each(a, b) => format!("{}{}", if no { "not " } else { "" }, match (*a, *b) {
                (0, b) => format!("each song under {}", long(b)),
                (a, b) if b < u32::MAX => format!("each song {} to {}", clock(a), clock(b)),
                (a, _) => format!("each song over {}", long(a)),
            }),
            _ => if no { "no singing" } else { "with singing" }.into(),
        }
    }

    /// Whether a song that was listened to is like this.
    pub fn suits(&self, m: &Mood) -> bool {
        self.fits(m) >= 0.5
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
    /// It can't be said which way a mood after it is meant: "not just sad".
    Unsure,
    /// The same in front of a mood that no "not" is before: "too sad".
    Too,
    /// Says nothing after a length.
    Long,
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
        ("i love|we love|would love|id love|love to|why not|no problem|no worries|no matter|hard to|nothing but|what about|how about|how long|as long as", Fill),
        ("anything but|everything but|all but|cant stand|fed up with|tired of|sick of|rather not|apart from|other than|instead of|rather than|leave out|free of|enough of", No),
        ("cant sleep|can not sleep|cannot sleep|couldnt sleep", w(Calm)),
        ("cant focus|can not focus|cannot focus|cant concentrate|can not concentrate|cannot concentrate", w(Focus)),
        ("not just|not only|not always|not necessarily|not exactly|not all|than", Unsure),
        ("too", Too),
        ("long", Long),
        ("low tempo|slow tempo|down tempo|downtempo", w(Slow)),
        ("high tempo|fast tempo|up tempo", w(Fast)),
        ("cheer me up|cheer up", w(Happy)),
        ("this pc|my pc|the pc|my computer|this computer|my own files|my files|local|locally|offline|downloaded|downloads|saved here|on disk", w(Here)),
        ("low energy|little energy|laid back|easy going|wind down|calm down|slow down", w(Calm)),
        ("high energy|full of energy|lots of energy|wake up", w(Lively)),
        ("mid tempo|medium tempo|middle tempo|medium speed|not too slow and not too fast", w(Medium)),
        ("feel good|good mood|good vibes", w(Happy)),
        ("beats per minute|beats a minute|bpm", Beats),
        ("calm|calming|calmer|quiet|quieter|soft|softer|gentle|relax|relaxed|relaxing|chill|chilled|chilling|chillout|mellow|peaceful|soothing|sleep|sleepy|sleeping|tranquil|ambient|cozy|cosy|bedtime", w(Calm)),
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
        ("no|not|non|without|none|never|dont|doesnt|didnt|isnt|arent|wasnt|werent|wont|wouldnt|shouldnt|couldnt|mustnt|hasnt|havent|hadnt|aint|cant|cannot|rarely|seldom|stop|remove|ban|except|excluding|exclude|minus|avoid|skip|less|nothing|neither|hardly|barely|nobody|no one|hate|hating|hates|dislike|dislikes|cannot stand", No),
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
        ("i|im|id|ill|me|my|mine|we|us|our|you|your|it|its|a|an|the|some|any|of|to|so|for|with|and|but|also|plus|that|this|these|those|which|who|is|are|was|be|being|been|in|on|at|as|if|do|does|can|could|would|should|will|please|want|wanna|need|like|lets|let|give|gimme|make|made|play|playing|put|get|find|show|hear|hearing|listen|listening|queue|playlist|mix|list|music|musical|sound|sounds|sounding|something|anything|stuff|ones|thing|things|kind|kinda|sort|type|bit|little|slightly|rather|quite|pretty|fairly|somewhat|much|many|more|most|lots|lot|just|only|all|everything|about|around|roughly|approximately|approx|circa|maybe|perhaps|worth|time|while|when|now|today|tonight|mood|moods|vibe|vibes|feel|feeling|tempo|speed|there|have|has|having|own|where|what|how|then|them|they|he|she|hi|hello|hey|thanks|thank|length|total|lasting|lasts|last|am", Fill),
    ]
};

/// These turn a line around, and differ by a letter from many a word: they count only as they are.
const SHORT: &[&str] = &["ban", "stop", "aint", "cant", "than", "too", "long"];

/// Real words that only look like one of those above with a typing error. They are told as not understood.
const OTHERS: &[&str] = &[
    "love", "loves", "loved", "lover", "still", "down", "said", "instead", "mind", "worry",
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
                all.push(Bit { word: String::new(), shown: ch.into(), by: None });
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
    /// Words that can be meant either way. Nothing is chosen then.
    pub unclear: Vec<String>,
    /// What was written, and what it is taken for: "2 to 3 hours".
    pub taken: Vec<(String, String)>,
    /// The line was longer than what is read of it.
    pub cut: bool,
    /// More was asked for than there can be.
    pub over: bool,
}

/// A word or a name of the line, and what it means.
#[derive(Clone, Debug)]
enum What {
    /// A sentence or a part of it ends; true at a comma.
    End(bool),
    By(Is),
    Word(Word),
    Lost,
}

#[derive(Clone, Debug)]
struct Tok {
    what: What,
    word: String,
    shown: String,
    /// It is the opposite of what it says, because of a word before it.
    not: bool,
}

/// The kinds of things that are listed after each other: "no sad, slow or loud songs".
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Mood,
    Song,
    Sung,
    By,
    From,
}

impl Tok {
    fn is(&self, w: Word) -> bool {
        matches!(&self.what, What::Word(x) if *x == w)
    }

    fn kind(&self) -> Option<Kind> {
        match &self.what {
            What::By(_) => Some(Kind::By),
            What::Word(Word::Is(k, _)) => Some(match k {
                Know::Sung => Kind::Sung,
                Know::Spotify | Know::YouTube | Know::Here => Kind::From,
                Know::Brief | Know::Lengthy => Kind::Song,
                _ => Kind::Mood,
            }),
            _ => None,
        }
    }
}

/// Take the line apart.
fn tokens(line: &str, artists: &Artists, w: &mut Wish) -> Vec<Tok> {
    let (b, t) = (bits(line, artists, &mut w.also), table());
    let (mut o, mut i) = (Vec::<Tok>::new(), 0);
    while i < b.len() {
        let shown = |n: usize| b[i..i + n].iter().map(|b| b.shown.as_str()).collect::<Vec<_>>().join(" ");
        let tok = |what: What, n: usize| Tok { what, word: b[i..i + n].iter().map(|b| b.word.as_str()).collect::<Vec<_>>().join(" "), shown: shown(n), not: false };
        if b[i].word.is_empty() {
            o.push(tok(What::End(b[i].shown == "," || b[i].shown == "/"), 1));
            i += 1;
            continue;
        }
        if let Some(n) = &b[i].by {
            o.push(tok(What::By(artists.is(n.clone())), 1));
            i += 1;
            continue;
        }
        let digits = b[i].word.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0 && b[i].word.as_bytes()[0].is_ascii_digit());
        let found = (1..=t.longest.min(b.len() - i)).rev().find_map(|n| {
            if b[i..i + n].iter().any(|b| b.by.is_some()) {
                return None;
            }
            let s = b[i..i + n].iter().map(|b| b.word.as_str()).collect::<Vec<_>>().join(" ");
            t.all.get(s.as_str()).map(|x| (n, *x))
        });
        let by = o.last().is_some_and(|l| l.is(Word::By));
        // "h" and "m" alone are only units behind a number.
        let alone = matches!(b[i].word.as_str(), "h" | "m") && !o.last().is_some_and(|l| matches!(l.what, What::Word(Word::Number(_) | Word::Half)));
        let (n, what) = if let Some(d) = digits {
            (1, What::Word(Word::Number(d)))
        } else if let Some((n, x)) = found.filter(|_| !alone) {
            (n, What::Word(x))
        } else if let Some((n, name)) = by.then(|| artists.near(&b[i..])).flatten() {
            let is = artists.is(name);
            if let Is::By(_, name) = &is {
                w.read_as.push((shown(n), name.clone()));
            }
            (n, What::By(is))
        } else if by {
            // The whole of a name that isn't there.
            let more = b[i + 1..].iter().take_while(|x| !x.word.is_empty() && x.by.is_none() && x.word.parse::<f64>().is_err() && !t.all.contains_key(x.word.as_str())).count();
            (1 + more, What::Lost)
        } else {
            let close = Some(b[i].word.as_str()).filter(|x| !alone && !OTHERS.contains(x)).and_then(|x| {
                let of = |fill: bool| meant(x, t.all.iter().filter(move |k| (*k.1 == Word::Fill) == fill && !k.0.contains(' ')).map(|k| *k.0));
                // What may be a word that says nothing isn't bent into one that does.
                of(false).filter(|k| !SHORT.contains(k)).filter(|k| of(true).is_none_or(|f| errors(x, f) > errors(x, k)))
            });
            if let Some(k) = close {
                w.read_as.push((b[i].shown.clone(), k.into()));
            }
            (1, close.map_or(What::Lost, |k| What::Word(t.all[k])))
        };
        let mut tok = tok(what, n);
        if by && matches!(tok.what, What::Lost) {
            tok.shown = format!("by {}", tok.shown);
        }
        o.push(tok);
        i += n;
    }
    o
}

/// Find out what each "no" and "not" belongs to. What isn't clear goes into `unclear`, and what has nothing to act on is said to be not understood.
fn negate(t: &mut [Tok], w: &mut Wish) {
    /// After a "no" that stands for a whole answer: "no, I want sad songs".
    const ALONE: &[&str] = &["i", "im", "id", "ill", "we", "you", "it", "its", "they", "he", "she", "that", "this", "these", "please", "thanks", "thank", "play", "playing", "give", "gimme", "want", "wanna", "need", "like", "just", "then", "put", "find", "show", "let", "lets", "now", "today", "tonight"];
    let n = t.len();
    // Words that have nothing to act on yet, or for good.
    let (mut pend, mut lone) = (None::<usize>, Vec::new());
    // "No drums calm": nobody knows whether the second is meant too.
    let mut behind = None::<usize>;
    let mut ask = |t: &Tok| if !w.unclear.contains(&t.shown) { w.unclear.push(t.shown.clone()) };
    let mut i = 0;
    while i < n {
        let next = t[i + 1..].iter().find(|x| !x.is(Word::Very));
        match t[i].what.clone() {
            What::End(_) => {
                lone.extend(pend.take());
                behind = None;
            }
            What::Word(Word::No) => {
                if let Some(p) = pend.replace(i) {
                    // Two of them may cancel each other, or not.
                    lone.extend([p, i]);
                    pend = None;
                } else if t[i].word == "no" && t.get(i + 1).is_some_and(|x| ALONE.contains(&x.word.as_str())) {
                    lone.extend(pend.take());
                }
            }
            // "Less than happy", "rather sad than happy", "not just sad".
            What::Word(Word::Over | Word::Under | Word::Unsure) if next.is_some_and(|x| x.kind().is_some()) => {
                ask(&t[i]);
                pend = None;
            }
            What::Word(Word::Unsure) => lone.push(i),
            // "Too sad" is a complaint, "not too sad" and "calm too" aren't.
            What::Word(Word::Too) if pend.is_none() && next.is_some_and(|x| x.kind().is_some()) => ask(&t[i]),
            // "No sad songs over 5 minutes."
            What::Word(Word::Over | Word::Under) if i > 1 && t[i - 1].is(Word::Songs) && t[i - 2].not => ask(&t[i]),
            What::Word(Word::Over | Word::Under | Word::Between) if pend.is_some() => {
                t[i].not = true;
                pend = None;
            }
            What::Word(Word::Number(_) | Word::Half) if pend.is_some() => {
                t[i].not = true;
                behind = pend.take();
            }
            What::Word(Word::Fill) if t[i].word == "but" => {
                lone.extend(pend.take());
                behind = None;
            }
            What::Lost | What::By(_) | What::Word(Word::Is(..)) => {
                let known = t[i].kind().is_some();
                if let Some(b) = behind.filter(|_| known) {
                    ask(&t[b]);
                }
                if let Some(p) = pend.take() {
                    t[i].not = true;
                    match list(t, p, i) {
                        // "I can't relax" wants it, "I can't hear calm songs" doesn't.
                        List::One if known && p + 1 == i && matches!(t[p].word.as_str(), "cant" | "cannot" | "couldnt") => ask(&t[p]),
                        List::One => behind = Some(p).filter(|_| !known),
                        List::All(v) => {
                            v.iter().for_each(|k| t[*k].not = true);
                            i = v.last().map_or(i, |k| *k);
                        }
                        List::Unclear => ask(&t[p]),
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    lone.extend(pend);
    // Beside a mood or a name it may be about that: "sad songs I hate".
    let about = t.iter().any(|x| x.kind().is_some());
    for k in lone {
        if about { ask(&t[k]) } else { w.unknown.push(t[k].shown.clone()) }
    }
}

enum List {
    One,
    All(Vec<usize>),
    Unclear,
}

/// What else the word at `p` negates, beside the thing at `first`.
fn list(t: &[Tok], p: usize, first: usize) -> List {
    // "No sad" needs a noun, "not sad" is complete.
    let whole = matches!(t[p].word.as_str(), "not" | "never" | "hardly" | "barely" | "rarely" | "seldom") || t[p].word.ends_with("nt");
    let kind = t[first].kind();
    // Each other thing: where, and whether a comma, an "or" or an "and" is before it.
    let mut more: Vec<(usize, bool, bool, bool)> = Vec::new();
    let (mut comma, mut or, mut and, mut noun, mut k) = (false, false, false, false, first + 1);
    while let Some(x) = t.get(k) {
        match &x.what {
            What::End(true) if !noun => comma = true,
            What::Word(Word::Or) => or = true,
            What::Word(Word::Very | Word::Too) => {}
            What::Word(Word::Songs) => noun = true,
            What::Word(Word::Fill) => match x.word.as_str() {
                "and" => and = true,
                "so" | "the" | "a" | "an" | "any" | "also" | "much" | "quite" | "rather" | "pretty" => {}
                "music" | "stuff" | "ones" | "things" | "thing" | "sound" | "sounds" | "musical" => noun = true,
                _ => break,
            },
            What::By(_) | What::Word(Word::Is(..)) if !noun || or || and => {
                more.push((k, comma, or, and));
                (comma, or, and, noun) = (false, false, false, false);
            }
            // "No vocals or drums" is no drums either.
            What::Lost if or || and => {
                more.push((k, comma, or, and));
                break;
            }
            _ => break,
        }
        k += 1;
    }
    let Some(last) = more.iter().rposition(|m| m.2 || m.3) else {
        let Some(m) = more.first() else { return List::One };
        let other = t[m.0].kind();
        return match (m.1, kind == other) {
            // "Without coldplay, muse", "no sad, slow songs", but "not sad, slow".
            (true, true) if !whole || noun || kind == Some(Kind::By) => List::Unclear,
            // "No loud, singing": "no loud" alone says nothing.
            (true, false) if (!whole || noun) && kind == Some(Kind::Mood) => List::Unclear,
            (true, _) => List::One,
            // "No singing calm", but not "no sad slow songs" and "no sad singing".
            (false, false) if matches!(kind, Some(Kind::Sung | Kind::By | Kind::From)) && other != Some(Kind::By) && !(noun && kind == Some(Kind::Sung)) => List::One,
            _ => List::Unclear,
        };
    };
    more.truncate(last + 1);
    let (comma, and) = (more.iter().any(|m| m.1), more.iter().any(|m| m.3));
    let alike = |k: Option<Kind>| more.iter().all(|m| matches!(t[m.0].what, What::Lost) || t[m.0].kind() == k);
    let all = || List::All(more.iter().map(|m| m.0).collect());
    if alike(kind) {
        return if !and || kind == Some(Kind::By) || kind == Some(Kind::From) || (!whole && noun) || more.iter().all(|m| matches!(t[m.0].what, What::Lost)) { all() } else { List::Unclear };
    }
    // "No singing, calm and slow" are two things, "no singing or loud songs" is one.
    if comma && and && matches!(kind, Some(Kind::Sung | Kind::By | Kind::From)) && alike(Some(Kind::Mood)) {
        return List::One;
    }
    if !comma && !and { all() } else { List::Unclear }
}

/// Understand a line.
pub fn read(line: &str, artists: &Artists) -> Wish {
    let mut w = Wish::default();
    let mut t = tokens(line, artists, &mut w);
    w.cut = line.trim_end().chars().count() > LINE;
    negate(&mut t, &mut w);
    // `was` says that the last thing was negated, `no` that the coming length or tempo is.
    let (mut no, mut was, mut or, mut very) = (false, false, false, false);
    // Over or under with the word for it, and the lower end of a range.
    let (mut side, mut low, mut between) = (None::<(bool, String)>, None::<f64>, false);
    // The number that waits for what it counts, and the unit before it, for "1 h 30".
    let (mut num, mut unit) = (None::<(f64, String)>, None::<Word>);
    // Songs were just named, so that "under 4 minutes" is about each of them. And what the last length was before it, for "4 minutes each".
    let (mut songs, mut before) = (false, None::<(Option<u32>, bool, Option<bool>, u32)>);
    // "A sad song" is one song.
    let mut one = false;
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
    let lost = |w: &mut Wish, n: &mut Option<(f64, String)>, side: &mut Option<(bool, String)>, no: &mut bool| {
        let not = if std::mem::take(no) { "not " } else { "" };
        match (side.take(), n.take()) {
            (Some((_, a)), Some((_, s))) => w.unknown.push(format!("{not}{a} {s}")),
            (Some((_, s)), None) | (None, Some((_, s))) => w.unknown.push(format!("{not}{s}")),
            (None, None) => {}
        }
    };
    let n = t.len();
    for i in 0..=n {
        let end = Tok { what: What::End(false), word: String::new(), shown: String::new(), not: false };
        let x = t.get(i).cloned().unwrap_or(end);
        let prev = |k: usize| i.checked_sub(k).map_or("", |i| t[i].word.as_str());
        let shown = x.shown.clone();
        // "20 happy songs": what the songs are like can stand between. But "1 h 30 happy songs" are 90 minutes, and "2 hours of 20 happy songs" are not.
        let of = || t[..i].iter().rposition(|x| matches!(x.what, What::Word(Word::Number(_)))).is_some_and(|k| k > 0 && t[k - 1].word == "of");
        let counts = num.is_some() && (unit != Some(Word::Hours) || of()) && t[i.min(n)..].iter().find(|x| !matches!(x.kind(), Some(Kind::Mood | Kind::Sung)) && !x.is(Word::Very) && !x.is(Word::Or) && !x.is(Word::Too) && !(x.is(Word::Fill) && x.word == "and")).is_some_and(|x| x.is(Word::Songs));
        // A number that nothing followed: "1 h 30" means minutes.
        if let (Some((v, _)), false) = (&num, counts || matches!(x.what, What::Word(Word::Number(_) | Word::Hours | Word::Minutes | Word::Songs | Word::Beats | Word::Half | Word::Fill | Word::Each | Word::Over | Word::Under))) {
            if unit == Some(Word::Hours) && *v < 60.0 && !of() {
                w.secs = w.secs.map(|s| s + (*v * 60.0) as u32);
                num = None;
            } else {
                lost(&mut w, &mut num, &mut side, &mut no);
                low = None;
            }
        }
        let what = match x.what.clone() {
            What::End(_) => {
                lost(&mut w, &mut num, &mut side, &mut no);
                (was, or, very, between, low, unit, songs, before, one) = (false, false, false, false, None, None, false, None, false);
                continue;
            }
            What::By(is) => {
                lost(&mut w, &mut num, &mut side, &mut no);
                add(&mut w, is, x.not, false, false);
                (was, or, very, songs, one, unit) = (x.not, false, false, false, false, None);
                continue;
            }
            What::Lost => None,
            What::Word(x) => Some(x),
        };
        no |= x.not && !matches!(what, None | Some(Word::Is(..)));
        match what {
            Some(Word::Is(k, turned)) => {
                if !counts {
                    lost(&mut w, &mut num, &mut side, &mut no);
                }
                // "Little singing" is hardly any, but "a little slow" is slow.
                let few = k == Know::Sung && prev(1) == "little";
                let not = (x.not || few) != turned;
                add(&mut w, k.is(), not, or && !was, very && !not);
                (was, or, very) = (x.not, false, false);
            }
            Some(Word::Very) => very = true,
            Some(Word::Or) => or = true,
            // "Not over" is under. That is all the "not" says.
            Some(x @ (Word::Over | Word::Under)) => {
                let over = (x == Word::Over) != std::mem::take(&mut no);
                match (&side, num.take()) {
                    // "Over 100 and under 120".
                    (Some((true, _)), Some((a, _))) if !over => low = Some(a),
                    (_, Some(a)) => lost(&mut w, &mut Some(a), &mut side, &mut false),
                    _ => lost(&mut w, &mut None, &mut side, &mut false),
                }
                side = Some((over, shown));
                was = false;
            }
            Some(Word::Each) => {
                if let Some((secs, most, side, each)) = before.take().filter(|b| b.3 <= EACH) {
                    (w.secs, w.most) = (secs, most);
                    add(&mut w, each_of(side, each), false, false, false);
                } else if x.word == "a song" {
                    w.songs = w.songs.or(Some(1));
                    songs = true;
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
                let to = matches!(prev(1), "to" | "and") && num.is_some();
                let mut all = shown.clone();
                match num.take() {
                    Some((a, s)) if to && (between || a < v) => {
                        all = format!("{s} {} {shown}", prev(1));
                        low = Some(a);
                    }
                    // "Two hundred".
                    Some((a, s)) if v == 100.0 && !shown.starts_with('1') => {
                        num = Some((a * 100.0, format!("{s} {shown}")));
                        continue;
                    }
                    Some((_, s)) => w.unknown.push(s),
                    None => {}
                }
                num = Some((v, all));
            }
            Some(x @ (Word::Hours | Word::Minutes)) => {
                let v = match (num.take(), matches!(prev(1), "a" | "an" | "per" | "another")) {
                    (Some((v, s)), _) => Some((v, s)),
                    (None, true) => Some((1.0, prev(1).into())),
                    _ => None,
                };
                let said = side.take();
                let over = said.as_ref().map(|s| s.0);
                match v.filter(|v| v.0 > 0.0) {
                    // "Not 2 hours" doesn't say how long.
                    Some((_, s)) if no && over.is_none() => w.unknown.push(format!("not {s} {shown}")),
                    Some((v, s)) => {
                        let of = if x == Word::Hours { 3600.0 } else { 60.0 };
                        let all = low.filter(|a| *a < v).map_or(v, |a| (a + v) / 2.0) * of;
                        w.over |= all > LONGEST as f64;
                        let secs = all.min(LONGEST as f64) as u32;
                        let each = t.get(i + 1).is_some_and(|x| x.is(Word::Songs)) && low.is_none() && over.is_none();
                        if songs && over.is_some() && secs <= EACH {
                            add(&mut w, each_of(over, secs), false, false, false);
                            songs = false;
                        } else if each && secs <= EACH {
                            // "3 minute songs".
                            add(&mut w, Is::Each(secs.saturating_sub(30), secs + 30), false, false, false);
                        } else {
                            if let Some((_, a)) = said.filter(|s| s.0) {
                                w.taken.push((format!("{a} {s} {shown}"), long(secs)));
                            } else if low.is_some() {
                                w.taken.push((format!("{s} {shown}"), long(secs)));
                            }
                            before = Some((w.secs, w.most, over, secs));
                            w.most = over == Some(false);
                            // "1 hour 30 minutes" is one length.
                            w.secs = Some(if x == Word::Minutes && unit == Some(Word::Hours) { w.secs.unwrap_or(0) + secs } else { secs }.min(LONGEST));
                            unit = Some(x);
                        }
                    }
                    None => w.unknown.push(shown),
                }
                (low, no) = (None, false);
            }
            Some(Word::Songs) => {
                if let Some((v, s)) = num.take() {
                    if no {
                        w.unknown.push(format!("not {s} {shown}"));
                    } else if v >= 1.0 {
                        let v = low.filter(|a| *a < v).map_or(v, |a| (a + v) / 2.0);
                        (w.songs, w.over) = (Some((v as usize).min(MOST)), w.over || v > MOST as f64);
                        if let Some((_, a)) = &side {
                            w.taken.push((format!("{a} {s} {shown}"), count(v as usize, "song")));
                        } else if low.is_some() {
                            w.taken.push((format!("{s} {shown}"), count(v as usize, "song")));
                        }
                    } else {
                        w.unknown.push(s);
                    }
                    (low, side, no) = (None, None, false);
                } else if one && matches!(x.word.as_str(), "song" | "track" | "tune") {
                    w.songs = w.songs.or(Some(1));
                }
            }
            Some(Word::Beats) => {
                if let Some((v, s)) = num.take() {
                    let v = v.min(999.0) as u32;
                    let range = match (low.take(), side.take().map(|s| s.0)) {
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
            // "An hour long."
            Some(Word::Long) if matches!(unit, Some(Word::Hours | Word::Minutes)) => {}
            Some(Word::By | Word::From | Word::Fill | Word::Too | Word::No | Word::Unsure) => {}
            None | Some(Word::Long) => {
                lost(&mut w, &mut num, &mut side, &mut no);
                w.unknown.push(if x.not || (or && was) { format!("no {shown}") } else { shown });
                (was, or, very) = (false, false, false);
            }
        }
        if !matches!(what, Some(Word::Hours | Word::Minutes | Word::Number(_) | Word::Half | Word::Fill | Word::Long)) {
            unit = None;
        }
        one = match what {
            Some(Word::Fill) => matches!(x.word.as_str(), "a" | "an" | "another"),
            Some(Word::Is(..) | Word::Very | Word::Too) => one,
            _ => false,
        };
        let nothing = x.is(Word::No) && x.word == "nothing";
        songs = nothing || matches!(what, Some(Word::Songs)) || (songs && matches!(what, Some(Word::Over | Word::Under | Word::Number(_) | Word::Half | Word::Fill | Word::No | Word::Each)));
    }
    // Wanted and not wanted at once.
    let both: Vec<String> = w.yes.iter().flatten().filter(|y| w.no.contains(&y.0)).flat_map(|y| {
        let mut said: Vec<String> = t.iter().filter(|x| match &x.what {
            What::By(is) => *is == y.0,
            What::Word(Word::Is(k, _)) => k.is() == y.0,
            _ => false,
        }).map(|x| x.shown.clone()).collect();
        let mut seen = HashSet::new();
        said.retain(|s| seen.insert(s.to_lowercase()));
        if said.is_empty() { vec![y.0.told(false)] } else { said }
    }).collect();
    both.into_iter().for_each(|b| if !w.unclear.contains(&b) { w.unclear.push(b) });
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

fn clock(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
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
    if !w.unclear.is_empty() {
        note(format!("It isn't clear how {} is meant. Say it another way, for example \"calm, not sad, no singing\".", w.unclear.iter().map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(" and ")), true);
        return a;
    }
    if w.empty() {
        note(if w.unknown.is_empty() { "Nothing of this was understood.".into() } else { format!("Nothing of this was understood: {}.", w.unknown.iter().take(12).map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(", ")) }, true);
    } else {
        note(format!("Understood: {}.", w.told()), false);
    }
    for (was, is) in &w.taken {
        note(format!("\"{was}\" is taken as {is}."), false);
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

    fn unclear(w: &Wish) -> bool {
        !w.unclear.is_empty()
    }

    /// What was understood, in short.
    fn told(line: &str) -> String {
        let w = read(line, &artists());
        if unclear(&w) {
            return "??".into();
        }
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
            ("not sad or slow", "no sad, no slow"), ("neither sad nor slow", "no sad, no slow"), ("not sad, slow", "no sad, slow"), ("not sad and slow", "??"), ("not too fast", "no fast"), ("not very loud", "no lively"), ("not sad but calm", "calm, no sad"),
            ("no singing calm", "calm, no sung"), ("calm not sad no singing", "calm, no sad, no sung"), ("happy without nirvana", "happy, no by nirvana"), ("not by daft punk", "no by daftpunk"), ("not from youtube", "no on YouTube"), ("less singing", "no sung"), ("little singing", "no sung"), ("not much singing", "no sung"), ("a little slow", "slow"),
            ("no drums, calm", "calm, ?no drums"), ("no drums calm", "??"), ("no doubt", "by nodoubt"),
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
        all(&[("clam down music", "calm, ?down"), ("camlm", "calm"), ("clalm 2 huors", "calm, 120 min"), ("instumental", "no sung"), ("enregtic", "lively"), ("energtic", "lively"), ("without signing", "no sung"), ("relaxng", "calm"), ("spotfy", "on Spotify"), ("melancoly", "sad"), ("20 sonsg", "20 songs")]);
        let w = read("instumental by nirvanna", &artists());
        assert_eq!(w.read_as, [("instumental".to_string(), "instrumental".to_string()), ("nirvanna".into(), "nirvana".into())]);
        // Other words are not bent into ones it knows.
        all(&[("rock", "?rock"), ("jazz piano", "?jazz, ?piano"), ("sand", "?sand"), ("ballads", "?ballads")]);
    }

    #[test]
    fn nonsense_is_said_to_be_nonsense() {
        all(&[("purple monkey dishwasher", "?purple, ?monkey, ?dishwasher"), ("asdf qwer", "?asdf, ?qwer"), ("calm purple 2 hours", "calm, 120 min, ?purple"), ("🎵🎵", "?🎵🎵"), ("no no no not", "?no, ?not"), ("or or and", ""), ("hours", "?hours"), ("half", "?half")]);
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

    /// Every word for a mood with every word that negates, in many sentences: it is the right sense or it is asked about, never the opposite.
    #[test]
    fn no_mood_is_ever_read_as_its_opposite() {
        let of = |f: fn(&Word) -> bool| KNOWN.iter().filter(|k| f(&k.1)).flat_map(|k| k.0.split('|').map(|w| (w, k.1))).collect::<Vec<_>>();
        let moods: Vec<(&str, Is, bool)> = of(|w| matches!(w, Word::Is(..))).into_iter().filter_map(|(w, x)| if let Word::Is(k, turned) = x { Some((w, k.is(), turned)) } else { None }).collect();
        let no = of(|w| *w == Word::No);
        assert!(moods.len() > 120 && no.len() > 30);
        // @ is the negating word, # the mood.
        let against = ["@ #", "@ # songs", "I want @ # music", "@ #, 2 hours", "2 hours @ #", "@ something #", "@ any # songs please", "@ so #", "@ very # songs", "# songs @", "#, @ thanks", "# songs I @", "@ purple # songs", "@, #", "@ no #", "@ dark, # or purple songs", "@ # or nirvana", "@ nirvana, muse or #", "@ nirvana and # songs", "@ nirvana or #", "@ really, really # ones", "@ 2 hours of #"];
        let pairs = ["@ %, # or % songs", "@ % or #", "@ % and # songs", "@ % # songs", "@ %, # songs", "@ %, % and # songs"];
        let for_it = ["#", "# songs", "very #", "2 hours of #", "I love # songs", "please play something #", "@ purple, #", "@ nirvana, 2 hours, #", "#, 20 songs, @ nirvana", "why not #"];
        let (mut wrong, mut asked, mut all) = (Vec::new(), 0, 0);
        // All of them take minutes, so each word meets each other word in a quarter of the forms. MOOD_ALL looks at all.
        let every = std::env::var_os("MOOD_ALL").is_some();
        let some = |n: usize| move |f: &(usize, &&str)| every || (f.0 + n) % 4 == 0;
        let mut look = |line: String, is: &Is, want_no: bool| {
            let w = read(&line, &artists());
            all += 1;
            if unclear(&w) {
                asked += 1;
            } else if if want_no { w.yes.iter().flatten().any(|y| y.0 == *is) } else { w.no.contains(is) } {
                wrong.push(format!("{line} => {}", told(&line)));
            }
        };
        for (i, (m, is, turned)) in moods.iter().enumerate() {
            // "Can't sleep" is a word of its own.
            for (j, (n, _)) in no.iter().enumerate().filter(|(_, n)| !table().all.contains_key(format!("{} {m}", n.0).as_str())) {
                against.iter().enumerate().filter(some(i + j)).for_each(|(_, f)| look(f.replace('@', n).replace('#', m), is, !turned));
                for_it.iter().enumerate().filter(some(i + j)).for_each(|(_, f)| look(f.replace('@', n).replace('#', m), is, *turned));
                for o in ["sad", "fast"].iter().filter(|o| moods.iter().any(|x| x.0 == **o && x.1 != *is)) {
                    pairs.iter().enumerate().filter(some(i + j)).for_each(|(_, f)| look(f.replace('@', n).replace('%', o).replace('#', m), is, !turned));
                }
            }
            for f in ["less than #", "more than #", "not just #", "not only # songs", "under #", "too #"] {
                look(f.replace('#', m), is, !turned);
                look(f.replace('#', m), is, *turned);
            }
        }
        println!("{all} lines, {asked} asked about, {} the wrong way", wrong.len());
        // Not by asking about everything.
        assert!(asked * 10 < all * 6, "{asked} of {all}");
        assert!(wrong.is_empty(), "{} of {all}, such as\n{}", wrong.len(), wrong.iter().step_by((wrong.len() / 60).max(1)).cloned().collect::<Vec<_>>().join("\n"));
    }

    /// The question is asked in the words that were written.
    #[test]
    fn it_asks_back_with_the_users_own_words() {
        for (line, words) in [("loud but not aggressive", "\"loud\" and \"aggressive\""), ("Melancholic, 2 hours, without gloomy songs", "\"Melancholic\" and \"gloomy\""), ("nirvana but not Nirvana", "\"nirvana\"")] {
            let w = read(line, &artists());
            assert_eq!(w.unclear.iter().map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(" and "), words, "{line}");
        }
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
