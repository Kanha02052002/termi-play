use super::super::super::Charge;
use super::super::trial::{choose, full, hex, now, trial};
use super::*;

fn talk(name: &str) -> Box<dyn Talk> {
    find(name, &[]).expect("known")
}

/// Made after the chip maker's own source; no recording is public.
fn told(kind: u8, tags: &str) -> Vec<u8> {
    let tags = hex(tags);
    let mut f = vec![3, if kind == 2 { 0x27 } else { 0x28 }, kind, 0, tags.len() as u8];
    f.extend(tags);
    f
}

const ALL: &str = "01 03 5A D0 32  08 01 00  09 01 01  0C 01 02  19 01 01  1E 01 00";

fn allowed(f: &[u8]) -> bool {
    let [seq @ 0..=15, command, 1, 0, length, value @ ..] = f else { return false };
    let _ = seq;
    *length as usize == value.len()
        && match (command, value) {
            (0x27, tags) => tags.chunks(2).all(|t| [1, 8, 9, 0x0c, 0x19, 0x1e, 0xff].contains(&t[0]) && t[1] == 0),
            (0x25 | 0x26, [0 | 1]) | (0x2c, [0..=2]) | (0x35, [1, 1, 0..=2]) | (0x33 | 0x36, [1, 1, 0 | 1]) => true,
            _ => false,
        }
}

#[test]
fn only_known_names() {
    for name in ["boAt Airdopes Stride", "Airdopes Plus 421 ANC", "GOBOULT Buds", "Boult Audio Z40"] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for other in ["boAt Airdopes 800", "boAt Airdopes 141", "boAt Nirvana Lucid", "Airdopes", "Boulton", "GOBOULT Bassbox X500", "GOBOULT Drift", "boAt Stone 1200", ""] {
        assert!(find(other, &[super::super::SERIAL]).is_none(), "{other}");
    }
}

