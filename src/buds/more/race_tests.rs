use super::super::trial::{choose, full, hex, now, trial};
use super::*;

fn talk(name: &str) -> Box<dyn Talk> {
    find(name, &[]).expect("known")
}

fn play(talk: &mut dyn Talk, messages: &[&str]) -> (State, Vec<Vec<u8>>) {
    let mut s = State::default();
    let sent = messages.iter().flat_map(|m| talk.read(&hex(m), &mut s)).collect();
    (s, sent)
}

/// Recorded from a Nirvana Lucid, but for the 88 %, which the notes give in words.
const LUCID: [&str; 8] = [
    "05 5B 03 00 D6 0C 00",
    "05 5D 05 00 D6 0C 00 00 58",
    "05 5B 08 00 00 0D 00 00 05 0C 03 05",
    "05 5D 0D 00 01 0D 05 0C 05 5D 05 00 D6 0C 00 00 60",
    "05 5B 08 00 01 09 05 00 00 03 00 00",
    "05 5B 06 00 01 09 06 00 00 00",
    "05 5B 04 00 21 03 00 01",
    "05 5B 04 00 21 03 01 01",
];

/// From an AZ100: the model, the modes and what the side is were recorded; the rest follows the same notes.
const AZ100: [&str; 7] = [
    "05 5B 09 00 00 00 00 A1 00 00 FA F9 01",
    "05 5B 04 00 D4 0C 00 00",
    "05 5D 05 00 D6 0C 00 00 50",
    "05 5D 05 00 D6 0C 00 01 46",
    "05 5B 04 00 40 00 00 3C",
    "05 5B 06 00 0A 00 00 01 35 4C",
    "05 5B 04 00 3A 00 00 02",
];

fn allowed_boat(f: &[u8]) -> bool {
    let inner = |f: &[u8]| match f {
        [5, 0x5a, n, 0, rest @ ..] if *n as usize == rest.len() => match rest {
            [0xd6, 0x0c, 0] | [0x01, 0x09, 5 | 6, 0] | [0x21, 0x03, 0 | 1] | [0x20, 0x03, 0 | 1, 0 | 1] | [0x01, 0x11, 0xa4 | 0xa5, 0] | [0, 0x0d] => true,
            // Never 5 to 7: they make the Lucid restart.
            [0x06, 0x0e, 0, 0x0b] | [0x06, 0x0e, 0, 0x0a, 1..=3, 1] | [0x06, 0x0e, 0, 0x0a, 0x0a, 4] => true,
            _ => false,
        },
        _ => false,
    };
    match f {
        [5, 0x5a, n, 0, 0x01, 0x0d, 5, _, rest @ ..] => *n as usize == f.len() - 4 && inner(rest),
        _ => inner(f),
    }
}

fn allowed_technics(f: &[u8]) -> bool {
    match f {
        [5, 0x5a, n, 0, rest @ ..] if *n as usize == rest.len() => match rest {
            [0 | 10 | 58 | 64, 0] | [0xd4, 0x0c] | [0xd6, 0x0c, 0 | 1] | [59, 0, 0..=2] => true,
            [11, 0, 0..=2, nc, ambient] => (1..=100).contains(nc) && (1..=100).contains(ambient),
            _ => false,
        },
        _ => false,
    }
}

#[test]
fn only_known_models() {
    for name in ["boAt Nirvana Lucid", "Nirvana Space", "boAt Rockerz 255 Pro+", "EAH-AZ100", "Technics EAH-AZ80"] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for other in ["boAt Airdopes 141", "boAt Stone 350", "Lucid", "Technics SC-C70", "EAH-", "JBL Live Pro 2", "boAt", ""] {
        assert!(find(other, &[RACE]).is_none(), "{other}");
    }
}

#[test]
fn lucid_is_read() {
    let mut t = talk("boAt Nirvana Lucid");
    assert_eq!(t.services(), [0x00000000_0000_0000_0099_aabbccddeeff]);
    assert_eq!(t.hello()[..2], [hex("05 5A 03 00 D6 0C 00"), hex("05 5A 02 00 00 0D")]);
    let (s, sent) = play(&mut *t, &LUCID);
    // The other earphone is asked through the first; the lower of the two is shown, since none says which side it is.
    assert_eq!(sent, [hex("05 5A 0B 00 01 0D 05 0C 05 5A 03 00 D6 0C 00")]);
    assert_eq!((s.whole, s.left, s.right, s.case), (full(88), None, None, None));
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::LowDelay)), (Some("Noise cancelling"), Some("Strong"), Some("Off")));
    assert_eq!((now(&s, What::InEar), now(&s, What::TwoDevices)), (Some("On"), Some("On")));
}

