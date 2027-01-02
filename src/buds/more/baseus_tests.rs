use super::super::trial::{choose, full, hex, now, trial};
use super::*;

fn talk(name: &str) -> Box<dyn Talk> {
    find(name, &[]).expect("known")
}

fn play(talk: &mut dyn Talk, messages: &[&str]) -> State {
    let mut s = State::default();
    for m in messages {
        assert!(talk.read(&hex(m), &mut s).is_empty());
    }
    s
}

// All recorded from the earphones named.
const PRO: [&str; 5] = ["AA 02 5A 00 64 01", "AA 27 32 00", "AA 33 01 65", "AA 23 00", "AA 25 01"];
const BC1: [&str; 7] = ["AA 02 64 00 64 01", "AA 19 01 10 0D 10 0D", "AA 42 00", "AA 21 00 03 03", "AA 53 01", "AA 30 65", "AA 23 00"];
const ULTRA: [&str; 2] = ["78 9C 00 0E 02 01 05 02 5A 00 64 01 C4 5B", "78 9C 00 0C 02 01 03 27 64 00 6D 60"];

fn ultra(body: &str) -> Vec<u8> {
    framed(1, &hex(body))
}

fn allowed_plain(f: &[u8]) -> bool {
    matches!(f, [0xba, 1 | 2 | 0x23 | 0x25 | 0x33] | [0xba, 0x24 | 0x26 | 0x54, 0 | 1] | [0xba, 0x34, 0 | 2, 0xff] | [0xba, 0x34, 1, 0..=0x68 | 0xff])
}

fn allowed_ultra(f: &[u8]) -> bool {
    match f {
        [0x78, 0x9c, 0, _, 2, 1, 1, 2 | 0x23 | 0x27 | 0x30 | 0x33 | 0x53, _, _] => true,
        [0x78, 0x9c, 0, _, 2, 3, n, body @ .., _, _] if *n as usize == body.len() => match body {
            [0x24, 0 | 1] | [0x54, 0 | 1, 1..=3] | [0x34, 0, 0xff] | [0x34, 1, 1..=5 | 0x65..=0x68 | 0x6c] | [0x34, 2, 1 | 2] => true,
            [0x31, 0 | 1 | 9 | 0x10, curve @ ..] => curve.len() == 64,
            _ => false,
        },
        _ => false,
    }
}

#[test]
fn only_known_models() {
    for name in ["Baseus Bass BP1 Pro", "Bass BP1 Pro", "Baseus Bass BP1 Ultra", "Baseus Bass BC1", "Baseus Bowie MC1"] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for other in ["Baseus Bowie MA10", "Baseus Bass BC1 Lite", "Baseus", "Baseus Car Charger", "BP1", ""] {
        assert!(find(other, &[super::super::SERIAL]).is_none(), "{other}");
    }
}

#[test]
fn bp1_pro() {
    let mut t = talk("Baseus Bass BP1 Pro");
    assert!(t.hello().contains(&hex("BA 02")) && t.hello().contains(&hex("BA 33")));
    let mut s = play(&mut *t, &PRO);
    assert_eq!((s.left, s.right, s.case), (full(90), full(100), full(50)));
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::LowDelay), now(&s, What::InEar)), (Some("Noise cancelling"), None, Some("Off"), Some("On")));
    for (what, word, sent) in [
        (What::Noise, "Off", "BA 34 00 FF"),
        (What::Noise, "Transparency", "BA 34 02 FF"),
        (What::Noise, "Noise cancelling", "BA 34 01 65"),
        (What::Strength, "100 %", "BA 34 01 64"),
        (What::LowDelay, "On", "BA 24 01"),
        (What::LowDelay, "Off", "BA 24 00"),
        (What::InEar, "Off", "BA 26 00"),
    ] {
        assert_eq!(choose(&mut *t, &s, what, word)[0], hex(sent), "{word}");
    }
    // That it was heard says nothing about what is on now.
    t.read(&hex("AA 34 01 AA 24 01"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay)), (Some("Noise cancelling"), Some("Off")));
    t.read(&hex("AA 34 0C 00 AA 33 02 FF"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Transparency"));
    assert!(s.controls.iter().all(|c| c.what != What::Strength));
    // One in the case says 0.
    t.read(&hex("AA 02 00 00 64 01"), &mut s);
    assert_eq!((s.left, s.right), (None, full(100)));
}

#[test]
fn bc1_tells_all_at_once() {
    let mut t = talk("Baseus Bass BC1");
    assert_eq!(t.hello(), [hex("BA 01")]);
    let s = play(&mut *t, &[&BC1.concat()]);
    assert_eq!((s.left, s.right, s.case), (full(100), full(100), None));
    assert_eq!((now(&s, What::Bass), now(&s, What::LowDelay)), (Some("On"), Some("Off")));
    assert_eq!(s.controls.len(), 2);
    assert_eq!(choose(&mut *t, &s, What::Bass, "Off"), [hex("BA 54 00"), hex("BA 01")]);
}

#[test]
fn bp1_ultra() {
    let mut t = talk("Baseus Bass BP1 Ultra");
    let mut s = play(&mut *t, &ULTRA);
    assert_eq!((s.left, s.right, s.case), (full(90), full(100), full(100)));
    for m in ["33 01 66 01 05", "53 01 02", "23 00", "30 00"] {
        t.read(&ultra(m), &mut s);
    }
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::Bass), now(&s, What::Tone)), (Some("Noise cancelling"), Some("Outdoor"), Some("Medium"), Some("Balanced")));
    assert_eq!(choose(&mut *t, &s, What::Noise, "Off")[0], hex("78 9C 00 0C 02 03 03 34 00 FF E8 82"));
    assert_eq!(choose(&mut *t, &s, What::Noise, "Transparency")[0], hex("78 9C 00 0C 02 03 03 34 02 01 08 02"));
    assert_eq!(choose(&mut *t, &s, What::Strength, "Level 5")[0], hex("78 9C 00 0C 02 03 03 34 01 05 3B 03"));
    assert_eq!(choose(&mut *t, &s, What::Bass, "Off")[0][7..10], hex("54 00 02"));
    // The checksums that were recorded with their own app.
    for (word, end) in [("Balanced", "EE 3E"), ("Strong bass", "B0 BC"), ("Podcast", "5D 1D"), ("Clear treble", "B0 3E")] {
        let sent = &choose(&mut *t, &s, What::Tone, word)[0];
        assert_eq!(sent[sent.len() - 2..], hex(end), "{word}");
    }
    t.read(&ultra("33 02 05 02 05"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::Ambient)), (Some("Transparency"), Some("Voices")));
    t.read(&ultra("30 65"), &mut s);
    assert_eq!(now(&s, What::Tone), None, "a curve of their own");
}

