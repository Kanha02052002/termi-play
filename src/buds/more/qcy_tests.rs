use super::super::super::Charge;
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

/// Recorded from a MeloBuds N70, but for the battery, whose message is put together from the notes.
const N70: [&str; 4] = ["ff051703010302", "ff03090102", "ff052c03000101", "ff052f035f5f99"];
/// The values are those in the reports of a T13 ANC2 and an N65; the messages around them follow the notes.
const T13: &str = "FE DC BA 00 C1 00 0D 00 01 04 00 64 64 00 02 05 01 02 08 01 EF";
const N65_BATTERY: &str = "FE DC BA 00 FF 00 07 00 02 2F 03 64 64 19 EF";
const N65_NOISE: &str = "FE DC BA 00 FF 00 07 00 03 17 03 01 03 01 EF";

fn allowed_item(f: &[u8]) -> bool {
    matches!(f, [0xfe, 1, 6 | 9 | 0x17 | 0x2c | 0x2f] | [6 | 9, 1, 1 | 2] | [0x17, 3, 2, 0, 0] | [0x17, 3, 1 | 3, 0..=5, 0..=6] | [0x2c, 3 | 4, 1 | 2, ..])
}

fn allowed(f: &[u8]) -> bool {
    match f {
        [0xff, n, item @ ..] => *n as usize == item.len() && allowed_item(item),
        [0xfe, 0xdc, 0xba, flags, op, 0, n, body @ .., 0xef] if *n as usize == body.len() => match (flags, op, body) {
            (0xc0, 0xff, [_, item @ ..]) => allowed_item(item),
            (0xc0, 0xc1, [_, 0, 0, 1, 0x21]) | (0xc0, 0xc0, [_, 2, 5 | 8, 1 | 2]) => true,
            // Only says that something was received.
            (0, _, [0, _]) => true,
            _ => false,
        },
        _ => false,
    }
}

#[test]
fn only_their_earphones() {
    for (name, service) in [("QCY MeloBuds N70", 0xa001u128), ("QCY-T18", 0xa001), ("QCY T13 ANC2", 0xa002), ("QCY H3 Pro", 0xa002), ("QCY MeloBuds N65", 0xa002)] {
        let gatt = talk(name).gatt().expect("LE");
        assert_eq!(gatt.service, service << 96 | 0x1000_8000_00805f9b34fb, "{name}");
    }
    for other in ["QCY Watch GT", "QCY", "QCY SP7", "MeloBuds N70", "QCY T8S", "T13", ""] {
        assert!(find(other, &[]).is_none(), "{other}");
    }
}

#[test]
fn recorded_answers_are_read() {
    let mut t = talk("QCY MeloBuds N70");
    assert!(t.hello().contains(&hex("ff03fe0117")) && t.hello().contains(&hex("ff03fe0109")));
    let (s, _) = play(&mut *t, &N70);
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::LowDelay), now(&s, What::InEar)), (Some("Noise cancelling"), Some("Noisy"), Some("Off"), Some("Off")));
    assert_eq!((s.left, s.right, s.case), (full(95), full(95), Some(Charge { percent: 25, charging: true })));
}

#[test]
fn switches_as_recorded() {
    let mut t = talk("QCY MeloBuds N70");
    let (mut s, _) = play(&mut *t, &N70);
    for (what, word, sent) in [
        (What::Strength, "Adaptive", "ff051703010500"),
        (What::Strength, "Indoor", "ff051703010102"),
        (What::Strength, "Commute", "ff051703010202"),
        (What::Strength, "Noisy", "ff051703010302"),
        (What::Strength, "Wind", "ff051703010400"),
        (What::Noise, "Off", "FF 05 17 03 02 00 00"),
        (What::Noise, "Transparency", "FF 05 17 03 03 01 04"),
        (What::LowDelay, "On", "FF 03 09 01 01"),
        (What::InEar, "On", "ff052c03010101"),
        (What::InEar, "Off", "ff052c03020101"),
    ] {
        assert_eq!(choose(&mut *t, &s, what, word)[0], hex(sent), "{word}");
    }
    // Several things in one message.
    t.read(&hex("FF 08 17 03 02 00 00 09 01 01"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay)), (Some("Off"), Some("On")));
    assert!(s.controls.iter().all(|c| c.what != What::Strength));
}

#[test]
fn noise_only_where_its_numbers_are_known() {
    let (s, _) = play(&mut *talk("QCY-T18"), &N70);
    assert!(s.controls.iter().all(|c| c.what != What::Noise && c.what != What::Strength));
    let (s, _) = play(&mut *talk("QCY AilyBuds Pro"), &["ff051703010500"]);
    assert_eq!(s.controls[0].choices, ["Off", "Noise cancelling"]);
}

