use super::*;

/// Recorded from a FreeBuds Pro 5 (freebuds-client, MIT).
const FULL: &str = "5A001B0001080101530203535345030301010104020A140502010106010A9F73";
const OFF: &str = "5A000A002B2A01020000020100E8E6";
const CANCEL: &str = "5A000A002B2A010203010201007080";
const THROUGH: &str = "5A000A002B2A010204020201008C88";
const OTHER: &str = "5A0024002BAC0101010201010301000401000501000601000701000801000901000A01000B01006244";

fn hex(s: &str) -> Vec<u8> {
    s.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
}

fn with(name: &str, all: &[Vec<u8>]) -> (Box<dyn Talk>, State) {
    let mut t = find(name, &[]).unwrap();
    let mut s = State::default();
    for m in all {
        assert!(t.read(m, &mut s).is_empty());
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

fn pick(s: &State, what: What, word: &str) -> usize {
    s.controls.iter().find(|c| c.what == what).unwrap().choices.iter().position(|c| *c == word).unwrap()
}

/// What an owner's FreeBuds 5i answered, as its fields (a report to PairFree: facts only).
fn five_i() -> Vec<Vec<u8>> {
    vec![
        message(0x0108, &[(1, &[0x1e]), (2, &[0x1e, 0x4b, 0x28]), (3, &[0, 0, 0]), (4, &[0x14, 0x0a])]),
        message(0x2b2a, &[(1, &[2, 2])]),
        message(0x2b11, &[(1, &[1])]),
        message(0x2b6c, &[(2, &[0])]),
        message(0x2b2f, &[(1, &[1])]),
        message(0x2b4a, &[(1, &[1]), (2, &[1]), (3, &[1, 2, 3, 9]), (4, &[1])]),
    ]
}

#[test]
fn questions_as_recorded() {
    let all = find("HUAWEI FreeBuds Pro 5", &[]).unwrap().hello();
    assert_eq!(all[..2], [hex("5A0009000108010002000300FBB9"), hex("5A0007002B2A010002001D33")]);
    assert!(all.contains(&hex("5A0005002B110100772A")) && all.contains(&hex("5A0005002B6C0200B820")));
    assert_eq!(find("HUAWEI FreeArc", &[]).unwrap().hello().len(), 1);
}

#[test]
fn recorded_answers() {
    let (_, s) = with("HUAWEI FreeBuds Pro 5", &[hex(FULL), hex(OTHER), hex(CANCEL)]);
    assert_eq!((s.left, s.right, s.case, s.whole), (charge(83, true), charge(83, true), charge(69, true), None));
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength)), (Some("Noise cancelling"), Some("Dynamic")));
    for (m, mode) in [(OFF, "Off"), (THROUGH, "Transparency")] {
        let (_, s) = with("HUAWEI FreeBuds Pro 5", &[hex(CANCEL), hex(m)]);
        assert_eq!((now(&s, What::Noise), s.controls.len()), (Some(mode), 1), "a level belongs to noise cancelling only");
    }
    let (_, s) = with("HUAWEI FreeBuds 5i", &five_i());
    assert_eq!((s.left, s.right, s.case), (charge(30, false), charge(75, false), charge(40, false)));
    assert_eq!((now(&s, What::Noise), now(&s, What::Tone), now(&s, What::InEar)), (Some("Transparency"), Some("Default"), Some("On")));
    assert_eq!((now(&s, What::LowDelay), now(&s, What::TwoDevices)), (Some("Off"), Some("On")));
    assert_eq!(s.model.as_deref(), Some("HUAWEI FreeBuds 5i"));
}

#[test]
fn impossible_values_and_headphones() {
    // Only the case charges, and the right one is not there.
    let (mut t, mut s) = with("HUAWEI FreeBuds 5i", &[message(0x0127, &[(1, &[35]), (2, &[35, 0, 45]), (3, &[0, 0, 1])])]);
    assert_eq!((s.left, s.right, s.case), (charge(35, false), None, charge(45, true)));
    for bad in [101, 127, 128, 255] {
        t.read(&message(0x0108, &[(2, &[bad, 50, bad]), (3, &[1, 0, 1])]), &mut s);
        assert_eq!((s.left, s.right, s.case), (None, charge(50, false), None));
    }
    t.read(&message(0x2b2a, &[(1, &[1])]), &mut s);
    t.read(&message(0x2b11, &[(1, &[7])]), &mut s);
    assert_eq!((s.right, s.controls.len()), (charge(50, false), 0));
    t.read(&message(0x2b2a, &[(1, &[9, 1])]), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength)), (Some("Noise cancelling"), None));
    let (_, s) = with("HUAWEI FreeBuds Studio", &[message(0x0108, &[(1, &[64]), (2, &[64, 0, 0]), (3, &[1])])]);
    assert_eq!((s.whole, s.left), (charge(64, true), None));
}

