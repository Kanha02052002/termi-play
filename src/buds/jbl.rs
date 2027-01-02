//! JBL, over Bluetooth LE: `AA`, command, length, and what belongs to it. There is no checksum, so every value is looked at twice.
//! Only the models that speak this language: the newest ones and those with Airoha's chips have others.
//! Sources: CREDITS.md. Tried by others with a Live 770NC, Wave Buds 2, Tune Flex 2 and Tune 720BT; the other models come from tables.
//! Nothing was tried by TermiPlay.
use super::{Charge, Control, Gatt, State, Talk, What};

const GATT: Gatt = Gatt { service: 0x65786365_6c70_6f69_6e74_2e636f6d0000, notify: 0x65786365_6c70_6f69_6e74_2e636f6d0001, write: 0x65786365_6c70_6f69_6e74_2e636f6d0002 };
/// The longest that is known has 120 bytes.
const LONGEST: usize = 600;

const RECORDS: u8 = 0x06;
const BATTERY: u8 = 0x25;
const NOISE: u8 = 0x91;
const TONE: u8 = 0xa2;

/// Which modes JBL's own program offers.
#[derive(Clone, Copy, PartialEq)]
enum Modes {
    No,
    All,
    /// For earphones that don't cancel noise.
    Open,
    Cancel,
}
use Modes::*;

#[derive(Clone, Copy)]
struct Model {
    /// As it calls itself, without "JBL" in front and "TWS" behind.
    name: &'static str,
    pair: bool,
    /// Battery of each part as records; the older ones have one message for all.
    records: bool,
    modes: Modes,
    /// Recorded from this model: the number that goes in front of the curve.
    tone: Option<f32>,
}

const fn m(name: &'static str, pair: bool, records: bool, modes: Modes) -> Model {
    Model { name, pair, records, modes, tone: None }
}

#[rustfmt::skip]
const MODELS: [Model; 48] = [
    Model { tone: Some(0.0), ..m("Live 770NC", false, false, All) },
    Model { tone: Some(-1.0), ..m("Wave Buds 2", true, true, All) },
    m("Live 775NC", false, false, All), m("Live 670NC", false, false, All), m("Live 675NC", false, false, All),
    m("Tour One", false, false, All), m("Tour One M2", false, false, All),
    m("Tune 720BT", false, false, No), m("Tune 520BT", false, false, No), m("Tune 525BT", false, false, No), m("Tune 527BT", false, false, No),
    m("Tune130NC", true, false, All), m("Tune230NC", true, false, All), m("Tune235NC", true, false, All), m("Tune 245NC", true, false, All),
    m("Tune Flex", true, false, All), m("Tune Beam", true, false, All), m("Tune Buds", true, false, All),
    m("Live Pro 2", true, false, All), m("Tour Pro 2", true, false, All), m("Live Flex", true, false, Cancel),
    m("Endurance Peak 3", true, false, Open), m("Wave Flex", true, false, Open), m("Wave Buds", true, false, Open), m("Wave Beam", true, false, Open),
    m("Soundgear Sense", true, false, No),
    m("Live Beam 3", true, true, All), m("Live Flex 3", true, true, Cancel), m("Wave Flex 2", true, true, Open),
    m("Tune Buds 2", true, true, All), m("Tune Flex 2", true, true, All), m("Tune Beam 2", true, true, All), m("Tune 255NC", true, true, All),
    m("Vibe Flex 2", true, true, Open), m("Vibe Buds 2", true, true, All),
    m("Junior 320BT", false, true, No), m("Junior 470NC", false, true, Cancel),
    // These switch noise in an older way that nobody has recorded.
    m("Live460NC", false, false, No), m("Live660NC", false, false, No), m("RFL Flow Pro", true, false, No), m("Endurance Race", true, false, No),
    m("Club One", false, false, No), m("Live220BT", false, false, No), m("Live400BT", false, false, No), m("Live500BT", false, false, No),
    m("Live650BTNC", false, false, No), m("Club700BT", false, false, No), m("Club950NC", false, false, No),
];

/// Name, what JBL calls it, and noise cancelling, Ambient Aware, TalkThru on or off.
const MODES: [(&str, [u8; 3]); 4] = [("Off", [0, 0, 0]), ("Noise cancelling", [1, 0, 0]), ("Ambient Aware", [0, 1, 0]), ("TalkThru", [0, 0, 1])];

