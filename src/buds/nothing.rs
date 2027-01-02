//! Nothing and CMF. What is known about their language, and from whom: `CREDITS.md`.
//!
//! A message: 55, control (2 bytes), command (2), length of the contents (2), number, contents, checksum (2); all little-endian.
//! Questions are C0xx and answered as 40xx; switches are F0xx and confirmed as 70xx; E0xx comes unasked.
//! Only the commands in this file are ever sent. Others find, rename or update the earphones, or restart them.
use super::{Charge, Control, State, Talk, What};

const SERVICE: u128 = 0xaeac4a03_dff5_498f_843a_34487cf133eb;

const START: u8 = 0x55;
const HEAD: usize = 8;
const LONGEST: usize = 512;
const HAS_SUM: u8 = 0x20;
const ERROR: u8 = 0x1F;

const BATTERY: u16 = 0xC007;
const IN_EAR: u16 = 0xC00E;
const NOISE: u16 = 0xC01E;
const TONE: u16 = 0xC01F;
const LOW_DELAY: u16 = 0xC041;
const BASS: u16 = 0xC04E;
const LISTENING: u16 = 0xC050;
const PUSHED_BATTERY: u16 = 0xE001;
const PUSHED_NOISE: u16 = 0xE003;
const SET_IN_EAR: u16 = 0xF004;
const SET_NOISE: u16 = 0xF00F;
const SET_TONE: u16 = 0xF010;
const SET_LISTENING: u16 = 0xF01D;
const SET_LOW_DELAY: u16 = 0xF040;
const SET_BASS: u16 = 0xF051;

const HIGH: u8 = 1;
const OFF: u8 = 5;
const TRANSPARENCY: u8 = 7;
/// Some tell "off" and "transparency" with these instead. They are never sent.
const TOLD_OFF: u8 = 0;
const TOLD_TRANSPARENCY: u8 = 0xFE;

/// A choice and its number on the air.
type Choices = &'static [(&'static str, u8)];

const SWITCH: [&str; 2] = ["Off", "On"];
const NOISES: [&str; 3] = ["Off", "Noise cancelling", "Transparency"];
const ALL: Choices = &[("Low", 3), ("Medium", 2), ("High", HIGH), ("Adaptive", 4)];
const THREE: Choices = &[("Low", 3), ("Medium", 2), ("High", HIGH)];
const TWO: Choices = &[("Low", 3), ("High", HIGH)];
const EQUALIZER: Choices = &[("Balanced", 0), ("More bass", 3), ("More treble", 2), ("Voice", 1)];
const MODES: Choices = &[("Pop", 3), ("Rock", 1), ("Electronic", 2), ("Vocals", 4), ("Classical", 5), ("Custom", 6)];
const LEVELS: [&str; 6] = ["Off", "1", "2", "3", "4", "5"];

#[derive(Clone, Copy, PartialEq)]
enum Bass {
    No,
    /// Five levels, sent as twice the level.
    Five,
    /// The same name is sold with five levels and with three, which count differently: only on and off, at the level they have.
    Own,
}

struct Model {
    name: &'static str,
    /// Other Bluetooth names, in small letters. Those that could be another brand's are in `vague`.
    also: &'static [&'static str],
    vague: &'static [&'static str],
    /// None: no noise control. Empty: a single strength.
    noise: Option<Choices>,
    /// The question for the equalizer, and its choices.
    tone: Option<(u16, Choices)>,
    bass: Bass,
    in_ear: bool,
}

const PLAIN: Model = Model { name: "", also: &[], vague: &[], noise: None, tone: None, bass: Bass::No, in_ear: false };
const CLASSIC: Option<(u16, Choices)> = Some((TONE, EQUALIZER));
const LISTEN: Option<(u16, Choices)> = Some((LISTENING, MODES));

