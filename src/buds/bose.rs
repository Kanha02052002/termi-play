//! Bose headphones and earphones (BMAP). Each message is a block, a function in it, what to do, a length and the contents.
//! There is no checksum. They are first asked which model they are, and then what they have; what they refuse isn't shown.
//! They never say whether they are charging.
use super::{Charge, Control, State, Talk, What};
use std::collections::VecDeque;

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

/// A mode tells which word it says aloud, by this number less one. Its name can be anything.
const WORDS: [&str; 36] = [
    "Quiet", "Aware", "Transparent", "Transparency", "Masking", "Comfort", "Commute", "Outdoor", "Workout", "Home", "Work", "Music",
    "Focus", "Relax", "Flight", "Airport", "Driving", "Training", "Gym", "Run", "Walk", "Hike", "Talk", "Call", "Whisper", "Hearing",
    "Learn", "Podcast", "Audiobook", "Calm", "Sleep", "Meditate", "Yoga", "Immersion", "Stereo", "Cinema",
];
/// More would be shown as steps of one scale.
const MODES: usize = 8;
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
}

/// One message at a time: the next goes out when the last was answered.
#[derive(Default)]
pub(super) struct Queue {
    next: VecDeque<Item>,
    waits: Option<Item>,
    /// What wasn't answered once. It comes last from then on, so that it holds up nothing.
    late: Vec<u16>,
}

impl Queue {
    fn step(&mut self) -> Vec<Vec<u8>> {
        self.waits = self.next.pop_front();
        self.waits.iter().map(|i| i.bytes.clone()).collect()
    }

    /// Ask all this, after what is left of a switch.
    pub fn start(&mut self, questions: impl IntoIterator<Item = (u16, Vec<u8>)>) -> Vec<Vec<u8>> {
        if let Some(i) = self.waits.take().filter(|i| i.what.is_none() && !self.late.contains(&i.id)) {
            self.late.push(i.id);
        }
        self.next.retain(|i| i.what.is_some());
        let steps = self.next.len();
        self.next.extend(questions.into_iter().map(|(id, bytes)| Item { id, what: None, bytes }));
        self.next.make_contiguous()[steps..].sort_by_key(|i| self.late.contains(&i.id));
        self.step()
    }

    /// Something more to ask in this round, once.
    pub fn add(&mut self, id: u16, bytes: Vec<u8>) {
        if self.next.iter().all(|i| i.bytes != bytes) {
            self.next.push_back(Item { id, what: None, bytes });
        }
    }

    /// Switch `what` by these steps, before anything else. An older wish for the same is forgotten.
    pub fn switch(&mut self, what: What, steps: Vec<(u16, Vec<u8>)>) -> Vec<Vec<u8>> {
        if steps.is_empty() {
            return Vec::new();
        }
        self.next.retain(|i| i.what != Some(what));
        // A question that is under way is asked again later: its answer may come after the switch.
        if let Some(i) = self.waits.take().filter(|i| i.what.is_none()) {
            self.next.push_back(i);
        }
        for (id, bytes) in steps.into_iter().rev() {
            self.next.push_front(Item { id, what: Some(what), bytes });
        }
        self.step()
    }

    /// An answer came. When a step was refused, the rest of that switch isn't sent.
    pub fn answered(&mut self, id: u16, refused: bool) -> Vec<Vec<u8>> {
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
    /// The number of each mode, and its word.
    modes: Vec<(u8, &'static str)>,
    mode: Option<u8>,
    /// Noise step, automatic, kind of space, wind block, noise cancelling.
    live: Option<[u8; 5]>,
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
                let words: Vec<_> = self.modes.iter().map(|m| m.1).collect();
                add(What::Noise, &words, self.modes.iter().position(|m| Some(m.0) == self.mode));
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

    /// The step of the noise cancelling, when changing it does something.
    fn strength(&self) -> Option<u8> {
        match (self.noise(), self.live, self.level) {
            (Noise::Modes, Some([step, 0, _, 0, 1]), _) | (Noise::Level | Noise::Both, _, Some((step, true, _))) => Some(step),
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
        if !matches!(act, STATUS | RESULT) {
            return;
        }
        if id == BATTERY {
            return battery(p, state);
        }
        if self.model.flatten().is_none() {
            return;
        }
        match (id, p) {
            (OLD_NOISE, [now, ..]) => self.old = Some(*now),
            (LEVEL, [11, step @ 0..=10, flags, ..]) => self.level = Some((*step, flags & 1 == 1, flags & 2 == 0)),
            (TONE, _) if p.len() % 4 == 0 => {
                let band = p.chunks_exact(4).find(|b| b[3] == 0).map(|b| [b[0] as i8, b[1] as i8, b[2] as i8]);
                self.bass = band.filter(|[low, high, now]| -10 <= *low && low < high && *high <= 10 && (low..=high).contains(&now));
            }
            // On, there at all, and whether it can be turned off.
            (TWO, [b]) => self.two = (b & 6 == 6).then_some(b & 1 == 1),
            (IN_EAR, [b @ 0..=1]) => self.in_ear = Some(*b == 1),
            (MODE, [n]) => {
                // What is written with the strength belongs to one mode. It is read again with the next round.
                if self.mode.replace(*n) != Some(*n) {
                    self.live = None;
                }
            }
            (MODE_IS, [n, 0, word, ..]) if p.len() >= 44 => {
                self.modes.retain(|m| m.0 != *n);
                if let Some(w) = (*word as usize).checked_sub(1).and_then(|w| WORDS.get(w)).filter(|_| self.modes.len() < MODES) {
                    self.modes.push((*n, w));
                    self.modes.sort_by_key(|m| m.0);
                }
            }
            (LIVE, [step, a, b, c, d]) => self.live = (*step <= 10).then_some([*step, *a, *b, *c, *d]),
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
            self.heard(id, act, &m[4..], state);
            if matches!(act, STATUS | ERROR | RESULT) {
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
            (What::Noise, _) => (MODE, START, vec![self.modes[choice].0, 0]),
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
        self.queue.switch(what, vec![(id, message(id, act, &contents))])
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let all = self.questions();
        self.queue.start(all)
    }
}

#[cfg(test)]
#[path = "bose_tests.rs"]
mod tests;
