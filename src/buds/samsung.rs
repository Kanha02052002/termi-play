//! Samsung Galaxy Buds. A message is `start, size, number, content, checksum, end`, and the first Buds of 2019 have other
//! marks at the ends and another size than all later ones. Where each value stands differs by generation, so it must be sure
//! which one it is: the name says it, and the colour number in the long status must not contradict. If it does, or if nobody
//! knows the model, only the battery is shown. Sources: `CREDITS.md`. Never tried with real earphones by us.
use super::{Charge, Control, State, Talk, What};

/// The services as the sources name them. The newest earphones have a second one for another language, which isn't used.
const FIRST: u128 = 0x00001102_0000_1000_8000_00805f9b34fd;
const STANDARD: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;
const MODERN: u128 = 0x2e73a4ad_332d_41fc_90e2_16bef06523f2;

// The message numbers that are used. No other one is ever sent: among them are reset, firmware, pairing and the search tone.
const ACK: u8 = 0x42;
const STATUS: u8 = 0x60;
const LONG_STATUS: u8 = 0x61;
const PAUSE: u8 = 0x6c;
const NOISE_NOW: u8 = 0x77;
const NOISE: u8 = 0x78;
const AMBIENT_ON: u8 = 0x80;
const AMBIENT_NOW: u8 = 0x81;
const STRENGTH: u8 = 0x83;
const AMBIENT: u8 = 0x84;
const LOW_DELAY: u8 = 0x85;
const TONE: u8 = 0x86;
const HELLO: u8 = 0x88;

const MODES: [&str; 4] = ["Off", "Noise cancelling", "Ambient", "Adaptive"];
const AMBIENT_ONLY: [&str; 2] = ["Off", "Ambient"];
const TWO_STEPS: [&str; 2] = ["Low", "High"];
const STEPS: [&str; 5] = ["1", "2", "3", "4", "5"];
const TONES: [&str; 6] = ["Normal", "Bass boost", "Soft", "Dynamic", "Clear", "Treble boost"];
const ON_OFF: [&str; 2] = ["Off", "On"];

struct Model {
    name: &'static str,
    /// What follows "Galaxy Buds" in the Bluetooth name, without spaces.
    tail: &'static str,
    service: u128,
    /// First and last colour number.
    colors: [u16; 2],
    /// The status says what is charging from this revision on.
    charging_since: Option<u8>,
    noise: &'static [&'static str],
    strength: &'static [&'static str],
    ambient: &'static [&'static str],
    tone: bool,
    low_delay: bool,
    pause: bool,
}

/// Only the battery.
const PLAIN: Model =
    Model { name: "", tail: "", service: MODERN, colors: [0, 0], charging_since: None, noise: &[], strength: &[], ambient: &[], tone: false, low_delay: false, pause: false };

