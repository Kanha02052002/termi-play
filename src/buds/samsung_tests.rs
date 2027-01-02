use super::super::{Charge, State, Talk, What};
use super::find;

const MODERN: u128 = 0x2e73a4ad_332d_41fc_90e2_16bef06523f2;
const STANDARD: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;
const FIRST: u128 = 0x00001102_0000_1000_8000_00805f9b34fd;

// Recorded from real earphones: all but Buds3 Pro from the test data of GalaxyBudsClient, Buds3 Pro from the tests of Pinna.
const BUDS: &str = "fe0112610300465f0100000000020107002201a575ee";
const PLUS: &str = "fd1b10610d00575401001165000000030022010401040100000003001e55dd";
const LIVE: &str = "fd1c106109010f610100116400000022010017011701000003001000000281dd";
const PRO: &str = "fd290c610a02595e010113640001002200002a012a0101000355000201000002001000010000220200009d24dd";
const BUDS2: &str = "fd2810610a0364640101113300033f2201003c013c0102000366000100100000000011020101000000bea3dd";
const BUDS2_PRO: &str = "fd3100610d046464010033580001bf220001460146010000033500030010010101013203010101000cae0100030001000101b637dd";
const FE: &str = "fd31106102063a590100110000008f3300004a014a01030004650001001000000101110300000000e80300009d0e1d005000c2cfdd";
const BUDS3_PRO: &str = "fd4000610408646401 01334a0001ff22000054015401070004c500040010000100001102000000000000000000000000000001000001000200 01ff01010000 00002c5add";
const BUDS4_PRO: &str = "fd411061040d4659010111000000ff220100670167010700049a00020410000000001102000000000000000000000000000000000101000000ff01010000000c00013825dd";
const ALL: [(&str, &str); 9] = [
    ("Galaxy Buds (A1B2)", BUDS),
    ("Galaxy Buds+ (A1B2)", PLUS),
    ("Galaxy Buds Live (A1B2)", LIVE),
    ("Galaxy Buds Pro (A1B2)", PRO),
    ("Galaxy Buds2 (A1B2)", BUDS2),
    ("Galaxy Buds2 Pro (A1B2)", BUDS2_PRO),
    ("Galaxy Buds FE (A1B2)", FE),
    ("Galaxy Buds3 Pro (A1B2)", BUDS3_PRO),
    ("Galaxy Buds4 Pro (A1B2)", BUDS4_PRO),
];
const NAMES: [&str; 16] = [
    "Galaxy Buds", "Galaxy Buds+", "Galaxy Buds Live", "Galaxy Buds Pro", "Galaxy Buds2", "Galaxy Buds2 Pro", "Galaxy Buds FE", "Galaxy Buds Core",
    "Galaxy Buds3", "Galaxy Buds3 Pro", "Galaxy Buds3 FE", "Galaxy Buds4", "Galaxy Buds4 Pro", "Galaxy Buds On", "Galaxy Buds9 Ultra", "Galaxy Buds (1)",
];

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A message written independently of the program's own code.
fn message(first: bool, id: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![id];
    body.extend(payload);
    let mut crc = 0u16;
    for b in &body {
        crc ^= (*b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { crc << 1 ^ 0x1021 } else { crc << 1 };
        }
    }
    let n = body.len() + 2;
    let mut m = if first { vec![0xfe, 0, n as u8] } else { vec![0xfd, n as u8, (n >> 8) as u8] };
    m.extend(body);
    m.extend([crc as u8, (crc >> 8) as u8, if first { 0xee } else { 0xdd }]);
    m
}

fn full(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}

/// The payload of a recorded message.
fn payload(m: &str) -> Vec<u8> {
    let m = hex(m);
    m[4..m.len() - 3].to_vec()
}

fn heard(name: &str, bytes: &[u8]) -> (Box<dyn Talk>, State) {
    let (mut t, mut s) = (find(name, &[]).unwrap(), State::default());
    assert!(t.read(bytes, &mut s).is_empty());
    (t, s)
}

fn now(s: &State, what: What) -> Option<usize> {
    s.controls.iter().find(|c| c.what == what).unwrap_or_else(|| panic!("no {what:?}")).now
}

fn whats(s: &State) -> Vec<What> {
    s.controls.iter().map(|c| c.what).collect()
}

