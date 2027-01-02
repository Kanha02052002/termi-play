//! Google Pixel Buds Pro, Pro 2 and 2a. They are called like a server: a number for the service and one for what is wanted,
//! in Google's protobuf form, in frames between two 7E with a checksum. Which of six ways leads to them is found out first.
use super::super::{Charge, State, Talk, What};
use super::{Cut, LONGEST, Pieces, percent, said, show, wanted};

const MAESTRO: u128 = 0x25e97ff7_24ce_4c4c_8951_f764a708f7b5;
/// The same with its bytes the other way round, as some systems see it.
const MAESTRO_TURNED: u128 = 0xb5f708a7_64f7_5189_4c4c_ce24f77fe925;

const SERVICE: u32 = 0x7ede71ea;
const HELLO: u32 = 0x7199fa44;
const READ: u32 = 0xaed0ae51;
const WRITE: u32 = 0x9e8c9a1d;
const LIVE: u32 = 0xe61e8290;
const CHANGES: u32 = 0x2821adf5;

/// Settings by number.
const IN_EAR: u32 = 2;
const TWO: u32 = 11;
const NOISE: u32 = 13;
const TONE: u32 = 16;

const ON_OFF: &[(&str, u8)] = super::ON_OFF;
const MODES: &[(&str, u8)] = &[("Off", 1), ("Noise cancelling", 2), ("Transparency", 3), ("Adaptive", 4)];
/// Low bass, bass, middle, treble, high treble in dB, as Google's app sends them.
const TONES: [(&str, [f32; 5]); 6] = [
    ("Default", [0.0; 5]),
    ("Heavy bass", [5.0, 3.0, 0.0, 0.0, 0.0]),
    ("Light bass", [-5.0, -1.5, 0.0, 0.0, 0.0]),
    ("Balanced", [-3.5, 0.5, 1.0, -1.0, 2.5]),
    ("Vocal boost", [-1.0, 0.0, 4.0, 2.0, 0.0]),
    ("Clarity", [-2.0, 0.0, 2.0, 3.0, 5.0]),
];

fn checksum(bytes: &[u8]) -> [u8; 4] {
    let sum = bytes.iter().fold(u32::MAX, |sum, b| (0..8).fold(sum ^ *b as u32, |s, _| if s & 1 == 1 { s >> 1 ^ 0xedb8_8320 } else { s >> 1 }));
    (!sum).to_le_bytes()
}

fn wrap(mut address: u32, data: &[u8]) -> Vec<u8> {
    let mut inner = Vec::new();
    while address > 0x7f {
        inner.push((address as u8 & 0x7f) << 1);
        address >>= 7;
    }
    inner.extend([(address as u8) << 1 | 1, 3]);
    inner.extend(data);
    inner.extend(checksum(&inner));
    let mut f = vec![0x7e];
    for b in inner {
        if matches!(b, 0x7d | 0x7e) { f.extend([0x7d, b ^ 0x20]) } else { f.push(b) }
    }
    f.push(0x7e);
    f
}

/// What is in a frame, when its checksum is right. The 7E at its end may be missing.
fn unwrap(f: &[u8]) -> Option<Vec<u8>> {
    let f = f.strip_prefix(&[0x7e])?;
    let mut bytes = f.strip_suffix(&[0x7e]).unwrap_or(f).iter();
    let mut inner = Vec::new();
    while let Some(b) = bytes.next() {
        inner.push(if *b == 0x7d { bytes.next()? ^ 0x20 } else { *b });
    }
    let (rest, sum) = inner.split_last_chunk::<4>()?;
    let address = rest.iter().position(|b| b & 1 == 1)?;
    (*sum == checksum(rest) && rest.get(address + 1) == Some(&3)).then(|| rest[address + 2..].to_vec())
}

fn cut(b: &[u8]) -> Cut {
    if b[0] != 0x7e {
        return Cut::Skip(b.iter().position(|b| *b == 0x7e).unwrap_or(b.len()));
    }
    // The 7E at the end stays: it may be the start of the next one as well.
    match b[1..].iter().take(LONGEST).position(|b| *b == 0x7e) {
        Some(0) => Cut::Skip(1),
        Some(n) => Cut::Whole(n + 1),
        None => Cut::Wait,
    }
}

