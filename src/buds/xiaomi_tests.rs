use super::*;

/// Recorded from a Redmi Buds 6 Play, with its name cut out (redmi-buds-linux, MIT).
const ABOUT_PLAY: &str = "fedcba04020023001e05012022202202020a05032717509b020401020500030602020407e4e432020d02ef";
/// Recorded from a Redmi Buds 6 Lite (Komimi, MIT).
const BATTERY: &str = "fedcbac70e00061704005e2cffef";
const THROUGH: &str = "fedcbac7f400064e04000b0203ef";
const STORED_NOISE: &str = "fedcba00f300070003 04000b0105ef";

fn hex(s: &str) -> Vec<u8> {
    let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    s.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
}

fn with(all: &[Vec<u8>]) -> (Xiaomi, State) {
    let (mut t, mut s) = (Xiaomi::default(), State::default());
    for m in all {
        t.read(m, &mut s);
    }
    (t, s)
}

fn charge(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}

fn now(s: &State, what: What) -> Option<&'static str> {
    let c = s.controls.iter().find(|c| c.what == what)?;
    c.now.map(|n| c.choices[n])
}

#[test]
fn questions_as_recorded() {
    let mut t = find("Redmi Buds 6 Lite", &[]).unwrap();
    assert_eq!(t.services(), [SERVICE]);
    assert_eq!(t.hello(), [hex("fedcbac002000501ffffffffef"), hex("fedcbac009000502ffffffffef"), hex("fedcbac0f30003030007ef")]);
}