#[test]
fn recorded_batteries() {
    let want = [
        ("Galaxy Buds", 70, 95, None, None),
        ("Galaxy Buds+", 87, 84, None, Some([true, true])), // The case said 101: not known.
        ("Galaxy Buds Live", 15, 97, full(100, false), Some([true, true])),
        ("Galaxy Buds Pro", 89, 94, full(100, false), Some([true, false])),
        ("Galaxy Buds2", 100, 100, full(51, false), Some([true, true])),
        ("Galaxy Buds2 Pro", 100, 100, full(88, false), Some([false, false])),
        ("Galaxy Buds FE", 58, 89, None, Some([true, true])),
        ("Galaxy Buds3 Pro", 100, 100, full(74, false), Some([false, false])),
        ("Galaxy Buds4 Pro", 70, 89, None, Some([true, true])),
    ];
    for ((name, m), (model, l, r, case, worn)) in ALL.into_iter().zip(want) {
        let (_, s) = heard(name, &hex(m));
        assert_eq!(s.model.as_deref(), Some(model));
        assert_eq!((s.left, s.right, s.case, s.whole, s.worn), (full(l, false), full(r, false), case, None, worn), "{name}");
    }
}

#[test]
fn recorded_switches() {
    use What::*;
    let want: [&[(What, usize)]; 9] = [
        &[(Noise, 0), (Ambient, 2)],
        &[(Noise, 0), (Ambient, 0), (Tone, 3), (LowDelay, 0)],
        &[(Tone, 0), (LowDelay, 0)],
        &[(Noise, 0), (Strength, 1), (Ambient, 2), (Tone, 1)],
        &[(Noise, 1), (Ambient, 1), (Tone, 3), (LowDelay, 0)],
        &[(Noise, 0), (Tone, 1), (LowDelay, 0)],
        &[(Noise, 0), (Tone, 0)],
        &[(Noise, 0), (Strength, 0), (Ambient, 4), (Tone, 1), (LowDelay, 0), (InEar, 1)],
        &[(Noise, 1), (Strength, 4), (Ambient, 2), (Tone, 0), (LowDelay, 0), (InEar, 0)],
    ];
    for ((name, m), want) in ALL.into_iter().zip(want) {
        let (_, s) = heard(name, &hex(m));
        let got: Vec<_> = s.controls.iter().map(|c| (c.what, c.now.unwrap())).collect();
        assert_eq!(got, want, "{name}");
    }
    let (_, s) = heard("Galaxy Buds3 Pro", &hex(BUDS3_PRO));
    assert_eq!(s.controls[0].choices, ["Off", "Noise cancelling", "Ambient", "Adaptive"]);
    assert_eq!(s.controls[3].choices, ["Normal", "Bass boost", "Soft", "Dynamic", "Clear", "Treble boost"]);
    let (_, s) = heard("Galaxy Buds+", &hex(PLUS));
    assert_eq!(s.controls[0].choices, ["Off", "Ambient"]);
}

#[test]
fn every_cut_says_nothing_and_the_rest_completes_it() {
    for (name, m) in ALL {
        let m = hex(m);
        let (_, want) = heard(name, &m);
        for cut in 0..m.len() {
            let (mut t, mut s) = heard(name, &m[..cut]);
            assert_eq!(s, State::default(), "{name} {cut}");
            t.read(&m[cut..], &mut s);
            assert_eq!(s, want, "{name} {cut}");
        }
    }
}

#[test]
fn every_flipped_bit_is_noticed() {
    for (name, m) in ALL {
        let m = hex(m);
        let (_, want) = heard(name, &m);
        for bit in 0..m.len() * 8 {
            let mut bad = m.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            let (_, s) = heard(name, &bad);
            // The checksum leaves out the header, where some bits only say who sent it.
            assert!(s == State::default() || (s == want && (1..3).contains(&(bit / 8))), "{name} bit {bit}: {s:?}");
        }
    }
}

#[test]
fn pieces_several_at_once_and_between_rubbish() {
    let (_, want) = heard("Galaxy Buds2", &hex(BUDS2));
    let (mut t, mut s) = heard("Galaxy Buds2", &[]);
    for b in hex(BUDS2) {
        t.read(&[b], &mut s);
    }
    assert_eq!(s, want);
    let mut many = vec![0xdd, 0xfd, 2, 0, 9, 0xfe];
    many.extend(hex(BUDS2));
    many.extend(message(false, 0x60, &[10, 41, 42, 1, 1, 0x12, 43, 0]));
    many.extend(message(false, 0x77, &[2, 0x11]));
    let (_, s) = heard("Galaxy Buds2", &many);
    assert_eq!((s.left, s.right, s.case, s.worn), (full(41, false), full(42, false), full(43, false), Some([true, false])));
    assert_eq!(now(&s, What::Noise), Some(2));
}