/// Only what at least two sources say of a model. Where they disagree it is left out.
const MODELS: &[Model] = &[
    Model { name: "Nothing ear (1)", also: &["ear (1)"], noise: Some(TWO), tone: CLASSIC, in_ear: true, ..PLAIN },
    Model { name: "Nothing Ear (stick)", also: &["ear (stick)"], tone: CLASSIC, in_ear: true, ..PLAIN },
    Model { name: "Nothing Ear (2)", also: &["ear (2)"], noise: Some(ALL), tone: CLASSIC, in_ear: true, ..PLAIN },
    Model { name: "Nothing Ear", noise: Some(ALL), tone: CLASSIC, bass: Bass::Five, in_ear: true, ..PLAIN },
    Model { name: "Nothing Ear (a)", also: &["ear (a)"], noise: Some(ALL), tone: CLASSIC, bass: Bass::Five, in_ear: true, ..PLAIN },
    Model { name: "Nothing Ear (open)", also: &["ear (open)"], ..PLAIN },
    Model { name: "Nothing Ear (3)", also: &["ear (3)"], noise: Some(ALL), bass: Bass::Five, in_ear: true, ..PLAIN },
    Model { name: "Nothing Ear (3a)", also: &["ear (3a)"], noise: Some(ALL), in_ear: true, ..PLAIN },
    Model { name: "Nothing Headphone (1)", vague: &["headphone (1)"], noise: Some(ALL), bass: Bass::Five, ..PLAIN },
    Model { name: "Nothing Headphone (1) Pro", vague: &["headphone (1) pro"], noise: Some(ALL), ..PLAIN },
    Model { name: "Nothing Headphone (a)", vague: &["headphone (a)"], noise: Some(ALL), ..PLAIN },
    Model { name: "CMF Headphone Pro", vague: &["headphone pro"], noise: Some(ALL), tone: LISTEN, ..PLAIN },
    Model { name: "CMF Buds", noise: Some(&[]), tone: LISTEN, bass: Bass::Five, in_ear: true, ..PLAIN },
    Model { name: "CMF Buds Pro", vague: &["buds pro"], noise: Some(THREE), tone: CLASSIC, in_ear: true, ..PLAIN },
    Model { name: "CMF Buds Pro 2", vague: &["buds pro 2"], noise: Some(ALL), tone: LISTEN, bass: Bass::Own, in_ear: true, ..PLAIN },
    Model { name: "CMF Buds 2", vague: &["buds 2"], noise: Some(ALL), tone: LISTEN, bass: Bass::Own, in_ear: true, ..PLAIN },
    Model { name: "CMF Buds 2 Plus", vague: &["buds 2 plus"], noise: Some(ALL), tone: LISTEN, bass: Bass::Five, in_ear: true, ..PLAIN },
    Model { name: "CMF Buds 2a", vague: &["buds 2a"], noise: Some(&[]), tone: LISTEN, bass: Bass::Five, ..PLAIN },
    Model { name: "CMF Neckband Pro", vague: &["neckband pro"], noise: Some(THREE), tone: CLASSIC, ..PLAIN },
    Model { name: "CMF Buds Neo", vague: &["buds neo"], tone: LISTEN, ..PLAIN },
    Model { name: "CMF Clip Pro", vague: &["clip pro"], tone: LISTEN, ..PLAIN },
];

struct Nothing {
    /// None: only the battery is asked for.
    model: Option<&'static Model>,
    /// The number of the next message.
    next: u8,
    /// The latest questions and their numbers.
    asked: Vec<(u16, u8)>,
    kept: Vec<u8>,
    /// The strength to go back to, and the bass level, as the earphones said them.
    strength: Option<u8>,
    bass: Option<u8>,
    /// An equalizer setting whose number differs between models, once they said it.
    extra: Option<(&'static str, u8)>,
}

pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    make(name, services).map(|n| Box::new(n) as Box<dyn Talk>)
}

fn make(name: &str, services: &[u128]) -> Option<Nothing> {
    let name = name.trim().to_lowercase();
    let theirs = services.contains(&SERVICE);
    let model = MODELS.iter().find(|m| m.name.to_lowercase() == name || m.also.contains(&&*name) || theirs && m.vague.contains(&&*name));
    let brand = name.starts_with("nothing ") || name.starts_with("cmf ");
    let worn = name.split(|c: char| !c.is_alphabetic()).any(|word| matches!(word, "ear" | "buds" | "headphone" | "headphones" | "neckband" | "clip"));
    if model.is_none() && !(theirs && brand && worn) {
        return None;
    }
    Some(Nothing { model, next: 1, asked: Vec::new(), kept: Vec::new(), strength: None, bass: None, extra: None })
}

fn checksum(bytes: &[u8]) -> [u8; 2] {
    let mut sum = 0xFFFFu16;
    for byte in bytes {
        sum ^= *byte as u16;
        for _ in 0..8 {
            sum = if sum & 1 == 1 { sum >> 1 ^ 0xA001 } else { sum >> 1 };
        }
    }
    sum.to_le_bytes()
}

fn frame(command: u16, number: u8, contents: &[u8]) -> Vec<u8> {
    let (c, n) = (command.to_le_bytes(), (contents.len() as u16).to_le_bytes());
    let mut message = vec![START, 0x60, 0x01, c[0], c[1], n[0], n[1], number];
    message.extend(contents);
    let sum = checksum(&message);
    message.extend(sum);
    message
}

/// What the earphones said about `what`. `now` is None when it is a setting TermiPlay has no name for.
fn say(state: &mut State, what: What, choices: Vec<&'static str>, now: Option<usize>) {
    state.controls.retain(|c| c.what != what);
    state.controls.push(Control { what, choices, now });
    state.controls.sort_by_key(|c| c.what);
}

fn names(choices: Choices) -> Vec<&'static str> {
    choices.iter().map(|c| c.0).collect()
}

