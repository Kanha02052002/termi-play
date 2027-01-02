//! AirPods say their battery by Bluetooth LE to everybody around. Their other functions need a channel Windows doesn't give to programs.
//!
//! The message: 07, its length (25), 01, the model in two bytes, a status byte, the two earphones' batteries, the case's battery
//! with the charging bits, the lid, the colour, and 17 bytes that are not read (the last 16 are encrypted).
//! It never says "left" or "right", only "the one that sends" and "the other one"; a status bit says which side sends.
use super::{Charge, State};

/// What an LE message says, without anything on the heap: these come many times a second.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Said {
    /// The product number, the same as in Windows' name for the paired device.
    pub product: u16,
    pub left: Option<Charge>,
    pub right: Option<Charge>,
    pub case: Option<Charge>,
    pub whole: Option<Charge>,
    pub worn: Option<[bool; 2]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Two earphones and a case.
    Pair,
    /// The same, but they don't feel whether they are in the ear.
    Deaf,
    /// One battery.
    Whole,
}
use Kind::*;

/// Numbers that at least two sources give for the same model.
const MODELS: [(u16, &str, Kind); 30] = [
    (0x2002, "AirPods", Pair),
    (0x200F, "AirPods 2", Pair),
    (0x2013, "AirPods 3", Pair),
    (0x2019, "AirPods 4", Pair),
    (0x201B, "AirPods 4 (ANC)", Pair),
    (0x2030, "AirPods 5", Pair), // With the wireless charging case.
    (0x2036, "AirPods 5", Pair),
    (0x200E, "AirPods Pro", Pair),
    (0x2014, "AirPods Pro 2", Pair),
    (0x2024, "AirPods Pro 2 (USB-C)", Pair),
    (0x2027, "AirPods Pro 3", Pair),
    (0x200A, "AirPods Max", Whole),
    (0x201F, "AirPods Max (USB-C)", Whole),
    (0x202D, "AirPods Max 2", Whole),
    (0x200B, "Powerbeats Pro", Pair),
    (0x201D, "Powerbeats Pro 2", Pair),
    (0x202F, "Powerbeats Fit", Pair),
    (0x2012, "Beats Fit Pro", Pair),
    (0x2011, "Beats Studio Buds", Deaf),
    (0x2016, "Beats Studio Buds +", Deaf),
    (0x2026, "Beats Solo Buds", Deaf),
    (0x2003, "Powerbeats3", Whole),
    (0x200D, "Powerbeats 4", Whole),
    (0x2005, "BeatsX", Whole),
    (0x2010, "Beats Flex", Whole),
    (0x2006, "Beats Solo3", Whole),
    (0x2009, "Beats Studio3", Whole),
    (0x200C, "Beats Solo Pro", Whole),
    (0x2025, "Beats Solo 4", Whole),
    (0x2017, "Beats Studio Pro", Whole),
];

fn find(product: u16) -> Option<(&'static str, Kind)> {
    MODELS.iter().find(|m| m.0 == product).map(|m| (m.1, m.2))
}

/// The model with this product number, if it is one that can be read.
pub fn model(product: u16) -> Option<&'static str> {
    find(product).map(|m| m.0)
}