#[test]
fn rubbish_does_no_harm_and_is_forgotten() {
    for name in ["Galaxy Buds", "Galaxy Buds3 Pro"] {
        let mut x = 7u32;
        for kind in 0..4 {
            let (mut t, mut s) = heard(name, &[]);
            let junk: Vec<u8> = (0..100_000)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    [(x >> 24) as u8, 0xfd, 0xfe, 0xff][kind]
                })
                .collect();
            for part in junk.chunks(977) {
                t.read(part, &mut s);
            }
            assert_eq!(s, State::default());
            // What looks like the start of a long message is dropped when it stays unfinished.
            t.ask();
            t.ask();
            t.read(&hex(if name == "Galaxy Buds" { BUDS } else { BUDS3_PRO }), &mut s);
            assert!(s.left.is_some(), "{name} {kind}");
        }
    }
}

#[test]
fn unknown_batteries_stay_unknown() {
    for (value, want) in [(0, None), (1, full(1, false)), (100, full(100, false)), (101, None), (127, None), (255, None)] {
        for (id, at) in [(0x60u8, [1usize, 2, 6]), (0x61, [2, 3, 7])] {
            for i in 0..3 {
                let mut p = vec![0; 8];
                (p[at[0]], p[at[1]], p[at[2]]) = (50, 60, 70);
                p[at[i]] = value;
                let (_, s) = heard("Galaxy Buds2 Pro", &message(false, id, &p));
                let mut all = [full(50, false), full(60, false), full(70, false)];
                all[i] = want;
                assert_eq!([s.left, s.right, s.case], all, "{id:#x} {i} {value}");
            }
        }
    }
    // The case said nothing (0, 101): what it said last stays. Anything else isn't a battery.
    for (value, want) in [(0, full(70, false)), (101, full(70, false)), (102, None), (255, None)] {
        let (mut t, mut s) = heard("Galaxy Buds2 Pro", &message(false, 0x60, &[13, 50, 60, 1, 0, 0x31, 70, 0]));
        t.read(&message(false, 0x60, &[13, 50, 200, 0, 0, 0x01, value, 0]), &mut s);
        assert_eq!((s.left, s.right, s.case), (full(50, false), None, want), "{value}");
    }
    // An earphone that went silent is no longer shown; the case keeps what it said last, because it only speaks with an earphone inside.
    let (mut t, mut s) = heard("Galaxy Buds2 Pro", &message(false, 0x60, &[13, 50, 60, 1, 0, 0x31, 70, 0]));
    t.read(&message(false, 0x60, &[13, 0, 60, 0, 0, 0x01, 101, 0]), &mut s);
    assert_eq!((s.left, s.right, s.case, s.worn), (None, full(60, false), full(70, false), None));
}

#[test]
fn charging_left_right_and_case_are_not_mixed_up() {
    for (bits, l, r, c) in [(0x10, true, false, false), (0x04, false, true, false), (0x01, false, false, true), (0x15, true, true, true), (0xea, false, false, false)] {
        let want = (full(10, l), full(20, r), full(30, c));
        let (_, s) = heard("Galaxy Buds3 (X)", &message(false, 0x60, &[4, 10, 20, 1, 0, 0x33, 30, bits]));
        assert_eq!((s.left, s.right, s.case), want);
        let mut p = vec![0; 58];
        p[..8].copy_from_slice(&[4, 0, 10, 20, 1, 0, 0x33, 30]);
        p[43] = bits;
        let (_, s) = heard("Galaxy Buds3 (X)", &message(false, 0x61, &p));
        assert_eq!((s.left, s.right, s.case), want);
        // Older ones don't say it: the same byte means something else there.
        let (_, s) = heard("Galaxy Buds Pro", &message(false, 0x60, &[4, 10, 20, 1, 0, 0x33, 30, bits]));
        assert_eq!((s.left, s.right, s.case), (full(10, false), full(20, false), full(30, false)));
        let (_, s) = heard("Galaxy Buds2", &message(false, 0x60, &[9, 10, 20, 1, 0, 0x33, 30, bits]));
        assert_eq!((s.left, s.right, s.case), (full(10, false), full(20, false), full(30, false)));
        let mut p = payload(BUDS2);
        p[36] = bits;
        let (_, s) = heard("Galaxy Buds2", &message(false, 0x61, &p));
        assert_eq!((s.left, s.right, s.case), (full(100, l), full(100, r), full(51, c)));
    }
}

