//! Sennheiser headphones and earphones (GAIA, version 3). They are first asked which model they are. An unknown one is asked
//! for its battery only.
//!
//! Each message: FF, version, flags, length of the contents, maker, command, contents. In a command, two bits tell whether it
//! is an answer, a refusal or news that nobody asked for.
use super::bose::Queue;
use super::{Charge, Control, State, Talk, What};

const SERVICE: u128 = 0xa2129ff3_081b_4c45_8afe_469d9c4842ec;
const MAKER: [u8; 2] = [0x04, 0x95];
/// No message that matters is longer.
const LONGEST: usize = 255;

const NEWS: u16 = 0x0080;
const ANSWER: u16 = 0x0100;
const REFUSED: u16 = 0x0180;

const REGISTER: u16 = 0x0007;
const SENSOR: u16 = 0x0401;
const WORN: u16 = 0x0402;
const CHARGING: u16 = 0x0602;
const BATTERY: u16 = 0x0603;
const SET_SOUND: u16 = 0x0803;
const SOUND: u16 = 0x0804;
const SET_IN_EAR: u16 = 0x080c;
const IN_EAR: u16 = 0x080d;
const BANDS: u16 = 0x1000;
const SET_BAND: u16 = 0x1001;
/// Only heard, never sent: older firmware writes with it.
const CURVE_NEWS: u16 = 0x1002;
const CURVE: u16 = 0x1003;
const SET_BASS: u16 = 0x1008;
const BASS: u16 = 0x1009;
const MODEL: u16 = 0x1206;
const SET_HEAR: u16 = 0x1804;
const HEAR: u16 = 0x1805;
const SET_MODES: u16 = 0x1a00;
const MODES: u16 = 0x1a01;
const SET_LEVEL: u16 = 0x1a02;
const LEVEL: u16 = 0x1a03;
const SET_ANC: u16 = 0x1a04;
const ANC: u16 = 0x1a05;

/// In `MODES`, each mode is its number and whether it is on. Their order differs between models.
const ADAPTIVE: u8 = 3;

/// How a model's noise control works.
#[derive(Clone, Copy, PartialEq)]
enum Noise {
    None,
    /// Cancelling or transparency. This one is never off.
    On,
    /// Cancelling, transparency, off.
    Plain,
    /// Adaptive or by hand, with a level from cancelling to surroundings. This one can't be off.
    Level,
    LevelOff,
    /// The level, and transparency beside it.
    Momentum4,
}

struct Model {
    ids: &'static [&'static str],
    name: &'static str,
    noise: Noise,
    /// Over the head: one battery, and worn or not as a whole.
    band: bool,
    /// The presets are known for its equalizer.
    tone: bool,
}

const fn model(ids: &'static [&'static str], name: &'static str, noise: Noise, band: bool, tone: bool) -> Model {
    Model { ids, name, noise, band, tone }
}

static MODELS: [Model; 9] = [
    model(&["M4AEBT"], "MOMENTUM 4", Noise::Momentum4, true, true),
    model(&["M5AEBT"], "MOMENTUM 5", Noise::LevelOff, true, false),
    model(&["HDB 630", "HDBT"], "HDB 630", Noise::LevelOff, true, true),
    model(&["ACPAEBT", "ACP1"], "ACCENTUM Plus", Noise::Level, true, false),
    model(&["ACAEBT", "AC1"], "ACCENTUM", Noise::On, true, false),
    model(&["ATW1"], "ACCENTUM True Wireless", Noise::Plain, false, false),
    model(&["MTW3"], "MOMENTUM True Wireless 3", Noise::Plain, false, false),
    model(&["MTW4"], "MOMENTUM True Wireless 4", Noise::Plain, false, false),
    model(&["MSPORT1"], "MOMENTUM Sport", Noise::None, false, false),
];