/// A switch is here when two sources agree on its number and values for the model; `CREDITS.md` says what was left out.
static MODELS: [Model; 14] = [
    // Left out: the equalizer, because the sources disagree about its message here.
    Model { name: "Galaxy Buds", service: FIRST, colors: [257, 257], noise: &AMBIENT_ONLY, ambient: &STEPS, ..PLAIN },
    Model { name: "Galaxy Buds+", tail: "+", service: STANDARD, colors: [258, 266], noise: &AMBIENT_ONLY, ambient: STEPS.split_at(3).0, tone: true, low_delay: true, ..PLAIN },
    // Left out: noise cancelling, whose number only one source knows here.
    Model { name: "Galaxy Buds Live", tail: "live", service: STANDARD, colors: [278, 284], tone: true, low_delay: true, ..PLAIN },
    Model {
        name: "Galaxy Buds Pro",
        tail: "pro",
        service: STANDARD,
        colors: [298, 301],
        noise: MODES.split_at(3).0,
        strength: &TWO_STEPS,
        ambient: STEPS.split_at(4).0,
        tone: true,
        ..PLAIN
    },
    Model {
        name: "Galaxy Buds2",
        tail: "2",
        colors: [313, 321],
        charging_since: Some(10),
        noise: MODES.split_at(3).0,
        ambient: STEPS.split_at(3).0,
        tone: true,
        low_delay: true,
        ..PLAIN
    },
    Model { name: "Galaxy Buds2 Pro", tail: "2pro", colors: [325, 328], charging_since: Some(11), noise: MODES.split_at(3).0, tone: true, low_delay: true, ..PLAIN },
    Model { name: "Galaxy Buds FE", tail: "fe", colors: [330, 331], charging_since: Some(0), noise: MODES.split_at(3).0, tone: true, ..PLAIN },
    Model { name: "Galaxy Buds Core", tail: "core", colors: [322, 323], charging_since: Some(0), noise: MODES.split_at(3).0, tone: true, ..PLAIN },
    Model {
        name: "Galaxy Buds3",
        tail: "3",
        colors: [333, 334],
        charging_since: Some(0),
        noise: MODES.split_at(3).0,
        ambient: STEPS.split_at(3).0,
        tone: true,
        low_delay: true,
        pause: true,
        ..PLAIN
    },
    Model {
        name: "Galaxy Buds3 Pro",
        tail: "3pro",
        colors: [340, 341],
        charging_since: Some(0),
        noise: &MODES,
        strength: &STEPS,
        ambient: &STEPS,
        tone: true,
        low_delay: true,
        pause: true,
        ..PLAIN
    },
    Model {
        name: "Galaxy Buds3 FE",
        tail: "3fe",
        colors: [347, 348],
        charging_since: Some(0),
        noise: MODES.split_at(3).0,
        strength: &TWO_STEPS,
        tone: true,
        low_delay: true,
        pause: true,
        ..PLAIN
    },
    Model {
        name: "Galaxy Buds4",
        tail: "4",
        colors: [355, 356],
        charging_since: Some(0),
        noise: &MODES,
        ambient: STEPS.split_at(3).0,
        tone: true,
        low_delay: true,
        pause: true,
        ..PLAIN
    },
    Model {
        name: "Galaxy Buds4 Pro",
        tail: "4pro",
        colors: [359, 361],
        charging_since: Some(0),
        noise: &MODES,
        strength: &STEPS,
        ambient: &STEPS,
        tone: true,
        low_delay: true,
        pause: true,
        ..PLAIN
    },
    Model { name: "Galaxy Buds On", tail: "on", colors: [363, 365], charging_since: Some(0), ..PLAIN },
];

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let name: String = name.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    // "Galaxy Buds" is Samsung's alone; "Buds" alone only together with the service that is Samsung's alone.
    let tail = match name.split_once("galaxybuds") {
        Some((_, tail)) => tail,
        None if services.contains(&MODERN) => name.split_once("buds")?.1,
        None => return None,
    };
    let tail = tail.split('(').next().unwrap_or(tail);
    let mut model = MODELS.iter().find(|m| m.tail == tail);
    // The first ones have no number in the name, but so has every renamed one.
    if tail.is_empty() && !services.is_empty() && !services.contains(&FIRST) {
        model = None;
    }
    // A renamed one may be of any generation that has these messages, so what Windows names decides, or both are tried.
    let services = match model {
        Some(m) => vec![m.service],
        None if [MODERN, STANDARD].iter().any(|s| services.contains(s)) => [MODERN, STANDARD].into_iter().filter(|s| services.contains(s)).collect(),
        None => vec![MODERN, STANDARD],
    };
    Some(Box::new(Samsung { model, services, seen: Vec::new(), doubt: false, buf: Vec::new(), waited: false }))
}

struct Samsung {
    /// None: only the battery.
    model: Option<&'static Model>,
    services: Vec<u128>,
    /// What these earphones reported on this connection. Only that can be switched.
    seen: Vec<What>,
    /// Name and colour number contradict each other.
    doubt: bool,
    /// An unfinished message, never longer than one can be.
    buf: Vec<u8>,
    /// It was already unfinished when `ask` was called last.
    waited: bool,
}

impl Talk for Samsung {
    fn services(&self) -> Vec<u128> {
        self.services.clone()
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        (self.buf, self.waited, self.seen) = (Vec::new(), false, Vec::new());
        let mut out = self.ask();
        if self.model.is_some() {
            // Who is calling, in the words of GalaxyBudsClient. Budsy says it in others, and Pinna not at all.
            out.insert(0, self.message(HELLO, &[1, 1, 34]));
        }
        out
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        for part in bytes.chunks(1024) {
            self.buf.extend_from_slice(part);
            self.waited = false;
            let mut at = 0;
            loop {
                match take(&self.buf[at..], self.first()) {
                    Took::Nothing(skip) => at += skip,
                    Took::More => break,
                    Took::Message(len, whole) => {
                        let m = self.buf[at + 3..at + len - 3].to_vec();
                        at += len;
                        if whole {
                            self.heard(m[0], &m[1..], state);
                        }
                    }
                }
            }
            self.buf.drain(..at);
        }
        Vec::new() // The sources disagree whether an answer is wanted, and the one tried the most gives none.
    }