#[test]
fn in_the_ear() {
    for (byte, want) in [(0x11, Some([true, true])), (0x12, Some([true, false])), (0x31, Some([false, true])), (0x42, Some([false, false])), (0x01, None), (0x15, None), (0xff, None)] {
        let (_, s) = heard("Galaxy Buds Live", &message(false, 0x60, &[9, 10, 20, 1, 0, byte, 30]));
        assert_eq!(s.worn, want, "{byte:#x}");
    }
    // The sources disagree which bit is left on the first ones.
    for byte in [0, 1, 16, 17] {
        let (_, s) = heard("Galaxy Buds", &message(true, 0x60, &[0, 10, 20, 1, 0, byte]));
        assert_eq!((s.left, s.right, s.case, s.worn), (full(10, false), full(20, false), None, None));
    }
}

#[test]
fn values_outside_the_choices_are_not_shown_as_one_of_them() {
    let mut p = payload(BUDS3_PRO);
    (p[8], p[9], p[12], p[23], p[24], p[46]) = (2, 7, 4, 5, 5, 9);
    let (_, s) = heard("Galaxy Buds3 Pro", &message(false, 0x61, &p));
    assert_eq!(s.controls.len(), 6);
    assert!(s.controls.iter().all(|c| c.now.is_none()));
    // A short message only tells what is in it.
    let (_, s) = heard("Galaxy Buds3 Pro", &message(false, 0x61, &p[..20]));
    assert_eq!(whats(&s), [What::Noise, What::Tone, What::LowDelay]);
}

#[test]
fn every_switch_byte_for_byte() {
    use What::*;
    // The four of Noise are recorded examples of Pinna; the others have its frame around the documented number and value.
    let want: &[(&str, &str, What, usize, &str)] = &[
        ("Galaxy Buds3 Pro", BUDS3_PRO, Noise, 0, "fd04007800f081dd"),
        ("Galaxy Buds3 Pro", BUDS3_PRO, Noise, 1, "fd04007801d191dd"),
        ("Galaxy Buds3 Pro", BUDS3_PRO, Noise, 2, "fd04007802b2a1dd"),
        ("Galaxy Buds3 Pro", BUDS3_PRO, Noise, 3, "fd0400780393b1dd"),
        ("Galaxy Buds3 Pro", BUDS3_PRO, Strength, 4, "fd040083044f0edd"),
        ("Galaxy Buds3 Pro", BUDS3_PRO, Ambient, 4, "fd04008404d897dd"),
        ("Galaxy Buds3 Pro", BUDS3_PRO, InEar, 1, "fd04006c01665edd"),
        ("Galaxy Buds Pro", PRO, Strength, 1, "fd04008301ea5edd"),
        ("Galaxy Buds2", BUDS2, Ambient, 2, "fd040084021ef7dd"),
        ("Galaxy Buds2", BUDS2, LowDelay, 1, "fd040085014cf4dd"),
        ("Galaxy Buds Live", LIVE, Tone, 1, "fd040086011fa1dd"),
        ("Galaxy Buds Live", LIVE, Tone, 5, "fd040086059be1dd"),
        ("Galaxy Buds+", PLUS, Noise, 1, "fd04008001b90bdd"),
        ("Galaxy Buds+", PLUS, Noise, 0, "fd04008000981bdd"),
        ("Galaxy Buds", BUDS, Noise, 1, "fe00048001b90bee"),
        ("Galaxy Buds", BUDS, Ambient, 3, "fe000484033fe7ee"),
    ];
    for (name, m, what, choice, bytes) in want {
        let (mut t, s) = heard(name, &hex(m));
        let ask = if *name == "Galaxy Buds" { "fe000361877cee" } else { "fd030061877cdd" };
        assert_eq!(t.set(*what, *choice, &s), [hex(bytes), hex(ask)], "{name} {what:?} {choice}");
    }
}