impl Nothing {
    fn send(&mut self, command: u16, contents: &[u8]) -> Vec<u8> {
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        if contents.is_empty() {
            if self.asked.len() >= 64 {
                self.asked.remove(0);
            }
            self.asked.push((command, number));
        }
        frame(command, number, contents)
    }

    /// Takes the first whole message out of `kept`: its command and contents.
    fn take(&mut self) -> Option<(u16, Vec<u8>)> {
        let mut at = 0;
        let found = loop {
            match self.kept[at..].iter().position(|b| *b == START) {
                Some(next) => at += next,
                None => {
                    at = self.kept.len();
                    break None;
                }
            }
            let rest = &self.kept[at..];
            if rest.len() < HEAD {
                break None;
            }
            let (control, command, number) = (rest[1], u16::from_le_bytes([rest[3], rest[4]]), rest[7]);
            let (length, summed) = (u16::from_le_bytes([rest[5], rest[6]]) as usize, control & HAS_SUM != 0);
            // Without a checksum only the two messages are believed that are known to come like that.
            let plausible = if summed { matches!(command >> 8, 0x40 | 0x70 | 0xE0) && length <= LONGEST } else { matches!(command, PUSHED_BATTERY | PUSHED_NOISE) && length <= 16 };
            if !plausible {
                at += 1;
                continue;
            }
            let end = HEAD + length;
            let Some(message) = rest.get(..end + if summed { 2 } else { 0 }) else { break None };
            // Older firmware sums up only the contents; then the number has to be that of a question.
            let sum = &message[end..];
            let good = !summed
                || sum == checksum(&message[..end])
                || sum == checksum(&message[HEAD..end]) && command >> 8 == 0x40 && self.asked.contains(&(command | 0x8000, number));
            if !good {
                at += 1;
                continue;
            }
            let contents = message[HEAD..end].to_vec();
            at += message.len();
            if control & ERROR == 0 {
                break Some((command, contents));
            }
        };
        self.kept.drain(..at);
        found
    }

    /// `whole`: an answer, which names every part that is there. Only the closed case is silent; a push may name one part.
    fn battery(&self, said: &[u8], whole: bool, state: &mut State) {
        let Some((count, parts)) = said.split_first() else { return };
        if *count == 0 || parts.len() != *count as usize * 2 {
            return;
        }
        if whole {
            (state.left, state.right, state.whole) = (None, None, None);
        }
        for part in parts.chunks_exact(2) {
            let charge = Some(Charge { percent: part[1] & 0x7F, charging: part[1] & 0x80 != 0 }).filter(|c| c.percent <= 100);
            match part[0] {
                2 => state.left = charge,
                3 => state.right = charge,
                4 => state.case = charge,
                6 => state.whole = charge,
                _ => {}
            }
        }
    }

    /// Groups of three: 1 is the mode, 2 the strength that comes back with noise cancelling.
    fn noise(&mut self, model: &Model, said: &[u8], state: &mut State) {
        let Some(strengths) = model.noise else { return };
        let of = |group: u8| said.chunks_exact(3).find(|g| g[0] == group).map(|g| g[1]);
        let Some(mode) = of(1) else { return };
        let cancelling = (1..OFF).contains(&mode);
        let now = match mode {
            TOLD_OFF | OFF => Some(0),
            TRANSPARENCY | TOLD_TRANSPARENCY => Some(2),
            _ => Some(1).filter(|_| cancelling),
        };
        self.strength = Some(mode).filter(|_| cancelling).or(of(2).filter(|s| (1..OFF).contains(s))).or(self.strength);
        say(state, What::Noise, NOISES.to_vec(), now);
        if !strengths.is_empty() {
            say(state, What::Strength, names(strengths), strengths.iter().position(|s| Some(s.1) == self.strength));
        }
    }

    fn tones(&self, known: Choices) -> Vec<(&'static str, u8)> {
        let extra = self.extra.into_iter();
        // Dirac is the first in their app, one's own setting the last.
        if self.extra.is_some_and(|e| e.0 == "Dirac") { extra.chain(known.iter().copied()).collect() } else { known.iter().copied().chain(extra).collect() }
    }

    fn tone(&mut self, asked: u16, known: Choices, id: u8, state: &mut State) {
        match (asked, id) {
            // 6 is somebody's "custom" too, but nobody else says so.
            (TONE, 5) => self.extra = Some(("Custom", id)),
            (LISTENING, 0 | 7) => self.extra = Some(("Dirac", id)),
            _ => {}
        }
        let all = self.tones(known);
        say(state, What::Tone, all.iter().map(|t| t.0).collect(), all.iter().position(|t| t.1 == id));
    }

