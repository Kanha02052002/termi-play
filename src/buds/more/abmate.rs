//! Bluetrum's language (ABmate), as boAt and GOBOULT use it: a counter, a number, 1 asks / 2 answers / 3 tells, which part
//! of how many, length, value. Everything there is to know comes as tag, length, value.
use super::super::{State, Talk, What};
use super::{Cut, ON_OFF, Pieces, SERIAL, charge, known, said, wanted};

const OWN_SERVICE: u128 = 0xb6632277_0642_458b_a7a0_23fb1dc92c93;
const INFO: u8 = 0x27;
const TELLS: u8 = 0x28;
/// How long a message may be. Only asked to see whether it is this language at all.
const PROBE: u8 = 0xff;
const BATTERY: u8 = 1;

struct Row {
    what: What,
    tag: u8,
    /// What to send before the value.
    set: &'static [u8],
}

const fn row(what: What, tag: u8, set: &'static [u8]) -> Row {
    Row { what, tag, set }
}

const BOAT_ROWS: &[Row] = &[row(What::LowDelay, 8, &[0x25]), row(What::InEar, 9, &[0x26]), row(What::Noise, 0x0c, &[0x35, 1, 1]), row(What::TwoDevices, 0x19, &[0x33, 1, 1]), row(What::Bass, 0x1e, &[0x36, 1, 1])];
const GOBOULT_ROWS: &[Row] = &[row(What::LowDelay, 8, &[0x25]), row(What::InEar, 9, &[0x26]), row(What::Noise, 0x0c, &[0x2c])];

/// The first three can be chosen. The others only boAt's app knows, so they are shown, but never sent.
const NOISE: &[(&str, u8)] = &[("Off", 0), ("Noise cancelling", 1), ("Transparency", 2), ("Commute", 3), ("Indoor", 4), ("Adaptive", 5)];

const BOAT: &[&str] = &[
    "Airdopes 172", "Airdopes 341ANC", "Airdopes 393ANC", "Airdopes 423 ANC", "Airdopes 441", "Airdopes Clip", "Airdopes Harry Potter", "Airdopes Plus 221", "Airdopes Plus 222", "Airdopes Plus 223", "Airdopes Plus 224",
    "Airdopes Plus 421 ANC", "Airdopes Plus 422 ANC", "Airdopes Plus Aura", "Airdopes Plus Neo", "Airdopes Plus Nova", "Airdopes Plus Spark ANC", "Airdopes Plus Wave", "Airdopes Prime 513 ANC", "Airdopes Prime 700 ANC",
    "Airdopes Prime 702 ANC", "Airdopes ProClip", "Airdopes Stride", "Nirvana Crown", "Nirvana Eutopia 2 ANC", "Nirvana Ion V2", "Rockerz 255 Max", "Rockerz 351 ANC", "Rockerz Plus 450 ANC",
];

struct Abmate {
    model: String,
    rows: &'static [Row],
    /// Headphones and neckbands: only the first value counts.
    one: bool,
    /// Whether it is known that they speak this.
    sure: bool,
    pieces: Pieces,
    count: u8,
    /// A message that comes in parts, and the part that is next.
    parts: (Vec<u8>, u8),
}

fn cut(b: &[u8]) -> Cut {
    match *b {
        [0..=15, 0x20..=0x3f, 2 | 3, part, length, ..] if part & 15 <= part >> 4 => Cut::Whole(5 + length as usize),
        [0..=15] | [0..=15, 0x20..=0x3f] | [0..=15, 0x20..=0x3f, 2 | 3] | [0..=15, 0x20..=0x3f, 2 | 3, _] => Cut::Wait,
        _ => Cut::Skip(1),
    }
}

impl Abmate {
    fn frame(&mut self, command: u8, value: &[u8]) -> Vec<u8> {
        let mut f = vec![self.count, command, 1, 0, value.len() as u8];
        f.extend(value);
        self.count = (self.count + 1) % 16;
        f
    }