/// Names in Bluetooth, without spaces.
const NAMES: [&str; 23] = [
    "momentum4", "momentum5", "momentumtw3", "momentumtw4", "momentumtw5", "momentumtruewireless3", "momentumtruewireless4",
    "momentumtruewireless5", "momentumsport", "accentum", "accentumplus", "accentumtw", "accentumtruewireless", "hdb630",
    "m4aebt", "m5aebt", "acaebt", "acpaebt", "mtw3", "mtw4", "mtw5", "atw1", "msport1",
];

/// Tenths of a decibel in the five bands.
const PRESETS: [(&str, [i8; 5]); 8] = [
    ("Neutral", [0, 0, 0, 0, 0]),
    ("Rock", [0, 20, 25, 15, -20]),
    ("Pop", [0, -25, 0, 25, 0]),
    ("Dance", [35, 20, -15, 15, 30]),
    ("Hip-Hop", [30, 15, -15, 0, -15]),
    ("Classical", [-20, -15, 0, 35, 40]),
    ("Movie", [0, 0, 20, 20, -20]),
    ("Jazz", [-32, 0, 22, 22, 0]),
];
const SWITCH: [&str; 2] = ["Off", "On"];
const PERCENT: [&str; 21] = ["0%", "5%", "10%", "15%", "20%", "25%", "30%", "35%", "40%", "45%", "50%", "55%", "60%", "65%", "70%", "75%", "80%", "85%", "90%", "95%", "100%"];

pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let name = name.to_lowercase().replace(' ', "");
    let name = name.strip_prefix("le-").unwrap_or(&name);
    let known = NAMES.contains(&name.strip_prefix("sennheiser").unwrap_or(name));
    (known && (services.is_empty() || services.contains(&SERVICE))).then(|| Box::new(Sennheiser::default()) as Box<dyn Talk>)
}

fn message(id: u16, contents: &[u8]) -> Vec<u8> {
    let [a, b] = id.to_be_bytes();
    [&[0xff, 3, 0, contents.len() as u8, MAKER[0], MAKER[1], a, b], contents].concat()
}

#[derive(Default)]
struct Sennheiser {
    message: Vec<u8>,
    queue: Queue,
    /// None until they said which model they are; then None inside for an unknown one.
    model: Option<Option<&'static Model>>,
    /// The groups of news that are still to be asked for. It holds until the connection ends.
    register: Vec<u8>,
    battery: Vec<u8>,
    /// Of headphones, or of the left and the right earphone. 1 is charging, 2 is charged up.
    charging: Vec<u8>,
    sensor: bool,
    in_ear: Option<bool>,
    /// The number of bands, and the lowest and highest value. None with older firmware, where other commands differ too.
    bands: Option<[u8; 3]>,
    /// Bass and curve were asked in this round.
    asked: bool,
    curve: Option<[i8; 5]>,
    /// 0 is without the equalizer, 1 with it, the others are sounds of their own.
    sound: Option<u8>,
    bass: Option<bool>,
    anc: Option<bool>,
    adaptive: Option<bool>,
    /// Transparency.
    hear: Option<bool>,
    /// From the most cancelling, 0, to the most surroundings, 100.
    level: Option<u8>,
}

