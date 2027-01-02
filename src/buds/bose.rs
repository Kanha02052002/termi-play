//! Bose headphones and earphones (BMAP). Each message is a block, a function in it, what to do, a length and the contents.
//! There is no checksum. They are first asked which model they are, and then what they have; what they refuse isn't shown.
//! They never say whether they are charging.
use super::{Charge, Control, State, Talk, What};
use std::collections::VecDeque;
use std::sync::LazyLock;

const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;
/// The earbuds of 2024 speak another language, which isn't known well enough.
const OTHER: u128 = 0x5550f4bf_c9c6_4375_ab7d_8e5bb1173048;

// What to do. SET (0) needs Bose's servers and is never sent.
const GET: u8 = 1;
const SET_GET: u8 = 2;
const STATUS: u8 = 3;
const ERROR: u8 = 4;
const START: u8 = 5;
const RESULT: u8 = 6;
/// "I am at it": the only answer of some to a switch of the mode.
const PROCESSING: u8 = 7;

// Block and function.
const HELLO: u16 = 0x0001;
const PRODUCT: u16 = 0x0003;
const LEVEL: u16 = 0x0105;
const OLD_NOISE: u16 = 0x0106;
const TONE: u16 = 0x0107;
const TWO: u16 = 0x010a;
const IN_EAR: u16 = 0x0118;
const BATTERY: u16 = 0x0202;
const ALL_MODES: u16 = 0x1f01;
const MODE: u16 = 0x1f03;
const MODE_IS: u16 = 0x1f06;
const LIVE: u16 = 0x1f0a;

/// Where a model has its noise control.
#[derive(Clone, Copy, PartialEq)]
enum Noise {
    None,
    Old,
    Level,
    Modes,
    /// Modes, and the strength where `Level` has it.
    Both,
}

const MODELS: [(u16, &str, Noise); 21] = [
    (0x400c, "QuietComfort 35", Noise::Old),
    (0x4020, "QuietComfort 35 II", Noise::Old),
    (0x4024, "Noise Cancelling Headphones 700", Noise::Level),
    (0x4039, "QuietComfort 45", Noise::Modes),
    (0x4075, "QuietComfort Headphones", Noise::Modes),
    (0x4066, "QC Ultra Headphones", Noise::Modes),
    (0x4082, "QC Ultra Headphones (2nd Gen)", Noise::Modes),
    (0x4083, "QuietComfort Headphones (2nd Gen)", Noise::Modes),
    (0x402f, "QuietComfort Earbuds", Noise::Both),
    (0x4064, "QuietComfort Earbuds II", Noise::Modes),
    (0x4072, "QC Ultra Earbuds", Noise::Modes),
    (0x4062, "QC Ultra Earbuds (2nd Gen)", Noise::Modes),
    (0x4068, "Ultra Open Earbuds", Noise::None),
    (0x4089, "Ultra Open Earbuds (2nd Gen)", Noise::None),
    (0x403a, "Sport Open Earbuds", Noise::None),
    (0x4097, "Sport Open Earbuds", Noise::None),
    (0x402d, "Sport Earbuds", Noise::None),
    (0x4018, "SoundSport Free", Noise::None),
    (0x4012, "SoundSport", Noise::None),
    (0x4013, "SoundSport Pulse", Noise::None),
    (0x4014, "QuietControl 30", Noise::None),
];

/// A mode tells which word it says aloud, by this number. Its name can be anything, and the user can choose no word.
const WORDS: [&str; 37] = [
    "Own mode", "Quiet", "Aware", "Transparent", "Transparency", "Masking", "Comfort", "Commute", "Outdoor", "Workout", "Home", "Work", "Music",
    "Focus", "Relax", "Flight", "Airport", "Driving", "Training", "Gym", "Run", "Walk", "Hike", "Talk", "Call", "Whisper", "Hearing",
    "Learn", "Podcast", "Audiobook", "Calm", "Sleep", "Meditate", "Yoga", "Immersion", "Stereo", "Cinema",
];
/// More would be shown as steps of one scale.
const MODES: usize = 8;
/// The words again for the second mode with the same one, the third and so on.
static NUMBERED: LazyLock<Vec<String>> = LazyLock::new(|| (2..=MODES).flat_map(|n| WORDS.map(|w| format!("{w} {n}"))).collect());
const SWITCH: [&str; 2] = ["Off", "On"];
const STRENGTH: [&str; 11] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];
const BASS: [&str; 21] = ["-10", "-9", "-8", "-7", "-6", "-5", "-4", "-3", "-2", "-1", "0", "+1", "+2", "+3", "+4", "+5", "+6", "+7", "+8", "+9", "+10"];
/// "High", "Low", "Off" of the QC35.
const OLD: [u8; 3] = [1, 3, 0];