#[test]
fn lucid_noise_goes_to_both_ears() {
    let mut t = talk("Nirvana Lucid");
    let (mut s, _) = play(&mut *t, &LUCID);
    let sent = choose(&mut *t, &s, What::Noise, "Off");
    assert_eq!(sent, [hex("05 5A 04 00 06 0E 00 0B"), hex("05 5A 02 00 00 0D"), hex("05 5A 04 00 01 09 05 00")]);
    let relayed = t.read(&hex(LUCID[2]), &mut s);
    assert_eq!(relayed[0], hex("05 5A 0C 00 01 0D 05 0C 05 5A 04 00 06 0E 00 0B"));
    assert!(t.read(&hex(LUCID[2]), &mut s).is_empty(), "only once");
    assert_eq!(choose(&mut *t, &s, What::Noise, "Transparency")[0], hex("05 5A 06 00 06 0E 00 0A 0A 04"));
    assert_eq!(choose(&mut *t, &s, What::Noise, "Noise cancelling")[0], hex("05 5A 06 00 06 0E 00 0A 03 01"));
    assert_eq!(choose(&mut *t, &s, What::Strength, "Light")[0], hex("05 5A 06 00 06 0E 00 0A 01 01"));
    // Now in transparency: the strength has no meaning, and is not shown.
    t.read(&hex("05 5B 08 00 01 09 05 00 00 0A 00 00"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Transparency"));
    assert!(s.controls.iter().all(|c| c.what != What::Strength));
}

#[test]
fn lucid_switches() {
    let mut t = talk("Nirvana Lucid");
    let (s, _) = play(&mut *t, &LUCID);
    for (what, word, sent) in [
        (What::LowDelay, "On", "05 5A 04 00 01 11 A4 00"),
        (What::LowDelay, "Off", "05 5A 04 00 01 11 A5 00"),
        (What::InEar, "Off", "05 5A 04 00 20 03 00 00"),
        (What::TwoDevices, "On", "05 5A 04 00 20 03 01 01"),
    ] {
        assert_eq!(choose(&mut *t, &s, what, word)[0], hex(sent));
    }
}

#[test]
fn lucid_partner_leaves_and_unknown_is_absent() {
    let mut t = talk("Nirvana Lucid");
    let (mut s, _) = play(&mut *t, &["05 5D 05 00 D6 0C 00 00 58", LUCID[2], "05 5D 0D 00 01 0D 05 0C 05 5D 05 00 D6 0C 00 00 20"]);
    assert_eq!(s.whole, full(32));
    t.read(&hex("05 5D 06 00 00 0D 00 00 03 05"), &mut s);
    assert_eq!(s.whole, full(88));
    t.read(&hex("05 5D 05 00 D6 0C 00 00 C8"), &mut s);
    assert_eq!(s.whole, None);
    // 02 means the model doesn't have it.
    t.read(&hex("05 5B 04 00 21 03 00 02"), &mut s);
    t.read(&hex("05 5B 08 00 01 09 05 00 FF 03 00 00"), &mut s);
    assert!(s.controls.is_empty());
}

#[test]
fn other_boat_models_get_only_what_is_sure() {
    let (s, _) = play(&mut *talk("boAt Nirvana Space"), &LUCID);
    assert_eq!(s.controls[0].choices, ["Off", "Noise cancelling"]);
    assert!(s.controls.iter().all(|c| c.what != What::Strength));
    assert_eq!(talk("boAt Rockerz 333").hello(), [hex("05 5A 03 00 D6 0C 00"), hex("05 5A 02 00 00 0D")]);
}

/// Chooses, lets the earphones answer how things are now, and gives back what is then written.
fn wish(t: &mut dyn Talk, s: &mut State, what: What, word: &str, now: &str) -> Vec<u8> {
    let question = hex("05 5a 02 00 0a 00");
    assert_eq!(choose(t, s, what, word), [question.clone()], "asks first");
    let answer = hex(&format!("05 5B 06 00 0A 00 00 {now}"));
    let mut sent = t.read(&answer, s);
    assert_eq!((sent.len(), sent.pop()), (2, Some(question)), "read back");
    assert!(t.read(&answer, s).is_empty(), "only once");
    sent.remove(0)
}

#[test]
fn technics_quick_orders_old_orders_and_touch() {
    let mut t = talk("EAH-AZ100");
    let (mut s, _) = play(&mut *t, &AZ100);
    choose(&mut *t, &s, What::Noise, "Off");
    choose(&mut *t, &s, What::Strength, "25 %");
    assert_eq!(t.read(&hex(AZ100[5]), &mut s)[0], hex("055a05000b0000194c"), "both");
    // Changed by touch: what it says then is not known, so it is asked for, but not without end.
    let touch = "05 5D 06 00 0A 00 00 02 64 4C".repeat(50);
    assert_eq!(t.read(&hex(&touch), &mut s), [hex("05 5a 02 00 0a 00")]);
    assert_eq!(now(&s, What::Noise), Some("Noise cancelling"));
    // An order that was not answered in time is not carried out later.
    let long_ago = Instant::now().checked_sub(std::time::Duration::from_secs(7));
    let mut t = Technics { model: "EAH-AZ100", sure: true, wishes: [Some(0), None, None], wished: long_ago, ..Default::default() };
    assert!(t.read(&hex(AZ100[5]), &mut s).is_empty());
    // Nor one that can't be written with levels that are no levels.
    choose(&mut t, &s, What::Noise, "Off");
    assert!(t.read(&hex("05 5B 06 00 0A 00 00 01 C8 4C"), &mut s).is_empty());
}

#[test]
fn technics_refusals_clear_what_was_asked() {
    let mut t = talk("EAH-AZ100");
    let (mut s, _) = play(&mut *t, &AZ100);
    t.ask();
    // The first has an answer, the second refuses.
    t.read(&hex("05 5B 03 00 D6 0C 00 05 5B 03 00 D6 0C 01"), &mut s);
    assert_eq!((s.left, s.right), (full(80), None));
    t.read(&hex("05 5B 03 00 3A 00 01 05 5B 03 00 0A 00 01"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::Ambient), now(&s, What::LowDelay)), (None, None, None));
    t.ask();
    t.read(&hex("05 5B 03 00 D6 0C 01"), &mut s);
    assert_eq!(s.left, None);
}

#[test]
fn lucid_asks_when_something_was_changed_by_touch() {
    let mut t = talk("Nirvana Lucid");
    let (mut s, _) = play(&mut *t, &LUCID);
    for kind in ["5C", "5D"] {
        let notice = format!("05 {kind} 05 00 01 09 05 00 00").repeat(50);
        let sent = talk("Nirvana Lucid").read(&hex(&notice), &mut s);
        assert_eq!(sent, [hex("05 5A 04 00 01 09 05 00")]);
    }
    assert!(talk("Rockerz 333").read(&hex("05 5D 05 00 01 09 05 00 00"), &mut s).is_empty());
    // Refused: unknown. The other earphone's battery is still known.
    t.read(&hex("05 5B 08 00 01 09 05 00 FF 03 00 00 05 5B 03 00 D6 0C 01"), &mut s);
    assert_eq!((now(&s, What::Noise), s.whole), (None, full(96)));
}

#[test]
fn technics_is_read() {
    let mut t = talk("EAH-AZ100");
    assert_eq!(t.hello(), [hex("05 5a 02 00 00 00")]);
    let (s, sent) = play(&mut *t, &AZ100);
    assert!(sent.contains(&hex("05 5a 02 00 0a 00")) && sent.contains(&hex("05 5a 02 00 3a 00")));
    assert_eq!((s.left, s.right, s.case), (full(80), full(70), full(60)));
    assert_eq!(s.model.as_deref(), Some("Technics EAH-AZ100"));
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay)), (Some("Noise cancelling"), Some("Low delay")));
    // 53 of 100 is none of the steps offered.
    assert_eq!(now(&s, What::Strength), None);
    let (s, _) = play(&mut *talk("EAH-AZ100"), &[AZ100[0], "05 5B 04 00 D4 0C 00 01", AZ100[2], AZ100[3]]);
    assert_eq!((s.left, s.right), (full(70), full(80)), "the first earphone is the right one");
    let (s, _) = play(&mut *talk("EAH-AZ100"), &[AZ100[0], AZ100[2], AZ100[3]]);
    assert_eq!((s.left, s.right), (None, None), "sides not known");
}