#[test]
fn boat_is_read() {
    let mut t = talk("boAt Airdopes Plus 421 ANC");
    assert_eq!(t.hello(), [hex("00 27 01 00 0C 01 00 08 00 09 00 0C 00 19 00 1E 00")]);
    let mut s = State::default();
    assert!(t.read(&told(2, ALL), &mut s).is_empty());
    assert_eq!((s.left, s.right, s.case), (full(90), Some(Charge { percent: 80, charging: true }), full(50)));
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay), now(&s, What::InEar)), (Some("Transparency"), Some("Off"), Some("On")));
    assert_eq!((now(&s, What::TwoDevices), now(&s, What::Bass)), (Some("On"), Some("Off")));
    // A change by itself.
    t.read(&told(3, "0C 01 00"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Off"));
}

#[test]
fn boat_is_switched() {
    let mut t = talk("boAt Airdopes Plus 421 ANC");
    let mut s = State::default();
    t.read(&told(2, ALL), &mut s);
    for (n, (what, word, sent)) in [
        (What::Noise, "Noise cancelling", "35 01 00 03 01 01 01"),
        (What::TwoDevices, "Off", "33 01 00 03 01 01 00"),
        (What::Bass, "On", "36 01 00 03 01 01 01"),
        (What::LowDelay, "On", "25 01 00 01 01"),
        (What::InEar, "Off", "26 01 00 01 00"),
    ]
    .into_iter()
    .enumerate()
    {
        let got = choose(&mut *t, &s, what, word);
        assert_eq!(got[0][1..], hex(sent), "{what:?}");
        assert_eq!(got[0][0] as usize, n * 2 % 16, "counted on");
        assert_eq!(got[1][1], 0x27);
    }
    // Its owner found that the Stride must not be asked right after.
    let mut t = talk("boAt Airdopes Stride");
    t.read(&told(2, ALL), &mut s);
    assert_eq!(choose(&mut *t, &s, What::LowDelay, "On"), [hex("00 25 01 00 01 01")]);
}

#[test]
fn goboult_is_asked_which_chip_it_has_first() {
    let mut t = talk("GOBOULT Buds");
    assert_eq!(t.hello(), [hex("00 27 01 00 02 FF 00")]);
    let mut s = State::default();
    // Others with the same name have another chip, which answers this or nothing.
    assert!(t.read(&hex("FE DC BA 00 03 00 06 00 01 02 03 04 05 EF"), &mut s).is_empty());
    assert_eq!(t.ask(), [hex("01 27 01 00 02 FF 00")]);
    let more = t.read(&told(2, "FF 01 FF"), &mut s);
    assert_eq!(more, [hex("02 27 01 00 08 01 00 08 00 09 00 0C 00")]);
    t.read(&told(2, "01 03 64 5A 00 0C 01 01 19 01 01 1E 01 01"), &mut s);
    assert_eq!((s.left, s.right, s.case), (full(100), full(90), None));
    assert_eq!(choose(&mut *t, &s, What::Noise, "Transparency")[0], hex("03 2C 01 00 01 02"));
    assert!(s.controls.iter().all(|c| !matches!(c.what, What::TwoDevices | What::Bass)));
}

#[test]
fn a_mode_without_a_second_source_is_only_shown() {
    let mut t = talk("boAt Nirvana Crown");
    let mut s = State::default();
    t.read(&told(2, "0C 01 05"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Adaptive"));
    assert!(choose(&mut *t, &s, What::Noise, "Adaptive").is_empty());
    assert_eq!(choose(&mut *t, &s, What::Noise, "Off")[0][1], 0x35);
}

#[test]
fn a_message_in_parts() {
    let mut t = talk("boAt Nirvana Crown");
    let mut s = State::default();
    let parts = [hex("01 27 02 10 04 01 03 5A 50"), hex("01 27 02 11 04 32 0C 01 01")];
    t.read(&parts[1], &mut s);
    assert_eq!(s, State::default(), "the second part alone means nothing");
    t.read(&parts.concat(), &mut s);
    assert_eq!((s.left, s.right, s.case, now(&s, What::Noise)), (full(90), full(80), full(50), Some("Noise cancelling")));
}

#[test]
fn stands_everything() {
    let messages = [told(2, ALL), told(3, "01 03 5A 50 32"), told(3, "08 01 01")];
    for name in ["boAt Airdopes Plus 421 ANC", "boAt Airdopes Stride"] {
        let mut want = State::default();
        talk(name).read(&messages.concat(), &mut want);
        trial(&|| talk(name), &messages, &want, &allowed);
    }
    let messages = [&[told(2, "FF 01 FF")], &messages[..]].concat();
    let mut want = State::default();
    talk("GOBOULT Buds").read(&messages.concat(), &mut want);
    assert_eq!(want.left, full(90));
    trial(&|| talk("GOBOULT Buds"), &messages, &want, &allowed);
}

#[test]
fn what_is_left_out_or_unknown_is_cleared() {
    let mut t = talk("boAt Nirvana Crown");
    let mut s = State::default();
    t.read(&told(2, ALL), &mut s);
    t.read(&told(3, "01 02 5A C8 0C 01 44 08 01 07"), &mut s);
    assert_eq!((s.left, s.right.map(|c| c.percent), s.case), (full(90), Some(72), None));
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay)), (None, None));
    t.read(&told(3, "01 00"), &mut s);
    assert_eq!((s.left, s.right, s.case), (None, None, None));
    assert!(find("GOBOULT Z400", &[]).is_none() && find("boAtAirdopes 441", &[]).is_none());
}

#[test]
fn headphones_have_one_battery() {
    for name in ["boAt Rockerz 255 Max", "boAt Rockerz 351 ANC", "boAt Rockerz Plus 450 ANC"] {
        let mut s = State::default();
        talk(name).read(&told(2, "01 03 5A 5A 00"), &mut s);
        assert_eq!((s.whole, s.left, s.right, s.case), (full(90), None, None, None), "{name}");
        talk(name).read(&told(2, "01 01 50"), &mut s);
        assert_eq!(s.whole, full(80));
    }
}

#[test]
fn goboults_speakers_are_left_alone() {
    for other in ["GOBOULT Soundbar Audio", "Boult Audio BassBox X500", "Boult Audio Sound Bar", "Boult Audio Bass Box"] {
        assert!(find(other, &[]).is_none(), "{other}");
    }
}