/// None for speakers, which have "Bose" in their name too, and for the earbuds of 2024.
pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let name = name.trim().to_lowercase();
    let rest = name.strip_prefix("le-").unwrap_or(&name).strip_prefix("bose ")?;
    let worn = rest.split(' ').any(|w| w.starts_with("qc")) || ["quietcomfort", "quiet comfort", "nc 700", "headphones", "earbuds", "soundsport", "quietcontrol"].iter().any(|k| rest.contains(k));
    let can = services.is_empty() || services.contains(&SERIAL) && !services.contains(&OTHER);
    (worn && !rest.contains("soundlink") && can).then(|| Box::new(Bose::default()) as Box<dyn Talk>)
}

fn message(id: u16, act: u8, contents: &[u8]) -> Vec<u8> {
    let [block, function] = id.to_be_bytes();
    [&[block, function, act, contents.len() as u8], contents].concat()
}

/// A question, or a step of a switch.
pub(super) struct Item {
    /// What its answer is known by.
    pub id: u16,
    /// Of a switch: which one.
    pub what: Option<What>,
    pub bytes: Vec<u8>,
    /// No answer will come, so the next one goes with it.
    pub quiet: bool,
}

/// One message at a time: the next goes out when the last was answered.
#[derive(Default)]
pub(super) struct Queue {
    next: VecDeque<Item>,
    waits: Option<Item>,
    /// What wasn't answered once. It comes last from then on, so that it holds up nothing.
    late: Vec<u16>,
    /// Steps nobody has to answer, but which can still be refused.
    quiet: Vec<u16>,
}

impl Queue {
    fn step(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Some(i) = self.next.pop_front() {
            out.push(i.bytes.clone());
            if !i.quiet {
                self.waits = Some(i);
                break;
            }
            self.quiet.push(i.id);
        }
        out
    }

    /// Ask all this, after what is left of a switch.
    pub fn start(&mut self, questions: impl IntoIterator<Item = (u16, Vec<u8>)>) -> Vec<Vec<u8>> {
        if let Some(i) = self.waits.take().filter(|i| i.what.is_none() && !self.late.contains(&i.id)) {
            self.late.push(i.id);
        }
        self.quiet.clear();
        self.next.retain(|i| i.what.is_some());
        let steps = self.next.len();
        self.next.extend(questions.into_iter().map(|(id, bytes)| Item { id, what: None, bytes, quiet: false }));
        self.next.make_contiguous()[steps..].sort_by_key(|i| self.late.contains(&i.id));
        self.step()
    }

    /// Something more to ask in this round, once.
    pub fn add(&mut self, id: u16, bytes: Vec<u8>) {
        if self.next.iter().all(|i| i.bytes != bytes) {
            self.next.push_back(Item { id, what: None, bytes, quiet: false });
        }
    }

    /// Switch `what` by these steps, before anything else, and then ask these questions, also when a step was refused.
    /// An older wish for the same is forgotten.
    pub fn switch(&mut self, what: What, steps: Vec<(u16, Vec<u8>)>, quiet: bool, questions: Vec<(u16, Vec<u8>)>) -> Vec<Vec<u8>> {
        if steps.is_empty() {
            return Vec::new();
        }
        self.next.retain(|i| i.what != Some(what));
        // A question that is under way is asked again later: its answer may come after the switch.
        if let Some(i) = self.waits.take().filter(|i| i.what.is_none()) {
            self.next.push_back(i);
        }
        self.next.retain(|i| questions.iter().all(|q| q.1 != i.bytes));
        let steps = steps.into_iter().map(|(id, bytes)| Item { id, what: Some(what), bytes, quiet });
        let questions = questions.into_iter().map(|(id, bytes)| Item { id, what: None, bytes, quiet: false });
        for i in steps.chain(questions).collect::<Vec<_>>().into_iter().rev() {
            self.next.push_front(i);
        }
        self.step()
    }

