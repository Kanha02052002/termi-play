//! Airoha's language (RACE): 05, kind, length, number, value; lengths and numbers with the low byte first. 5A asks, 5B
//! answers, 5D tells. Only one earphone has the connection; what the other one is to hear is passed on by the first.
//! The numbers that matter are each brand's own, so a model has to be known by name.
use super::super::{State, Talk, What};
use super::{Cut, LONGEST, ON_OFF, Pieces, hide, known, once, percent, said, show, wanted};

pub const RACE: u128 = 0x00000000_0000_0000_0099_aabbccddeeff;

fn frame(number: u16, value: &[u8]) -> Vec<u8> {
    let mut f = vec![5, 0x5a];
    f.extend((value.len() as u16 + 2).to_le_bytes());
    f.extend(number.to_le_bytes());
    f.extend(value);
    f
}

fn cut(b: &[u8]) -> Cut {
    match *b {
        // 15 is the same, passed on.
        [5 | 0x15, 0x5b..=0x5d, low, high, ..] => match u16::from_le_bytes([low, high]) as usize {
            n @ 2..LONGEST => Cut::Whole(4 + n),
            _ => Cut::Skip(1),
        },
        [5 | 0x15] | [5 | 0x15, 0x5b..=0x5d] | [5 | 0x15, 0x5b..=0x5d, _] => Cut::Wait,
        _ => Cut::Skip(1),
    }
}

/// Kind, number and value of a whole message.
fn parts(f: &[u8]) -> Option<(u8, u16, &[u8])> {
    match f {
        [5 | 0x15, kind, _, _, low, high, value @ ..] => Some((*kind, u16::from_le_bytes([*low, *high]), value)),
        _ => None,
    }
}

const BATTERY: u16 = 0x0cd6;
const ANSWER: u8 = 0x5b;
const TELLS: u8 = 0x5d;

// boAt

const OTHERS: u16 = 0x0d00;
const PASS_ON: u16 = 0x0d01;
const NOISE: u16 = 0x0e06;
const MODULE: u16 = 0x0901;
const KEY: u16 = 0x1101;
const SWITCH: u16 = 0x0320;
const SWITCHED: u16 = 0x0321;

#[derive(Clone, Copy, PartialEq)]
enum Has {
    /// Everything was tried on this model by the author of the notes.
    Tried,
    /// Noise cancelling and boAt's switches, as boAt's app uses them.
    Switches,
    Noise,
    Nothing,
}

const BOAT: &[(&str, Has)] = &[
    ("Nirvana Lucid", Has::Tried),
    ("Nirvana Space", Has::Switches),
    ("Airdopes Flex 454 ANC", Has::Switches),
    ("Nirvana 525ANC", Has::Noise),
    ("Rockerz 255 Pro+", Has::Nothing),
    ("Rockerz 330 Pro", Has::Nothing),
    ("Rockerz 333", Has::Nothing),
    ("Rockerz 333 Pro", Has::Nothing),
];

const STRENGTH: &[(&str, u8)] = &[("Light", 1), ("Medium", 2), ("Strong", 3)];

struct Boat {
    model: &'static str,
    has: Has,
    pieces: Pieces,
    /// What the earphone with the connection has, and the other one.
    percents: [Option<u8>; 2],
    /// For the other earphone, as soon as its number is known. It changes, so it is asked each time.
    waiting: Option<Vec<u8>>,
    /// It was asked for that number. What they say without that is not answered.
    asked: bool,
}

impl Boat {
    fn noise(&mut self, value: &[u8]) -> Vec<Vec<u8>> {
        let message = frame(NOISE, value);
        self.waiting = Some(message.clone());
        self.asked = true;
        vec![message, frame(OTHERS, &[]), frame(MODULE, &[5, 0])]
    }

    /// Which side is which they don't say. So it is one battery: the lower of the two.
    fn battery(&mut self, other: usize, value: &[u8], state: &mut State) {
        let &[0, role, left] = value else { return };
        if other == 1 || role == 0 {
            self.percents[other] = percent(left, false).map(|c| c.percent);
            self.told(state);
        }
    }

    fn told(&self, state: &mut State) {
        state.model = Some(format!("boAt {}", self.model));
        state.whole = self.percents.iter().flatten().min().and_then(|p| percent(*p, false));
    }

    fn filter(&self, filter: u8, state: &mut State) {
        let tried = self.has == Has::Tried;
        let now = match filter {
            0 => Some(0),
            1..=4 => Some(1),
            0x0a if tried => Some(2),
            _ => None,
        };
        let mut choices = vec!["Off", "Noise cancelling"];
        if tried {
            choices.push("Transparency");
        }
        show(state, What::Noise, choices, now);
        if tried && now == Some(1) {
            said(state, What::Strength, STRENGTH, 3, filter);
        } else {
            hide(state, What::Strength);
        }
    }
}

