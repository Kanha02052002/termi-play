//! Soundcore (Anker), over RFCOMM. The earphones answer one question with everything they know, and where each thing sits in that
//! answer depends on the model. So the model has to be known first: by the last digits of Soundcore's own service, or by the name.
//! Sources: CREDITS.md. The switches of the Space A40 are confirmed by somebody who has one. About 20 more models have recorded answers
//! (among them P30i, Q20i, Life Note 3i, P40i, AeroClip, Space 2 and Space One Pro); the rest comes from tables. Nothing was tried by TermiPlay.
use super::{Charge, Control, State, Talk, What};
use std::time::{Duration, Instant};

/// The last five digits say the model, such as b3936 for the A3936 and d1402 for the D1402.
const OWN: u128 = 0x0cf12d31_fac3_4553_bd80_d6832e700000;
const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;
/// The longest answer known has 250 bytes.
const LONGEST: usize = 1024;
/// So long an order without an answer still counts for the next one.
const WISH: Duration = Duration::from_secs(3);

const STATE: [u8; 2] = [1, 1];
const SET_GAME: [u8; 2] = [1, 0x87];
const SET_TONE: [u8; 2] = [2, 0x83];
const SET_NOISE: [u8; 2] = [6, 0x81];
const SET_TWO: [u8; 2] = [0x0b, 0x84];

#[derive(Clone, Copy, PartialEq)]
enum Parts {
    /// Left, right, left charging, right charging, from byte 2.
    Pair,
    /// The same without charging.
    Levels,
    /// Level and charging, from byte 0.
    One,
}
use Parts::*;

/// Where things are in the answer. 0: this model doesn't have it, or it isn't known well enough.
#[derive(Clone, Copy)]
struct Model {
    id: u32,
    /// Without "Soundcore" in front.
    names: &'static [&'static str],
    parts: Parts,
    /// Steps of the battery, and what is added first.
    steps: (u8, u8),
    /// Place, steps, added.
    case: (usize, u8, u8),
    /// Place and length. Only where a recording or Soundcore's own program shows how it is written back.
    noise: (usize, usize),
    two: usize,
    game: usize,
    tone: (usize, Tones),
    /// Recorded: strength 1 to 5, and "adaptive".
    strength: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Tones {
    No,
    /// All 22, and Bass Booster has a number of its own.
    All,
    /// Only the ones that were recorded from this model.
    These(&'static [u16], usize),
}

const fn m(id: u32, names: &'static [&'static str], parts: Parts, steps: (u8, u8)) -> Model {
    Model { id, names, parts, steps, case: (0, 0, 0), noise: (0, 0), two: 0, game: 0, tone: (0, Tones::No), strength: false }
}

/// The Life P3 and what came after it. Their case is left out: the sources count it in fifths, but a Note 3i said 99.
const fn p3(id: u32, names: &'static [&'static str]) -> Model {
    Model { noise: (116, 4), two: 128, game: 124, ..m(id, names, Pair, (5, 0)) }
}