#[test]
fn recorded_answers() {
    assert_eq!(hex(ABOUT_PLAY).len(), 7 + 0x23 + 1);
    let (_, s) = with(&[hex(ABOUT_PLAY)]);
    assert_eq!((s.left, s.right, s.case), (charge(100, true), charge(100, true), charge(50, false)));
    let (mut t, mut s) = with(&[]);
    assert_eq!(t.read(&hex(BATTERY), &mut s), [hex("fedcba000e00020017ef")]);
    assert_eq!((s.left, s.right, s.case), (charge(94, false), charge(44, false), None));
    assert_eq!(t.read(&hex(THROUGH), &mut s), [hex("fedcba00f40002004eef")]);
    assert_eq!(now(&s, What::Noise), Some("Transparency"));
    assert!(t.read(&hex(STORED_NOISE), &mut s).is_empty());
    assert_eq!(now(&s, What::Noise), Some("Transparency"), "what is stored is not what is on");
    // Addresses come with this one, and are passed over.
    t.read(&hex("fedcba000900150002 0700010203040506 0701010203040506 020901ef"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Noise cancelling"));
    t.read(&hex("fedcba00f3000600030300070 5ef"), &mut s);
    assert_eq!(now(&s, What::Tone), Some("Bass boost"));
}

#[test]
fn impossible_values() {
    for bad in [101, 127, 229, 255] {
        let (_, s) = with(&[message(0xc7, NEWS, &[1, 4, 0, bad, 50, 128 + 20])]);
        assert_eq!((s.left, s.right, s.case), (None, charge(50, false), charge(20, true)));
    }
    let (_, s) = with(&[message(0xc7, STORED_NEWS, &[1, 4, 0, NOISE, 3, 1]), message(0, STORED, &[0, 1, 3, 0, TONE, 99])]);
    assert_eq!((now(&s, What::Noise), now(&s, What::Tone), s.controls.len()), (None, None, 2));
    // They refuse.
    let (_, s) = with(&[message(0, ABOUT, &[9, 1, 4, 7, 50, 50, 50])]);
    assert_eq!(s, State::default());
}

#[test]
fn switches_as_recorded() {
    let (mut t, mut s) = with(&[hex(THROUGH), message(0, STORED, &[0, 1, 3, 0, TONE, 0])]);
    t.count = 3;
    assert_eq!(t.set(What::Noise, 2, &s), [hex("fedcbac008000404020402ef")]);
    assert_eq!(t.set(What::Tone, 2, &s), [hex("fedcbac0f200050503000705ef")]);
    assert!(t.set(What::Noise, 3, &s).is_empty() && t.set(What::Tone, 5, &s).is_empty() && t.set(What::InEar, 0, &s).is_empty());
    assert!(t.set(What::Noise, 1, &State::default()).is_empty());
    assert_eq!(now(&s, What::Tone), Some("Balanced"), "not before they say so");
    assert_eq!(t.read(&hex("fedcba000800020004ef"), &mut s), [hex("fedcbac009000506ffffffffef")]);
    assert_eq!(t.read(&hex("fedcba00f200020005ef"), &mut s), [hex("fedcbac0f30003070007ef")]);
}

#[test]
fn pieces_several_at_once_cuts_and_flipped_bits() {
    let all = [hex(BATTERY), hex(THROUGH)].concat();
    let (_, whole) = with(&[all.clone()]);
    for cut in 0..=all.len() {
        assert_eq!(with(&[all[..cut].to_vec(), all[cut..].to_vec()]).1, whole);
        if cut < hex(BATTERY).len() {
            assert_eq!(with(&[all[..cut].to_vec()]).1, State::default());
        }
    }
    for bit in 0..all.len() * 8 {
        let mut bad = all.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        let (mut t, mut s) = with(&[bad]);
        // Nothing protects these messages, so a wrong bit can give a wrong number, but never an impossible one.
        assert!([s.left, s.right, s.case].iter().flatten().all(|c| c.percent <= 100));
        for _ in 0..40 {
            t.read(&all, &mut s);
        }
        assert_eq!((s.left, s.right, s.case, now(&s, What::Noise)), (whole.left, whole.right, whole.case, now(&whole, What::Noise)), "{bit}");
    }
}

#[test]
fn rubbish_never_hurts_and_little_is_kept() {
    let mut x = 88172645463325252u64;
    let noise: Vec<u8> = (0..100_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    let (mut t, mut s) = with(&[]);
    for all in [noise, vec![0xfe; 100_000], HEAD.repeat(33_000), [0xfe, 0xdc, 0xba, 0, 2, 3, 0].repeat(15_000), hex(BATTERY).repeat(7_000)] {
        assert!(t.read(&all, &mut s).len() <= 64);
        assert!(t.buf.len() <= 2 * LONGEST);
    }
}

#[test]
fn only_known_commands_are_ever_sent() {
    let (mut t, mut s) = with(&[]);
    let mut all = t.hello();
    for flags in [0, 7, 0x80, 0xc0, 0xc7] {
        for what in 0..=255 {
            for body in [&[0, 1][..], &[0, 1, 2, 9, 1], &[0, 1, 3, 0, 7, 1], &[1, 4, 0, 11, 1, 1], &[1, 1]] {
                all.extend(t.read(&message(flags, what, body), &mut s));
            }
        }
    }
    for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
        for choice in 0..30 {
            all.extend(t.set(what, choice, &s));
        }
    }
    let sent: std::collections::BTreeSet<_> = all.iter().map(|m| (m[3], m[4])).collect();
    assert_eq!(sent.into_iter().collect::<Vec<_>>(), [(0, NEWS), (0, STORED_NEWS), (0xc0, ABOUT), (0xc0, SWITCH), (0xc0, NOW), (0xc0, STORE), (0xc0, STORED)]);
    for m in all {
        assert!(m[4] != SWITCH || m[8..10] == [2, 4], "only the noise");
        assert!(m[4] != STORE || m[8..11] == [3, 0, TONE], "only the equalizer");
    }
}

#[test]
fn only_sure_ones_are_found() {
    assert!(find("redmi buds 6 lite", &[]).is_some());
    for name in ["", "Redmi", "Redmi Note 13", "Redmi Watch 4", "Xiaomi 14", "Mi TV", "Redmi Buds 6 Play", "Redmi Buds 6", "Xiaomi Buds 5", "Redmi Buds 6 Lite 2", "Redmi Buds 6 Litex"] {
        assert!(find(name, &[SERVICE]).is_none(), "{name}");
    }
}

#[test]
fn nothing_old_stays_when_they_say_something_unknown() {
    let (mut t, mut s) = with(&[hex(BATTERY), hex(THROUGH), message(0, STORED, &[0, 1, 3, 0, TONE, 5])]);
    assert_eq!((now(&s, What::Noise), now(&s, What::Tone)), (Some("Transparency"), Some("Bass boost")));
    t.read(&message(0, NOW, &[0, 1, 2, 9, 7]), &mut s);
    t.read(&message(0, STORED, &[0, 1, 3, 0, TONE, 77]), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::Tone), s.controls.len()), (None, None, 2));
    // The answer that should have all batteries has fewer, or none.
    t.read(&message(0xc7, NEWS, &[1, 3, 0, 50, 60]), &mut s);
    assert_eq!((s.left, s.right, s.case), (charge(50, false), charge(60, false), None));
    t.read(&message(0, ABOUT, &[0, 1, 2, 5, 0]), &mut s);
    assert_eq!((s.left, s.right, s.case), (None, None, None));
}

#[test]
fn each_switch_is_read_back_once_and_nothing_else() {
    let (mut t, mut s) = with(&[hex(THROUGH), message(0, STORED, &[0, 1, 3, 0, TONE, 5])]);
    for what in [SWITCH, STORE] {
        assert!(t.read(&message(0, what, &[0, 9]).repeat(50), &mut s).is_empty(), "nobody ordered that");
    }
    let orders = [t.set(What::Noise, 1, &s), t.set(What::Noise, 0, &s), t.set(What::Tone, 0, &s)].concat();
    for (m, question) in orders.iter().zip([NOW, NOW, STORED]) {
        // Also when they refuse.
        let answer = message(0, m[4], &[9, m[7]]);
        let got = t.read(&answer, &mut s);
        assert_eq!((got.len(), got[0][4]), (1, question));
        assert!(t.read(&answer, &mut s).is_empty());
    }
    // One acknowledgement for each message, and none for one that doesn't want it.
    assert_eq!(t.read(&hex(BATTERY).repeat(3), &mut s).len(), 3);
    assert!(t.read(&message(0x80, NEWS, &[1, 4, 0, 50, 50, 50]), &mut s).is_empty());
}
