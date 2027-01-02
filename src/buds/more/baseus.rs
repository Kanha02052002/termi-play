//! Baseus. Most models send a start byte (BA to them, AA back), a number and a value, with no length and no checksum: how
//! long a message is has to be known for each number. The BP1 Ultra has the same numbers in a frame with both.
//! What they answer to a change only says that it was heard, so they are asked afterwards.
use super::super::{State, Talk, What};
use super::{Cut, ON_OFF, Pieces, SERIAL, hide, known, percent, said, wanted};

const STATUS: u8 = 1;
const BATTERY: u8 = 2;
const GAME: u8 = 0x23;
const IN_EAR: u8 = 0x25;
const CASE: u8 = 0x27;
const TONE: u8 = 0x30;
const NOISE: u8 = 0x33;
const BASS: u8 = 0x53;

/// How long the values are, for everything that was seen from them.
const LENGTHS: &[(u8, usize)] = &[
    (BATTERY, 4), (0x10, 1), (0x12, 13), (0x19, 5), (0x21, 3), (0x22, 1), (GAME, 1), (0x24, 1), (IN_EAR, 1), (0x26, 1), (CASE, 2), (TONE, 1), (0x31, 1), (0x32, 2), (NOISE, 2), (0x34, 1), (0x35, 1), (0x36, 1), (0x42, 1), (0x43, 1), (BASS, 1),
    (0x54, 1), (0x80, 7),
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Pro,
    /// BC1 and MC1: no noise cancelling, and all there is to know comes after one question.
    Open,
    Ultra,
}

const MODELS: &[(&str, Kind)] = &[("Bass BP1 Pro", Kind::Pro), ("Bass BP1 Ultra", Kind::Ultra), ("Bass BC1", Kind::Open), ("Bowie MC1", Kind::Open)];
const MODES: &[(&str, u8)] = &[("Off", 0), ("Noise cancelling", 1), ("Transparency", 2)];
const PRO_STRENGTH: &[(&str, u8)] = &[("Adaptive", 0x68), ("25 %", 25), ("50 %", 50), ("75 %", 75), ("100 %", 100)];
const ULTRA_STRENGTH: &[(&str, u8)] =
    &[("Adaptive", 0x68), ("Level 1", 1), ("Level 2", 2), ("Level 3", 3), ("Level 4", 4), ("Level 5", 5), ("Indoor", 0x65), ("Outdoor", 0x66), ("Commute", 0x67), ("Travel", 0x6c)];
const AMBIENT: &[(&str, u8)] = &[("Full", 1), ("Voices", 2)];
const ULTRA_BASS: &[(&str, u8)] = &[("Off", 0), ("Light", 1), ("Medium", 2), ("Strong", 3)];
const TONES: &[(&str, u8)] = &[("Balanced", 0), ("Strong bass", 1), ("Podcast", 0x10), ("Clear treble", 9)];

/// The BP1 Ultra doesn't keep its curves; their own app sends these. Eight times: frequency, gain, width, kind of filter.
type Curve = [[u16; 4]; 8];
const CURVES: [Curve; 4] = [
    [[4200, 70, 10, 1], [12000, 280, 10, 1], [126, 70, 10, 1], [320, 18, 6, 1], [2600, 310, 8, 1], [620, 105, 10, 1], [6000, 180, 16, 1], [1560, 142, 10, 1]],
    [[4200, 70, 10, 1], [12000, 280, 10, 1], [76, 170, 8, 1], [220, 18, 4, 1], [2600, 310, 8, 1], [620, 85, 8, 1], [6000, 180, 16, 1], [1560, 142, 10, 1]],
    [[4200, 90, 10, 1], [12000, 200, 18, 1], [80, 120, 8, 4], [320, 38, 6, 1], [2200, 300, 8, 1], [620, 105, 10, 1], [6000, 180, 16, 1], [1260, 142, 10, 1]],
    [[4200, 70, 10, 1], [12000, 290, 10, 1], [126, 70, 10, 1], [320, 20, 6, 1], [2400, 320, 8, 1], [620, 105, 10, 1], [6000, 200, 12, 1], [1360, 142, 10, 1]],
];