impl Sennheiser {
    fn known(&self) -> Option<&'static Model> {
        self.model.flatten()
    }

    fn noise(&self) -> Noise {
        self.known().map_or(Noise::None, |m| m.noise)
    }

    fn noise_values(&self) -> &'static [u16] {
        match self.noise() {
            Noise::None => &[],
            Noise::On | Noise::Plain => &[ANC, HEAR],
            _ => &[ANC, MODES, LEVEL, HEAR],
        }
    }

    fn questions(&self) -> Vec<(u16, Vec<u8>)> {
        if self.model.is_none() {
            return vec![(MODEL, message(MODEL, &[]))];
        }
        let mut all: Vec<_> = self.register.iter().map(|g| (REGISTER, message(REGISTER, &[*g]))).collect();
        let mut ids = vec![CHARGING, BATTERY];
        if let Some(m) = self.known() {
            ids.extend([SENSOR, IN_EAR, BANDS]);
            if m.band {
                ids.push(WORN);
            }
            if m.tone {
                ids.push(SOUND);
            }
            ids.extend(self.noise_values());
        }
        all.extend(ids.into_iter().map(|i| (i, message(i, &[]))));
        all
    }

    fn controls(&self) -> Vec<Control> {
        let mut all = Vec::new();
        let mut add = |what, choices: &[&'static str], now| all.push(Control { what, choices: choices.to_vec(), now });
        match (self.noise(), self.anc, self.adaptive, self.hear) {
            (Noise::On, anc, _, Some(hear)) => {
                let now = if hear { Some(1) } else { (anc != Some(false)).then_some(0) };
                add(What::Noise, &["Noise cancelling", "Transparency"], now);
            }
            (Noise::Plain, Some(anc), _, Some(hear)) => {
                let now = if hear { 1 } else if anc { 0 } else { 2 };
                add(What::Noise, &["Noise cancelling", "Transparency", "Off"], Some(now));
            }
            (Noise::Momentum4, Some(anc), Some(adaptive), Some(hear)) => {
                let now = if !anc { 3 } else if hear { 2 } else { !adaptive as usize };
                add(What::Noise, &["Adaptive", "Noise cancelling", "Transparency", "Off"], Some(now));
            }
            (n @ (Noise::Level | Noise::LevelOff), Some(anc), Some(adaptive), hear) => {
                let now = match (anc, adaptive) {
                    (false, _) => (n == Noise::LevelOff).then_some(2),
                    (_, true) => Some(0),
                    _ => (hear != Some(true)).then_some(1),
                };
                add(What::Noise, if n == Noise::Level { &["Adaptive", "By hand"] } else { &["Adaptive", "By hand", "Off"] }, now);
            }
            _ => {}
        }
        // In the other modes the earphones choose the level themselves.
        let by_hand = self.anc == Some(true) && self.adaptive == Some(false) && self.hear != Some(true);
        if let Some(level) = self.level.filter(|_| by_hand && matches!(self.noise(), Noise::Momentum4 | Noise::Level | Noise::LevelOff)) {
            add(What::Ambient, &PERCENT, Some((level as usize + 2) / 5));
        }
        if let (Some([5, 0xc4, 0x3c]), Some(curve), Some(sound @ 0..=1), true) = (self.bands, self.curve, self.sound, self.known().is_some_and(|m| m.tone)) {
            add(What::Tone, &PRESETS.map(|p| p.0), PRESETS.iter().position(|p| sound == 1 && p.1 == curve));
        }
        for (what, on) in [(What::Bass, self.bass.filter(|_| self.bands.is_some())), (What::InEar, self.in_ear.filter(|_| self.sensor))] {
            if let Some(on) = on {
                add(what, &SWITCH, Some(on as usize));
            }
        }
        all
    }

    fn show_battery(&self, state: &mut State) {
        // 0 is an earphone that doesn't tell, which is not the same as an empty one.
        let part = |b: u8, charging: bool| (1..=100).contains(&b).then_some(Charge { percent: b, charging });
        let (left_on, right_on) = match self.charging[..] {
            [left, right] => (left == 1, right == 1),
            _ => (false, false),
        };
        // What is no longer told is gone.
        (state.left, state.right, state.case, state.whole) = (None, None, None, None);
        match self.battery[..] {
            [one] => state.whole = (one <= 100).then_some(Charge { percent: one, charging: self.charging.first() == Some(&1) }),
            [left, right] => (state.left, state.right) = (part(left, left_on), part(right, right_on)),
            // Nothing tells whether the case is charging.
            [left, right, case] => (state.left, state.right, state.case) = (part(left, left_on), part(right, right_on), part(case, false)),
            _ => {}
        }
    }

    fn heard(&mut self, id: u16, kind: u16, p: &[u8], state: &mut State) {
        if id == MODEL && self.model.is_none() && kind != NEWS {
            let text = if kind == ANSWER { p.split(|b| *b == 0).next().unwrap_or_default() } else { &[] };
            let text = String::from_utf8_lossy(text);
            // The colour follows after a space.
            let fits = |id: &&str| text.strip_prefix(*id).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
            let known = MODELS.iter().find(|m| m.ids.iter().any(|i| fits(&i)));
            self.model = Some(known);
            if let Some(m) = known {
                state.model = Some(format!("Sennheiser {}", m.name));
                self.register = vec![2, 3, 4, 8, 12, 13];
            }
            let more = self.questions();
            more.into_iter().for_each(|(i, b)| self.queue.add(i, b));
            return;
        }
        if id == REGISTER && kind != NEWS && !self.register.is_empty() {
            self.register.remove(0);
            return;
        }
        if self.model.is_none() {
            return;
        }
        // A refusal is like an answer that says nothing.
        let p = if kind == REFUSED { &[] } else { p };
        let on = match p {
            [b @ 0..=1] => Some(*b == 1),
            _ => None,
        };
        if matches!(id, BATTERY | CHARGING) {
            *(if id == BATTERY { &mut self.battery } else { &mut self.charging }) = p.to_vec();
            return self.show_battery(state);
        }
        let Some(m) = self.known() else { return };
        match (id, p) {
            (WORN, _) if m.band => state.worn = match p {
                [2] => Some([false; 2]),
                [3] => Some([true; 2]),
                _ => None,
            },
            (SENSOR, _) => self.sensor = on == Some(true),
            (IN_EAR, _) => self.in_ear = on,
            (BANDS, _) if kind != NEWS => {
                self.bands = p.first_chunk().copied();
                let Some([count, ..]) = self.bands.filter(|_| !self.asked) else {
                    state.controls = self.controls();
                    return;
                };
                self.asked = true;
                self.queue.add(BASS, message(BASS, &[]));
                if m.tone && count == 5 {
                    self.queue.add(CURVE, message(CURVE, &[0]));
                }
            }
            (CURVE | CURVE_NEWS, _) if (id == CURVE) == (kind != NEWS) => self.curve = p.try_into().ok().map(|c: [u8; 5]| c.map(|g| g as i8)),
            (SOUND, _) => self.sound = match p {
                [0, mode] => Some(*mode),
                _ => None,
            },
            (BASS, _) => self.bass = on,
            (ANC, _) => self.anc = on,
            (HEAR, _) => self.hear = on,
            (MODES, _) => self.adaptive = p.chunks_exact(2).find(|c| p.len() % 2 == 0 && c[0] == ADAPTIVE && c[1] <= 1).map(|c| c[1] == 1),
            (LEVEL, _) => self.level = match p {
                [l @ 0..=100] => Some(*l),
                _ => None,
            },
            _ => return,
        }
        state.controls = self.controls();
    }

    /// One whole message from the front of what came in. None when more has to come.
    fn next(&mut self) -> Option<(u16, Vec<u8>)> {
        loop {
            let start = self.message.iter().position(|b| *b == 0xff).unwrap_or(self.message.len());
            self.message.drain(..start);
            let m = &self.message;
            if m.len() < 4 {
                // What can't be a message isn't waited for.
                if m.get(1).is_none_or(|v| matches!(v, 3 | 4)) && m.get(2).is_none_or(|f| *f < 4) {
                    return None;
                }
                self.message.remove(0);
                continue;
            }
            let (sum, long) = (m[2] & 1, m[2] >> 1 & 1);
            let head = 8 + long as usize;
            let length = if long == 0 { m[3] as usize } else { u16::from_be_bytes([m[3], *m.get(4)?]) as usize };
            if !matches!(m[1], 3 | 4) || m[2] > 3 || length > LONGEST {
                self.message.remove(0);
                continue;
            }
            let end = head + length;
            if m.len() < end + sum as usize {
                return None;
            }
            let good = m[head - 4..head - 2] == MAKER && (sum == 0 || m[..=end].iter().fold(0, |x, b| x ^ b) == 0);
            let found = (u16::from_be_bytes([m[head - 2], m[head - 1]]), m[head..end].to_vec());
            self.message.drain(..end + sum as usize);
            if good {
                return Some(found);
            }
        }
    }
}

