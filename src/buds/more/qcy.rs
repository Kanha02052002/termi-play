//! QCY, over Bluetooth LE. What they say comes in items: number, length, value. Models with a JieLi chip have the same items
//! inside JieLi's own frame, and a few things in JieLi's own way; no proof of who is asking is needed for that.
//! Where an item has an off and an on, 1 is on and 2 is off.
use super::super::{Gatt, State, Talk, What};
use super::{Cut, LONGEST, Pieces, Seldom, charge, hide, said, wanted};

const ON: &[(&str, u8)] = &[("Off", 2), ("On", 1)];
/// JieLi's game mode.
const WORK: &[(&str, u8)] = &[("Off", 1), ("On", 2)];

const ASK: u8 = 0xfe;
const IN_EAR: u8 = 6;
const GAME: u8 = 9;
const NOISE: u8 = 0x17;
const WEAR: u8 = 0x2c;
const BATTERY: u8 = 0x2f;

// JieLi's own commands, and the three things asked with the second one.
const SET: u8 = 0xc0;
const GET: u8 = 0xc1;
/// Something changed, but not what.
const CHANGED: u8 = 0xc4;
const ITEMS: u8 = 0xff;
const WANTED: [u8; 4] = [0, 0, 1, 0x21];

/// Models with QCY's own frame. Two sizes of letters, spaces, "QCY" and "APP" don't count.
const OWN: &str = "ailybudse50 ailybudspro ailybudspro+ arcbuds baram c1 c1canal c1open c2 crosskyc30 crosskyc30s crosskyc50 crosskyc50s crosskylink crosskylink2 crosskyr50 crosskyr70 ct03 dt06 era5 g1 h2slite h4 h4ancheadset \
    heroadgt2 heroadv200 heroadvt200 ht01 ht01c ht02 ht03 ht03s ht07anc ht08 ht08melobudsproplus ht10anc ht10hiresanc ht19melobudsdualbt6 ht27 m10 melobudsanc melobudsht18lite melobudsn60 melobudsn70 melobudsn70i melobudspro \
    qt10 qt10pro qt10s qt11 qt11s qt12s qt16 t11s t17s t18 t1c t1s t1x t22 t2c t3 t33 t4 t4s t5pro t5s t6 t7s t9 t9s twsht05 twsht07";
/// Models with a JieLi chip. Where a name was used for both, the one that more versions have.
const JIELI: &str = "ailybudsclear ailybudse10 ailybudse20 ailybudslite ailypods ailypodsneo arcbudslite at02 budsanc crosskyc10 crosskyc50i crosskygtr crosskygtr2 ct01 dt08 dt10 era7 fairybuds h2 h2pro h3 h3ancheadset h3lite h3liteanc h3pro h3proanc h3s \
    h3sextremeanc ht12melobudsn50 ht16melobuds ht20melobudsneobt6 m18 melobudsa30 melobudsn20 melobudsn20pro melobudsn30 melobudsn50 melobudsn65 melobudsneo qt12 t13 t13anc t13anc2 t13plus t13pro t13proancbt6 t13x t17 t19 t1cpro \
    t29 t30air t31melobudsneo t35ailybuds t37ancailybuds t41motif t43buds t5 t7 t8 twsqt26 twsqt27 twsqt29";
const ONE_BATTERY: &str = "baram c1 c1canal c1open c2 crosskylink era5 era7 h2 h2pro h2slite h3 h3ancheadset h3lite h3liteanc h3pro h3proanc h3s h3sextremeanc h4 h4ancheadset heroadgt2 heroadv200 heroadvt200 t22";

/// Which noise scenes there are. The others have numbers that only one source knows.
const SCENES: &str = "ht08 ht08melobudsproplus ht19melobudsdualbt6 melobudsht18lite melobudsn60 melobudsn70 melobudsn70i melobudspro";
const SCENES_TURNED: &str = "budsanc h3 h3ancheadset h3pro h3proanc h3s h3sextremeanc ht12melobudsn50 ht16melobuds ht20melobudsneobt6 melobudsa30 melobudsn20 melobudsn20pro melobudsn30 melobudsn50 melobudsn65 t13plus t13pro t13proancbt6";
const ADAPTIVE_ONLY: &str = "ailybudse20 ailybudspro ailybudspro+ ht10anc ht10hiresanc t37ancailybuds";

