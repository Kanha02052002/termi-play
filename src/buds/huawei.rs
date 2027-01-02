//! Huawei, and Honor whose earphones speak the same language with a few other numbers: `5A`, length, 0, command, fields, CRC-16.
//! Sources: CREDITS.md. Tried by others with FreeBuds 4i, 5i, 6i, SE 4 ANC, SE 5 MAX and Pro 5, and Honor's Earbuds 3 Pro; the other models
//! come from tables. OpenFreebuds marks the low delay of the Pro 3 (and so of the Pro 4) as not tested, and of the FreeClip 2 only the battery
//! and the pause as confirmed. Nothing was tried by TermiPlay.
//! Left out: two devices at once, because the order can throw the other device out.
use super::{Charge, Control, State, Talk, What};

/// The serial port that everyone has: the name has to decide.
const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;
/// The longest that is known has under 300 bytes.
const LONGEST: usize = 1024;

const BATTERY: u16 = 0x0108;
const BATTERY_NEWS: u16 = 0x0127;
const NOISE_SET: u16 = 0x2b04;
const NOISE: u16 = 0x2b2a;
const TONE_SET: u16 = 0x2b49;
const TONE: u16 = 0x2b4a;

/// On or off: what, question, the field of the answer, and the command that switches.
type Switch = (What, u16, u8, u16);
const WEAR: Switch = (What::InEar, 0x2b11, 1, 0x2b10);
const DELAY: Switch = (What::LowDelay, 0x2b6c, 2, 0x2b6c);

/// How strong the noise cancelling can be.
type Levels = &'static [(u8, &'static str)];
const NOT: Levels = &[];
const THREE: Levels = &[(1, "Cozy"), (0, "General"), (2, "Ultra")];
const FOUR: Levels = &[(1, "Cozy"), (0, "General"), (2, "Ultra"), (3, "Dynamic")];
const HONOR: Levels = &[(0, "Cozy"), (1, "General"), (2, "Ultra"), (3, "Intelligent")];

const OLD: Levels = &[(1, "Default"), (2, "Bass boost"), (3, "Treble boost"), (9, "Voices")];
const NEW: Levels = &[(5, "Balanced"), (9, "Voices"), (2, "Bass boost"), (13, "Movie"), (14, "Game"), (15, "Podcast")];

const MODES: [&str; 3] = ["Off", "Noise cancelling", "Transparency"];

#[derive(Clone, Copy)]
struct Model {
    name: &'static str,
    /// Two earphones and a case, or headphones.
    pair: bool,
    /// None: they don't cancel noise, or nobody has tried to switch it.
    noise: Option<Levels>,
    tones: Levels,
    switches: &'static [Switch],
}

const fn m(name: &'static str, noise: Option<Levels>, tones: Levels, switches: &'static [Switch]) -> Model {
    Model { name, pair: true, noise, tones, switches }
}

const MODELS: [Model; 31] = [
    m("HUAWEI FreeBuds 4i", Some(NOT), NOT, &[WEAR]),
    m("HUAWEI FreeBuds 5i", Some(FOUR), OLD, &[WEAR, DELAY]),
    m("HUAWEI FreeBuds 6i", Some(FOUR), OLD, &[WEAR, DELAY]),
    // Two sources disagree about the order of its levels.
    m("HUAWEI FreeBuds 7i", Some(NOT), OLD, &[WEAR, DELAY]),
    m("HUAWEI FreeBuds 7", Some(FOUR), NEW, &[WEAR, DELAY]),
    // For these four the sources disagree about the numbers of the equalizer.
    m("HUAWEI FreeBuds Pro 2", Some(THREE), NOT, &[WEAR]),
    m("HUAWEI FreeBuds Pro 3", Some(FOUR), NOT, &[WEAR, DELAY]),
    m("HUAWEI FreeBuds Pro 4", Some(FOUR), NOT, &[WEAR, DELAY]),
    m("HUAWEI FreeClip", None, NOT, &[WEAR, DELAY]),
    m("HUAWEI FreeClip 2", None, OLD, &[WEAR, DELAY]),
    m("HUAWEI FreeBuds Pro", Some(FOUR), NOT, &[]),
    m("HUAWEI FreeBuds Pro 5", Some(FOUR), NEW, &[WEAR, DELAY]),
    m("HUAWEI FreeBuds SE 2", None, OLD, &[DELAY]),
    m("HUAWEI FreeBuds SE 4 ANC", Some(FOUR), OLD, &[DELAY]),
    m("HUAWEI FreeBuds SE 5 MAX", Some(FOUR), NOT, &[DELAY]),
    Model { pair: false, ..m("HUAWEI FreeBuds Studio", Some(FOUR), NOT, &[WEAR]) },
    Model { pair: false, ..m("HUAWEI FreeLace Pro 2", Some(FOUR), NOT, &[DELAY]) },
    Model { pair: false, ..m("HUAWEI FreeLace Pro", None, NOT, &[]) },
    m("HONOR Earbuds 3 Pro", Some(HONOR), NOT, &[WEAR]),
    // Only the battery: what else they can do has one source, or two that disagree.
    m("HUAWEI FreeBuds 3", None, NOT, &[]),
    m("HUAWEI FreeBuds 5", None, NOT, &[]),
    m("HUAWEI FreeBuds 6", None, NOT, &[]),
    m("HUAWEI FreeBuds SE", None, NOT, &[]),
    m("HUAWEI FreeBuds SE 3", None, NOT, &[]),
    m("HUAWEI FreeArc", None, NOT, &[]),
    m("HONOR Earbuds 2", None, NOT, &[]),
    m("HONOR Earbuds 2 SE", None, NOT, &[]),
    m("HONOR Earbuds 2 Lite", None, NOT, &[]),
    m("HONOR Earbuds S2", None, NOT, &[]),
    m("HONOR Earbuds X10 Pro", None, NOT, &[]),
    m("HONOR Earbuds X10 Lite", None, NOT, &[]),
];

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    let n = name.trim().replace("荣耀", "HONOR ").replace("  ", " ");
    let model = *MODELS.iter().find(|m| m.name.eq_ignore_ascii_case(&n) || m.name.strip_prefix("HUAWEI ").is_some_and(|m| m.eq_ignore_ascii_case(&n)))?;
    Some(Box::new(Huawei::new(model)))
}