impl Talk for Sennheiser {
    fn services(&self) -> Vec<u128> {
        vec![SERVICE]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for b in bytes {
            self.message.push(*b);
            while let Some((command, contents)) = self.next() {
                let (id, kind) = (command & !REFUSED, command & REFUSED);
                // Without one of the bits it is a question, and nobody asks us.
                if kind == 0 {
                    continue;
                }
                self.heard(id, kind, &contents, state);
                if kind != NEWS {
                    out.extend(self.queue.answered(id, kind == REFUSED));
                }
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, _state: &State) -> Vec<Vec<u8>> {
        if !self.controls().iter().any(|c| c.what == what && choice < c.choices.len()) {
            return Vec::new();
        }
        let n = choice as u8;
        let adaptive = |on: u8| (SET_MODES, vec![ADAPTIVE, on]);
        let (on, off) = ((SET_ANC, vec![1]), (SET_ANC, vec![0]));
        let (hear, no_hear) = ((SET_HEAR, vec![1]), (SET_HEAR, vec![0]));
        let steps = match (what, self.noise(), choice) {
            (What::Noise, Noise::On, 0) if self.anc == Some(false) => vec![no_hear, on],
            (What::Noise, Noise::On, 0) => vec![no_hear],
            (What::Noise, Noise::On, _) => vec![hear],
            (What::Noise, Noise::Plain, 0) => vec![no_hear, on],
            (What::Noise, Noise::Plain, 1) => vec![hear],
            (What::Noise, Noise::Plain, _) => vec![no_hear, off],
            (What::Noise, Noise::Momentum4, 3) => vec![off],
            (What::Noise, Noise::Momentum4, 2) if self.anc == Some(true) => vec![hear],
            (What::Noise, Noise::Momentum4, 2) => vec![on, hear],
            (What::Noise, Noise::Momentum4, _) => {
                let mut steps = Vec::new();
                if self.hear == Some(true) {
                    steps.push(no_hear);
                }
                if choice == 0 {
                    steps.extend([on, adaptive(1)]);
                } else {
                    // Writing it sets the level back, so only when it is needed.
                    if self.adaptive == Some(true) {
                        steps.push(adaptive(0));
                    }
                    steps.push(on);
                }
                steps
            }
            (What::Noise, _, 0) => vec![on, adaptive(1)],
            (What::Noise, _, 1) => vec![adaptive(0), on],
            (What::Noise, ..) => vec![off],
            (What::Ambient, ..) => vec![(SET_LEVEL, vec![n * 5])],
            (What::Bass, ..) => vec![(SET_BASS, vec![n])],
            (What::InEar, ..) => vec![(SET_IN_EAR, vec![n])],
            (What::Tone, ..) => {
                let mut steps: Vec<_> = PRESETS[choice].1.iter().zip(0..).map(|(gain, band)| (SET_BAND, vec![band, *gain as u8])).collect();
                if self.sound == Some(0) {
                    steps.push((SET_SOUND, vec![0, 1]));
                }
                steps
            }
            _ => return Vec::new(),
        };
        // One value can change others, and a refusal in the middle leaves them half way.
        let questions: Vec<(u16, &[u8])> = match what {
            What::Tone => vec![(SOUND, &[]), (CURVE, &[0])],
            What::Bass => vec![(BASS, &[])],
            What::InEar => vec![(IN_EAR, &[])],
            _ => self.noise_values().iter().map(|i| (*i, &[][..])).collect(),
        };
        let steps = steps.into_iter().map(|(id, contents)| (id, message(id, &contents))).collect();
        self.queue.switch(what, steps, false, questions.into_iter().map(|(id, contents)| (id, message(id, contents))).collect())
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        self.asked = false;
        let all = self.questions();
        self.queue.start(all)
    }
}

#[cfg(test)]
#[path = "sennheiser_tests.rs"]
mod tests;
