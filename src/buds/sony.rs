//! Sony headphones and earphones. There are two versions of their language, with the same frame but other numbers: what asks
//! for the battery in the second one (0x22) switches the headphones off in the first. So nothing but the greeting is sent
//! until its answer says which one it is: 4 bytes in the first, 8 in the second. One message is sent at a time, and the
//! next after its acknowledgement. Sources: `CREDITS.md`. Never tried with real headphones by us.
use super::{Charge, Control, State, Talk, What};
use std::collections::VecDeque;

const SERVICE_1: u128 = 0x96cc203e_5068_46ad_b32d_e316f5e069ba;
const SERVICE_2: u128 = 0x956c7b26_d49a_4ba8_b03f_b17d393cb6e2;

const START: u8 = 0x3e;
const END: u8 = 0x3c;
const ESCAPE: u8 = 0x3d;
// Kinds of message. The second table has commands of its own: its messages are acknowledged, but never read or sent.
const ACK: u8 = 0x01;
const TABLE_1: u8 = 0x0c;
const TABLE_2: u8 = 0x0e;
/// The longest message that is read, as it comes over the air.
const LONGEST: usize = 2048;

const MODES: [&str; 3] = ["Off", "Noise cancelling", "Ambient"];
const LEVELS: [&str; 20] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20"];
/// The last one only in the second version: the sources disagree about its number in the first.
const TONES: [(u8, &str); 10] = [
    (0x00, "Off"),
    (0x10, "Bright"),
    (0x11, "Excited"),
    (0x12, "Mellow"),
    (0x13, "Relaxed"),
    (0x14, "Vocal"),
    (0x15, "Treble boost"),
    (0x16, "Bass boost"),
    (0x17, "Speech"),
    (0xa0, "Custom"),
];

/// What a model lets us switch, in each version. Everything here must also be answered in exactly the known layout.
struct Model {
    name: &'static str,
    noise: [bool; 2],
    tone: [bool; 2],
}

static MODELS: [Model; 14] = [
    Model { name: "WH-1000XM4", noise: [true, false], tone: [true, false] },
    Model { name: "WH-1000XM3", noise: [true, false], tone: [false, false] },
    Model { name: "WH-1000XM2", noise: [true, false], tone: [false, false] },
    Model { name: "WH-XB900N", noise: [true, false], tone: [false, false] },
    Model { name: "WH-1000XM5", noise: [false, true], tone: [false, true] },
    Model { name: "WF-1000XM5", noise: [false, true], tone: [false, true] },
    // Its noise cancelling has another layout, which only Gadgetbridge read.
    Model { name: "WF-1000XM4", noise: [false, false], tone: [false, true] },
    Model { name: "WF-C700N", noise: [false, true], tone: [false, true] },
    Model { name: "WH-CH720N", noise: [false, true], tone: [false, true] },
    Model { name: "WH-ULT900N", noise: [false, true], tone: [false, true] },
    Model { name: "ULT WEAR", noise: [false, true], tone: [false, true] },
    // Nobody tried this one: a source expects it to answer like the others.
    Model { name: "WH-XB910N", noise: [false, true], tone: [false, true] },
    Model { name: "WH-CH520", noise: [false, false], tone: [false, true] },
    Model { name: "LinkBuds S", noise: [false, true], tone: [false, true] },
    // Left out: WH-1000XM6. The sources disagree how its noise cancelling and its equalizer are switched.
];