#[test]
fn switches_as_documented() {
    let (mut t, s) = with("HUAWEI FreeBuds 5i", &five_i());
    assert_eq!(t.set(What::LowDelay, 1, &s), [hex("5A0006002B6C010101A411")]);
    assert_eq!(t.set(What::InEar, 1, &s), [hex("5A0006002B10010101A956")]);
    assert_eq!(t.set(What::TwoDevices, 1, &s), [hex("5A0006002B2E01010127E5")]);
    assert_eq!(t.set(What::Tone, 3, &s), [message(0x2b49, &[(1, &[9])])]);
    let sent = |mode, level| [message(0x2b04, &[(1, &[mode, level])])];
    assert_eq!(t.set(What::Noise, 0, &s), sent(0, 0));
    assert_eq!(t.set(What::Noise, 1, &s), sent(1, 255));
    assert_eq!(t.set(What::Noise, 2, &s), sent(2, 255));
    assert!(t.set(What::Strength, 1, &s).is_empty(), "they don't cancel noise now");
    assert!(t.set(What::Noise, 3, &s).is_empty() && t.set(What::Bass, 0, &s).is_empty() && t.set(What::InEar, 2, &s).is_empty());
    assert!(t.set(What::Noise, 1, &State::default()).is_empty());
    let (mut t, s) = with("HUAWEI FreeBuds Pro 5", &[hex(CANCEL), message(0x2b4a, &[(2, &[5])])]);
    assert_eq!(t.set(What::Strength, pick(&s, What::Strength, "Ultra"), &s), sent(1, 2));
    assert_eq!(t.set(What::Strength, pick(&s, What::Strength, "Cozy"), &s), sent(1, 1));
    assert_eq!(t.set(What::Tone, pick(&s, What::Tone, "Podcast"), &s), [message(0x2b49, &[(1, &[15])])]);
}

#[test]
fn a_confirmed_switch_is_read_back_once() {
    let (mut t, mut s) = with("HUAWEI FreeBuds 5i", &five_i());
    t.set(What::LowDelay, 1, &s);
    assert_eq!(now(&s, What::LowDelay), Some("Off"));
    let done = message(0x2b6c, &[(127, &[0, 1, 0x86, 0xa0])]);
    assert_eq!(t.read(&done, &mut s), [hex("5A0005002B6C0200B820")]);
    assert!(t.read(&done, &mut s).is_empty(), "never in a circle");
    t.set(What::Noise, 1, &s);
    assert_eq!(t.read(&message(0x2b04, &[(2, &[0])]), &mut s), [hex("5A0007002B2A010002001D33")]);
}

#[test]
fn each_switch_is_read_back_once_and_nothing_else() {
    let (mut t, mut s) = with("HUAWEI FreeBuds 5i", &five_i());
    let echo = |what| message(what, &[(2, &[0])]);
    for what in [0x2b03, 0x2b04, 0x2b10, 0x2b2e, 0x2b49] {
        assert!(t.read(&echo(what).repeat(50), &mut s).is_empty(), "nobody ordered {what:04x}");
    }
    t.set(What::Noise, 1, &s);
    t.set(What::InEar, 0, &s);
    t.set(What::TwoDevices, 0, &s);
    let both = [echo(0x2b04), echo(0x2b2e)].concat();
    assert_eq!(t.read(&both, &mut s), [hex("5A0007002B2A010002001D33"), ask(0x2b2f, &[1])]);
    assert_eq!(t.read(&echo(0x2b10), &mut s), [hex("5A0005002B110100772A")]);
    assert!(t.read(&both, &mut s).is_empty());
}

#[test]
fn nothing_old_stays_when_they_say_something_unknown() {
    let (mut t, mut s) = with("HUAWEI FreeBuds 5i", &five_i());
    for m in [message(0x2b2a, &[(1, &[0, 5])]), message(0x2b11, &[(1, &[7])]), message(0x2b6c, &[(2, &[9])]), message(0x2b2f, &[(1, &[])]), message(0x2b4a, &[(2, &[77])])] {
        t.read(&m, &mut s);
    }
    assert_eq!(s.controls.len(), 5);
    assert!(s.controls.iter().all(|c| c.now.is_none()), "{:?}", s.controls);
    t.read(&message(0x2b2a, &[(1, &[0, 0])]), &mut s);
    t.read(&message(0x2b2a, &[(1, &[0])]), &mut s);
    assert_eq!(now(&s, What::Noise), None);
    // A refusal says nothing at all.
    let before = s.clone();
    t.read(&message(0x0108, &[(127, &[0, 1, 0x86, 0xa3])]), &mut s);
    assert_eq!(s, before);
    for short in [message(0x0108, &[(1, &[30])]), message(0x0108, &[(1, &[30]), (2, &[30, 75])])] {
        t.read(&five_i()[0], &mut s);
        assert!(s.left.is_some());
        t.read(&short, &mut s);
        assert_eq!((s.left, s.right, s.case), (None, None, None));
    }
}