#[test]
fn a_switch_counts_when_the_earphones_confirm_it() {
    let (mut t, mut s) = heard("Galaxy Buds3 Pro", &hex(BUDS3_PRO));
    let before = s.clone();
    t.set(What::Noise, 2, &s);
    assert_eq!(s, before);
    t.read(&message(false, 0x42, &[0x78, 2]), &mut s);
    assert_eq!(now(&s, What::Noise), Some(2));
    // Recorded: somebody held the earphone, and it is off again.
    t.read(&hex("fd0bc07700330100 0c0502023d3cdd"), &mut s);
    assert_eq!(now(&s, What::Noise), Some(0));
    for (id, what) in [(0x83, What::Strength), (0x84, What::Ambient), (0x85, What::LowDelay), (0x86, What::Tone), (0x6c, What::InEar)] {
        t.read(&message(false, 0x42, &[id, 1]), &mut s);
        assert_eq!(now(&s, what), Some(1));
    }
    t.read(&message(false, 0x77, &[9]), &mut s);
    assert_eq!(now(&s, What::Noise), None);
    t.read(&message(false, 0x42, &[0x86, 6]), &mut s);
    assert_eq!(now(&s, What::Tone), None);
    // Each of several quick ones is read back, and news nobody asked for draws no question.
    let quick: Vec<_> = [What::Noise, What::Tone, What::Tone].iter().flat_map(|w| t.set(*w, 1, &s)).collect();
    assert_eq!(quick.iter().filter(|m| m[3] == 0x61).count(), 3);
    for _ in 0..50 {
        assert!(t.read(&message(false, 0x77, &[1]), &mut s).is_empty());
    }
    let before = s.clone();
    for odd in [&[0x78][..], &[], &[0x50, 0], &[0x90, 1]] {
        t.read(&message(false, 0x42, odd), &mut s);
    }
    assert_eq!(s, before);
    let (mut t, mut s) = heard("Galaxy Buds+", &hex(PLUS));
    t.read(&message(false, 0x81, &[1]), &mut s);
    assert_eq!(now(&s, What::Noise), Some(1));
}

#[test]
fn nothing_to_switch_before_the_earphones_said_what_they_have() {
    for name in NAMES {
        let mut t = find(name, &[]).unwrap();
        for what in EVERY {
            assert!(t.set(what, 0, &State::default()).is_empty());
        }
    }
    // The page may hand over a state of an earlier connection, or of other earphones.
    for (_, m) in ALL {
        let (_, old) = heard("Galaxy Buds3 Pro", &hex(BUDS3_PRO));
        let (mut t, _) = heard("Galaxy Buds9 Ultra", &message(false, 0x60, &[4, 10, 20, 1, 0, 0x33, 30, 0]));
        let (mut u, _) = heard("Galaxy Buds2", &payload(m)[..1]);
        for what in EVERY {
            assert!(t.set(what, 0, &old).is_empty() && u.set(what, 0, &old).is_empty());
        }
    }
    let (mut t, s) = heard("Galaxy Buds2", &hex(BUDS2));
    assert!(!t.set(What::Noise, 0, &s).is_empty());
    t.hello();
    assert!(t.set(What::Noise, 0, &s).is_empty());
    let (mut t, s) = heard("Galaxy Buds2", &hex(BUDS2));
    assert!(t.set(What::Noise, 3, &s).is_empty());
    assert!(t.set(What::Tone, usize::MAX, &s).is_empty());
    assert!(t.set(What::Strength, 0, &s).is_empty());
}

const EVERY: [What; 8] = [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices];

#[test]
fn only_harmless_messages_are_ever_sent() {
    let allowed = [0x61, 0x6c, 0x78, 0x80, 0x83, 0x84, 0x85, 0x86, 0x88];
    let mut seen = std::collections::BTreeSet::new();
    for name in NAMES {
        let first = find(name, &[]).unwrap().services() == [FIRST];
        let mut t = find(name, &[]).unwrap();
        let mut s = State::default();
        let mut out = t.hello();
        for id in 0..=255u8 {
            for p in [vec![], vec![2; 64], vec![0; 64]] {
                out.extend(t.read(&message(first, id, &p), &mut s));
            }
        }
        out.extend(t.ask());
        for what in EVERY {
            for choice in 0..30 {
                out.extend(t.set(what, choice, &s));
            }
        }
        for m in out {
            assert_eq!(m, message(first, m[3], &m[4..m.len() - 3]), "{name}");
            assert!(allowed.contains(&m[3]), "{name} sent {:#x}", m[3]);
            seen.insert(m[3]);
        }
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), allowed);
}

#[test]
fn hello_and_ask() {
    let mut t = find("Galaxy Buds2 Pro (A1B2)", &[]).unwrap();
    assert_eq!(t.hello(), [hex("fd060088010122da58dd"), hex("fd030061877cdd")]);
    assert_eq!(t.ask(), [hex("fd030061877cdd")]);
    let mut t = find("Galaxy Buds (A1B2)", &[]).unwrap();
    assert_eq!(t.hello(), [hex("fe000688010122da58ee"), hex("fe000361877cee")]);
    // Not known: only asked for the battery.
    let mut t = find("Galaxy Buds5 Pro (A1B2)", &[]).unwrap();
    assert_eq!(t.hello(), [hex("fd030061877cdd")]);
}