    /// Whether a refusal of this is that of a switch, not of a question.
    pub fn switching(&self, id: u16) -> bool {
        self.quiet.contains(&id) || self.waits.as_ref().is_some_and(|i| i.id == id && i.what.is_some())
    }

    /// An answer came. When a step was refused, the rest of that switch isn't sent.
    pub fn answered(&mut self, id: u16, refused: bool) -> Vec<Vec<u8>> {
        if let Some(at) = self.quiet.iter().position(|q| *q == id) {
            self.quiet.remove(at);
            if refused {
                return Vec::new();
            }
        }
        let Some(i) = self.waits.take_if(|i| i.id == id) else { return Vec::new() };
        if refused && i.what.is_some() {
            self.next.retain(|n| n.what != i.what);
        }
        self.step()
    }
}

#[derive(Default)]
struct Bose {
    message: Vec<u8>,
    queue: Queue,
    /// None until they said which model they are; then None inside for an unknown one.
    model: Option<Option<(&'static str, Noise)>>,
    old: Option<u8>,
    /// The step, 0 is the strongest; whether it is on; whether that can be switched.
    level: Option<(u8, bool, bool)>,
    /// Lowest, highest, now.
    bass: Option<[i8; 3]>,
    two: Option<bool>,
    in_ear: Option<bool>,
    modes: Vec<Mode>,
    mode: Option<u8>,
    /// Noise step, automatic, kind of space, wind block, noise cancelling.
    live: Option<[u8; 5]>,
    /// `mode` and `live` as they were before a switch of the mode, in case it is refused.
    before: Option<(Option<u8>, Option<[u8; 5]>)>,
}

#[derive(Clone, Copy)]
struct Mode {
    number: u8,
    /// Its place in `WORDS`.
    word: usize,
    /// Made or changed by the user, and stored in the headphones.
    own: bool,
}

impl Bose {
    fn noise(&self) -> Noise {
        self.model.flatten().map_or(Noise::None, |m| m.1)
    }

    fn questions(&self) -> Vec<(u16, Vec<u8>)> {
        let mut ids = vec![BATTERY];
        match self.model {
            None => ids = vec![HELLO, PRODUCT],
            Some(None) => {}
            Some(Some((_, noise))) => {
                ids.extend([TONE, TWO, IN_EAR]);
                match noise {
                    Noise::None => {}
                    Noise::Old => ids.push(OLD_NOISE),
                    Noise::Level => ids.push(LEVEL),
                    Noise::Modes => ids.extend([MODE, LIVE, ALL_MODES]),
                    Noise::Both => ids.extend([LEVEL, MODE, ALL_MODES]),
                }
            }
        }
        ids.retain(|i| *i != ALL_MODES || self.modes.is_empty());
        // The list of modes comes only when it is started. That changes nothing.
        ids.into_iter().map(|i| (i, message(i, if i == ALL_MODES { START } else { GET }, &[]))).collect()
    }