#[rustfmt::skip]
const MODELS: [Model; 46] = [
    Model { noise: (35, 6), two: 41, tone: (23, Tones::All), ..m(0xa3004, &["Q20i"], One, (5, 0)) },
    m(0xa3005, &["Q11i"], One, (10, 1)),
    Model { two: 36, tone: (23, Tones::All), ..m(0xa3012, &["H30i"], One, (10, 1)) },
    Model { noise: (35, 4), ..m(0xa3025, &["Life Q20", "Q20"], One, (5, 0)) },
    Model { noise: (35, 4), ..m(0xa3027, &["Life Q35", "Q35"], One, (5, 0)) },
    Model { noise: (35, 4), ..m(0xa3028, &["Q30", "Life Q30"], One, (5, 0)) },
    Model { noise: (35, 4), ..m(0xa3029, &["Life Tune", "Tune", "Life Tune XR"], One, (5, 0)) },
    Model { noise: (35, 4), ..m(0xa3030, &["Life Tune Pro"], One, (5, 0)) },
    m(0xa3033, &["Life 2 Neo", "Q10i"], One, (5, 0)),
    m(0xa3035, &["Space One"], One, (5, 0)),
    m(0xa3040, &["Space Q45"], One, (5, 0)),
    m(0xa3062, &["Space One Pro"], One, (10, 1)),
    m(0xd1402, &["Space 2"], One, (10, 1)),
    Model { case: (35, 5, 0), ..m(0xa3330, &["C30i"], Levels, (5, 0)) },
    Model { case: (35, 10, 1), ..m(0xa3388, &["AeroClip"], Levels, (10, 1)) },
    m(0xa3876, &["V20i"], Levels, (10, 1)),
    m(0xd1101, &["C50i"], Levels, (10, 1)),
    m(0xd1301, &["Sleep A30", "Sleep A30 Special"], Levels, (10, 1)),
    Model { case: (126, 10, 1), tone: (30, Tones::These(&[1, 15, 4, 17, 2], 1)), ..m(0xa6611, &["Sleep A20"], Levels, (10, 1)) },
    m(0xa6610, &["Sleep A10"], Pair, (5, 0)),
    m(0xa3850, &["VR P10"], Pair, (5, 0)),
    m(0xa3909, &["Liberty 2 Pro"], Pair, (5, 0)),
    m(0xa3910, &["Liberty Air2", "Liberty Air 2"], Pair, (5, 0)),
    m(0xa3913, &["Liberty 2"], Pair, (5, 0)),
    m(0xa3926, &["Life Dot 2S", "Liberty Neo 2"], Pair, (4, 0)),
    m(0xa3927, &["Life A1", "A1"], Pair, (4, 0)),
    Model { noise: (77, 4), ..m(0xa3930, &["Liberty 2 Pro+"], Pair, (5, 0)) },
    Model { noise: (36, 4), ..m(0xa3931, &["Life Dot 2 NC", "Life Dot 2 XR"], Pair, (5, 0)) },
    Model { noise: (36, 4), ..m(0xa3935, &["Life A2 NC", "Life A2 NC+"], Pair, (5, 0)) },
    Model { noise: (77, 4), ..m(0xa3951, &["Liberty Air 2 Pro"], Pair, (5, 0)) },
    Model { two: 0, ..p3(0xa3933, &["Life Note 3"]) },
    Model { two: 0, ..p3(0xa3939, &["Life P3", "P3"]) },
    p3(0xa3982, &["Life Dot 3i", "Dot 3i"]),
    Model { case: (125, 100, 0), tone: (32, Tones::These(&[14, 16, 19, 13, 21], 2)), ..p3(0xa3983, &["Life Note 3i", "Note 3i"]) },
    p3(0xa3992, &["Life A3i", "A3i"]),
    p3(0xa3993, &["Life P3i", "P3i"]),
    Model { case: (124, 100, 0), noise: (117, 6), two: 127, game: 130, ..m(0xa3936, &["Space A40"], Pair, (5, 0)) },
    Model { case: (139, 5, 0), noise: (126, 7), ..m(0xa3947, &["Liberty 4 NC"], Pair, (5, 0)) },
    m(0xa3948, &["A20i", "A25i"], Pair, (5, 0)),
    m(0xa3949, &["P20i", "P25i", "R50i"], Pair, (5, 0)),
    Model { noise: (129, 6), two: 147, ..m(0xa3953, &["Liberty 4"], Pair, (5, 0)) },
    Model { case: (37, 5, 0), ..m(0xa3955, &["P40i"], Pair, (5, 0)) },
    Model { case: (37, 10, 1), ..m(0xa3957, &["Liberty 5"], Pair, (10, 1)) },
    Model { noise: (64, 7), two: 73, game: 78, strength: true, ..m(0xa3959, &["P30i", "R50i NC"], Pair, (10, 0)) },
    Model { case: (37, 5, 0), ..m(0xa3968, &["Sport X20"], Pair, (5, 0)) },
    Model { case: (37, 10, 1), ..m(0xd1205, &["P42i"], Pair, (10, 1)) },
];

