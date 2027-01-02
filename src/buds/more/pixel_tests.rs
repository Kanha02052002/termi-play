use super::super::super::Charge;
use super::super::trial::{choose, full, hex, now, trial};
use super::*;

fn talk() -> Box<dyn Talk> {
    find("My Pixel Buds Pro", &[]).expect("known")
}

/// An answer: the values are from the report of a Pixel Buds Pro (release 5.9), the frame as they send it.
fn answer(kind: u8, channel: u8, method: u32, value: &str) -> Vec<u8> {
    let value = hex(value);
    let mut p = vec![8, kind, 0x10, channel, 0x1d];
    p.extend(SERVICE.to_le_bytes());
    p.push(0x25);
    p.extend(method.to_le_bytes());
    p.extend([0x2a, value.len() as u8]);
    p.extend(value);
    wrap(0x2a80, &p)
}

const SOFTWARE: &str = "22 36 12 19 0a 03 35 37 32 12 12 72 65 6c 65 61 73 65 5f 35 2e 39 5f 73 69 67 6e 65 64 1a 19 0a 03 35 37 32 12 12 72 65 6c 65 61 73 65 5f 35 2e 39 5f 73 69 67 6e 65 64 29 3c 94 38 52 04 4c 3e 2f 30 00";

fn recorded() -> Vec<Vec<u8>> {
    vec![
        answer(1, 21, HELLO, SOFTWARE),
        answer(7, 21, LIVE, "32 0c 12 04 08 5f 10 01 1a 04 08 64 10 01"),
        answer(1, 21, READ, "22 02 10 01"),
        answer(1, 21, READ, "22 02 58 01"),
        answer(1, 21, READ, "22 02 68 03"),
        answer(1, 21, READ, "22 1c 82 01 19 0d 00 00 a0 40 15 00 00 40 40 1d 00 00 00 00 25 00 00 00 00 2d 00 00 00 00"),
    ]
}

fn allowed(f: &[u8]) -> bool {
    let Some(data) = unwrap(f) else { return false };
    let fields: Vec<(u32, Value)> = Fields(&data).collect();
    let number = |n: u32| fields.iter().find_map(|(f, v)| match v {
        Value::Number(v) | Value::Fixed(v) if *f == n => Some(*v),
        _ => None,
    });
    let body = fields.iter().find_map(|(f, v)| match v {
        Value::Bytes(b) if *f == 5 => Some(*b),
        _ => None,
    }).unwrap_or(&[]);
    f.last() == Some(&0x7e)
        && number(1).is_none()
        && number(3) == Some(SERVICE)
        && match number(4) {
            Some(HELLO | LIVE | CHANGES) => body.is_empty(),
            Some(READ) => matches!(body, [0x20, 2 | 11 | 13 | 16]),
            Some(WRITE) => match body {
                [0x22, 2, 0x10 | 0x58, 0 | 1] | [0x22, 2, 0x68, 1..=4] => true,
                [0x22, 0x1c, 0x82, 1, 0x19, curve @ ..] => curve.len() == 25,
                _ => false,
            },
            _ => false,
        }
}

#[test]
fn only_these_models() {
    for (name, services) in [("Pixel Buds Pro 2", &[][..]), ("Pixel Buds 2a", &[]), ("Pixel Buds", &[MAESTRO]), ("Pixel Buds", &[MAESTRO_TURNED])] {
        assert!(find(name, services).is_some(), "{name}");
    }
    for (name, services) in [("Pixel Buds", &[][..]), ("Pixel Buds A-Series", &[]), ("Pixel 9 Pro", &[MAESTRO]), ("Pixel Watch", &[]), ("Kitchen", &[MAESTRO])] {
        assert!(find(name, services).is_none(), "{name}");
    }
}

#[test]
fn frames_as_others_make_them() {
    assert_eq!(wrap(66051, &[]), hex("7e060809038b3bf7427e"));
    assert_eq!(wrap(66051, &hex("0506077d7e7fff")), hex("7e060809030506077d5d7d5e7fffe62d17c67e"));
    let hello = talk().hello();
    assert_eq!((hello.len(), &hello[0]), (6, &hex("7e002b0310121dea71de7d5e2544fa997138ffffffff0fc85e0d127e")));
}