    fn bass(&mut self, model: &Model, on: bool, level: u8, state: &mut State) {
        self.bass = Some(level);
        match model.bass {
            Bass::No => {}
            Bass::Own if level > 0 => say(state, What::Bass, SWITCH.to_vec(), Some(on as usize)),
            Bass::Five if level % 2 == 0 && (level > 0 || !on) => say(state, What::Bass, LEVELS.to_vec(), Some(if on { level as usize / 2 } else { 0 })),
            _ => {
                self.bass = None;
                state.controls.retain(|c| c.what != What::Bass);
            }
        }
    }

    fn heard(&mut self, command: u16, said: &[u8], state: &mut State) {
        if matches!(command, 0x4007 | PUSHED_BATTERY) {
            self.battery(said, command != PUSHED_BATTERY, state);
        }
        let Some(model) = self.model else { return };
        state.model = Some(model.name.to_string());
        match (command, said) {
            (0x401E | PUSHED_NOISE, _) => self.noise(model, said, state),
            (0x401F, [id, ..]) | (0x4050, [id, ..]) => {
                if let Some((asked, known)) = model.tone.filter(|t| t.0 == command | 0x8000) {
                    self.tone(asked, known, *id, state);
                }
            }
            (0x4041, [value @ 0..=2, ..]) => say(state, What::LowDelay, SWITCH.to_vec(), Some((*value == 1) as usize)),
            (0x400E, [1..=255, 1, on @ 0..=1, ..]) if model.in_ear => say(state, What::InEar, SWITCH.to_vec(), Some(*on as usize)),
            (0x404E, [on @ 0..=1, level @ 0..=10, ..]) => self.bass(model, *on == 1, *level, state),
            _ => {}
        }
    }

    /// The command and contents that switch `what` to the choice with this name, and the question that reads it back.
    fn order(&self, model: &Model, what: What, choice: &str) -> Option<(u16, Vec<u8>, u16)> {
        let strengths = model.noise.unwrap_or(&[]);
        let of = |list: &[(&str, u8)]| list.iter().find(|c| c.0 == choice).map(|c| c.1);
        let on = SWITCH.iter().position(|c| *c == choice).map(|i| i as u8);
        Some(match what {
            What::Noise if model.noise.is_some() => {
                let back = self.strength.filter(|s| strengths.iter().any(|known| known.1 == *s)).unwrap_or(HIGH);
                let code = [OFF, back, TRANSPARENCY][NOISES.iter().position(|c| *c == choice)?];
                (SET_NOISE, vec![1, code, 0], NOISE)
            }
            // This also switches noise cancelling on: they have no message for the strength alone.
            What::Strength => (SET_NOISE, vec![1, of(strengths)?, 0], NOISE),
            What::Tone => {
                let (asked, known) = model.tone?;
                (if asked == TONE { SET_TONE } else { SET_LISTENING }, vec![of(&self.tones(known))?, 0], asked)
            }
            What::Bass => {
                let level = self.bass?;
                let contents = match model.bass {
                    Bass::No => return None,
                    Bass::Own => vec![on?, level],
                    Bass::Five => match LEVELS.iter().position(|c| *c == choice)? {
                        0 => vec![0, level],
                        chosen => vec![1, chosen as u8 * 2],
                    },
                };
                (SET_BASS, contents, BASS)
            }
            What::LowDelay => (SET_LOW_DELAY, vec![2 - on?], LOW_DELAY),
            What::InEar if model.in_ear => (SET_IN_EAR, vec![1, 1, on?], IN_EAR),
            _ => return None,
        })
    }
}

impl Talk for Nothing {
    fn services(&self) -> Vec<u128> {
        vec![SERVICE]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        for piece in bytes.chunks(1024) {
            self.kept.extend(piece);
            while let Some((command, said)) = self.take() {
                self.heard(command, &said, state);
            }
        }
        Vec::new()
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let chosen = state.controls.iter().find(|c| c.what == what).and_then(|c| c.choices.get(choice));
        let Some((command, contents, back)) = self.model.zip(chosen).and_then(|(model, chosen)| self.order(model, what, chosen)) else { return Vec::new() };
        vec![self.send(command, &contents), self.send(back, &[])]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let mut questions = vec![BATTERY];
        if let Some(model) = self.model {
            questions.extend(model.noise.map(|_| NOISE));
            questions.extend(model.tone.map(|t| t.0));
            questions.extend(Some(BASS).filter(|_| model.bass != Bass::No));
            questions.push(LOW_DELAY);
            questions.extend(Some(IN_EAR).filter(|_| model.in_ear));
        }
        questions.into_iter().map(|q| self.send(q, &[])).collect()
    }
}

#[cfg(test)]
fn starting_at(name: &str, next: u8) -> Box<dyn Talk> {
    Box::new(Nothing { next, ..make(name, &[]).unwrap() })
}

#[cfg(test)]
#[path = "nothing_tests.rs"]
mod tests;