const MODES: &[(&str, u8)] = &[("Off", 2), ("Noise cancelling", 1), ("Transparency", 3)];
const ORDER: &[(&str, u8)] = &[("Adaptive", 5), ("Indoor", 1), ("Commute", 2), ("Noisy", 3), ("Wind", 4)];
const TURNED: &[(&str, u8)] = &[("Adaptive", 5), ("Indoor", 3), ("Commute", 2), ("Noisy", 1), ("Wind", 4)];

struct Qcy {
    model: String,
    jieli: bool,
    one: bool,
    /// How many of `MODES` the model has, and its scenes.
    modes: usize,
    scenes: Option<&'static [(&'static str, u8)]>,
    pieces: Pieces,
    count: u8,
    /// Wearing detection is written together with what else is in it.
    wear: Option<Vec<u8>>,
    /// Game mode came in JieLi's own way, so it is set that way too.
    work: bool,
    /// What to send for each mode: what they last said of it, so that its level stays.
    kept: [[u8; 3]; 3],
    changed: Seldom,
}

/// Some models say 0 when it is off.
fn off(value: u8) -> u8 {
    if value == 0 { 2 } else { value }
}

fn cut_own(b: &[u8]) -> Cut {
    match *b {
        [0xff, all, _, one, ..] if all >= 3 && one as usize + 2 <= all as usize => Cut::Whole(2 + all as usize),
        [0xff] | [0xff, 3..=255] | [0xff, 3..=255, _] => Cut::Wait,
        _ => Cut::Skip(1),
    }
}

fn cut_jieli(b: &[u8]) -> Cut {
    const START: [u8; 3] = [0xfe, 0xdc, 0xba];
    if !b.starts_with(&START[..b.len().min(3)]) {
        return Cut::Skip(1);
    }
    let [_, _, _, _, _, high, low, ..] = *b else { return Cut::Wait };
    let all = 8 + u16::from_be_bytes([high, low]) as usize;
    match b.get(all - 1) {
        _ if all > LONGEST => Cut::Skip(1),
        None => Cut::Wait,
        Some(0xef) => Cut::Whole(all),
        Some(_) => Cut::Skip(1),
    }
}

impl Qcy {
    /// An item as it goes to this chip.
    fn item(&mut self, number: u8, value: &[u8]) -> Vec<u8> {
        let item = [&[number, value.len() as u8], value].concat();
        if self.jieli { self.jieli(ITEMS, &item) } else { [&[0xff, item.len() as u8], &item[..]].concat() }
    }

    fn jieli(&mut self, command: u8, value: &[u8]) -> Vec<u8> {
        self.count = self.count.wrapping_add(1);
        let length = (value.len() as u16 + 1).to_be_bytes();
        [&[0xfe, 0xdc, 0xba, 0xc0, command, length[0], length[1], self.count], value, &[0xef]].concat()
    }

    fn battery(&self, value: &[u8], state: &mut State) {
        let part = |n: usize| value.get(n).and_then(|b| charge(*b));
        state.model = Some(format!("QCY {}", self.model));
        if self.one {
            state.whole = part(0);
        } else {
            (state.left, state.right, state.case) = (part(0), part(1), part(2));
        }
    }

    fn items(&mut self, mut items: &[u8], state: &mut State) {
        while let [number, length, rest @ ..] = items {
            let Some((value, next)) = rest.split_at_checked(*length as usize) else { return };
            items = next;
            match (*number, value) {
                (BATTERY, _) => self.battery(value, state),
                (GAME, [on]) if !self.work => said(state, What::LowDelay, ON, 2, off(*on)),
                (IN_EAR, [on]) if self.wear.is_none() => said(state, What::InEar, ON, 2, off(*on)),
                (WEAR, [on, _, _] | [on, _, _, _]) => {
                    self.wear = Some(value.to_vec());
                    said(state, What::InEar, ON, 2, off(*on));
                }
                (NOISE, [mode, scene, level]) if self.modes > 0 => {
                    if matches!((mode, scene, level), (1 | 3, 0..=5, 0..=6)) {
                        self.kept[*mode as usize - 1] = [*mode, *scene, *level];
                    }
                    said(state, What::Noise, &MODES[..self.modes], self.modes, *mode);
                    match self.scenes {
                        Some(scenes) if *mode == 1 => said(state, What::Strength, scenes, scenes.len(), *scene),
                        _ => hide(state, What::Strength),
                    }
                }
                _ => {}
            }
        }
    }

    /// JieLi's way: length (with the number), number, value.
    fn attributes(&mut self, mut rest: &[u8], state: &mut State) {
        while let [length @ 1..=255, number, more @ ..] = rest {
            let Some((value, next)) = more.split_at_checked(*length as usize - 1) else { return };
            rest = next;
            match (*number, value) {
                (0, _) => self.battery(value, state),
                (5, [mode]) => {
                    self.work = true;
                    said(state, What::LowDelay, WORK, 2, *mode);
                }
                (8, [on]) => said(state, What::InEar, ON, 2, *on),
                _ => {}
            }
        }
    }
}

