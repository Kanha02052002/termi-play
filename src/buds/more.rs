//! Smaller brands. Many of them use the language of the chip's maker, so the files here are by language, with a table for
//! each brand: `gaia` (Qualcomm), `race` (Airoha), `abmate` (Bluetrum). What they all need is in this file.
use super::{Charge, Control, State, Talk, What};
use std::time::{Duration, Instant};

pub mod abmate;
pub mod baseus;
pub mod gaia;
pub mod pixel;
pub mod qcy;
pub mod race;
#[cfg(test)]
pub mod trial;

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let all: [fn(&str, &[u128]) -> Option<Box<dyn Talk>>; 6] = [gaia::find, race::find, abmate::find, qcy::find, baseus::find, pixel::find];
    all.iter().find_map(|f| f(name, services))
}

/// The serial port of most earphones. Many other things have it too, so it never says whose earphones they are.
pub const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;

pub const ON_OFF: &[(&str, u8)] = &[("Off", 0), ("On", 1)];

/// What the start of the bytes is.
pub enum Cut {
    /// Not the start of a message: leave out this many bytes.
    Skip(usize),
    /// Too short to tell.
    Wait,
    /// A message of this many bytes.
    Whole(usize),
}

/// The longest message that any language here takes. Anything longer is rubbish.
pub const LONGEST: usize = 2048;

/// Cuts what comes in into messages. Keeps at most `LONGEST` and one portion, so less than 4 KB.
#[derive(Default)]
pub struct Pieces(Vec<u8>);

impl Pieces {
    pub fn add(&mut self, bytes: &[u8], cut: impl Fn(&[u8]) -> Cut) -> Vec<Vec<u8>> {
        let mut whole = Vec::new();
        for portion in bytes.chunks(1024) {
            self.0.extend_from_slice(portion);
            let mut at = 0;
            while at < self.0.len() {
                let rest = &self.0[at..];
                at += match cut(rest) {
                    Cut::Whole(n) if n > 0 && n <= rest.len() => {
                        whole.push(rest[..n].to_vec());
                        n
                    }
                    Cut::Skip(n) => n.max(1),
                    // Waiting for more than a message can have would be waiting for ever.
                    _ if rest.len() >= LONGEST => 1,
                    _ => break,
                };
            }
            self.0.drain(..at.min(self.0.len()));
        }
        whole
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// 1 to 100. Zero means "not there" in these languages: an earphone with an empty battery doesn't talk.
pub fn percent(byte: u8, charging: bool) -> Option<Charge> {
    (1..=100).contains(&byte).then_some(Charge { percent: byte, charging })
}

/// The same, where the top bit means charging.
pub fn charge(byte: u8) -> Option<Charge> {
    percent(byte & 0x7f, byte & 0x80 != 0)
}

/// Puts a switch in the state, in the order of `What`, or renews it.
pub fn show(state: &mut State, what: What, choices: Vec<&'static str>, now: Option<usize>) {
    let new = Control { what, now: now.filter(|n| *n < choices.len()), choices };
    match state.controls.binary_search_by_key(&what, |c| c.what) {
        Ok(at) => state.controls[at] = new,
        Err(at) => state.controls.insert(at, new),
    }
}

pub fn hide(state: &mut State, what: What) {
    state.controls.retain(|c| c.what != what);
}

/// The earphones would not say it: what was shown may no longer be so.
pub fn unsure(state: &mut State, what: What) {
    if let Some(control) = state.controls.iter_mut().find(|c| c.what == what) {
        control.now = None;
    }
}

/// For a question that the earphones' own messages bring about: at most once a second, or they could make us ask for ever.
#[derive(Default)]
pub struct Seldom(Option<Instant>);

impl Seldom {
    pub fn now(&mut self) -> bool {
        self.at(Instant::now())
    }

    fn at(&mut self, now: Instant) -> bool {
        let yes = self.0.is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_secs(1));
        if yes {
            self.0 = Some(now);
        }
        yes
    }
}

/// A switch with a fixed table of words and the earphones' numbers. Only the first `sure` are always offered; the others
/// only while the earphones say that one is on, because not every model has them.
pub fn said(state: &mut State, what: What, table: &'static [(&'static str, u8)], sure: usize, value: u8) {
    let at = table.iter().position(|(_, v)| *v == value);
    let mut choices: Vec<&'static str> = table.iter().take(sure).map(|(word, _)| *word).collect();
    let now = match at {
        Some(at) if at >= sure => {
            choices.push(table[at].0);
            Some(sure)
        }
        at => at,
    };
    show(state, what, choices, now);
}

/// Adds something to send, once.
pub fn once(out: &mut Vec<Vec<u8>>, message: Vec<u8>) {
    if !out.contains(&message) {
        out.push(message);
    }
}

/// The earphones' number for a choice. Goes by the word, since the choices shown can be fewer than the table has.
pub fn wanted(state: &State, what: What, choice: usize, table: &[(&'static str, u8)]) -> Option<u8> {
    let word = *state.controls.iter().find(|c| c.what == what)?.choices.get(choice)?;
    table.iter().find(|(w, _)| *w == word).map(|(_, v)| *v)
}

/// Which of these models the name is, with or without the brand in front.
pub fn known<'a>(name: &str, brand: &str, models: &[&'a str]) -> Option<&'a str> {
    let name = name.trim().to_lowercase();
    let name = name.strip_prefix(&format!("{} ", brand.to_lowercase())).unwrap_or(&name).trim_start();
    models.iter().copied().find(|m| m.to_lowercase() == name)
}

#[cfg(test)]
#[path = "more/more_tests.rs"]
mod tests;