impl Talk for Boat {
    fn services(&self) -> Vec<u128> {
        vec![RACE]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for f in self.pieces.add(bytes, cut) {
            match parts(&f) {
                Some((TELLS, BATTERY, value)) => self.battery(0, value, state),
                Some((TELLS, PASS_ON, [5, _, inner @ ..])) => {
                    if let Some((TELLS, BATTERY, value)) = parts(inner) {
                        self.battery(1, value, state);
                    }
                }
                Some((_, OTHERS, [0, rest @ ..])) => {
                    // Pairs of kind and number, from the first byte on; 5 is the other earphone.
                    let other = rest.get(1..).and_then(|r| r.chunks_exact(2).find(|p| p[0] == 5)).map(|p| p[1]);
                    if let Some(other) = other {
                        let battery = std::mem::take(&mut self.asked).then(|| frame(BATTERY, &[0]));
                        for message in self.waiting.take().into_iter().chain(battery) {
                            once(&mut out, frame(PASS_ON, &[&[5, other], &message[..]].concat()));
                        }
                    } else {
                        self.waiting = None;
                        self.percents[1] = None;
                        self.told(state);
                    }
                }
                Some((ANSWER, MODULE, &[5, 0, 0, filter, ..])) if self.has != Has::Nothing => self.filter(filter, state),
                Some((ANSWER, MODULE, &[6, 0, 0, on, ..])) if self.has != Has::Nothing => said(state, What::LowDelay, ON_OFF, 2, on),
                Some((ANSWER, SWITCHED, &[which @ (0 | 1), on])) if matches!(self.has, Has::Tried | Has::Switches) => {
                    let what = if which == 0 { What::InEar } else { What::TwoDevices };
                    // 2 means that they don't have it.
                    if on == 2 { hide(state, what) } else { said(state, what, ON_OFF, 2, on) }
                }
                _ => {}
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let Some(control) = state.controls.iter().find(|c| c.what == what) else { return Vec::new() };
        let Some(word) = control.choices.get(choice) else { return Vec::new() };
        let on = (*word == "On") as u8;
        match what {
            What::Noise => match *word {
                "Off" => self.noise(&[0, 0x0b]),
                "Noise cancelling" => self.noise(&[0, 0x0a, 3, 1]),
                // Only this one. With 5 to 7, which other models use, the Lucid restarts.
                "Transparency" if self.has == Has::Tried => self.noise(&[0, 0x0a, 0x0a, 4]),
                _ => Vec::new(),
            },
            What::Strength => match wanted(state, what, choice, STRENGTH) {
                Some(level) if self.has == Has::Tried => self.noise(&[0, 0x0a, level, 1]),
                _ => Vec::new(),
            },
            What::LowDelay => vec![frame(KEY, &[0xa5 - on, 0]), frame(MODULE, &[6, 0])],
            What::InEar => vec![frame(SWITCH, &[0, on]), frame(SWITCHED, &[0])],
            What::TwoDevices => vec![frame(SWITCH, &[1, on]), frame(SWITCHED, &[1])],
            _ => Vec::new(),
        }
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        self.asked = true;
        let mut out = vec![frame(BATTERY, &[0]), frame(OTHERS, &[])];
        if self.has != Has::Nothing {
            out.extend([frame(MODULE, &[5, 0]), frame(MODULE, &[6, 0])]);
        }
        if matches!(self.has, Has::Tried | Has::Switches) {
            out.extend([frame(SWITCHED, &[0]), frame(SWITCHED, &[1])]);
        }
        out
    }
}

// Technics

const MODEL: u16 = 0;
const SOUNDS: u16 = 10;
const SET_SOUNDS: u16 = 11;
const DELAY: u16 = 58;
const SET_DELAY: u16 = 59;
const CASE: u16 = 64;
const SIDE: u16 = 0x0cd4;

const TECHNICS: &[&str] = &["EAH-AZ100", "EAH-AZ80", "EAH-AZ60", "EAH-AZ60M2", "EAH-AZ40", "EAH-AZ40M2", "EAH-AZ70W", "EAH-A800", "EAH-A1000"];
const DELAYS: &[(&str, u8)] = &[("Automatic", 0), ("Steady sound", 1), ("Low delay", 2)];
const MODES: &[(&str, u8)] = &[("Off", 0), ("Noise cancelling", 1), ("Transparency", 2)];
const LEVELS: &[(&str, u8)] = &[("25 %", 25), ("50 %", 50), ("75 %", 75), ("100 %", 100)];

#[derive(Default)]
struct Technics {
    model: &'static str,
    pieces: Pieces,
    /// The number of a Technics model was heard. Before that nothing else is asked: the numbers of the questions mean
    /// other things on other earphones with this chip.
    sure: bool,
    /// Whether the earphone with the connection is the right one.
    right: Option<bool>,
    /// Mode, strength of the noise cancelling, and how much of the surroundings. They are only written together.
    sounds: Option<[u8; 3]>,
}

impl Technics {
    fn headphones(&self) -> bool {
        matches!(self.model, "EAH-A800" | "EAH-A1000")
    }

    fn questions(&self) -> Vec<Vec<u8>> {
        let mut out = match self.headphones() {
            true => vec![frame(BATTERY, &[0])],
            false => vec![frame(SIDE, &[]), frame(BATTERY, &[0]), frame(BATTERY, &[1]), frame(CASE, &[])],
        };
        out.push(frame(DELAY, &[]));
        // The AZ40 has no noise cancelling, and says the rest in another way.
        if self.model != "EAH-AZ40" {
            out.push(frame(SOUNDS, &[]));
        }
        out
    }

    fn hear(&mut self, kind: u8, number: u16, value: &[u8], state: &mut State) {
        match (kind, number, value) {
            (ANSWER, SIDE, &[0, side]) => {
                let right = match side {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                };
                if right != self.right {
                    (state.left, state.right) = (None, None);
                }
                self.right = right;
            }
            (TELLS, BATTERY, &[well, role @ (0 | 1), left]) => {
                let left = if well == 0 { percent(left, false) } else { None };
                match self.right {
                    _ if self.headphones() => {
                        if role == 0 {
                            state.whole = left;
                        }
                    }
                    Some(right) if right == (role == 0) => state.right = left,
                    Some(_) => state.left = left,
                    None => {}
                }
            }
            (ANSWER, CASE, &[well, ref left @ ..]) if !self.headphones() => state.case = if well == 0 { left.first().and_then(|p| percent(*p, false)) } else { None },
            (ANSWER, DELAY, &[0, mode]) => said(state, What::LowDelay, DELAYS, 3, mode),
            (ANSWER, SOUNDS, &[0, mode, strength, ambient, ..]) if self.model != "EAH-AZ40" => {
                // Their own app never writes 0, but 1.
                self.sounds = (strength <= 100 && ambient <= 100).then_some([mode, strength.max(1), ambient.max(1)]);
                said(state, What::Noise, MODES, 3, mode);
                // The levels are written together with the mode, so they can't be changed while that is unknown.
                if mode > 2 || self.sounds.is_none() {
                    hide(state, What::Strength);
                    hide(state, What::Ambient);
                } else if self.model != "EAH-AZ40M2" {
                    said(state, What::Strength, LEVELS, 4, strength);
                    said(state, What::Ambient, LEVELS, 4, ambient);
                }
            }
            _ => {}
        }
    }
}

impl Talk for Technics {
    fn services(&self) -> Vec<u128> {
        vec![RACE]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        vec![frame(MODEL, &[])]
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for f in self.pieces.add(bytes, cut) {
            let Some((kind, number, value)) = parts(&f) else { continue };
            if self.sure {
                self.hear(kind, number, value, state);
            } else if let (ANSWER, MODEL, [0, 0x10 | 0x13 | 0x14 | 0x41 | 0x42 | 0x50..=0x53 | 0x60..=0x63 | 0x70..=0x73 | 0x80..=0x83 | 0x90..=0x93 | 0xa0..=0xa3 | 0xc0..=0xc2, 0, ..]) = (kind, number, value) {
                self.sure = true;
                state.model = Some(format!("Technics {}", self.model));
                out = self.questions();
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let table = match what {
            What::LowDelay => DELAYS,
            What::Noise => MODES,
            What::Strength | What::Ambient => LEVELS,
            _ => return Vec::new(),
        };
        let Some(value) = wanted(state, what, choice, table) else { return Vec::new() };
        if what == What::LowDelay {
            return vec![frame(SET_DELAY, &[value]), frame(DELAY, &[])];
        }
        let Some(mut sounds) = self.sounds else { return Vec::new() };
        sounds[match what {
            What::Noise => 0,
            What::Strength => 1,
            _ => 2,
        }] = value;
        vec![frame(SET_SOUNDS, &sounds), frame(SOUNDS, &[])]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        if self.sure { self.questions() } else { self.hello() }
    }
}

pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    if let Some(model) = known(name, "boAt", &BOAT.iter().map(|m| m.0).collect::<Vec<_>>()) {
        let has = BOAT.iter().find(|m| m.0 == model)?.1;
        return Some(Box::new(Boat { model, has, pieces: Pieces::default(), percents: [None; 2], waiting: None, asked: false }));
    }
    let model = TECHNICS.iter().find(|m| known(name, "Technics", TECHNICS) == Some(**m))?;
    Some(Box::new(Technics { model, ..Default::default() }))
}

#[cfg(test)]
#[path = "race_tests.rs"]
mod tests;