    fn set(&mut self, what: What, choice: usize, _: &State) -> Vec<Vec<u8>> {
        let Some(model) = self.model else { return Vec::new() };
        // The state may be of an earlier connection: what counts is what was heard on this one.
        if !self.seen.contains(&what) || choice >= model.choices(what).len() {
            return Vec::new();
        }
        let number = match what {
            What::Noise if model.noise.len() == AMBIENT_ONLY.len() => AMBIENT_ON,
            What::Noise => NOISE,
            What::Strength => STRENGTH,
            What::Ambient => AMBIENT,
            What::Tone => TONE,
            What::LowDelay => LOW_DELAY,
            What::InEar => PAUSE,
            What::Bass | What::TwoDevices => return Vec::new(),
        };
        vec![self.message(number, &[choice as u8]), self.message(LONG_STATUS, &[])]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        // Bytes that look like the start of a long message but never become one must not hold up the real ones for ever.
        if self.waited {
            self.buf.clear();
        }
        self.waited = !self.buf.is_empty();
        vec![self.message(LONG_STATUS, &[])]
    }
}

impl Model {
    fn choices(&self, what: What) -> &'static [&'static str] {
        match what {
            What::Noise => self.noise,
            What::Strength => self.strength,
            What::Ambient => self.ambient,
            What::Tone if self.tone => &TONES,
            What::LowDelay if self.low_delay => &ON_OFF,
            What::InEar if self.pause => &ON_OFF,
            _ => &[],
        }
    }
}

impl Samsung {
    fn first(&self) -> bool {
        self.model.is_some_and(|m| m.service == FIRST)
    }

    fn message(&self, number: u8, content: &[u8]) -> Vec<u8> {
        let size = content.len() as u8 + 3;
        let mut m = if self.first() { vec![0xfe, 0, size, number] } else { vec![0xfd, size, 0, number] };
        m.extend_from_slice(content);
        m.extend(checksum(&m[3..]).to_le_bytes());
        m.push(if self.first() { 0xee } else { 0xdd });
        m
    }

    fn heard(&mut self, number: u8, p: &[u8], state: &mut State) {
        match number {
            STATUS if self.first() => {
                if let [_, left, right, ..] = *p {
                    (state.left, state.right) = (charge(left, false), charge(right, false));
                }
            }
            STATUS => self.parts(p, 1, p.get(7), state),
            LONG_STATUS => self.long_status(p, state),
            NOISE_NOW => self.confirmed(NOISE, p, state),
            AMBIENT_NOW => self.confirmed(AMBIENT_ON, p, state),
            ACK => {
                if let [number, value @ ..] = p {
                    self.confirmed(*number, value, state);
                }
            }
            _ => {}
        }
        if self.model.is_some_and(|_| state.left.is_some() || state.right.is_some()) {
            state.model = self.model.map(|m| m.name.to_string());
        }
    }

    /// Battery, place and charging of each part, of all but the first Buds. Left stands at `at`.
    fn parts(&self, p: &[u8], at: usize, charging: Option<&u8>, state: &mut State) {
        let Some(&[left, right, _, _, place, case]) = p.get(at..at + 6) else { return };
        let told = self.model.and_then(|m| m.charging_since).is_some_and(|since| p[0] >= since);
        let bits = charging.filter(|_| told).copied().unwrap_or(0);
        state.left = charge(left, bits & 0x10 != 0);
        state.right = charge(right, bits & 0x04 != 0);
        // The case can only be heard with an earphone inside, so what it said last stays.
        if case != 0 && case != 101 {
            state.case = charge(case, bits & 0x01 != 0);
        }
        // 1 in the ear, 2 outside, 3 in the case, 4 in the closed case; 0 not known.
        let places = [place >> 4, place & 15];
        state.worn = places.iter().all(|p| (1..=4).contains(p)).then(|| places.map(|p| p == 1));
    }

    fn long_status(&mut self, p: &[u8], state: &mut State) {
        if self.first() {
            if let [_, _, left, right, ..] = *p {
                (state.left, state.right) = (charge(left, false), charge(right, false));
            }
            self.show(What::Noise, p.get(7), state);
            self.show(What::Ambient, p.get(9), state);
            return;
        }
        let plus = self.model.is_some_and(|m| m.tail == "+");
        self.check_color(p, if plus { 15 } else { 14 }, state);
        let charging = p.get(if self.model.is_some_and(|m| m.tail == "2") { 36 } else { 43 });
        self.parts(p, 2, charging, state);
        let places = if plus {
            [(What::Noise, 8), (What::Ambient, 9), (What::LowDelay, 10), (What::Tone, 11), (What::Strength, 24), (What::InEar, 46)]
        } else {
            [(What::Noise, 12), (What::Ambient, 23), (What::LowDelay, 8), (What::Tone, 9), (What::Strength, 24), (What::InEar, 46)]
        };
        for (what, at) in places {
            self.show(what, p.get(at), state);
        }
    }