struct Huawei {
    model: Model,
    buf: Vec<u8>,
    /// Honor's earphones want to be told the level with every mode, and keep even 255: the last one they said while cancelling noise.
    level: Option<u8>,
    /// What was switched and isn't confirmed yet, and the question for it: each is read back once.
    orders: Vec<(u16, Vec<u8>)>,
}

fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, b| (0..8).fold(crc ^ (*b as u16) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }))
}

fn message(what: u16, fields: &[(u8, &[u8])]) -> Vec<u8> {
    let n: usize = fields.iter().map(|f| f.1.len() + 2).sum();
    let mut m = vec![0x5a];
    m.extend((n as u16 + 3).to_be_bytes());
    m.push(0);
    m.extend(what.to_be_bytes());
    for (id, v) in fields {
        m.extend([*id, v.len() as u8]);
        m.extend(*v);
    }
    m.extend(crc(&m).to_be_bytes());
    m
}

fn ask(what: u16, fields: &[u8]) -> Vec<u8> {
    message(what, &fields.iter().map(|f| (*f, &[][..])).collect::<Vec<_>>())
}

fn field(mut b: &[u8], id: u8) -> Option<&[u8]> {
    while let [i, n, rest @ ..] = b {
        let v = rest.get(..*n as usize)?;
        if *i == id {
            return Some(v);
        }
        b = &rest[v.len()..];
    }
    None
}

/// 0 is an earphone that isn't there: one that is empty would be off.
fn charge(percent: u8, charging: Option<&u8>) -> Option<Charge> {
    (1..=100).contains(&percent).then_some(Charge { percent, charging: charging == Some(&1) })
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

fn words(l: Levels) -> Vec<&'static str> {
    l.iter().map(|l| l.1).collect()
}

impl Huawei {
    fn new(model: Model) -> Self {
        Huawei { model, buf: Vec::new(), level: None, orders: Vec::new() }
    }

    fn honor(&self) -> bool {
        self.model.name.starts_with("HONOR")
    }