#[test]
fn technics_switches_and_keeps_the_levels() {
    let mut t = talk("EAH-AZ100");
    let (mut s, _) = play(&mut *t, &AZ100);
    assert_eq!(choose(&mut *t, &s, What::LowDelay, "Steady sound")[0], hex("055a03003b0001"));
    assert_eq!(wish(&mut *t, &mut s, What::Noise, "Noise cancelling", "01 35 4C"), hex("055a05000b0001354c"));
    assert_eq!(wish(&mut *t, &mut s, What::Noise, "Off", "01 64 4C"), hex("055a05000b0000644c"));
    assert_eq!(now(&s, What::Strength), Some("100 %"));
    assert_eq!(wish(&mut *t, &mut s, What::Ambient, "50 %", "01 64 4C"), hex("055a05000b00016432"));
    // It was turned off by touch in the meantime, and stays off.
    assert_eq!(wish(&mut *t, &mut s, What::Strength, "25 %", "00 64 4C"), hex("055a05000b0000194c"));
}

#[test]
fn technics_asks_nothing_of_others() {
    // The numbers mean other things on other earphones with this chip.
    for answer in ["05 5B 09 00 00 00 00 12 00 00 FA F9 01", "05 5B 03 00 00 00 FF", "05 5B 04 00 D4 0C 00 00"] {
        let mut t = talk("EAH-AZ100");
        let (s, sent) = play(&mut *t, &[answer, AZ100[5]]);
        assert!(sent.is_empty() && s == State::default());
        assert!(t.ask().iter().all(|m| *m == hex("05 5a 02 00 00 00")));
    }
}