#[test]
fn recorded_values_are_read() {
    let (mut t, mut s) = (talk(), State::default());
    let sent = t.read(&recorded()[0], &mut s);
    assert_eq!(sent.len(), 6, "what follows once they answered");
    assert!(sent.iter().all(|f| allowed(f)));
    for m in &recorded()[1..] {
        assert!(t.read(m, &mut s).is_empty());
    }
    assert_eq!((s.left, s.right, s.case), (full(95), full(100), None));
    assert_eq!((now(&s, What::Noise), now(&s, What::InEar), now(&s, What::TwoDevices), now(&s, What::Tone)), (Some("Transparency"), Some("On"), Some("On"), Some("Heavy bass")));
    assert_eq!(s.controls[0].choices.len(), 3);
    t.read(&answer(7, 21, LIVE, "32 12 0a 04 08 32 10 03 12 04 08 5f 10 02 1a 04 08 64 10 00"), &mut s);
    assert_eq!((s.case, s.left), (Some(Charge { percent: 50, charging: true }), Some(Charge { percent: 95, charging: true })));
}

#[test]
fn switches_as_others_do() {
    let (mut t, mut s) = (talk(), State::default());
    t.read(&recorded().concat(), &mut s);
    // On channel 18 there are examples to compare with.
    let mut t = find("Pixel Buds Pro 2", &[]).expect("known");
    t.read(&answer(1, 18, HELLO, SOFTWARE), &mut s);
    t.read(&answer(7, 18, CHANGES, "22 02 68 04"), &mut s);
    assert_eq!(choose(&mut *t, &s, What::Noise, "Adaptive"), [hex("7e002b0310121dea71de7d5e251d9a8c9e2a0422026804111dd67b7e"), hex("7e002b0310121dea71de7d5e2551aed0ae2a02200dd44561d07e")]);
    assert_eq!(choose(&mut *t, &s, What::Tone, "Heavy bass")[0], hex("7e002b0310121dea71de7d5e251d9a8c9e2a1e221c8201190d0000a04015000040401d0000000025000000002d00000000b44d82687e"));
}

#[test]
fn the_first_earphone_is_asked() {
    let (mut t, mut s) = (talk(), State::default());
    // The second one says so, and is only asked when the first stays silent.
    assert!(t.read(&answer(1, 19, HELLO, "30 01"), &mut s).is_empty());
    let more = t.ask();
    assert!(!more.is_empty() && more.iter().all(|f| f.starts_with(&wrap(address(19), &[])[..3])));
    assert_eq!(t.read(&answer(1, 21, HELLO, "30 00"), &mut s).len(), 6);
}

#[test]
fn what_they_dont_have_is_not_shown() {
    let (mut t, mut s) = (talk(), State::default());
    t.read(&recorded()[0], &mut s);
    let mut p = hex("08 01 10 15 1d ea 71 de 7e 25 51 ae d0 ae 30 02");
    t.read(&wrap(0x2a80, &p), &mut s);
    p.extend(hex("2a 04 22 02 68 01"));
    t.read(&wrap(0x2a80, &p), &mut s);
    assert!(s.controls.is_empty());
}

#[test]
fn stands_everything() {
    let mut want = State::default();
    talk().read(&recorded().concat(), &mut want);
    trial(&talk, &recorded(), &want, &allowed);
}

#[test]
fn unknown_is_cleared_and_modes_are_right() {
    let (mut t, mut s) = (talk(), State::default());
    t.read(&recorded().concat(), &mut s);
    for (value, word) in [(1u8, "Off"), (2, "Noise cancelling"), (3, "Transparency")] {
        t.read(&answer(7, 21, CHANGES, &format!("22 02 68 {value:02x}")), &mut s);
        assert_eq!(now(&s, What::Noise), Some(word));
        let sent = unwrap(&choose(&mut *t, &s, What::Noise, word)[0]).expect("whole");
        assert!(sent.ends_with(&[0x22, 2, 0x68, value]));
    }
    for m in ["22 02 68 09", "22 02 10 07", "22 03 58 81 02"] {
        t.read(&answer(7, 21, CHANGES, m), &mut s);
    }
    assert_eq!((now(&s, What::Noise), now(&s, What::InEar), now(&s, What::TwoDevices)), (None, None, None));
    t.read(&answer(7, 21, LIVE, "32 06 12 04 08 5f 10 01"), &mut s);
    assert_eq!((s.left, s.right, s.case), (full(95), None, None));
    assert!(find("Pixel Buds Project", &[]).is_none() && find("Pixel Buds 2ab", &[]).is_none());
}

#[test]
fn a_wrong_checksum_is_nothing() {
    let mut bytes = recorded()[0].clone();
    for bit in 0..bytes.len() * 8 {
        bytes[bit / 8] ^= 1 << (bit % 8);
        assert!(talk().read(&bytes, &mut State::default()).is_empty(), "bit {bit}");
        bytes[bit / 8] ^= 1 << (bit % 8);
    }
}