fn checksum(bytes: &[u8]) -> [u8; 2] {
    let sum = bytes.iter().fold(0xffffu16, |sum, b| (0..8).fold(sum ^ *b as u16, |s, _| if s & 1 == 1 { s >> 1 ^ 0xa001 } else { s >> 1 }));
    sum.to_be_bytes()
}

/// For the BP1 Ultra: 1 asks, 3 changes.
fn framed(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut f = vec![0x78, 0x9c, 0, body.len() as u8 + 9, 2, kind, body.len() as u8];
    f.extend(body);
    f.extend(checksum(&f));
    f
}

fn cut_plain(b: &[u8]) -> Cut {
    match *b {
        [0xaa] => Cut::Wait,
        [0xaa, number, ..] => match LENGTHS.iter().find(|l| l.0 == number) {
            Some((_, length)) => Cut::Whole(2 + length),
            None => Cut::Skip(1),
        },
        _ => Cut::Skip(1),
    }
}

fn cut_framed(b: &[u8]) -> Cut {
    match *b {
        [0x78, 0x9c, 0, all @ 10..=255, 2, _, body, ..] if body as usize + 9 == all as usize => match b.get(..all as usize) {
            Some(whole) if whole[whole.len() - 2..] == checksum(&whole[..whole.len() - 2]) => Cut::Whole(whole.len()),
            Some(_) => Cut::Skip(1),
            None => Cut::Wait,
        },
        [0x78] | [0x78, 0x9c] | [0x78, 0x9c, 0] | [0x78, 0x9c, 0, 10..=255] | [0x78, 0x9c, 0, 10..=255, 2] | [0x78, 0x9c, 0, 10..=255, 2, _] => Cut::Wait,
        _ => Cut::Skip(1),
    }
}

struct Baseus {
    model: &'static str,
    kind: Kind,
    pieces: Pieces,
    /// What they last said, for when it is turned on again. FF, to the BP1 Pro, leaves the strength as it is.
    strength: u8,
    ambient: u8,
    bass: u8,
}

impl Baseus {
    fn question(&self, number: u8) -> Vec<u8> {
        if self.kind == Kind::Ultra { framed(1, &[number]) } else { vec![0xba, number] }
    }

    fn change(&self, body: &[u8]) -> Vec<u8> {
        if self.kind == Kind::Ultra { framed(3, body) } else { [&[0xba], body].concat() }
    }