#[test]
fn stands_everything() {
    for (name, messages, allowed) in [
        ("Nirvana Lucid", &LUCID[..], &allowed_boat as &dyn Fn(&[u8]) -> bool),
        ("Nirvana Space", &LUCID[..], &allowed_boat),
        ("Nirvana 525ANC", &LUCID[..], &allowed_boat),
        ("Rockerz 333", &LUCID[..], &allowed_boat),
        ("EAH-AZ100", &AZ100[..], &allowed_technics),
        ("EAH-AZ40", &AZ100[..], &allowed_technics),
    ] {
        let (want, _) = play(&mut *talk(name), messages);
        let messages: Vec<Vec<u8>> = messages.iter().map(|m| hex(m)).collect();
        trial(&|| talk(name), &messages, &want, allowed);
    }
}

#[test]
fn lucid_unknown_answers_and_no_endless_questions() {
    let mut t = talk("Nirvana Lucid");
    t.hello();
    let (mut s, _) = play(&mut *t, &LUCID);
    // Nobody asked for these.
    for m in [LUCID[2], "05 5D 04 00 06 0E 00 0B"] {
        assert!(t.read(&hex(&m.repeat(50)), &mut s).is_empty(), "{m}");
    }
    t.read(&hex("05 5B 08 00 01 09 05 00 00 77 00 00 05 5B 06 00 01 09 06 00 00 09 05 5B 04 00 21 03 01 07"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay), now(&s, What::TwoDevices)), (None, None, None));
    // Each of two quick orders is read back.
    for word in ["Off", "Noise cancelling"] {
        assert!(choose(&mut *t, &s, What::Noise, word).contains(&hex("05 5A 04 00 01 09 05 00")));
    }
}

#[test]
fn technics_unknown_answers_clear_the_old_ones() {
    let mut t = talk("EAH-AZ100");
    let (mut s, _) = play(&mut *t, &AZ100);
    for m in ["05 5B 06 00 0A 00 00 07 35 4C", "05 5B 03 00 40 00 01", "05 5D 05 00 D6 0C 01 01 46"] {
        t.read(&hex(m), &mut s);
    }
    assert_eq!((now(&s, What::Noise), s.left, s.right, s.case), (None, full(80), None, None));
    assert!(s.controls.iter().all(|c| !matches!(c.what, What::Strength | What::Ambient)));
    // The unknown mode is not sent back, but one that is known can be chosen.
    assert_eq!(wish(&mut *t, &mut s, What::Noise, "Off", "07 35 4C"), hex("055a05000b0000354c"));
}