// Protobuf: only what is needed here.

enum Value<'a> {
    Number(u32),
    Fixed(u32),
    Bytes(&'a [u8]),
}

struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn number(&mut self) -> Option<u64> {
        let mut number = 0u64;
        for at in 0..10 {
            let (b, rest) = self.0.split_first()?;
            self.0 = rest;
            number |= ((b & 0x7f) as u64) << (7 * at);
            if b & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        let key = self.number()?;
        let value = match key & 7 {
            0 => Value::Number(self.number()? as u32),
            5 => {
                let (four, rest) = self.0.split_first_chunk::<4>()?;
                self.0 = rest;
                Value::Fixed(u32::from_le_bytes(*four))
            }
            kind @ (1 | 2) => {
                let length = if kind == 1 { 8 } else { usize::try_from(self.number()?).ok()? };
                let (bytes, rest) = self.0.split_at_checked(length)?;
                self.0 = rest;
                Value::Bytes(bytes)
            }
            _ => return None,
        };
        Some(((key >> 3) as u32, value))
    }
}

/// The message in field `number`.
fn inside(bytes: &[u8], number: u32) -> Option<&[u8]> {
    Fields(bytes).find_map(|f| match f {
        (n, Value::Bytes(b)) if n == number => Some(b),
        _ => None,
    })
}

fn plain(bytes: &[u8], number: u32) -> Option<u32> {
    Fields(bytes).find_map(|f| match f {
        (n, Value::Number(v) | Value::Fixed(v)) if n == number => Some(v),
        _ => None,
    })
}

/// Two programs of theirs (10 and 13) talk to the case, the left and the right earphone.
const WAYS: [u8; 6] = [18, 19, 21, 23, 24, 26];

fn address(way: u8) -> u32 {
    let (us, them) = match way {
        18 => (10, 2),
        19 => (10, 3),
        21 => (10, 4),
        23 => (13, 2),
        24 => (13, 3),
        _ => (13, 4),
    };
    us << 6 | them << 10
}

fn call(way: u8, method: u32, body: &[u8]) -> Vec<u8> {
    let mut p = vec![0x10, way, 0x1d];
    p.extend(SERVICE.to_le_bytes());
    p.push(0x25);
    p.extend(method.to_le_bytes());
    if !body.is_empty() {
        p.extend([0x2a, body.len() as u8]);
        p.extend(body);
    }
    if method == HELLO {
        // The number of this call, as they use it when they introduce themselves.
        p.extend([0x38, 0xff, 0xff, 0xff, 0xff, 0x0f]);
    }
    wrap(address(way), &p)
}

struct Pixel {
    model: &'static str,
    pieces: Pieces,
    way: Option<u8>,
    /// The way to the earphone that said it is not the one that leads.
    second: Option<u8>,
}

impl Pixel {
    fn questions(&self, way: u8) -> Vec<Vec<u8>> {
        let mut out = vec![call(way, LIVE, &[])];
        out.extend([NOISE, TONE, IN_EAR, TWO].map(|n| call(way, READ, &[0x20, n as u8])));
        out
    }

    fn setting(&self, value: &[u8], state: &mut State) {
        // What is no number of ours becomes one that no table has.
        let small = |v: u32| u8::try_from(v).unwrap_or(u8::MAX);
        for (number, value) in Fields(value) {
            match (number, value) {
                (NOISE, Value::Number(mode)) => said(state, What::Noise, MODES, if self.model.ends_with("Pro 2") { 4 } else { 3 }, small(mode)),
                (IN_EAR, Value::Number(on)) => said(state, What::InEar, ON_OFF, 2, small(on)),
                (TWO, Value::Number(on)) => said(state, What::TwoDevices, ON_OFF, 2, small(on)),
                (TONE, Value::Bytes(curve)) => {
                    let heard: [f32; 5] = std::array::from_fn(|n| plain(curve, n as u32 + 1).map_or(0.0, f32::from_bits));
                    let now = TONES.iter().position(|(_, t)| t.iter().zip(heard).all(|(a, b)| (a - b).abs() < 0.05));
                    show(state, What::Tone, TONES.iter().map(|t| t.0).collect(), now);
                }
                _ => {}
            }
        }
    }