#[test]
fn with_jielis_frame() {
    let mut t = talk("QCY T13 ANC2");
    assert_eq!(t.hello()[0], hex("FE DC BA C0 C1 00 05 01 00 00 01 21 EF"));
    let (s, _) = play(&mut *t, &[T13]);
    assert_eq!((s.left, s.right, s.case), (full(100), full(100), None));
    assert_eq!((now(&s, What::LowDelay), now(&s, What::InEar)), (Some("Off"), Some("On")));
    assert_eq!(choose(&mut *t, &s, What::LowDelay, "On")[0][4..], hex("C0 00 04 05 02 05 02 EF"));
    let mut t = talk("QCY MeloBuds N65");
    let (s, _) = play(&mut *t, &[N65_BATTERY, N65_NOISE]);
    assert_eq!((s.left, s.right, s.case), (full(100), full(100), full(25)));
    // The scenes have their numbers the other way round here.
    assert_eq!(now(&s, What::Strength), Some("Indoor"));
    assert_eq!(choose(&mut *t, &s, What::Strength, "Noisy")[0][4..], hex("FF 00 06 01 17 03 01 01 02 EF"));
    // What they say by themselves wants an answer.
    let (_, sent) = play(&mut *t, &["FE DC BA C0 FF 00 06 33 17 03 02 00 00 EF"]);
    assert_eq!(sent, [hex("FE DC BA 00 FF 00 02 00 33 EF")]);
}

#[test]
fn headphones_have_one_battery() {
    let (s, _) = play(&mut *talk("QCY H3 Pro"), &["FE DC BA 00 C1 00 07 00 01 04 00 64 00 00 EF"]);
    assert_eq!((s.whole, s.left, s.right, s.case), (full(100), None, None, None));
}

#[test]
fn stands_everything() {
    for (name, messages) in [("QCY MeloBuds N70", &N70[..]), ("QCY MeloBuds N65", &[N65_BATTERY, N65_NOISE, T13]), ("QCY H3 Pro", &[T13])] {
        let (want, _) = play(&mut *talk(name), messages);
        let messages: Vec<Vec<u8>> = messages.iter().map(|m| hex(m)).collect();
        trial(&|| talk(name), &messages, &want, &allowed);
    }
}

#[test]
fn what_is_left_out_or_unknown_is_cleared() {
    let mut t = talk("QCY MeloBuds N70");
    let (mut s, _) = play(&mut *t, &N70);
    t.read(&hex("ff051703030104"), &mut s);
    assert_eq!(now(&s, What::Noise), Some("Transparency"));
    t.read(&hex("ff051703090302"), &mut s);
    assert_eq!(now(&s, What::Noise), None);
    t.read(&hex("ff03090107ff052c03070101ff042f025f5f"), &mut s);
    assert_eq!((now(&s, What::LowDelay), now(&s, What::InEar)), (None, None));
    assert_eq!((s.left, s.right, s.case), (full(95), full(95), None));
}

#[test]
fn nobody_makes_them_ask_endlessly() {
    let mut t = talk("QCY MeloBuds N65");
    // They say that something changed, but not what.
    let sent = t.read(&hex(&"FE DC BA 80 C4 00 02 33 01 EF".repeat(50)), &mut State::default());
    assert_eq!(sent, [hex("FE DC BA C0 C1 00 05 01 00 00 01 21 EF")]);
    let sent = t.read(&hex("FE DC BA C0 C4 00 02 33 01 EF"), &mut State::default());
    assert_eq!(sent, [hex("FE DC BA 00 C4 00 02 00 33 EF")]);
    let (mut t, mut s) = (talk("QCY T13 ANC2"), State::default());
    t.read(&hex(T13), &mut s);
    t.read(&hex("FE DC BA 00 C1 00 08 00 01 02 05 09 02 08 09 EF"), &mut s);
    assert_eq!((now(&s, What::LowDelay), now(&s, What::InEar)), (None, None));
}

#[test]
fn each_noise_mode_keeps_its_level() {
    let mut t = talk("QCY MeloBuds N70");
    let (mut s, _) = play(&mut *t, &N70);
    t.read(&hex("ff051703030106 ff051703020000"), &mut s);
    assert_eq!(choose(&mut *t, &s, What::Noise, "Noise cancelling")[0], hex("ff051703010302"));
    assert_eq!(choose(&mut *t, &s, What::Noise, "Transparency")[0], hex("ff051703030106"));
    // What is no level is not sent back.
    t.read(&hex("ff0517030301C8 ff051703017702"), &mut s);
    assert_eq!(choose(&mut *t, &s, What::Noise, "Transparency")[0], hex("ff051703030106"));
    assert_eq!(choose(&mut *t, &s, What::Noise, "Noise cancelling")[0], hex("ff051703010302"));
}