#[test]
fn honor_has_its_own_numbers() {
    let (mut t, mut s) = with("HONOR Earbuds 3 Pro", &[message(0x2b2a, &[(1, &[0, 1])]), message(0x2b2e, &[(1, &[0])])]);
    assert_eq!((now(&s, What::Strength), now(&s, What::TwoDevices)), (Some("Cozy"), Some("Off")));
    assert_eq!(t.set(What::TwoDevices, 1, &s), [message(0x2b2f, &[(1, &[1])])]);
    t.read(&message(0x2b2a, &[(1, &[2, 1])]), &mut s);
    t.read(&message(0x2b2a, &[(1, &[0, 0])]), &mut s);
    // The level goes with every mode, and 0 while it is off is not one.
    for mode in 0..3 {
        assert_eq!(t.set(What::Noise, mode, &s), [message(0x2b04, &[(1, &[mode as u8, 2])])]);
    }
}

#[test]
fn pieces_several_at_once_cuts_and_flipped_bits() {
    let parts = [hex(FULL), hex(OTHER), hex(CANCEL)];
    let all = parts.concat();
    let (_, whole) = with("HUAWEI FreeBuds Pro 5", &parts);
    for cut in 0..=all.len() {
        let (_, s) = with("HUAWEI FreeBuds Pro 5", &[all[..cut].to_vec(), all[cut..].to_vec()]);
        assert_eq!(s, whole);
    }
    for (m, n) in [(FULL, 32), (CANCEL, 15)] {
        let m = hex(m);
        assert_eq!(m.len(), n);
        for cut in 0..n {
            assert_eq!(with("HUAWEI FreeBuds Pro 5", &[m[..cut].to_vec()]).1, State::default());
        }
        for bit in 0..n * 8 {
            let mut bad = m.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            let (mut t, mut s) = with("HUAWEI FreeBuds Pro 5", &[bad]);
            assert_eq!(s, State::default(), "{bit}");
            for _ in 0..30 {
                t.read(&all, &mut s);
            }
            assert_eq!(s, whole, "{bit}");
        }
    }
}

#[test]
fn rubbish_never_hurts_and_little_is_kept() {
    let mut x = 88172645463325252u64;
    let noise: Vec<u8> = (0..100_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    for m in [MODELS[1], MODELS[18]] {
        let mut t = Huawei::new(m);
        let mut s = State::default();
        for all in [noise.clone(), vec![0x5a; 100_000], [0x5a, 3, 0, 0].repeat(25_000)] {
            t.read(&all, &mut s);
            assert!(t.buf.len() <= 2 * LONGEST);
        }
        assert_eq!(s, State::default());
    }
}

#[test]
fn only_known_commands_are_ever_sent() {
    let mut sent = std::collections::BTreeSet::new();
    for m in MODELS {
        let mut t = Huawei::new(m);
        let mut s = State::default();
        let mut all = t.hello();
        for what in (0x0100..0x0200).chain(0x2b00..0x2c00) {
            for v in [&[0][..], &[1], &[1, 1], &[1, 2, 3]] {
                all.extend(t.read(&message(what, &[(1, v), (2, v), (3, v)]), &mut s));
            }
        }
        // Everything they could ever have, whatever the model.
        for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
            if !s.controls.iter().any(|c| c.what == what) {
                control(&mut s, what, vec!["Off", "On", "Cozy", "Default"], None);
            }
        }
        for mode in [0, 1, 2] {
            t.read(&message(0x2b2a, &[(1, &[1, mode])]), &mut s);
            for c in s.controls.clone() {
                for choice in 0..30 {
                    all.extend(t.set(c.what, choice, &s));
                }
            }
        }
        for m in &all {
            let what = u16::from_be_bytes([m[4], m[5]]);
            // For Honor this switches, for Huawei it asks, and the other way round.
            assert!(what != 0x2b2e || t.honor() == (m[7] == 0));
            assert!(what != 0x2b2f || t.honor() == (m[7] == 1));
            sent.insert(what);
        }
    }
    assert_eq!(sent.into_iter().collect::<Vec<_>>(), [0x0108, 0x2b04, 0x2b10, 0x2b11, 0x2b2a, 0x2b2e, 0x2b2f, 0x2b49, 0x2b4a, 0x2b6c]);
}

#[test]
fn only_sure_ones_are_found() {
    for name in ["HUAWEI FreeBuds 5i", "FreeBuds 5i", "Huawei Freebuds Pro 3", "HONOR Earbuds 3 Pro", "荣耀Earbuds 3 Pro", "荣耀 Earbuds X10 Pro"] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for name in ["", "HUAWEI", "HUAWEI P60 Pro", "HUAWEI WATCH GT 4", "HUAWEI Sound Joy", "HUAWEI FreeGO", "HONOR 90", "HONOR Pad 9", "Earbuds 3 Pro", "HONOR Band 7", "HUAWEI FreeBuds 99", "HUAWEI FreeBuds"] {
        assert!(find(name, &[SERIAL]).is_none(), "{name}");
    }
}