    fn live(&self, value: &[u8], state: &mut State) {
        let Some(batteries) = inside(value, 6) else { return };
        let charge = |part: u32| -> Option<Charge> {
            let part = inside(batteries, part)?;
            percent(u8::try_from(plain(part, 1)?).ok()?, matches!(plain(part, 2), Some(2 | 3)))
        };
        (state.case, state.left, state.right) = (charge(1), charge(2), charge(3));
        state.model = Some(format!("Google {}", self.model));
    }
}

impl Talk for Pixel {
    fn services(&self) -> Vec<u128> {
        vec![MAESTRO, MAESTRO_TURNED]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        WAYS.map(|way| call(way, HELLO, &[])).to_vec()
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for f in self.pieces.add(bytes, cut) {
            let Some(packet) = unwrap(&f) else { continue };
            // 1 answers and 7 tells. A status other than 0: they can't.
            if !matches!(plain(&packet, 1), Some(1 | 7)) || plain(&packet, 3) != Some(SERVICE) || plain(&packet, 6).unwrap_or(0) != 0 {
                continue;
            }
            let Some(body) = inside(&packet, 5) else { continue };
            match plain(&packet, 4) {
                Some(HELLO) if self.way.is_none() => {
                    let Some(way) = plain(&packet, 2).and_then(|way| WAYS.into_iter().find(|w| *w as u32 == way)) else { continue };
                    if plain(body, 6) == Some(1) {
                        self.second = Some(way);
                    } else {
                        self.way = Some(way);
                        out = self.questions(way);
                        out.push(call(way, CHANGES, &[]));
                    }
                }
                Some(READ | CHANGES) => {
                    if let Some(value) = inside(body, 4) {
                        self.setting(value, state);
                    }
                }
                Some(LIVE) => self.live(body, state),
                _ => {}
            }
        }
        out
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let Some(way) = self.way.or(self.second) else { return Vec::new() };
        let (number, setting) = match what {
            What::Tone => {
                let word = state.controls.iter().find(|c| c.what == what).and_then(|c| c.choices.get(choice));
                let Some((_, curve)) = TONES.iter().find(|t| word == Some(&t.0)) else { return Vec::new() };
                let mut setting = vec![0x82, 1, 25];
                for (n, gain) in curve.iter().enumerate() {
                    setting.push((n as u8 + 1) << 3 | 5);
                    setting.extend(gain.to_le_bytes());
                }
                (TONE, setting)
            }
            _ => {
                let (number, table) = match what {
                    What::Noise => (NOISE, MODES),
                    What::InEar => (IN_EAR, ON_OFF),
                    What::TwoDevices => (TWO, ON_OFF),
                    _ => return Vec::new(),
                };
                let Some(value) = wanted(state, what, choice, table) else { return Vec::new() };
                (number, vec![(number as u8) << 3, value])
            }
        };
        let body = [&[0x22, setting.len() as u8], &setting[..]].concat();
        vec![call(way, WRITE, &body), call(way, READ, &[0x20, number as u8])]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        match self.way.or(self.second) {
            Some(way) => self.questions(way),
            None => self.hello(),
        }
    }
}

pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    // People put their own name in front of it.
    let low = format!(" {} ", name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" "));
    let has = |words: &str| low.contains(&format!(" {} ", words.to_lowercase()));
    let model = ["Pixel Buds Pro 2", "Pixel Buds Pro", "Pixel Buds 2a"].into_iter().find(|m| has(m));
    // The older ones speak another language, and have the same name. These here are known by their service.
    let model = model.or_else(|| (has("Pixel Buds") && services.iter().any(|s| matches!(*s, MAESTRO | MAESTRO_TURNED))).then_some("Pixel Buds"))?;
    Some(Box::new(Pixel { model, pieces: Pieces::default(), way: None, second: None }))
}

#[cfg(test)]
#[path = "pixel_tests.rs"]
mod tests;