#[test]
fn another_generation_than_the_name_says_only_shows_its_battery() {
    // Renamed: a Buds3 Pro that calls itself Buds2.
    let (mut t, s) = heard("Galaxy Buds2", &hex(&[BUDS3_PRO, BUDS3_PRO].concat()));
    assert_eq!((s.left, s.case, s.controls.len(), s.model.clone()), (full(100, false), full(74, false), 0, None));
    assert!(t.set(What::Noise, 1, &s).is_empty());
    // A name that tells no model: the colour number does.
    let (_, s) = heard("Galaxy Buds of Anna", &hex(BUDS3_PRO));
    assert_eq!((s.model.as_deref(), s.controls.len()), (Some("Galaxy Buds3 Pro"), 6));
    for (name, m) in [("Galaxy Buds Live von Anna", LIVE), ("Galaxy Buds von Anna", PRO)] {
        let (_, s) = heard(name, &hex(m));
        assert!(s.model.is_some() && !s.controls.is_empty(), "{name}");
    }
    let (_, s) = heard("Galaxy Buds von Anna", &hex(PLUS));
    assert_eq!((s.left, s.right, s.controls.len()), (full(87, false), full(84, false), 0));
    // Neither.
    let mut p = payload(BUDS3_PRO);
    p[14..18].copy_from_slice(&[0xff; 4]);
    let (_, s) = heard("Galaxy Buds5", &message(false, 0x61, &p));
    assert_eq!((s.left, s.controls.len(), s.model), (full(100, false), 0, None));
    // A new colour of a known model is no reason for doubt.
    let (_, s) = heard("Galaxy Buds3 Pro", &message(false, 0x61, &p));
    assert_eq!(s.controls.len(), 6);
}

#[test]
fn a_message_in_fragments_is_left_out() {
    let mut m = hex(BUDS2);
    m[2] |= 0x20;
    let (mut t, mut s) = heard("Galaxy Buds2", &m);
    assert_eq!(s, State::default());
    t.read(&hex(BUDS2), &mut s);
    assert!(s.left.is_some());
}

#[test]
fn whose_earphones() {
    let services = |name: &str, s: &[u128]| find(name, s).map(|t| t.services());
    assert_eq!(services("Galaxy Buds (A1B2)", &[]), Some(vec![FIRST]));
    assert_eq!(services("Galaxy Buds (A1B2)", &[MODERN]), Some(vec![MODERN]));
    for name in ["Galaxy Buds+ (A1B2)", "Galaxy Buds Live (A1B2)", "GALAXY BUDS PRO"] {
        assert_eq!(services(name, &[]), Some(vec![STANDARD]), "{name}");
    }
    for name in &NAMES[4..14] {
        assert_eq!(services(name, &[]), Some(vec![MODERN]), "{name}");
    }
    // Renamed: it may be one of the older ones. What Windows names decides.
    for name in ["Galaxy Buds Live von Anna", "Galaxy Buds9 Ultra"] {
        assert_eq!(services(name, &[]), Some(vec![MODERN, STANDARD]), "{name}");
        assert_eq!(services(name, &[STANDARD]), Some(vec![STANDARD]), "{name}");
        assert_eq!(services(name, &[MODERN, STANDARD]), Some(vec![MODERN, STANDARD]), "{name}");
    }
    assert_eq!(services("Anna's Buds2 Pro", &[MODERN]), Some(vec![MODERN]));
    for name in [
        "Galaxy S24 Ultra", "Galaxy Watch6", "Galaxy Tab S9", "[TV] Samsung 7 Series (55)", "Samsung Soundbar Q800", "Galaxy Home Mini", "Galaxy Fit3", "Galaxy Ring",
        "Redmi Buds 4 Pro", "OnePlus Buds Pro 2", "Pixel Buds Pro", "CMF Buds Pro 2", "Buds2 Pro", "realme Buds Air 5", "", "Buds",
    ] {
        assert!(find(name, &[]).is_none(), "{name}");
        assert!(find(name, &[STANDARD]).is_none(), "{name}");
    }
    for name in ["Galaxy S24 Ultra", "Galaxy Watch6", "My speaker", ""] {
        assert!(find(name, &[MODERN]).is_none(), "{name}");
    }
}