    /// The colour number belongs to one model each. It names a renamed one, and unmasks one that has another's name.
    fn check_color(&mut self, p: &[u8], at: usize, state: &mut State) {
        for at in [at, at + 2] {
            let Some(&[low, high]) = p.get(at..at + 2) else { return };
            let color = u16::from_le_bytes([low, high]);
            // The first two generations have their colour elsewhere, so there it proves nothing.
            let Some(says) = MODELS.iter().find(|m| (m.colors[0]..=m.colors[1]).contains(&color)) else { continue };
            match self.model {
                None if says.service != FIRST && says.tail != "+" && !self.doubt => self.model = Some(says),
                Some(m) if !std::ptr::eq(m, says) => {
                    (self.model, self.doubt) = (None, true);
                    self.seen.clear();
                    (state.model, state.controls) = (None, Vec::new());
                    return;
                }
                _ => {}
            }
        }
    }

    /// The earphones took over a switch, or somebody switched at the earphone itself.
    fn confirmed(&mut self, number: u8, value: &[u8], state: &mut State) {
        let what = match number {
            NOISE | AMBIENT_ON => What::Noise,
            STRENGTH => What::Strength,
            AMBIENT => What::Ambient,
            TONE => What::Tone,
            LOW_DELAY => What::LowDelay,
            PAUSE => What::InEar,
            _ => return,
        };
        let simple = self.model.is_some_and(|m| m.noise.len() == AMBIENT_ONLY.len());
        if what == What::Noise && simple != (number == AMBIENT_ON) {
            return;
        }
        if self.seen.contains(&what) {
            self.show(what, value.first(), state);
        }
    }

    fn show(&mut self, what: What, value: Option<&u8>, state: &mut State) {
        let choices = self.model.map_or(&[][..], |m| m.choices(what));
        let Some(value) = value.filter(|_| !choices.is_empty()) else { return };
        let now = Some(*value as usize).filter(|v| *v < choices.len());
        if !self.seen.contains(&what) {
            self.seen.push(what);
        }
        match state.controls.binary_search_by_key(&what, |c| c.what) {
            Ok(i) => state.controls[i] = Control { what, choices: choices.to_vec(), now },
            Err(i) => state.controls.insert(i, Control { what, choices: choices.to_vec(), now }),
        }
    }
}

/// 0 is an earphone that can't be heard, 101 a case that can't.
fn charge(percent: u8, charging: bool) -> Option<Charge> {
    (1..=100).contains(&percent).then_some(Charge { percent, charging })
}

enum Took {
    /// So many bytes are no start of a message. Never 0.
    Nothing(usize),
    More,
    /// Its length, and whether it is a whole message and not a piece of a longer one.
    Message(usize, bool),
}

fn take(b: &[u8], first: bool) -> Took {
    let (start, end) = if first { (0xfe, 0xee) } else { (0xfd, 0xdd) };
    match b.iter().position(|x| *x == start) {
        Some(0) => {}
        Some(n) => return Took::Nothing(n),
        None if b.is_empty() => return Took::More,
        None => return Took::Nothing(b.len()),
    }
    let &[_, one, two, ..] = b else { return Took::More };
    // Later ones have a size of 10 bits. The bits above it say other things about the message, and only 0x20 matters here.
    let (size, good) = if first { (two as usize, one < 2) } else { (u16::from_le_bytes([one, two & 3]) as usize, true) };
    if size < 3 || !good {
        return Took::Nothing(1);
    }
    let len = size + 4;
    if b.len() < len {
        return Took::More;
    }
    if b[len - 1] != end || checksum(&b[3..len - 3]).to_le_bytes() != b[len - 3..len - 1] {
        return Took::Nothing(1);
    }
    Took::Message(len, first || two & 0x20 == 0)
}

/// CRC-16 with the polynomial 0x1021, starting at 0.
fn checksum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, b| (0..8).fold(crc ^ (*b as u16) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }))
}

#[cfg(test)]
#[path = "samsung_tests.rs"]
mod tests;