#[test]
fn a_wrong_checksum_is_nothing() {
    let mut bytes = hex(ULTRA[0]);
    for bit in 0..bytes.len() * 8 {
        bytes[bit / 8] ^= 1 << (bit % 8);
        let mut s = State::default();
        talk("Baseus Bass BP1 Ultra").read(&bytes, &mut s);
        assert_eq!(s, State::default(), "bit {bit}");
        bytes[bit / 8] ^= 1 << (bit % 8);
    }
}

#[test]
fn stands_everything() {
    let ultra_messages: Vec<Vec<u8>> = ULTRA.iter().map(|m| hex(m)).chain(["33 01 66 01 05", "53 01 02", "23 00", "30 00"].iter().map(|m| ultra(m))).collect();
    let all = |m: &[&str]| m.iter().map(|m| hex(m)).collect::<Vec<_>>();
    for (name, messages, allowed) in [
        ("Baseus Bass BP1 Pro", all(&PRO), &allowed_plain as &dyn Fn(&[u8]) -> bool),
        ("Baseus Bass BC1", all(&BC1), &allowed_plain),
        ("Baseus Bowie MC1", all(&["AA 02 5A 00 64 01", "AA 27 64 00", "AA 53 00", "AA 23 01"]), &allowed_plain),
        ("Baseus Bass BP1 Ultra", ultra_messages, &allowed_ultra),
    ] {
        let mut want = State::default();
        talk(name).read(&messages.concat(), &mut want);
        trial(&|| talk(name), &messages, &want, allowed);
    }
}

#[test]
fn what_is_unknown_is_cleared() {
    let mut t = talk("Baseus Bass BP1 Pro");
    let mut s = play(&mut *t, &PRO);
    t.read(&hex("AA 33 07 65 AA 23 09 AA 25 09 AA 27 C8 00"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay), now(&s, What::InEar), s.case), (None, None, None, None));
    let mut t = talk("Baseus Bass BP1 Ultra");
    for m in ["33 01 66 01 05", "53 01 02", "33 09 66 01 05", "53 01 07"] {
        t.read(&ultra(m), &mut s);
    }
    assert_eq!((now(&s, What::Noise), now(&s, What::Bass)), (None, None));
    assert!(find("BaseusBass BP1 Pro", &[]).is_none());
}

#[test]
fn bp1_pro_keeps_its_strength() {
    let mut t = talk("Baseus Bass BP1 Pro");
    let mut s = play(&mut *t, &["AA 33 00 FF"]);
    // Not heard yet: FF leaves it as it is.
    assert_eq!(choose(&mut *t, &s, What::Noise, "Noise cancelling")[0], hex("BA 34 01 FF"));
    t.read(&hex("AA 33 01 32 AA 33 00 FF"), &mut s);
    assert_eq!(choose(&mut *t, &s, What::Noise, "Noise cancelling")[0], hex("BA 34 01 32"));
}