impl Talk for Qcy {
    fn services(&self) -> Vec<u128> {
        Vec::new()
    }

    fn gatt(&self) -> Option<Gatt> {
        let uuid = |short: u128| short << 96 | 0x1000_8000_00805f9b34fb;
        Some(match self.jieli {
            true => Gatt { service: uuid(0xa002), write: uuid(1), notify: uuid(2) },
            false => Gatt { service: uuid(0xa001), write: uuid(0x1001), notify: uuid(0x1002) },
        })
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        self.count = 0;
        self.ask()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for f in self.pieces.add(bytes, if self.jieli { cut_jieli } else { cut_own }) {
            if !self.jieli {
                self.items(&f[2..], state);
                continue;
            }
            let (flags, command, body) = (f[3], f[4], &f[7..f.len() - 1]);
            match body {
                // Something they say by themselves. If they want to know whether it came, they are told.
                [count, value @ ..] if flags & 0x80 != 0 => {
                    if command == ITEMS {
                        self.items(value, state);
                    }
                    if flags & 0x40 != 0 && out.len() < 16 {
                        out.push(vec![0xfe, 0xdc, 0xba, 0, command, 0, 2, 0, *count, 0xef]);
                    }
                    if command == CHANGED && self.changed.now() {
                        out.push(self.jieli(GET, &WANTED));
                    }
                }
                [0, _, value @ ..] if flags & 0x80 == 0 => match command {
                    ITEMS => self.items(value, state),
                    GET => self.attributes(value, state),
                    _ => {}
                },
                _ => {}
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let table = match what {
            What::Noise => &MODES[..self.modes],
            What::Strength => self.scenes.unwrap_or(&[]),
            What::LowDelay if self.work => WORK,
            What::LowDelay | What::InEar => ON,
            _ => return Vec::new(),
        };
        let Some(value) = wanted(state, what, choice, table) else { return Vec::new() };
        let mut out = vec![match what {
            What::Noise => {
                let whole = self.kept.into_iter().find(|k| k[0] == value).unwrap_or([2, 0, 0]);
                self.item(NOISE, &whole)
            }
            // Only the first three have a strength; this is the strongest.
            What::Strength => self.item(NOISE, &[1, value, if value <= 3 { 2 } else { 0 }]),
            What::LowDelay if self.work => self.jieli(SET, &[2, 5, value]),
            What::LowDelay => self.item(GAME, &[value]),
            _ => match self.wear.clone() {
                Some(mut wear) => {
                    wear[0] = value;
                    self.item(WEAR, &wear)
                }
                None if self.jieli => self.jieli(SET, &[2, 8, value]),
                None => self.item(IN_EAR, &[value]),
            },
        }];
        out.extend(self.ask());
        out
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if self.jieli {
            out.push(self.jieli(GET, &WANTED));
        }
        for number in [BATTERY, GAME, NOISE, WEAR, IN_EAR] {
            // JieLi's in-ear detection is among what was asked above.
            if !(self.jieli && number == IN_EAR || self.modes == 0 && number == NOISE) {
                out.push(self.item(ASK, &[number]));
            }
        }
        out
    }
}

pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    let name = name.trim();
    let low = name.to_lowercase();
    let short: String = low.strip_prefix("qcy")?.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    let short = short.strip_suffix("app").unwrap_or(&short);
    let among = |list: &str| list.split_whitespace().any(|m| m == short);
    let jieli = among(JIELI);
    if !jieli && !among(OWN) {
        return None;
    }
    let (modes, scenes) = match () {
        _ if among(SCENES) => (3, Some(ORDER)),
        _ if among(SCENES_TURNED) => (3, Some(TURNED)),
        _ if among(ADAPTIVE_ONLY) => (2, None),
        _ if short == "ailybudse50" => (3, None),
        _ => (0, None),
    };
    let model = name.get(3..)?.trim_start_matches([' ', '-']).to_string();
    Some(Box::new(Qcy { model, jieli, one: among(ONE_BATTERY), modes, scenes, pieces: Pieces::default(), count: 0, wear: None, work: false, kept: [[1, 5, 0], [2, 0, 0], [3, 1, 4]], changed: Seldom::default() }))
}

#[cfg(test)]
#[path = "qcy_tests.rs"]
mod tests;