    fn hear(&mut self, what: u16, b: &[u8], s: &mut State) {
        let m = self.model;
        match what {
            BATTERY | BATTERY_NEWS => {
                let on = field(b, 3).unwrap_or_default();
                match (m.pair, field(b, 1), field(b, 2)) {
                    // A refusal.
                    (_, None, None) => return,
                    (true, _, Some([l, r, c])) => (s.left, s.right, s.case) = (charge(*l, on.first()), charge(*r, on.get(1)), charge(*c, on.get(2))),
                    (true, ..) => (s.left, s.right, s.case) = (None, None, None),
                    (false, Some([p]), _) => s.whole = charge(*p, on.iter().find(|c| **c == 1)),
                    (false, ..) => s.whole = None,
                }
            }
            NOISE => {
                let (Some(levels), Some(b)) = (m.noise, field(b, 1)) else { return };
                let [level, mode] = b else {
                    unknown(s, What::Noise);
                    return unknown(s, What::Strength);
                };
                // While it is off they say a level that isn't theirs.
                let now = levels.iter().position(|l| *mode == 1 && l.0 == *level);
                self.level = now.map(|_| *level).or(self.level);
                if self.honor() && self.level.is_none() {
                    // A switch would change how strong it is.
                    return;
                }
                control(s, What::Noise, MODES.to_vec(), (*mode < 3).then_some(*mode as usize));
                s.controls.retain(|c| c.what != What::Strength);
                if *mode == 1 && !levels.is_empty() {
                    control(s, What::Strength, words(levels), now);
                }
            }
            TONE if !m.tones.is_empty() => {
                let Some(now) = field(b, 2) else { return };
                let [now] = now else { return unknown(s, What::Tone) };
                let has = field(b, 3).unwrap_or_default();
                let all: Vec<_> = m.tones.iter().filter(|t| has.is_empty() || has.contains(&t.0)).collect();
                control(s, What::Tone, all.iter().map(|t| t.1).collect(), all.iter().position(|t| t.0 == *now));
            }
            _ => {
                let Some((w, _, id, _)) = m.switches.iter().find(|s| s.1 == what) else { return };
                match field(b, *id) {
                    // Only the confirmation of a switch.
                    None => return,
                    Some([now @ 0..=1]) => control(s, *w, vec!["Off", "On"], Some(*now as usize)),
                    _ => unknown(s, *w),
                }
            }
        }
        s.model = Some(m.name.into());
    }
}

impl Talk for Huawei {
    fn services(&self) -> Vec<u128> {
        vec![SERIAL]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut answers = Vec::new();
        // In parts, so that little is kept however much comes at once.
        for part in bytes.chunks(LONGEST) {
            self.buf.extend(part);
            let mut at = 0;
            while let Some(h) = self.buf[at..].iter().position(|b| *b == 0x5a) {
                at += h;
                let b = &self.buf[at..];
                let [_, hi, lo, zero, ..] = *b else { break };
                let n = u16::from_be_bytes([hi, lo]) as usize + 5;
                if zero != 0 || !(8..=LONGEST).contains(&n) {
                    at += 1;
                    continue;
                }
                if b.len() < n {
                    break;
                }
                if crc(&b[..n - 2]).to_be_bytes() != b[n - 2..n] {
                    at += 1;
                    continue;
                }
                let (what, fields) = (u16::from_be_bytes([b[4], b[5]]), b[6..n - 2].to_vec());
                at += n;
                self.hear(what, &fields, state);
                if let Some(i) = self.orders.iter().position(|o| o.0 == what) {
                    answers.push(self.orders.remove(i).1);
                }
            }
            if !self.buf[at..].contains(&0x5a) {
                at = self.buf.len();
            }
            self.buf.drain(..at);
        }
        answers
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let Some(label) = state.controls.iter().find(|c| c.what == what).and_then(|c| c.choices.get(choice)) else { return Vec::new() };
        let m = self.model;
        let id = |l: Levels| l.iter().find(|l| l.1 == *label).map(|l| l.0);
        let (command, value, question) = match what {
            What::Noise if m.noise.is_some() && choice < 3 => {
                let level = match (self.honor(), self.level, choice) {
                    (true, Some(level), _) => level,
                    (true, None, _) => return Vec::new(),
                    (_, _, 0) => 0,
                    // The last level of this mode.
                    _ => 255,
                };
                (NOISE_SET, vec![choice as u8, level], ask(NOISE, &[1, 2]))
            }
            What::Strength => match m.noise.and_then(id) {
                Some(level) => (NOISE_SET, vec![1, level], ask(NOISE, &[1, 2])),
                None => return Vec::new(),
            },
            What::Tone => match id(m.tones) {
                Some(tone) => (TONE_SET, vec![tone], ask(TONE, &[2])),
                None => return Vec::new(),
            },
            _ => match m.switches.iter().find(|s| s.0 == what) {
                Some((_, question, id, command)) if choice < 2 => (*command, vec![choice as u8], ask(*question, &[*id])),
                _ => return Vec::new(),
            },
        };
        self.orders.drain(..self.orders.len().saturating_sub(15));
        self.orders.push((command, question));
        vec![message(command, &[(1, &value)])]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let mut all = vec![ask(BATTERY, &[1, 2, 3])];
        if self.model.noise.is_some() {
            all.push(ask(NOISE, &[1, 2]));
        }
        if !self.model.tones.is_empty() {
            all.push(ask(TONE, &[2]));
        }
        all.extend(self.model.switches.iter().map(|s| ask(s.1, &[s.2])));
        all
    }
}

#[cfg(test)]
#[path = "huawei_tests.rs"]
mod tests;