/// Number, name, eight bands, and the same bands as the chip needs them (the program works those out; here they are as recorded).
#[rustfmt::skip]
const TONES: [(u16, &str, [u8; 8], [u8; 8]); 22] = [
    (0x0000, "Signature", [0x78, 0x78, 0x78, 0x78, 0x78, 0x78, 0x78, 0x78], [0x78, 0x78, 0x78, 0x78, 0x78, 0x78, 0x78, 0x78]),
    (0x0001, "Acoustic", [0xa0, 0x82, 0x8c, 0x8c, 0xa0, 0xa0, 0xa0, 0x8c], [0x7d, 0x76, 0x7b, 0x78, 0x7c, 0x7a, 0x7c, 0x79]),
    (0x7e7e, "Bass Booster", [0xa0, 0x96, 0x82, 0x78, 0x78, 0x78, 0x78, 0x78], [0x7b, 0x7a, 0x78, 0x78, 0x78, 0x78, 0x78, 0x78]),
    (0x0003, "Bass Reducer", [0x50, 0x5a, 0x6e, 0x78, 0x78, 0x78, 0x78, 0x78], [0x75, 0x76, 0x78, 0x78, 0x78, 0x78, 0x78, 0x78]),
    (0x0004, "Classical", [0x96, 0x96, 0x64, 0x64, 0x78, 0x8c, 0x96, 0xa0], [0x7a, 0x7c, 0x74, 0x77, 0x78, 0x7a, 0x79, 0x7d]),
    (0x0005, "Podcast", [0x5a, 0x8c, 0xa0, 0xa0, 0x96, 0x8c, 0x78, 0x64], [0x74, 0x7b, 0x7a, 0x7b, 0x79, 0x7a, 0x78, 0x75]),
    (0x0006, "Dance", [0x8c, 0x5a, 0x6e, 0x82, 0x8c, 0x8c, 0x82, 0x5a], [0x7c, 0x73, 0x78, 0x78, 0x7a, 0x79, 0x7b, 0x73]),
    (0x0007, "Deep", [0x8c, 0x82, 0x96, 0x96, 0x8c, 0x64, 0x50, 0x46], [0x7a, 0x77, 0x7b, 0x79, 0x7b, 0x76, 0x76, 0x73]),
    (0x0008, "Electronic", [0x96, 0x8c, 0x64, 0x8c, 0x82, 0x8c, 0x96, 0x96], [0x7a, 0x7b, 0x73, 0x7d, 0x77, 0x7a, 0x7a, 0x7b]),
    (0x0009, "Flat", [0x64, 0x64, 0x6e, 0x78, 0x78, 0x78, 0x64, 0x64], [0x76, 0x77, 0x77, 0x78, 0x78, 0x79, 0x76, 0x76]),
    (0x000a, "Hip-Hop", [0x8c, 0x96, 0x6e, 0x6e, 0x8c, 0x6e, 0x8c, 0x96], [0x79, 0x7c, 0x76, 0x76, 0x7d, 0x74, 0x7b, 0x7b]),
    (0x000b, "Jazz", [0x8c, 0x8c, 0x64, 0x64, 0x78, 0x8c, 0x96, 0xa0], [0x79, 0x7b, 0x75, 0x77, 0x78, 0x7a, 0x79, 0x7d]),
    (0x000c, "Latin", [0x78, 0x78, 0x64, 0x64, 0x64, 0x78, 0x96, 0xaa], [0x78, 0x79, 0x76, 0x77, 0x76, 0x78, 0x7a, 0x7e]),
    (0x000d, "Lounge", [0x6e, 0x8c, 0xa0, 0x96, 0x78, 0x64, 0x8c, 0x82], [0x76, 0x7a, 0x7b, 0x7a, 0x78, 0x74, 0x7c, 0x78]),
    (0x000e, "Piano", [0x78, 0x96, 0x96, 0x8c, 0xa0, 0xaa, 0x96, 0xa0], [0x77, 0x7b, 0x7a, 0x78, 0x7b, 0x7c, 0x78, 0x7d]),
    (0x000f, "Pop", [0x6e, 0x82, 0x96, 0x96, 0x82, 0x6e, 0x64, 0x5a], [0x77, 0x79, 0x7a, 0x7a, 0x79, 0x77, 0x77, 0x75]),
    (0x0010, "R&B", [0xb4, 0x8c, 0x64, 0x64, 0x8c, 0x96, 0x96, 0xa0], [0x7e, 0x79, 0x76, 0x75, 0x7b, 0x7a, 0x79, 0x7d]),
    (0x0011, "Rock", [0x96, 0x8c, 0x6e, 0x6e, 0x82, 0x96, 0xa0, 0xaa], [0x7a, 0x7a, 0x76, 0x77, 0x79, 0x7a, 0x7a, 0x7e]),
    (0x0012, "Small Speakers", [0xa0, 0x96, 0x82, 0x78, 0x64, 0x5a, 0x50, 0x50], [0x7b, 0x7a, 0x78, 0x79, 0x76, 0x76, 0x75, 0x74]),
    (0x0013, "Spoken Word", [0x5a, 0x64, 0x82, 0x8c, 0x8c, 0x82, 0x78, 0x5a], [0x76, 0x76, 0x7a, 0x79, 0x7a, 0x78, 0x79, 0x74]),
    (0x0014, "Treble Booster", [0x64, 0x64, 0x64, 0x6e, 0x82, 0x8c, 0x8c, 0xa0], [0x76, 0x77, 0x77, 0x77, 0x79, 0x7a, 0x78, 0x7d]),
    (0x0015, "Treble Reducer", [0x78, 0x78, 0x78, 0x64, 0x5a, 0x50, 0x50, 0x3c], [0x78, 0x78, 0x79, 0x76, 0x77, 0x75, 0x77, 0x71]),
];
const BOOSTER: u16 = 0x7e7e;

