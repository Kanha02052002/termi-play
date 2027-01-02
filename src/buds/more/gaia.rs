//! Qualcomm's language in its older form, as SoundPEATS and EarFun use it: FF, version, flags, length, maker, command, value.
//! A question `03 xx` is answered by `83 xx`, 00 and the value; other earphones than these may mean something else by a number,
//! so each brand has its own table. What a model doesn't have, it doesn't answer, and then it isn't shown.
use super::super::{State, Talk, What};
use super::{Cut, ON_OFF, Pieces, SERIAL, charge, hide, known, percent, said, show, unsure, wanted};

#[derive(Clone, Copy)]
pub struct Row {
    pub what: What,
    pub get: u16,
    pub set: u16,
    /// Words and numbers. With `list` only those that the earphones name are offered.
    pub table: &'static [(&'static str, u8)],
    pub sure: usize,
    /// Answered by all levels there are, each with 1 behind it when it is the one in use.
    pub list: bool,
}

impl Row {
    pub const fn switch(what: What, get: u16, set: u16) -> Row {
        Row { what, get, set, table: ON_OFF, sure: 2, list: false }
    }
}

pub struct Gaia {
    model: String,
    /// The questions for left, right and case.
    batteries: [u16; 3],
    /// The top bit of a battery means charging.
    charging: bool,
    rows: Vec<Row>,
    pieces: Pieces,
}

const MAKER: u16 = 0x000a;

pub fn frame(command: u16, value: &[u8]) -> Vec<u8> {
    let mut f = vec![0xff, 4, 0, value.len() as u8];
    f.extend(MAKER.to_be_bytes());
    f.extend(command.to_be_bytes());
    f.extend(value);
    f
}

fn cut(b: &[u8]) -> Cut {
    match *b {
        [0xff, 3 | 4, 0, length, ..] => Cut::Whole(8 + length as usize),
        [0xff] | [0xff, 3 | 4] | [0xff, 3 | 4, 0] => Cut::Wait,
        _ => Cut::Skip(1),
    }
}

impl Gaia {
    pub fn new(model: String, batteries: [u16; 3], charging: bool, rows: Vec<Row>) -> Gaia {
        Gaia { model, batteries, charging, rows, pieces: Pieces::default() }
    }

    fn hear(&self, command: u16, value: &[u8], state: &mut State) {
        let battery = self.batteries.iter().position(|b| *b == command);
        // The first byte is 00 when it went well.
        let value = match value {
            [0, value @ ..] => value,
            [_, ..] if battery.is_some() => &[0],
            [_, ..] => {
                if let Some(row) = self.rows.iter().find(|r| r.get == command) {
                    unsure(state, row.what);
                }
                return;
            }
            _ => return,
        };
        if let Some(part) = battery {
            let [b] = *value else { return };
            let now = if self.charging { charge(b) } else { percent(b, false) };
            *[&mut state.left, &mut state.right, &mut state.case][part] = now;
        } else if let Some(row) = self.rows.iter().find(|r| r.get == command) {
            if row.list {
                let named: Vec<(&'static str, u8)> = value.chunks_exact(2).filter_map(|p| Some((row.table.iter().find(|(_, code)| *code == p[0])?.0, p[1]))).collect();
                if named.is_empty() {
                    hide(state, row.what);
                } else {
                    show(state, row.what, named.iter().map(|n| n.0).collect(), named.iter().position(|n| n.1 == 1));
                }
            } else if let [b] = *value {
                said(state, row.what, row.table, row.sure, b);
            }
        } else {
            return;
        }
        state.model = Some(self.model.clone());
    }
}

impl Talk for Gaia {
    fn services(&self) -> Vec<u128> {
        vec![SERIAL]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        for f in self.pieces.add(bytes, cut) {
            let word = |at: usize| u16::from_be_bytes([f[at], f[at + 1]]);
            if word(4) == MAKER && word(6) & 0x8000 != 0 {
                self.hear(word(6) & 0x7fff, &f[8..], state);
            }
        }
        Vec::new()
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let Some(row) = self.rows.iter().find(|r| r.what == what) else { return Vec::new() };
        let Some(value) = wanted(state, what, choice, row.table) else { return Vec::new() };
        vec![frame(row.set, &[value]), frame(row.get, &[])]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        self.batteries.iter().copied().chain(self.rows.iter().map(|r| r.get)).map(|c| frame(c, &[])).collect()
    }
}

/// EarFun's models with a Qualcomm chip. Those with EarFun's own language share the brand but nothing else, so the name
/// has to be one of these. Behind it: whether it has noise cancelling, and two devices without a restart.
const EARFUN: &[(&str, bool, bool)] =
    &[("Free Pro 3", true, true), ("Air Pro 3", true, true), ("Air Pro 4", true, false), ("Air Pro 4+", true, false), ("Air Pro 4+AI", true, false), ("Air Pro 5", true, false), ("Air S", true, false), ("Free 2S", false, false)];

pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    if !name.to_lowercase().starts_with("earfun") {
        return None;
    }
    let model = known(name, "EarFun", &EARFUN.iter().map(|m| m.0).collect::<Vec<_>>())?;
    let (_, noise, two) = *EARFUN.iter().find(|m| m.0 == model)?;
    let mut rows = vec![Row::switch(What::LowDelay, 0x0313, 0x0312)];
    if noise {
        rows.push(Row { what: What::Noise, get: 0x0315, set: 0x0314, table: &[("Off", 0), ("Noise cancelling", 1), ("Transparency", 2), ("Adaptive", 3), ("Wind", 4)], sure: 3, list: false });
        if !matches!(model, "Air Pro 3" | "Air S") {
            rows.push(Row { what: What::Ambient, get: 0x033d, set: 0x033c, table: &[("Normal", 0), ("Full", 1)], sure: 2, list: false });
        }
    }
    if two {
        rows.push(Row::switch(What::TwoDevices, 0x0326, 0x0327));
    }
    if model == "Air Pro 4" {
        // The other way round: 0 is on.
        rows.push(Row { what: What::InEar, get: 0x034a, set: 0x0349, table: &[("Off", 1), ("On", 0)], sure: 2, list: false });
    }
    let charging = matches!(model, "Air Pro 4+" | "Air Pro 4+AI" | "Air Pro 5");
    Some(Box::new(Gaia::new(format!("EarFun {model}"), [0x0306, 0x0307, 0x0317], charging, rows)))
}

#[cfg(test)]
#[path = "gaia_tests.rs"]
mod tests;