    fn hear(&self, mut tags: &[u8], state: &mut State) {
        while let [tag, length, rest @ ..] = tags {
            let Some((value, next)) = rest.split_at_checked(*length as usize) else { return };
            tags = next;
            match *value {
                _ if *tag == BATTERY => {
                    // One alone doesn't say which it is.
                    let part = |n: usize| if value.len() < 2 { None } else { value.get(n).and_then(|c| charge(*c)) };
                    if self.one {
                        state.whole = value.first().and_then(|c| charge(*c));
                    } else {
                        (state.left, state.right, state.case) = (part(0), part(1), part(2));
                    }
                    state.model = Some(self.model.clone());
                }
                [one] => {
                    if let Some(row) = self.rows.iter().find(|r| r.tag == *tag) {
                        match row.what {
                            What::Noise => said(state, row.what, NOISE, 3, one),
                            _ => said(state, row.what, ON_OFF, 2, one),
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl Talk for Abmate {
    fn services(&self) -> Vec<u128> {
        vec![OWN_SERVICE, SERIAL]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for f in self.pieces.add(bytes, cut) {
            let (command, last, at) = (f[1], f[3] >> 4, f[3] & 15);
            if !matches!((command, f[2]), (INFO, 2) | (TELLS, 3)) {
                continue;
            }
            if at == 0 {
                self.parts.0.clear();
            } else if at != self.parts.1 {
                self.parts = Default::default();
                continue;
            }
            // At most 16 parts of 255.
            self.parts.0.extend_from_slice(&f[5..]);
            self.parts.1 = at + 1;
            if at < last {
                continue;
            }
            let (tags, _) = std::mem::take(&mut self.parts);
            if self.sure {
                self.hear(&tags, state);
            } else if command == INFO && tags.first() == Some(&PROBE) {
                self.sure = true;
                out = self.ask();
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let Some(row) = self.rows.iter().find(|r| r.what == what) else { return Vec::new() };
        let Some(value) = wanted(state, what, choice, if what == What::Noise { &NOISE[..3] } else { ON_OFF }) else { return Vec::new() };
        let message = self.frame(row.set[0], &[&row.set[1..], &[value]].concat());
        // The owner of a Stride found that it must not be asked right after.
        if self.model.ends_with("Stride") { vec![message] } else { [vec![message], self.ask()].concat() }
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        // Not more than 15 bytes of value: that much they take without being asked.
        let tags: Vec<u8> = match self.sure {
            true => [BATTERY].into_iter().chain(self.rows.iter().map(|r| r.tag)).flat_map(|t| [t, 0]).collect(),
            false => vec![PROBE, 0],
        };
        vec![self.frame(INFO, &tags)]
    }
}

pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    let new = |model: String, rows, sure| Some(Box::new(Abmate { one: model.contains("Rockerz"), model, rows, sure, pieces: Pieces::default(), count: 0, parts: Default::default() }) as Box<dyn Talk>);
    if let Some(model) = known(name, "boAt", BOAT) {
        return new(format!("boAt {model}"), BOAT_ROWS, true);
    }
    // GOBOULT's earphones call themselves "GOBOULT Buds" whatever they are. Some have this chip, and only those answer.
    // Its watches and speakers have the brand in the name too.
    let low = name.trim().to_lowercase();
    let mut words = low.split_whitespace();
    let brand = matches!(words.next(), Some("goboult" | "boult"));
    let earphones = words.any(|w| matches!(w, "buds" | "audio" | "anc" | "z20" | "z40" | "z60"));
    let speaker = ["soundbar", "bassbox"].iter().any(|s| low.replace([' ', '-'], "").contains(s));
    if brand && earphones && !speaker { new(name.trim().to_string(), GOBOULT_ROWS, false) } else { None }
}

#[cfg(test)]
#[path = "abmate_tests.rs"]
mod tests;