const MODES: [(&str, u8); 3] = [("Off", 2), ("Noise cancelling", 0), ("Transparency", 1)];
const STRENGTH: [&str; 6] = ["Adaptive", "1", "2", "3", "4", "5"];

fn model(name: &str, services: &[u128]) -> Option<(Model, Vec<u128>)> {
    if let Some(s) = services.iter().find(|s| *s & !0xfffff == OWN) {
        // The P25i and the R50i have numbers that follow the P20i's.
        let id = match *s as u32 & 0xfffff {
            0xb394a | 0xb394b => 0xa3949,
            0xb392b => 0xa3926,
            id if id >> 16 == 0xb => id - 0x10000,
            id => id,
        };
        return Some((*MODELS.iter().find(|m| m.id == id)?, vec![*s]));
    }
    let name = name.trim().to_ascii_lowercase();
    let name = name.strip_prefix("anker ").unwrap_or(&name).strip_prefix("soundcore ")?.trim().to_string();
    let m = MODELS.iter().find(|m| m.names.iter().any(|n| n.eq_ignore_ascii_case(&name)))?;
    let own = OWN | if m.id >> 16 == 0xa { m.id as u128 + 0x10000 } else { m.id as u128 };
    // When Windows tells the services and Soundcore's own isn't there, it is an older one that uses the serial port.
    Some((*m, if services.is_empty() { vec![own, SERIAL] } else { vec![SERIAL] }))
}

/// None when they are not of this brand, or a model that is not known well enough. Soundcore's speakers have the same service, so an
/// unknown number is not asked at all.
pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let (model, services) = model(name, services)?;
    Some(Box::new(Soundcore { model, services, buf: Vec::new(), block: Vec::new(), orders: Vec::new(), wish: None }))
}

struct Soundcore {
    model: Model,
    services: Vec<u128>,
    buf: Vec<u8>,
    /// The noise settings as they are: they are always sent all together.
    block: Vec<u8>,
    /// As they were just asked to be, and when: for a second order before the answer. They may also have refused it.
    wish: Option<(Vec<u8>, Instant)>,
    /// What was switched and isn't confirmed yet: each is read back once.
    orders: Vec<[u8; 2]>,
}

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, b| a.wrapping_add(*b))
}

fn message(what: [u8; 2], body: &[u8]) -> Vec<u8> {
    let mut m = vec![8, 0xee, 0, 0, 0, what[0], what[1]];
    m.extend((body.len() as u16 + 10).to_le_bytes());
    m.extend(body);
    m.push(sum(&m));
    m
}

fn percent(level: u8, (steps, more): (u8, u8)) -> Option<u8> {
    let n = level.checked_add(more).filter(|n| *n <= steps && steps > 0)?;
    Some((n as u32 * 100 / steps as u32) as u8)
}