    fn hear(&mut self, number: u8, value: &[u8], state: &mut State) {
        let ultra = self.kind == Kind::Ultra;
        match (number, value) {
            // 0 and 1 name the side. Without them it is something else.
            (BATTERY, &[left, 0, right, 1]) => {
                state.model = Some(format!("Baseus {}", self.model));
                (state.left, state.right) = (percent(left, false), percent(right, false));
            }
            (CASE, &[left, charging]) => state.case = percent(left, charging == 1),
            (GAME, &[on]) => said(state, What::LowDelay, ON_OFF, 2, on),
            (IN_EAR, &[on]) if self.kind == Kind::Pro => said(state, What::InEar, ON_OFF, 2, on),
            (BASS, &[on]) if self.kind == Kind::Open => said(state, What::Bass, ON_OFF, 2, on),
            (BASS, &[on, level]) if ultra => {
                if matches!(level, 1..=3) {
                    self.bass = level;
                }
                let now = match (on, level) {
                    (0, _) => 0,
                    (1, 1..=3) => level,
                    _ => 0xff,
                };
                said(state, What::Bass, ULTRA_BASS, 4, now);
            }
            (TONE, &[tone, ..]) if ultra => said(state, What::Tone, TONES, 4, tone),
            (NOISE, &[mode, strength, ref rest @ ..]) if self.kind != Kind::Open => {
                said(state, What::Noise, MODES, 3, mode);
                let table = if ultra { ULTRA_STRENGTH } else { PRO_STRENGTH };
                if mode == 1 {
                    said(state, What::Strength, table, table.len(), strength);
                } else {
                    hide(state, What::Strength);
                }
                // The BP1 Pro says its strength only while it is in use.
                let keep = if ultra { table.iter().any(|t| t.1 == strength) } else { mode == 1 && strength <= 0x68 };
                if keep {
                    self.strength = strength;
                }
                match *rest {
                    [ambient, ..] if ultra => {
                        if matches!(ambient, 1 | 2) {
                            self.ambient = ambient;
                        }
                        if mode == 2 {
                            said(state, What::Ambient, AMBIENT, 2, ambient);
                        } else {
                            hide(state, What::Ambient);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Talk for Baseus {
    fn services(&self) -> Vec<u128> {
        vec![SERIAL]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let ultra = self.kind == Kind::Ultra;
        for f in self.pieces.add(bytes, if ultra { cut_framed } else { cut_plain }) {
            if ultra { self.hear(f[7], &f[8..f.len() - 2], state) } else { self.hear(f[1], &f[2..], state) }
        }
        Vec::new()
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let ultra = self.kind == Kind::Ultra;
        let (table, state_of) = match what {
            What::Noise => (MODES, NOISE),
            What::Strength => (if ultra { ULTRA_STRENGTH } else { PRO_STRENGTH }, NOISE),
            What::Ambient => (AMBIENT, NOISE),
            What::Tone => (TONES, TONE),
            What::Bass => (if ultra { ULTRA_BASS } else { ON_OFF }, BASS),
            What::LowDelay => (ON_OFF, GAME),
            What::InEar => (ON_OFF, IN_EAR),
            What::TwoDevices => return Vec::new(),
        };
        let Some(value) = wanted(state, what, choice, table) else { return Vec::new() };
        let change = match (what, value) {
            (What::Noise, 0) => self.change(&[0x34, 0, 0xff]),
            (What::Noise, 1) => self.change(&[0x34, 1, self.strength]),
            (What::Noise, _) => self.change(&[0x34, 2, if ultra { self.ambient } else { 0xff }]),
            (What::Strength, _) => self.change(&[0x34, 1, value]),
            (What::Ambient, _) => self.change(&[0x34, 2, value]),
            (What::Tone, _) => {
                let Some(at) = TONES.iter().position(|t| t.1 == value) else { return Vec::new() };
                let curve = CURVES[at].as_flattened().iter().flat_map(|n| n.to_le_bytes());
                self.change(&[0x31, value].into_iter().chain(curve).collect::<Vec<_>>())
            }
            (What::Bass, 0) if ultra => self.change(&[0x54, 0, self.bass]),
            (What::Bass, _) if ultra => self.change(&[0x54, 1, value]),
            (What::Bass, _) => self.change(&[0x54, value]),
            (What::LowDelay, _) => self.change(&[0x24, value]),
            _ => self.change(&[0x26, value]),
        };
        vec![change, self.question(if self.kind == Kind::Open { STATUS } else { state_of })]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let numbers: &[u8] = match self.kind {
            Kind::Pro => &[BATTERY, NOISE, GAME, IN_EAR],
            Kind::Open => &[STATUS],
            Kind::Ultra => &[BATTERY, CASE, NOISE, GAME, BASS, TONE],
        };
        numbers.iter().map(|n| self.question(*n)).collect()
    }
}

pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    let model = known(name, "Baseus", &MODELS.iter().map(|m| m.0).collect::<Vec<_>>())?;
    let kind = MODELS.iter().find(|m| m.0 == model)?.1;
    Some(Box::new(Baseus { model, kind, pieces: Pieces::default(), strength: if kind == Kind::Ultra { 0x68 } else { 0xff }, ambient: 1, bass: 1 }))
}

#[cfg(test)]
#[path = "baseus_tests.rs"]
mod tests;