/// The product number in Windows' name of a paired Apple device: BTHENUM\{...}_VID&0001004C_PID&2014\...
pub fn product(instance: &str) -> Option<u16> {
    let id = instance.to_ascii_uppercase();
    let (_, n) = id.split_once("_VID&0001004C_PID&")?;
    let n = n.get(..4).filter(|n| n.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u16::from_str_radix(n, 16).ok().filter(|n| find(*n).is_some())
}

/// Apple's part (company 0x004C) of a Bluetooth LE message. None when it isn't from AirPods or Beats, or is damaged.
pub fn heard(data: &[u8]) -> Option<State> {
    said(data).map(|s| s.state())
}

/// The same as `heard`, in numbers.
pub fn said(data: &[u8]) -> Option<Said> {
    // Several messages can follow each other, each with its kind and length.
    let mut rest = data;
    while let [kind, len, tail @ ..] = rest {
        let (message, next) = tail.split_at_checked(*len as usize)?;
        if *kind == 7 && *len == 25 {
            return read(message);
        }
        rest = next;
    }
    None
}

fn read(m: &[u8]) -> Option<Said> {
    let &[1, low, high, status, two, rest, ..] = m else { return None };
    let product = u16::from_le_bytes([low, high]);
    let (_, kind) = find(product)?;
    // Steps of 10 %. 15 is "unknown"; 11 to 14 mean nothing.
    let charge = |n: u8, charging: u8| (n <= 10).then_some(Charge { percent: n * 10, charging: rest & charging != 0 });
    let (sender, other, case) = (charge(two & 15, 0x10), charge(two >> 4, 0x20), charge(rest & 15, 0x40));
    let none = Said { product, left: None, right: None, case: None, whole: None, worn: None };
    if kind == Whole {
        return Some(Said { whole: sender, ..none });
    }
    let sender_left = status & 0x20 != 0;
    let (left, right) = if sender_left { (sender, other) } else { (other, sender) };
    // A sender that is in the case itself swaps the two bits for "in the ear".
    let (a, b) = (status & 2 != 0, status & 8 != 0);
    let worn = if sender_left != (status & 0x40 != 0) { [a, b] } else { [b, a] };
    let both_in_case = status & 4 != 0;
    let doubt = |worn: bool, c: Option<Charge>| worn && (both_in_case || c.is_none_or(|c| c.charging));
    let sure = kind == Pair && !doubt(worn[0], left) && !doubt(worn[1], right);
    Some(Said { left, right, case, worn: sure.then_some(worn), ..none })
}

impl Said {
    pub fn state(&self) -> State {
        State { model: model(self.product).map(String::from), left: self.left, right: self.right, case: self.case, whole: self.whole, worn: self.worn, ..State::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let h: Vec<u8> = hex.bytes().filter(|b| *b != b' ').collect();
        h.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
    }

    /// "80", "80+" while charging, "-" when unknown.
    fn short(c: Option<Charge>) -> String {
        c.map_or("-".into(), |c| format!("{}{}", c.percent, if c.charging { "+" } else { "" }))
    }

    fn told(s: &State) -> String {
        match s.whole {
            Some(_) => short(s.whole),
            None => format!("{} {} {}", short(s.left), short(s.right), short(s.case)),
        }
    }

    const NO: Option<[bool; 2]> = None;
    const BOTH: Option<[bool; 2]> = Some([true, true]);
    const LEFT: Option<[bool; 2]> = Some([true, false]);
    const RIGHT: Option<[bool; 2]> = Some([false, true]);
    const NONE: Option<[bool; 2]> = Some([false, false]);

    /// Recorded from real earphones by users of OpenPods and CAPoD, with what they really were: left, right, case; worn.
    const REAL: &[(&str, &str, &str, Option<[bool; 2]>)] = &[
        ("07 19 01 0F 20 02 F9 8F 01 00 05 F2 7E 14 E0 54 0A 53 69 5B 7D F2 15 1F D7 B1 12", "AirPods 2", "- 90 -", RIGHT),
        ("07 19 01 13 20 75 AA B9 31 00 04 67 9A 57 DF BE F6 90 52 B0 04 1F 8D 89 DA F4 9E", "AirPods 3", "100+ 100+ 90", NONE),
        ("07 19 01 13 20 2B 88 8F 01 00 08 E2 0E 84 37 C5 98 16 D4 B7 37 ED 23 8B 08 EA A1", "AirPods 3", "80 80 -", BOTH),
        ("07 19 01 19 20 2B 33 8F 11 00 04 59 D4 57 20 0F 1C 13 38 B2 00 74 E9 DD 70 D7 A5", "AirPods 4", "30 30 -", BOTH),
        ("07 19 01 1B 20 0B 9A 8F 10 00 04 43 DF EC 1D D3 F1 C3 F4 A1 9B 29 26 B9 E7 3A A0", "AirPods 4 (ANC)", "90 100 -", BOTH),
        ("07 19 01 36 20 15 99 F9 51 00 04 FB 0F 0C 65 33 51 1A CE 8F 04 32 66 9B D1 BD 4E", "AirPods 5", "90+ 90+ 90+", NONE),
        ("07 19 01 36 20 75 99 F9 51 00 04 FE FE 67 AA BA BE 80 C9 C3 2E 81 10 9E CD A7 46", "AirPods 5", "90+ 90+ 90+", NONE),
        // The same pair twice: first the right one sends, then the left one.
        ("07 19 01 30 20 55 A9 B9 5A 00 04 7E 88 A7 35 54 C2 34 41 4C 46 EC 23 9E BD A6 14", "AirPods 5", "100+ 90+ 90", NONE),
        ("07 19 01 30 20 25 9A B9 53 00 00 2A 46 EA D2 5A A6 33 38 D8 23 69 BD 57 C9 65 F7", "AirPods 5", "100+ 90+ 90", NONE),
        // One in the ear, the other charging.
        ("07 19 01 30 20 13 A9 A9 13 00 04 55 94 59 C6 1C C9 6D 13 4F EA D9 52 71 AE EB E4", "AirPods 5", "100+ 90 90", RIGHT),
        ("07 19 01 24 20 53 AA 98 32 00 05 49 0A B8 BF 8E 29 D8 70 12 0D A7 0C CE 77 56 00", "AirPods Pro 2 (USB-C)", "100 100+ 80", LEFT),
        ("07 19 01 1D 20 73 AA 98 32 02 04 7D 47 B0 15 DE 5F B6 6B CB 46 F9 16 5C 88 4F 4E", "Powerbeats Pro 2", "100+ 100 80", RIGHT),
        ("07 19 01 0E 20 33 66 A6 02 00 05 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00", "AirPods Pro", "60 60+ 60", LEFT),
        ("07 19 01 0E 20 2B 76 8F 02 00 05 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00", "AirPods Pro", "60 70 -", BOTH),
        ("07 19 01 0E 20 54 AA B5 31 00 00 E0 0C A7 8A 60 4B D3 7D F4 60 4F 2C 73 E9 A7 F4", "AirPods Pro", "100+ 100+ 50", NONE),
        ("07 19 01 0E 20 00 F3 8F 02 00 04 79 C6 3F F9 C3 15 D9 11 A1 3C B1 58 66 B9 8B 67", "AirPods Pro", "- 30 -", NONE),
        ("07 19 01 14 20 55 88 F9 51 00 04 20 50 03 CA D5 C9 AC 0F FA 84 78 94 5A 4D DF F5", "AirPods Pro 2", "80+ 80+ 90+", NONE),
        ("07 19 01 14 20 2B 9A 8F 01 00 04 0F 26 1A C4 2B FA 2F B9 B6 08 CD 60 CB DF 75 AB", "AirPods Pro 2", "100 90 -", BOTH),
        ("07 19 01 24 20 0B 99 8F 11 00 04 BD A7 3B FF 2D 8A 3C AF 9B 1A 7C 74 B7 A9 D1 C3", "AirPods Pro 2 (USB-C)", "90 90 -", BOTH),
        ("07 19 01 27 20 0B 99 8F 11 00 05 43 A8 85 17 07 FF 41 62 2C FE 5E 20 08 1A 52 40", "AirPods Pro 3", "90 90 -", BOTH),
        ("07 19 01 1D 20 2B AA 8F 01 02 04 30 42 6F CE 74 EE ED 56 AF 4E 31 16 9D 00 D7 DE", "Powerbeats Pro 2", "100 100 -", BOTH),
        ("07 19 01 0B 20 21 AA 8F 02 44 24 6D 3E CD 38 A6 F9 6C 6A EC 95 65 AF 97 08 95 49", "Powerbeats Pro", "100 100 -", NONE),
        ("07 19 01 12 20 20 FA 8F 01 11 24 9B 9B 23 52 60 5A 8C 32 1C A5 C2 81 51 82 AF C8", "Beats Fit Pro", "100 - -", NONE),
        ("07 19 01 12 20 04 FA 92 54 11 24 CE B1 DF 9D 8D F5 E3 37 60 B1 23 8B 90 3B 63 3F", "Beats Fit Pro", "- 100+ 20", NONE),
        ("07 19 01 0A 20 62 04 80 01 0F 40 0D 70 50 16 F2 40 83 16 BF 10 16 34 9B 74 84 E8", "AirPods Max", "40", NO),
        ("07 19 01 0A 20 02 05 80 04 0F 44 A7 60 9B F8 3C FD B1 D8 1C 61 EA 82 60 A3 2C 4E", "AirPods Max", "50", NO),
        ("07 19 01 1F 20 2B 05 80 03 12 C5 2E 8B F9 9A 7E 19 7B 63 0F 30 6E D7 3B E2 EC 32", "AirPods Max (USB-C)", "50", NO),
        ("07 19 01 2D 20 2B F6 8F 03 14 05 E7 17 3C 7D 65 B8 F3 94 45 12 90 EB E3 24 D3 3E", "AirPods Max 2", "60", NO),
        ("07 19 01 10 20 0A F4 8F 00 01 00 C4 71 9F 9C EF A2 E3 BA 66 FE 1D 45 9F C9 2F A0", "Beats Flex", "40", NO),
        ("07 19 01 05 20 00 F5 0F 01 01 00 6D CE C0 04 22 0A 85 31 2D 82 6B 42 80 01 20 1A", "BeatsX", "50", NO),
        ("07 19 01 0D 20 00 02 80 01 00 05 07 C5 E1 9C BD 9A 05 0E AE 9E 56 53 2F F9 75 4A", "Powerbeats 4", "20", NO),
    ];

    #[test]
    fn apple_reads_recorded_messages() {
        for (m, model, parts, worn) in REAL {
            let s = heard(&bytes(m)).unwrap_or_else(|| panic!("{model}: {m}"));
            assert_eq!((s.model.as_deref(), told(&s).as_str(), s.worn), (Some(*model), *parts, *worn), "{m}");
            assert!(s.controls.is_empty());
        }
    }

    #[test]
    fn apple_the_sender_decides_left_and_right() {
        let from = |status: u8, two: u8, rest: u8| {
            let mut m = bytes(REAL[0].0);
            m[5..8].copy_from_slice(&[status, two, rest]);
            heard(&m).unwrap()
        };
        // Left 80 %, charging, right 70 %: from the left one, then from the right one.
        assert_eq!(told(&from(0x20, 0x78, 0x95)), "80+ 70 50");
        assert_eq!(told(&from(0x00, 0x87, 0xA5)), "80+ 70 50");
        assert_eq!((from(0x22, 0x77, 0x8F).worn, from(0x08, 0x77, 0x8F).worn), (LEFT, LEFT));
        assert_eq!((from(0x28, 0x77, 0x8F).worn, from(0x02, 0x77, 0x8F).worn), (RIGHT, RIGHT));
    }

    #[test]
    fn apple_doubtful_wearing_is_not_told() {
        let worn = |status: u8, two: u8, rest: u8| {
            let mut m = bytes(REAL[0].0);
            m[5..8].copy_from_slice(&[status, two, rest]);
            heard(&m).unwrap().worn
        };
        assert_eq!(worn(0x2A, 0x77, 0x9F), NO, "in the ear and charging");
        assert_eq!(worn(0x26, 0x77, 0x8F), NO, "in the ear and both in the case");
        assert_eq!(worn(0x2A, 0xF7, 0x8F), NO, "in the ear, but the other one doesn't hear it");
        let mut m = bytes(REAL[0].0);
        (m[3], m[5], m[6]) = (0x11, 0x00, 0x77);
        assert_eq!(heard(&m).unwrap().worn, NO, "these can't feel it");
    }

    #[test]
    fn apple_every_nibble() {
        for n in 0..16u8 {
            let mut m = bytes(REAL[0].0);
            m[5..8].copy_from_slice(&[0x20, n << 4 | n, 0x70 | n]);
            let s = heard(&m).unwrap();
            let want = (n <= 10).then_some(Charge { percent: n * 10, charging: true });
            assert_eq!([s.left, s.right, s.case, s.whole], [want, want, want, None], "{n}");
            m[3] = 0x0A;
            let s = heard(&m).unwrap();
            assert_eq!([s.left, s.right, s.case, s.whole], [None, None, None, want], "{n}");
        }
    }

    #[test]
    fn apple_every_cut_and_flipped_bit() {
        for (m, ..) in REAL {
            let (m, whole) = (bytes(m), heard(&bytes(m)).unwrap());
            for n in 0..m.len() {
                assert_eq!(heard(&m[..n]), None, "cut at {n}");
            }
            for bit in 0..m.len() * 8 {
                let mut f = m.clone();
                f[bit / 8] ^= 1 << (bit % 8);
                let now = heard(&f);
                match bit / 8 {
                    0..=2 => assert_eq!(now, None, "bit {bit}"),
                    3 | 4 => assert!(now.is_none_or(|s| s.model != whole.model), "bit {bit}"),
                    5..=7 => assert_eq!(now.unwrap().model, whole.model),
                    _ => assert_eq!(now.as_ref(), Some(&whole), "bit {bit}"),
                }
            }
        }
    }

    #[test]
    fn apple_refuses_what_is_not_for_it() {
        let real = bytes(REAL[2].0);
        // Another kind of message before it, and bytes behind it.
        let mut after = bytes("10 05 01 18 00 00 00");
        after.extend_from_slice(&real);
        after.extend_from_slice(&[9, 9, 9]);
        assert_eq!(heard(&after), heard(&real));
        // Sent by AirPods 4 while they connect: no battery in it.
        assert_eq!(heard(&bytes("07 19 07 19 20 35 DF DE 46 76 CE 66 5C F4 6E BA B6 AC 1B 69 4C A7 D8 09 BF 9A 04")), None);
        for m in ["", "07", "07 19", "07 19 01", "10 00 10 00", "10 FF 01", "07 00 07 00"] {
            assert_eq!(heard(&bytes(m)), None, "{m}");
        }
        for product in 0..=u16::MAX {
            let mut m = real.clone();
            m[3..5].copy_from_slice(&product.to_le_bytes());
            assert_eq!(heard(&m).is_some(), MODELS.iter().any(|x| x.0 == product), "{product:04X}");
        }
        let mut x = 7u32;
        for n in 0..200_000usize {
            let junk: Vec<u8> = (0..n % 64).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
            for c in heard(&junk).into_iter().flat_map(|s| [s.left, s.right, s.case, s.whole]).flatten() {
                assert!(c.percent <= 100);
            }
        }
    }

    #[test]
    fn apple_product_number_from_windows_name() {
        assert_eq!(product(r"BTHENUM\{0000110B-0000-1000-8000-00805F9B34FB}_VID&0001004C_PID&2014\7&1"), Some(0x2014));
        assert_eq!(product(r"bthenum\{0000110b-0000-1000-8000-00805f9b34fb}_vid&0001004c_pid&200e\7&1"), Some(0x200E));
        for other in ["", r"X_VID&000205AC_PID&2014\1", r"X_LOCALMFG&0002\1", r"X_VID&0001004C_PID&20", r"X_VID&0001004C_PID&20é4", r"X_VID&0001004C_PID&+014\1", r"X_VID&0001004C_PID&9999\1"] {
            assert_eq!(product(other), None, "{other}");
        }
    }

    #[test]
    fn apple_no_number_twice() {
        for (i, m) in MODELS.iter().enumerate() {
            assert!(MODELS[..i].iter().all(|x| x.0 != m.0), "{:04X}", m.0);
        }
    }
}