/// Puts a new level in, and keeps what was known about charging.
fn put(c: &mut Option<Charge>, percent: Option<u8>, charging: Option<bool>) {
    *c = percent.map(|percent| Charge { percent, charging: charging.or(c.map(|c| c.charging)).unwrap_or(false) });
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

fn switch(s: &mut State, what: What, b: Option<&u8>) {
    match b {
        Some(b @ 0..=1) => control(s, what, vec!["Off", "On"], Some(*b as usize)),
        _ => unknown(s, what),
    }
}

impl Soundcore {
    fn tones(&self) -> Vec<usize> {
        (0..TONES.len()).filter(|i| match self.model.tone.1 {
            Tones::No => false,
            Tones::All => true,
            Tones::These(ids, _) => ids.contains(&self.number(*i)),
        }).collect()
    }

    /// Bass Booster is 2 in some models.
    fn number(&self, i: usize) -> u16 {
        if TONES[i].0 == BOOSTER && self.model.tone.1 != Tones::All { 2 } else { TONES[i].0 }
    }

    fn noise(&mut self, b: &[u8], s: &mut State) {
        self.wish = None;
        if b.len() != self.model.noise.1 || b.is_empty() {
            unknown(s, What::Noise);
            return unknown(s, What::Strength);
        }
        self.block = b.to_vec();
        if let Some(wind) = self.block.get_mut(4) {
            // The other bits only report: wind was heard.
            *wind &= 1;
        }
        if self.model.strength {
            // Environment detection: on or off, and FF when it was never set.
            self.block[5] = (b[5] == 1) as u8;
            let now = match (b[3], b[1] >> 4) {
                (1, _) => Some(0),
                (0, n @ 1..=5) => Some(n as usize),
                _ => None,
            };
            control(s, What::Strength, STRENGTH.to_vec(), now);
        }
        control(s, What::Noise, MODES.iter().map(|m| m.0).collect(), MODES.iter().position(|m| m.1 == b[0]));
    }

    fn all(&mut self, b: &[u8], s: &mut State) {
        let m = self.model;
        let known = match m.parts {
            One => 25,
            Pair | Levels => 30,
        };
        // A cut or another model's answer: nothing in it can be trusted.
        if b.len() < known.max(m.noise.0 + m.noise.1).max(m.tone.0 + 2) {
            return;
        }
        s.model = Some(format!("Soundcore {}", m.names[0]));
        match m.parts {
            One => put(&mut s.whole, percent(b[0], m.steps), Some(b[1] == 1)),
            _ => {
                let charging = |i: usize| (m.parts == Pair).then(|| b[i] == 1);
                // An earphone that isn't connected to the other one still has its last level in here, but everything else is FF.
                let away = |mine: usize, other: usize| m.parts == Pair && b[1] == 0 && b[mine] == 0xff && b[other] != 0xff;
                put(&mut s.left, percent(b[2], m.steps).filter(|_| !away(4, 5)), charging(4));
                put(&mut s.right, percent(b[3], m.steps).filter(|_| !away(5, 4)), charging(5));
            }
        }
        if m.case.0 > 0 {
            put(&mut s.case, b.get(m.case.0).and_then(|l| percent(*l, (m.case.1, m.case.2))), None);
        }
        if m.noise.1 > 0 {
            self.noise(&b[m.noise.0..m.noise.0 + m.noise.1], s);
        }
        if m.tone.0 > 0 {
            let id = u16::from_le_bytes([b[m.tone.0], b[m.tone.0 + 1]]);
            let all = self.tones();
            control(s, What::Tone, all.iter().map(|i| TONES[*i].1).collect(), all.iter().position(|i| self.number(*i) == id));
        }
        // The P30i has it since version 01.60, in both earphones; before, the byte is there but does nothing.
        if m.game > 0 && (m.id != 0xa3959 || (b[6..11] >= b"01.60"[..] && b[11..16] >= b"01.60"[..] && b[6] == b'0' && b[11] == b'0')) {
            switch(s, What::LowDelay, b.get(m.game));
        }
        if m.two > 0 {
            switch(s, What::TwoDevices, b.get(m.two));
        }
    }

    /// True: they confirmed a change of ours, so ask how it is now.
    fn hear(&mut self, what: [u8; 2], b: &[u8], s: &mut State) -> bool {
        let pair = self.model.parts != One;
        match (what, b) {
            (STATE, _) => self.all(b, s),
            ([1, 3], [l, r, ..]) if pair => {
                put(&mut s.left, percent(*l, self.model.steps), None);
                put(&mut s.right, percent(*r, self.model.steps), None);
            }
            ([1, 3], [n]) if !pair => put(&mut s.whole, percent(*n, self.model.steps), None),
            ([1, 4], [l, r, ..]) if pair => {
                for (c, on) in [(&mut s.left, l), (&mut s.right, r)] {
                    if let Some(c) = c {
                        c.charging = *on == 1;
                    }
                }
            }
            ([1, 4], [n]) if !pair => {
                if let Some(c) = &mut s.whole {
                    c.charging = *n == 1;
                }
            }
            ([6, 1], _) => self.noise(b, s),
            (SET_GAME | SET_TONE | SET_NOISE | SET_TWO, _) => {
                if let Some(i) = self.orders.iter().position(|o| *o == what) {
                    self.orders.remove(i);
                    return true;
                }
            }
            _ => {}
        }
        false
    }
}

impl Talk for Soundcore {
    fn services(&self) -> Vec<u128> {
        self.services.clone()
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut again = false;
        // In parts, so that little is kept however much comes at once.
        for part in bytes.chunks(LONGEST) {
            self.buf.extend(part);
            let mut at = 0;
            while let Some(h) = self.buf[at..].windows(2).position(|w| w == [9, 0xff]) {
                at += h;
                let b = &self.buf[at..];
                if b.len() < 9 {
                    break;
                }
                let len = u16::from_le_bytes([b[7], b[8]]) as usize;
                if b[2..5] != [0, 0, 1] || !(10..=LONGEST).contains(&len) {
                    at += 1;
                    continue;
                }
                if b.len() < len {
                    break;
                }
                if sum(&b[..len - 1]) != b[len - 1] {
                    at += 1;
                    continue;
                }
                let (what, body) = ([b[5], b[6]], b[9..len - 1].to_vec());
                again |= self.hear(what, &body, state);
                at += len;
            }
            // Without a beginning in it, only the last byte can matter.
            if !self.buf[at..].windows(2).any(|w| w == [9, 0xff]) {
                at = self.buf.len() - (self.buf.len() > at && self.buf.ends_with(&[9])) as usize;
            }
            self.buf.drain(..at);
        }
        if again { self.ask() } else { Vec::new() }
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        if !state.controls.iter().any(|c| c.what == what && choice < c.choices.len()) {
            return Vec::new();
        }
        let mut b = self.wish.as_ref().filter(|w| w.1.elapsed() < WISH).map_or(&self.block, |w| &w.0).clone();
        let m = match what {
            What::Noise | What::Strength if !b.is_empty() && if what == What::Noise { choice < 3 } else { self.model.strength && choice < 6 && b[0] < 3 } => {
                match (what, choice) {
                    (What::Noise, _) => b[0] = MODES[choice].1,
                    (_, 0) => b[3] = 1,
                    _ => (b[1], b[3]) = (b[1] & 15 | (choice as u8) << 4, 0),
                }
                let m = message(SET_NOISE, &b);
                self.wish = Some((b, Instant::now()));
                m
            }
            What::Tone => {
                let Some(i) = self.tones().get(choice).copied() else { return Vec::new() };
                let twice = if let Tones::These(_, n) = self.model.tone.1 { n } else { 1 };
                let mut b = self.number(i).to_le_bytes().to_vec();
                for bands in [TONES[i].2, TONES[i].3] {
                    for _ in 0..twice {
                        b.extend(bands);
                        b.extend([0x78, 0]);
                    }
                }
                message(SET_TONE, &b)
            }
            What::LowDelay if self.model.game > 0 && choice < 2 => message(SET_GAME, &[choice as u8]),
            // Some, such as the A40, begin their connection anew after this.
            What::TwoDevices if self.model.two > 0 && choice < 2 => message(SET_TWO, &[choice as u8]),
            _ => return Vec::new(),
        };
        self.orders.drain(..self.orders.len().saturating_sub(15));
        self.orders.push([m[5], m[6]]);
        vec![m]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        vec![message(STATE, &[])]
    }
}

#[cfg(test)]
#[path = "soundcore_tests.rs"]
mod tests;
