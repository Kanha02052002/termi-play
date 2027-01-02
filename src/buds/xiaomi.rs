//! Xiaomi and Redmi: `FE DC BA`, flags, command, length, content, `EF`. There is no checksum, so every value is looked at twice.
//! Only the Redmi Buds 6 Lite: it answers without a login. The others want one first whose numbers come out of Xiaomi's app.
//! Sources: CREDITS.md. Tried with real earphones by their authors, not yet by TermiPlay.
use super::{Charge, Control, State, Talk, What};

/// Xiaomi's own, which phones and watches may have too: the name has to decide.
const SERVICE: u128 = 0x0000fd2d_0000_1000_8000_00805f9b34fb;
const HEAD: [u8; 3] = [0xfe, 0xdc, 0xba];
/// The longest that is known has under 100 bytes.
const LONGEST: usize = 1024;

const ABOUT: u8 = 0x02;
const SWITCH: u8 = 0x08;
const NOW: u8 = 0x09;
const NEWS: u8 = 0x0e;
const STORE: u8 = 0xf2;
const STORED: u8 = 0xf3;
const STORED_NEWS: u8 = 0xf4;

const TONE: u8 = 7;
const NOISE: u8 = 11;

const MODES: [&str; 3] = ["Off", "Noise cancelling", "Transparency"];
/// Just those that Xiaomi's app offers for them; the last is the curve that was made there.
const TONES: [(u8, &str); 5] = [(0, "Balanced"), (1, "Voices"), (5, "Bass boost"), (6, "Treble boost"), (10, "Custom")];

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    name.trim().eq_ignore_ascii_case(NAME).then(|| Box::new(Xiaomi::default()) as Box<dyn Talk>)
}
const NAME: &str = "Redmi Buds 6 Lite";

#[derive(Default)]
struct Xiaomi {
    buf: Vec<u8>,
    /// Counts our messages.
    count: u8,
    /// What was switched and isn't answered yet, by the number of the message: each is read back once.
    orders: Vec<(u8, u8)>,
}

fn message(flags: u8, what: u8, body: &[u8]) -> Vec<u8> {
    let mut m = HEAD.to_vec();
    m.extend([flags, what]);
    m.extend((body.len() as u16).to_be_bytes());
    m.extend(body);
    m.push(0xef);
    m
}

/// A list of: length, then that many bytes.
fn items(mut b: &[u8]) -> Vec<&[u8]> {
    let mut all = Vec::new();
    while let [n @ 1..=255, rest @ ..] = b {
        let Some(v) = rest.get(..*n as usize) else { break };
        all.push(v);
        b = &rest[v.len()..];
    }
    all
}

fn charge(b: u8) -> Option<Charge> {
    (b & 127 <= 100).then_some(Charge { percent: b & 127, charging: b & 128 != 0 })
}

fn control(s: &mut State, what: What, choices: Vec<&'static str>, now: Option<usize>) {
    s.controls.retain(|c| c.what != what);
    s.controls.push(Control { what, choices, now });
    s.controls.sort_by_key(|c| c.what);
}

impl Xiaomi {
    fn send(&mut self, what: u8, body: &[u8]) -> Vec<u8> {
        self.count = self.count.wrapping_add(1);
        message(0xc0, what, &[&[self.count], body].concat())
    }

    fn hear(&mut self, flags: u8, what: u8, body: &[u8], s: &mut State) -> Option<Vec<u8>> {
        let theirs = flags & 0x80 != 0;
        if let (false, [_, n, ..]) = (theirs, body) && let Some(i) = self.orders.iter().position(|o| *o == (what, *n)) {
            self.orders.remove(i);
            return Some(if what == SWITCH { self.send(NOW, &[255; 4]) } else { self.send(STORED, &[0, TONE]) });
        }
        let b = match (theirs, body) {
            (true, [_, b @ ..]) => b,
            (false, [0, _, b @ ..]) => b,
            _ => return None,
        };
        match (theirs, what) {
            (false, ABOUT) | (true, NEWS) => {
                let id = if theirs { 0 } else { 7 };
                let all = items(b).into_iter().find(|i| i[0] == id);
                // We asked for everything; what they say by themselves can be about something else.
                if all.is_some() || !theirs {
                    let c = |n| all.and_then(|a| a.get(n)).and_then(|c| charge(*c));
                    (s.left, s.right, s.case) = (c(1), c(2), c(3));
                    s.model = Some(NAME.into());
                }
            }
            (false, NOW) => {
                for i in items(b) {
                    if let [9, mode] = *i {
                        control(s, What::Noise, MODES.to_vec(), (mode < 3).then_some(mode as usize));
                    }
                }
            }
            // What is stored about the noise can be old; only when they say it by themselves is it so.
            (false, STORED) | (true, STORED_NEWS) => {
                for i in items(b) {
                    match *i {
                        [0, TONE, t] => control(s, What::Tone, TONES.iter().map(|t| t.1).collect(), TONES.iter().position(|x| x.0 == t)),
                        [0, NOISE, mode, ..] if theirs => control(s, What::Noise, MODES.to_vec(), (mode < 3).then_some(mode as usize)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        // Without an answer they repeat these.
        (flags & 0xc0 == 0xc0 && matches!(what, NEWS | STORED_NEWS)).then(|| message(0, what, &[0, body[0]]))
    }
}

impl Talk for Xiaomi {
    fn services(&self) -> Vec<u128> {
        vec![SERVICE]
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
            loop {
                let b = &self.buf[at..];
                if b.len() < 8 {
                    break;
                }
                let n = u16::from_be_bytes([b[5], b[6]]) as usize + 8;
                if b[..3] != HEAD || n > LONGEST {
                    at += 1;
                    continue;
                }
                let Some(m) = b.get(..n) else { break };
                if m[n - 1] != 0xef {
                    at += 1;
                    continue;
                }
                let m = m.to_vec();
                at += n;
                answers.extend(self.hear(m[3], m[4], &m[7..n - 1], state));
            }
            self.buf.drain(..at);
        }
        answers.truncate(64);
        answers
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        if !state.controls.iter().any(|c| c.what == what && choice < c.choices.len()) {
            return Vec::new();
        }
        let m = match what {
            What::Noise if choice < MODES.len() => self.send(SWITCH, &[2, 4, choice as u8]),
            What::Tone if choice < TONES.len() => self.send(STORE, &[3, 0, TONE, TONES[choice].0]),
            _ => return Vec::new(),
        };
        self.orders.drain(..self.orders.len().saturating_sub(15));
        self.orders.push((m[4], m[7]));
        vec![m]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        vec![self.send(ABOUT, &[255; 4]), self.send(NOW, &[255; 4]), self.send(STORED, &[0, TONE])]
    }
}

#[cfg(test)]
#[path = "xiaomi_tests.rs"]
mod tests;