/// The model in the name, such as "wh-1000xm4", and whether it is two earphones with a case.
fn model_name(name: &str, known_service: bool) -> Option<(String, bool)> {
    let name = name.to_lowercase();
    if name.contains("speaker") {
        return None;
    }
    if name.contains("ult wear") {
        return Some(("ult wear".into(), false));
    }
    if let Some((_, tail)) = name.split_once("linkbuds") {
        return Some((format!("linkbuds{}", tail.split('(').next().unwrap_or("").trim_end()), true));
    }
    let starts = ["wh-1000x", "wh-ch", "wh-xb", "wh-ult", "wh-h", "wf-1000x", "wf-c", "wf-xb", "wf-sp", "wf-h", "wf-l"];
    // Names that others could have too count only together with Sony's service.
    let more = ["wh-", "wf-", "wi-", "mdr-"];
    for start in starts.iter().chain(more.iter().filter(|_| known_service)) {
        for (at, _) in name.match_indices(start) {
            let word: String = name[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            if !name[..at].ends_with(char::is_alphanumeric) && word.len() > start.len() {
                let pair = word.starts_with("wf-");
                return Some((word, pair));
            }
        }
    }
    None
}

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let offered: Vec<u128> = [SERVICE_1, SERVICE_2].into_iter().filter(|s| services.contains(s)).collect();
    let (word, pair) = model_name(name, !offered.is_empty())?;
    let model = MODELS.iter().find(|m| m.name.eq_ignore_ascii_case(&word));
    Some(Box::new(Sony {
        model,
        pair,
        offered,
        version: None,
        buf: Vec::new(),
        inside: false,
        queue: VecDeque::new(),
        out: None,
        number: 0,
        repeats: 0,
        pair_kind: None,
        case_kind: None,
        seen: Vec::new(),
        noise: Noise::default(),
    }))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Version {
    First,
    Second,
}

/// What the headphones said last, to change one thing and keep the others.
#[derive(Clone, Copy, Default)]
struct Noise {
    ambient: u8,
    voice: u8,
    level: u8,
}

struct Sony {
    /// None: only the battery.
    model: Option<&'static Model>,
    /// Two earphones and a case, each with a battery.
    pair: bool,
    /// Sony's services that Windows named. May be empty.
    offered: Vec<u128>,
    /// None until the headphones answered the greeting.
    version: Option<Version>,
    /// The inside of a message that has started, still escaped.
    buf: Vec<u8>,
    inside: bool,
    /// What is sent next. Each content is in it once at most.
    queue: VecDeque<Vec<u8>>,
    /// Sent, and not yet acknowledged.
    out: Option<Vec<u8>>,
    /// The number of the next message, 0 or 1. The acknowledgement says which one it is.
    number: u8,
    repeats: u8,
    /// Which of the two questions for both earphones was answered.
    pair_kind: Option<u8>,
    /// And which for the case.
    case_kind: Option<u8>,
    /// What these headphones reported on this connection, in a known layout. Only that can be switched.
    seen: Vec<What>,
    noise: Noise,
}

impl Talk for Sony {
    fn services(&self) -> Vec<u128> {
        if self.offered.is_empty() { vec![SERVICE_1, SERVICE_2] } else { self.offered.clone() }
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        (self.version, self.out, self.number, self.repeats, self.inside) = (None, None, 0, 0, false);
        self.buf.clear();
        self.queue.clear();
        self.seen.clear();
        (self.pair_kind, self.case_kind, self.noise) = (None, None, Noise::default());
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut answers = Vec::new();
        for b in bytes {
            // These two never stand inside a message, so the next one is always found.
            match *b {
                START => {
                    self.buf.clear();
                    self.inside = true;
                }
                END if self.inside => {
                    self.inside = false;
                    if let Some((kind, number, content)) = unpack(&self.buf) {
                        self.heard(kind, number, &content, state, &mut answers);
                    }
                    self.buf.clear();
                }
                b if self.inside && self.buf.len() < LONGEST => self.buf.push(b),
                _ => self.inside = false,
            }
        }
        answers
    }

    fn set(&mut self, what: What, choice: usize, _: &State) -> Vec<Vec<u8>> {
        // The state may be of an earlier connection: what counts is what was heard on this one.
        let Some(version) = self.version.filter(|_| self.seen.contains(&what)) else { return Vec::new() };
        let (noise, tone) = self.knows();
        let choices = match what {
            What::Noise if noise => MODES.len(),
            What::Ambient if noise => LEVELS.len(),
            What::Tone if tone => tones(version).len(),
            _ => 0,
        };
        if choice >= choices {
            return Vec::new();
        }
        let n = self.noise;
        let (order, question) = match what {
            What::Noise | What::Ambient => {
                let (mode, level) = match what {
                    What::Noise => (choice, n.level),
                    _ => (2, choice as u8 + 1),
                };
                // No level was ever said, and the sources disagree about a first one: it has to be chosen as one.
                if mode == 2 && level == 0 {
                    return Vec::new();
                }
                match version {
                    Version::First => match mode {
                        0 => (vec![0x68, 2, 0, 2, 0, 1, 0, level], [0x66, 2]),
                        1 => (vec![0x68, 2, 0x11, 2, 2, 1, 0, 0], [0x66, 2]),
                        _ => (vec![0x68, 2, 0x11, 2, 0, 1, n.voice, level], [0x66, 2]),
                    },
                    Version::Second => {
                        let (on, ambient) = [(0, n.ambient), (1, 0), (1, 1)][mode.min(2)];
                        (vec![0x68, 0x17, 1, on, ambient, n.voice, level.max(1)], [0x66, 0x17])
                    }
                }
            }
            What::Tone => {
                let sub = (version == Version::First) as u8;
                (vec![0x58, sub, TONES[choice].0, 0], [0x56, sub])
            }
            _ => return Vec::new(),
        };
        // Of several wishes of one kind only the last one counts.
        self.queue.retain(|q| q[0] != order[0] && q[..] != question);
        self.queue.push_front(question.to_vec());
        self.queue.push_front(order);
        self.next().into_iter().collect()
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        if let Some(content) = &self.out {
            self.repeats += 1;
            // A question may be repeated, with the same number. A switch is not: who knows what was switched since.
            if self.repeats <= 3 && !is_order(content) {
                return vec![pack(TABLE_1, self.number, content)];
            }
            (self.out, self.repeats) = (None, 0);
        }
        self.question();
        self.next().into_iter().collect()
    }
}

impl Sony {
    fn knows(&self) -> (bool, bool) {
        match (self.model, self.version) {
            (Some(m), Some(v)) => (m.noise[v as usize], m.tone[v as usize]),
            _ => (false, false),
        }
    }

    /// Queues everything this model can be asked.
    fn question(&mut self) {
        let mut questions: Vec<[u8; 2]> = Vec::new();
        let (noise, tone) = self.knows();
        match self.version {
            None => questions.push([0, 0]),
            Some(Version::First) => {
                if self.pair { questions.extend([[0x10, 1], [0x10, 2]]) } else { questions.push([0x10, 0]) }
                questions.extend(noise.then_some([0x66, 2]));
                questions.extend(tone.then_some([0x56, 1]));
            }
            Some(Version::Second) => {
                if self.pair {
                    // There are two questions for each. Once one is answered, the other isn't asked any more.
                    questions.extend([9, 1].into_iter().filter(|k| self.pair_kind.is_none_or(|known| known == *k)).map(|k| [0x22, k]));
                    questions.extend([10, 2].into_iter().filter(|k| self.case_kind.is_none_or(|known| known == *k)).map(|k| [0x22, k]));
                } else {
                    questions.push([0x22, 0]);
                }
                questions.extend(noise.then_some([0x66, 0x17]));
                questions.extend(tone.then_some([0x56, 0]));
            }
        }
        for q in questions {
            if !self.queue.iter().any(|old| old[..] == q) {
                self.queue.push_back(q.to_vec());
            }
        }
    }

    /// The next message, when nothing is waiting for its acknowledgement.
    fn next(&mut self) -> Option<Vec<u8>> {
        while self.out.is_none() {
            let content = self.queue.pop_front()?;
            if allowed(self.version, &content) {
                self.repeats = 0;
                self.out = Some(content.clone());
                return Some(pack(TABLE_1, self.number, &content));
            }
        }
        None
    }

    fn heard(&mut self, kind: u8, number: u8, content: &[u8], state: &mut State, answers: &mut Vec<Vec<u8>>) {
        match (kind, number) {
            (ACK, 0 | 1) => {
                // It carries the other number. The same one acknowledges something older.
                if self.out.is_some() && number != self.number {
                    (self.out, self.number) = (None, number);
                    answers.extend(self.next());
                }
            }
            (TABLE_1 | TABLE_2, 0 | 1) => {
                answers.push(pack(ACK, 1 - number, &[]));
                if kind == TABLE_1 {
                    self.content(content, state);
                    if self.version.is_some() {
                        answers.extend(self.next());
                    }
                }
            }
            _ => {}
        }
    }

    fn content(&mut self, p: &[u8], state: &mut State) {
        let Some(version) = self.version else {
            let (version, service) = match (p.first(), p.len()) {
                (Some(1), 4) => (Version::First, SERVICE_1),
                (Some(1), 8) => (Version::Second, SERVICE_2),
                _ => return,
            };
            if self.offered.is_empty() || self.offered.contains(&service) {
                self.version = Some(version);
                if let Some(m) = self.model {
                    state.model = Some(format!("Sony {}", m.name));
                }
                self.question();
            }
            return;
        };
        let (noise, tone) = self.knows();
        match (version, p) {
            (Version::First, [0x11 | 0x13, 0, level, charging, ..]) if !self.pair => state.whole = charge(*level, *charging),
            (Version::Second, [0x23 | 0x25, 0, level, charging, ..]) if !self.pair => state.whole = charge(*level, *charging),
            (Version::First, [0x11 | 0x13, kind @ 1, left, left_charging, right, right_charging, ..])
            | (Version::Second, [0x23 | 0x25, kind @ (1 | 9), left, left_charging, right, right_charging, ..])
                if self.pair =>
            {
                self.pair_kind = Some(*kind);
                // 0 is an earphone that says nothing, not an empty one.
                state.left = charge(*left, *left_charging).filter(|c| c.percent > 0);
                state.right = charge(*right, *right_charging).filter(|c| c.percent > 0);
            }
            // The case can only be heard with an earphone inside, so what it said last stays.
            (Version::First, [0x11 | 0x13, kind @ 2, level, charging, ..]) | (Version::Second, [0x23 | 0x25, kind @ (2 | 10), level, charging, ..]) if self.pair => {
                self.case_kind = Some(*kind);
                if *level > 0 {
                    state.case = charge(*level, *charging);
                }
            }
            (Version::First, [0x67 | 0x69, 2, on @ (0 | 1 | 0x10 | 0x11), 2, kind @ 0..=2, 1, voice @ (0 | 1), level @ 0..=20]) if noise && !(*on > 0 && *kind == 0 && *level == 0) => {
                let now = match (on, kind) {
                    (0, _) => Some(0),
                    (_, 2) => Some(1),
                    (_, 0) => Some(2),
                    _ => None, // Against wind; only one source switches to it.
                };
                // While it cancels noise it says 0 for both, which is not what comes back with the ambient sound.
                if *level > 0 {
                    (self.noise.level, self.noise.voice) = (*level, *voice);
                }
                self.show_noise(now, state);
            }
            (Version::Second, [0x67 | 0x69, 0x17, 1, on @ (0 | 1), ambient @ (0 | 1), voice @ (0 | 1), level @ 0..=20]) if noise => {
                self.noise = Noise { ambient: *ambient, voice: *voice, level: if *level > 0 { *level } else { self.noise.level } };
                self.show_noise(Some(if *on == 0 { 0 } else { 1 + *ambient as usize }), state);
            }
            // The same message with an unknown value or another length. All zeros is how the WH-1000XM6 says "ask me differently".
            (Version::First, [0x67 | 0x69, 2, ..]) | (Version::Second, [0x67 | 0x69, 0x17, 1, ..]) => {
                forget(state, What::Noise);
                forget(state, What::Ambient);
            }
            // Six bands: headphones with ten have other presets.
            (_, [0x57 | 0x59, sub, preset, 6, _, _, _, _, _, _]) if tone && *sub == (version == Version::First) as u8 => {
                let choices = tones(version);
                let now = choices.iter().position(|(number, _)| number == preset);
                self.show(state, What::Tone, choices.iter().map(|(_, name)| *name).collect(), now);
            }
            (_, [0x57 | 0x59, sub, ..]) if *sub == (version == Version::First) as u8 => forget(state, What::Tone),
            _ => {}
        }
    }

    fn show_noise(&mut self, now: Option<usize>, state: &mut State) {
        self.show(state, What::Noise, MODES.to_vec(), now);
        let level = (self.noise.level as usize).checked_sub(1);
        self.show(state, What::Ambient, LEVELS.to_vec(), level);
    }

    fn show(&mut self, state: &mut State, what: What, choices: Vec<&'static str>, now: Option<usize>) {
        if !self.seen.contains(&what) {
            self.seen.push(what);
        }
        match state.controls.binary_search_by_key(&what, |c| c.what) {
            Ok(i) => state.controls[i] = Control { what, choices, now },
            Err(i) => state.controls.insert(i, Control { what, choices, now }),
        }
    }
}

fn forget(state: &mut State, what: What) {
    if let Some(c) = state.controls.iter_mut().find(|c| c.what == what) {
        c.now = None;
    }
}

fn tones(version: Version) -> &'static [(u8, &'static str)] {
    if version == Version::First { &TONES[..9] } else { &TONES }
}