    fn controls(&self) -> Vec<Control> {
        let mut all = Vec::new();
        let mut add = |what, choices: &[&'static str], now| all.push(Control { what, choices: choices.to_vec(), now });
        match (self.noise(), self.old, self.level) {
            (Noise::Old, Some(now), _) => add(What::Noise, &["High", "Low", "Off"], OLD.iter().position(|o| *o == now)),
            (Noise::Level, _, Some((_, on, true))) => add(What::Noise, &["Noise cancelling", "Off"], Some(!on as usize)),
            (Noise::Modes | Noise::Both, ..) if !self.modes.is_empty() => {
                let name = |(at, m): (usize, &Mode)| match self.modes[..at].iter().filter(|o| o.word == m.word).count() {
                    0 => WORDS[m.word],
                    n => NUMBERED[(n - 1) * WORDS.len() + m.word].as_str(),
                };
                let words: Vec<_> = self.modes.iter().enumerate().map(name).collect();
                add(What::Noise, &words, self.modes.iter().position(|m| Some(m.number) == self.mode));
            }
            _ => {}
        }
        if let Some(step) = self.strength() {
            add(What::Strength, &STRENGTH, Some(10 - step as usize));
        }
        if let Some([low, high, now]) = self.bass {
            add(What::Bass, &BASS[(low + 10) as usize..=(high + 10) as usize], Some((now - low) as usize));
        }
        for (what, on) in [(What::InEar, self.in_ear), (What::TwoDevices, self.two)] {
            if let Some(on) = on {
                add(what, &SWITCH, Some(on as usize));
            }
        }
        all
    }

    /// The step of the noise cancelling, when changing it does something. Not in a mode of the user's own: nobody has looked
    /// whether the stored mode changes with it.
    fn strength(&self) -> Option<u8> {
        let own = self.modes.iter().find(|m| Some(m.number) == self.mode).map(|m| m.own);
        match (self.noise(), self.live, self.level) {
            (Noise::Modes, Some([step, 0, _, 0, 1]), _) if own == Some(false) => Some(step),
            (Noise::Level, _, Some((step, true, _))) => Some(step),
            (Noise::Both, _, Some((step, true, _))) if own != Some(true) => Some(step),
            _ => None,
        }
    }

    fn heard(&mut self, id: u16, act: u8, p: &[u8], state: &mut State) {
        if id == PRODUCT && self.model.is_none() && matches!(act, STATUS | ERROR) {
            let known = match p {
                [high, low, ..] if act == STATUS => MODELS.iter().find(|m| m.0 == u16::from_be_bytes([*high, *low])),
                _ => None,
            };
            self.model = Some(known.map(|m| (m.1, m.2)));
            state.model = known.map(|m| format!("Bose {}", m.1));
            let more = self.questions();
            more.into_iter().for_each(|(i, b)| self.queue.add(i, b));
            return;
        }
        // A refusal is like an answer that says nothing.
        let p = match act {
            STATUS | RESULT => p,
            ERROR => &[],
            _ => return,
        };
        if id == BATTERY {
            (state.left, state.right, state.case, state.whole) = (None, None, None, None);
            return battery(p, state);
        }
        if self.model.flatten().is_none() {
            return;
        }
        match (id, p) {
            (OLD_NOISE, _) => self.old = p.first().copied(),
            (LEVEL, [11, step @ 0..=10, flags, ..]) => self.level = Some((*step, flags & 1 == 1, flags & 2 == 0)),
            (LEVEL, _) => self.level = None,
            (TONE, _) => {
                let band = Some(p).filter(|p| p.len() % 4 == 0).unwrap_or_default();
                let band = band.chunks_exact(4).find(|b| b[3] == 0).map(|b| [b[0] as i8, b[1] as i8, b[2] as i8]);
                self.bass = band.filter(|[low, high, now]| -10 <= *low && low < high && *high <= 10 && (low..=high).contains(&now));
            }
            // On, there at all, and whether it can be turned off.
            (TWO, _) => self.two = match p {
                [b] if b & 6 == 6 => Some(b & 1 == 1),
                _ => None,
            },
            (IN_EAR, _) => self.in_ear = match p {
                [b @ 0..=1] => Some(*b == 1),
                _ => None,
            },
            (MODE, _) => {
                let now = match p {
                    [n] => Some(*n),
                    _ => None,
                };
                // What is written with the strength belongs to one mode. It is read again with the next round.
                if now.is_none() || self.mode != now {
                    self.live = None;
                }
                (self.mode, self.before) = (now, None);
            }
            (MODE_IS, [number, rest @ ..]) => {
                self.modes.retain(|m| m.number != *number);
                // Without a word it is an empty place, unless it says that there is a mode.
                if let [0, word, own, there, ..] = rest
                    && p.len() >= 44
                    && (*word > 0 || *there == 1)
                    && (*word as usize) < WORDS.len()
                    && self.modes.len() < MODES
                {
                    self.modes.push(Mode { number: *number, word: *word as usize, own: *own != 0 });
                    self.modes.sort_by_key(|m| m.number);
                }
            }
            (LIVE, _) => self.live = p.try_into().ok().filter(|l: &[u8; 5]| l[0] <= 10),
            _ => return,
        }
        state.controls = self.controls();
    }
}

/// The level, two bytes of time left, and which part it is. The oldest send the level alone.
fn battery(p: &[u8], state: &mut State) {
    let charge = |percent: u8| (percent <= 100).then_some(Charge { percent, charging: false });
    if let [only] = p {
        state.whole = charge(*only);
        return;
    }
    let parts = p.chunks_exact(4);
    if !parts.remainder().is_empty() || (0..=255).any(|n| parts.clone().filter(|c| c[3] == n).count() > 1) {
        return;
    }
    for c in parts {
        match c[3] {
            0 => state.whole = charge(c[0]),
            1 => state.right = charge(c[0]),
            2 => state.left = charge(c[0]),
            3 => state.case = charge(c[0]),
            // 4 is both earphones together.
            _ => {}
        }
    }
}

impl Talk for Bose {
    fn services(&self) -> Vec<u128> {
        vec![SERIAL]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for b in bytes {
            self.message.push(*b);
            if self.message.len() < 4 || self.message.len() < 4 + self.message[3] as usize {
                continue;
            }
            let m = std::mem::take(&mut self.message);
            // The upper half of the third byte is a port.
            let (id, act) = (u16::from_be_bytes([m[0], m[1]]), m[2] & 15);
            // A refused switch leaves everything as it was.
            if act == ERROR && self.queue.switching(id) {
                if let Some(before) = self.before.take_if(|_| id == MODE) {
                    (self.mode, self.live) = before;
                }
            } else {
                self.heard(id, act, &m[4..], state);
            }
            if matches!(act, STATUS | ERROR | RESULT | PROCESSING) {
                out.extend(self.queue.answered(id, act == ERROR));
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, _state: &State) -> Vec<Vec<u8>> {
        let Some(c) = self.controls().into_iter().find(|c| c.what == what && choice < c.choices.len()) else { return Vec::new() };
        let n = choice as u8;
        let (id, act, contents) = match (what, self.noise()) {
            (What::Noise, Noise::Old) => (OLD_NOISE, SET_GET, vec![OLD[choice]]),
            (What::Noise, Noise::Level) => (LEVEL, SET_GET, vec![self.level.map_or(0, |l| l.0), 1 - n]),
            // The second byte is a voice that says it.
            (What::Noise, _) => (MODE, START, vec![self.modes[choice].number, 0]),
            (What::Strength, Noise::Modes) => {
                let Some([_, auto, space, wind, on]) = self.live else { return Vec::new() };
                (LIVE, SET_GET, vec![10 - n, auto, space, wind, on])
            }
            (What::Strength, _) => (LEVEL, SET_GET, vec![10 - n, 1]),
            (What::Bass, _) => (TONE, SET_GET, vec![c.choices[choice].parse::<i8>().unwrap_or(0) as u8, 0]),
            (What::TwoDevices, _) => (TWO, SET_GET, vec![n]),
            (What::InEar, _) => (IN_EAR, SET_GET, vec![n]),
            _ => return Vec::new(),
        };
        let mut steps = vec![(id, message(id, act, &contents))];
        let mut questions = vec![(id, message(id, GET, &[]))];
        if id == MODE {
            self.before.get_or_insert((self.mode, self.live));
            (self.mode, self.live) = (None, None);
            if self.noise() == Noise::Modes {
                questions.push((LIVE, message(LIVE, GET, &[])));
            }
        }
        // Turning it on brings a stored strength, whatever was sent. Only the second one brings back the user's.
        if what == What::Noise && id == LEVEL && n == 0 && self.level.is_some_and(|l| !l.1) {
            steps.push(steps[0].clone());
        }
        // Headphones 700 do what they are told, but don't answer.
        self.queue.switch(what, steps, self.noise() == Noise::Level, questions)
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let all = self.questions();
        self.queue.start(all)
    }
}

#[cfg(test)]
#[path = "bose_tests.rs"]
mod tests;
