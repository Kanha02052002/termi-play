use super::super::State;
use super::super::more::trial::{choose, full, hex, now, trial};
use super::*;

fn talk() -> Box<dyn Talk> {
    find("SOUNDPEATS H3", &[]).expect("known")
}

/// Recorded from an H3.
fn recorded() -> Vec<Vec<u8>> {
    ["FF 03 00 02 00 0A 83 06 00 64", "FF 03 00 02 00 0A 83 07 00 5A", "FF 03 00 02 00 0A 83 23 00 5F", "FF 03 00 02 00 0A 83 10 00 02", "FF 03 00 09 00 0A 83 24 00 11 00 12 01 13 00 14 00", "FF 03 00 05 00 0A 83 4C 00 01 00 02 01", "FF 03 00 02 00 0A 83 0E 00 00"]
        .iter()
        .map(|m| hex(m))
        .collect()
}

fn allowed(f: &[u8]) -> bool {
    let commands = [0x0306, 0x0307, 0x0323, 0x0310, 0x0311, 0x0324, 0x0325, 0x034c, 0x034d, 0x033c, 0x033d, 0x030e, 0x030f, 0x030c, 0x030d, 0x0314, 0x0315];
    f[..6] == [0xff, 4, 0, (f.len() - 8) as u8, 0, 0x0a] && commands.contains(&u16::from_be_bytes([f[6], f[7]])) && f.len() <= 9
}

#[test]
fn only_their_earphones() {
    assert!(find("TRUEFREE 2", &[]).is_some());
    for other in ["SOUNDPEATS Capsule3 Pro", "SOUNDPEATS Capsule3Pro", "Peats", "Galaxy Buds", ""] {
        assert!(find(other, &[]).is_none(), "{other}");
    }
}

#[test]
fn recorded_answers_are_read() {
    let (mut t, mut s) = (talk(), State::default());
    assert_eq!(t.hello()[0], hex("FF 04 00 00 00 0A 03 06"));
    for m in recorded() {
        t.read(&m, &mut s);
    }
    assert_eq!((s.left, s.right, s.case, s.whole), (full(100), full(90), full(95), None));
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::Ambient)), (Some("Transparency"), Some("Indoor"), Some("Standard")));
    assert_eq!(s.controls[1].choices, ["Adaptive", "Indoor", "Outdoor", "Traffic"]);
    assert_eq!(s.controls[0].choices, ["Off", "Noise cancelling", "Transparency"]);
    assert_eq!(s.model.as_deref(), Some("SOUNDPEATS H3"));
}

#[test]
fn switches_as_recorded() {
    let (mut t, mut s) = (talk(), State::default());
    t.read(&recorded().concat(), &mut s);
    assert_eq!(choose(&mut *t, &s, What::Noise, "Noise cancelling")[0], hex("FF 04 00 01 00 0A 03 11 01"));
    assert_eq!(choose(&mut *t, &s, What::Strength, "Traffic")[0], hex("FF 04 00 01 00 0A 03 25 14"));
    assert_eq!(now(&s, What::Noise), Some("Transparency"));
    t.read(&hex("FF 03 00 02 00 0A 83 10 00 01"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Noise cancelling"));
}

#[test]
fn unknown_values_are_not_guessed() {
    let (mut t, mut s) = (talk(), State::default());
    for m in ["83060064", "830600FF", "83070165", "83070065", "832300", "8323"] {
        let value = hex(m);
        let mut f = vec![0xff, 3, 0, value.len() as u8 - 2, 0, 0x0a];
        f.extend(value);
        t.read(&f, &mut s);
    }
    assert_eq!((s.left, s.right, s.case), (None, None, None));
    // A mode that the model names is offered although not all have it; one without a name is not.
    t.read(&hex("FF 03 00 02 00 0A 83 10 00 03"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Adaptive"));
    t.read(&hex("FF 03 00 02 00 0A 83 10 00 FF"), &mut s);
    assert_eq!(now(&s, What::Noise), None);
    // Another maker's message with the same numbers.
    t.read(&hex("FF 03 00 02 00 1D 83 06 00 64"), &mut s);
    assert_eq!(s.left, None);
}

#[test]
fn stands_everything() {
    let mut want = State::default();
    talk().read(&recorded().concat(), &mut want);
    trial(&talk, &recorded(), &want, &allowed);
}

#[test]
fn an_unknown_answer_clears_the_old_one() {
    let (mut t, mut s) = (talk(), State::default());
    t.read(&recorded().concat(), &mut s);
    // Levels without a name, and a battery that the earphones refuse to tell.
    for m in ["FF 03 00 03 00 0A 83 24 00 77 01", "FF 03 00 02 00 0A 83 0E 00 09", "FF 03 00 01 00 0A 83 23 01"] {
        t.read(&hex(m), &mut s);
    }
    assert_eq!((now(&s, What::Strength), now(&s, What::LowDelay), s.case), (None, None, None));
    assert_eq!(s.left, full(100));
}

#[test]
fn only_whole_words() {
    assert!(find("TrueFree2", &[]).is_some() && find("TRUEFREE+", &[]).is_some());
    assert!(find("Truefreedom", &[]).is_none() && find("Soundpeatsy Air", &[]).is_none());
}

#[test]
fn only_known_models_are_asked_for_more_than_the_battery() {
    for other in ["SOUNDPEATS Watch 4", "SOUNDPEATS Smartwatch", "SOUNDPEATS Speaker", "SOUNDPEATS Capsule3 Pro+", "SOUNDPEATS Capsule3 Pro HS"] {
        assert!(find(other, &[]).is_none(), "{other}");
    }
    assert_eq!(find("SOUNDPEATS Air99", &[]).expect("battery").ask(), ["03 06", "03 07", "03 23"].map(|c| hex(&format!("FF 04 00 00 00 0A {c}"))));
    for name in ["SOUNDPEATS Air4 Pro", "soundpeats clip1", "TRUEFREE Clip C10", "SOUNDPEATS Air3 Deluxe HS"] {
        assert_eq!(find(name, &[]).expect("known").ask().len(), 10, "{name}");
    }
}

#[test]
fn a_refused_question_makes_the_switch_unknown() {
    let (mut t, mut s) = (talk(), State::default());
    t.read(&recorded().concat(), &mut s);
    for m in ["FF 03 00 01 00 0A 83 10 01", "FF 03 00 01 00 0A 83 24 05"] {
        t.read(&hex(m), &mut s);
    }
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::LowDelay)), (None, None, Some("Off")));
}