const HZ: [f32; 10] = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
#[rustfmt::skip]
const TONES: [(u8, &str, [f32; 10]); 7] = [
    (0, "Off", [0.0; 10]),
    (7, "Studio", [-2.0, -1.0, -1.0, -0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    (3, "Bass", [4.0, 4.0, 3.0, 2.5, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    (6, "Club", [2.0, 1.5, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0]),
    (9, "Extreme Bass", [4.0, 4.5, 4.5, 3.5, -1.0, 0.0, 0.0, 2.0, 2.0, 0.0]),
    (2, "Vocal", [-1.5, -3.0, -3.0, 1.0, 3.5, 3.5, 3.0, 1.5, 0.0, -1.5]),
    (1, "Jazz", [4.0, 3.0, 1.0, 2.5, -1.5, -1.5, 0.0, 1.0, 3.0, 4.0]),
];

fn plain(name: &str) -> String {
    let n: String = name.trim().to_ascii_lowercase();
    let n = n.strip_suffix(" tws").unwrap_or(&n);
    n.chars().filter(|c| !c.is_whitespace()).collect()
}

/// None when they are not of this brand, or a model that is not known well enough. JBL's speakers have the same service, so only the
/// name decides.
pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    let n = plain(name);
    if !name.trim().get(..4)?.eq_ignore_ascii_case("jbl ") {
        return None;
    }
    let n = n.strip_prefix("jbl")?;
    let model = *MODELS.iter().find(|m| plain(m.name) == n)?;
    Some(Box::new(Jbl { model, buf: Vec::new() }))
}

struct Jbl {
    model: Model,
    buf: Vec<u8>,
}

/// Only the records have a length of two bytes, and a whole curve.
fn message(what: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![0xaa, what, body.len() as u8];
    if what == RECORDS || body.len() > 100 {
        m.push(0);
    }
    m.extend(body);
    m
}

/// Where the content begins and ends. None: not all there yet.
fn size(b: &[u8]) -> Option<(usize, usize)> {
    let (start, n) = match *b {
        [_, RECORDS | TONE, a, b, ..] => (4, u16::from_le_bytes([a, b]) as usize),
        [_, RECORDS | TONE, ..] => return None,
        [_, _, n, ..] => (3, n as usize),
        _ => return None,
    };
    Some((start, start + n))
}

fn charge(charging: u8, percent: u8) -> Option<Charge> {
    (charging <= 1 && percent <= 100).then_some(Charge { percent, charging: charging == 1 })
}

fn control(s: &mut State, what: What, choices: Vec<&'static str>, now: Option<usize>) {
    s.controls.retain(|c| c.what != what);
    s.controls.push(Control { what, choices, now });
    s.controls.sort_by_key(|c| c.what);
}

/// What they say about it is unknown: then the old one isn't true any more either.
fn unknown(s: &mut State, what: What) {
    if let Some(c) = s.controls.iter_mut().find(|c| c.what == what) {
        c.now = None;
    }
}

impl Jbl {
    fn modes(&self) -> &'static [usize] {
        match self.model.modes {
            No => &[],
            All => &[0, 1, 2, 3],
            Open => &[0, 2, 3],
            Cancel => &[0, 1],
        }
    }

    fn hear(&self, what: u8, b: &[u8], s: &mut State) {
        let m = self.model;
        match (what, b) {
            (BATTERY, [1, b @ ..]) => {
                let c = |on: usize, p: usize| charge(*b.get(on)?, *b.get(p)?);
                if m.pair {
                    (s.left, s.right, s.case) = (c(0, 2), c(1, 3), c(4, 5));
                } else {
                    s.whole = c(1, 3);
                }
            }
            (RECORDS, [2, rest @ ..]) => {
                let (mut rest, mut all, mut any) = (rest, [None; 4], false);
                while let [hi, lo, n, more @ ..] = rest {
                    let Some(v) = more.get(..*n as usize) else { break };
                    rest = &more[v.len()..];
                    if let [0, id @ 0x19..=0x1c] = [*hi, *lo] {
                        any = true;
                        all[id as usize - 0x19] = if let [c, p] = v { charge(*c, *p) } else { None };
                    }
                }
                // Other things come this way too.
                match all {
                    _ if !any => return,
                    [_, l, r, c] if m.pair => (s.left, s.right, s.case) = (l, r, c),
                    [w, ..] => s.whole = w,
                }
            }
            // Some say it with the number of the order.
            (NOISE, [0x10 | 0x12, b @ ..]) if m.modes != No => {
                let all = self.modes();
                let now = if let [1, a, 2, b, 3, c] = b { all.iter().position(|i| MODES[*i].1 == [*a, *b, *c]) } else { None };
                control(s, What::Noise, all.iter().map(|i| MODES[*i].0).collect(), now);
            }
            (TONE, [4, id, ..]) if m.tone.is_some() => control(s, What::Tone, TONES.iter().map(|t| t.1).collect(), TONES.iter().position(|t| t.0 == *id)),
            (TONE, [4]) => unknown(s, What::Tone),
            _ => return,
        }
        s.model = Some(format!("JBL {}", m.name));
    }
}

impl Talk for Jbl {
    fn services(&self) -> Vec<u128> {
        Vec::new()
    }

    fn gatt(&self) -> Option<Gatt> {
        Some(GATT)
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        // A message begins with each notification. The Wave Buds 2 sends its curve four bytes too short: then the next one is no part of it.
        if matches!(bytes, [0xaa, RECORDS | BATTERY | NOISE | TONE | 0 | 0x12, ..]) {
            if let Some((start, _)) = size(&self.buf) && self.buf[1] == TONE {
                self.hear(TONE, &self.buf[start..], state);
            }
            self.buf.clear();
        }
        // In parts, so that little is kept however much comes at once.
        for part in bytes.chunks(LONGEST) {
            self.buf.extend(part);
            let mut at = 0;
            while let Some(h) = self.buf[at..].iter().position(|b| *b == 0xaa) {
                at += h;
                let Some((start, end)) = size(&self.buf[at..]) else { break };
                if end > LONGEST {
                    at += 1;
                    continue;
                }
                let Some(b) = self.buf.get(at + start..at + end) else { break };
                self.hear(self.buf[at + 1], b, state);
                at += end;
            }
            if !self.buf[at..].contains(&0xaa) {
                at = self.buf.len();
            }
            self.buf.drain(..at);
        }
        Vec::new()
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        if !state.controls.iter().any(|c| c.what == what && choice < c.choices.len()) {
            return Vec::new();
        }
        // Not every model confirms every order, so the question goes right behind each one.
        match (what, self.model.tone) {
            (What::Noise, _) => match self.modes().get(choice) {
                Some(0) => vec![message(NOISE, &[0x13]), message(NOISE, &[0x11])],
                Some(i) => {
                    let [a, b, c] = MODES[*i].1;
                    vec![message(NOISE, &[0x10, 1, a, 2, b, 3, c]), message(NOISE, &[0x11])]
                }
                None => Vec::new(),
            },
            (What::Tone, Some(first)) => {
                let (id, _, curve) = TONES[choice.min(TONES.len() - 1)];
                let mut b = vec![3, id];
                b.extend(first.to_le_bytes());
                // 48 kHz, no change of the volume left and right, ten bands.
                b.extend([48, 0, 0, 0, 0, 0, 0, 0, 0, 10]);
                for (db, hz) in curve.iter().zip(HZ) {
                    b.push(1);
                    b.extend(db.to_le_bytes());
                    b.extend(hz.to_le_bytes());
                    b.push(10);
                }
                vec![message(TONE, &b), message(TONE, &[1, 0xff])]
            }
            _ => Vec::new(),
        }
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let mut all = vec![match (self.model.records, self.model.pair) {
            (false, _) => message(BATTERY, &[0]),
            (true, true) => message(RECORDS, &[1, 0, 0x1a, 0, 0x1b, 0, 0x1c]),
            (true, false) => message(RECORDS, &[1, 0, 0x19]),
        }];
        if self.model.modes != No {
            all.push(message(NOISE, &[0x11]));
        }
        if self.model.tone.is_some() {
            all.push(message(TONE, &[1, 0xff]));
        }
        all
    }
}

#[cfg(test)]
#[path = "jbl_tests.rs"]
mod tests;