fn charge(percent: u8, charging: u8) -> Option<Charge> {
    (percent <= 100).then_some(Charge { percent, charging: charging == 1 })
}

fn is_order(content: &[u8]) -> bool {
    matches!(content[0], 0x58 | 0x68)
}

/// The last look before anything is sent: the same number can be harmless in one version and harmful in the other.
fn allowed(version: Option<Version>, content: &[u8]) -> bool {
    match version {
        None => content == [0, 0],
        Some(Version::First) => matches!(content, [0x10, 0..=2] | [0x66, 2] | [0x56, 1] | [0x68, 2, 0 | 0x11, 2, 0 | 2, 1, 0 | 1, 0..=20] | [0x58, 1, 0 | 0x10..=0x17, 0]),
        Some(Version::Second) => {
            matches!(content, [0x22, 0 | 1 | 2 | 9 | 10] | [0x66, 0x17] | [0x56, 0] | [0x68, 0x17, 1, 0 | 1, 0 | 1, 0 | 1, 1..=20] | [0x58, 0, 0 | 0x10..=0x17 | 0xa0, 0])
        }
    }
}

// These two are adapted from sony-control (MIT, see CREDITS.md).

/// Kind, number, length in 4 bytes, content and the sum of all that; start, end and the escape sign are masked inside.
fn pack(kind: u8, number: u8, content: &[u8]) -> Vec<u8> {
    let mut plain = vec![kind, number];
    plain.extend((content.len() as u32).to_be_bytes());
    plain.extend_from_slice(content);
    plain.push(sum(&plain));
    let mut m = vec![START];
    for b in plain {
        match b {
            START | END | ESCAPE => m.extend([ESCAPE, b - 0x10]),
            _ => m.push(b),
        }
    }
    m.push(END);
    m
}

fn unpack(escaped: &[u8]) -> Option<(u8, u8, Vec<u8>)> {
    let mut plain = Vec::with_capacity(escaped.len());
    let mut bytes = escaped.iter();
    while let Some(b) = bytes.next() {
        plain.push(match *b {
            ESCAPE => bytes.next().filter(|b| (END - 0x10..=START - 0x10).contains(*b))? + 0x10,
            b => b,
        });
    }
    let (check, plain) = plain.split_last()?;
    let [kind, number, a, b, c, d, content @ ..] = plain else { return None };
    (sum(plain) == *check && u32::from_be_bytes([*a, *b, *c, *d]) as usize == content.len()).then(|| (*kind, *number, content.to_vec()))
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |a, b| a.wrapping_add(*b))
}

#[cfg(test)]
#[path = "sony_tests.rs"]
mod tests;
