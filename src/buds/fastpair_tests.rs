//! Messages from Google's specification, and recorded ones from Bose QC Ultra Headphones (kaledcorona/bose-rfcomm, CC BY 4.0).
use super::super::{Charge, State, Talk, What};
use super::find;

const UUID: u128 = 0xdf21fe2c_2515_4fdb_8886_f12c4d67927c;
const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}
fn talk() -> Box<dyn Talk> {
    find("Some Earphones", &[SERIAL, UUID]).expect("the service is there")
}
fn heard(s: &str) -> State {
    let mut state = State::default();
    assert!(talk().read(&hex(s), &mut state).is_empty());
    state
}
fn charge(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}

#[test]
fn only_the_service_counts_never_the_name() {
    assert!(find("Pixel Buds Pro", &[]).is_none());
    assert!(find("Pixel Buds Pro", &[SERIAL]).is_none());
    assert!(find("", &[UUID]).is_some());
    assert_eq!(talk().services(), [UUID]);
    assert!(talk().gatt().is_none());
}

#[test]
fn battery_of_each_part() {
    // The example of the specification: 87, 65, unknown.
    let s = heard("03 03 00 03 57 41 7f");
    assert_eq!((s.left, s.right, s.case, s.whole), (charge(87, false), charge(65, false), None, None));
    let s = heard("03 03 00 03 d7 41 e4");
    assert_eq!((s.left, s.right, s.case), (charge(87, true), charge(65, false), charge(100, true)));
    let s = heard("03 03 00 01 d0");
    assert_eq!((s.left, s.right, s.case, s.whole), (None, None, None, charge(80, true)));
}

#[test]
fn unknown_and_impossible_batteries_are_absent() {
    for b in 0..=255u8 {
        let mut state = State::default();
        talk().read(&[3, 3, 0, 3, b, 50, b], &mut state);
        let want = (b & 127 <= 100).then_some(Charge { percent: b & 127, charging: b > 127 });
        assert_eq!((state.left, state.right, state.case), (want, charge(50, false), want));
    }
    // An earphone that was known and isn't any more.
    let (mut t, mut state) = (talk(), State::default());
    t.read(&hex("03 03 00 03 57 41 64"), &mut state);
    t.read(&hex("03 03 00 03 ff 41 ff"), &mut state);
    assert_eq!((state.left, state.right, state.case), (None, charge(65, false), None));
    // Two or four values have no documented meaning.
    assert_eq!(heard("03 03 00 02 57 41"), State::default());
    assert_eq!(heard("03 03 00 04 57 41 64 64"), State::default());
}

#[test]
fn a_battery_goes_when_it_is_no_longer_told() {
    for (m, whole) in [("03 03 00 02 10 11", None), ("03 03 00 00", None), ("03 03 01 00", None), ("03 03 00 01 32", charge(50, false))] {
        let (mut t, mut s) = (talk(), State::default());
        t.read(&hex("03 03 00 03 57 41 64"), &mut s);
        t.read(&hex(m), &mut s);
        assert_eq!((s.left, s.right, s.case, s.whole), (None, None, None, whole), "{m}");
        if m != "03 03 01 00" {
            t.read(&hex("03 06 00 01 03"), &mut s);
            assert_eq!((s.left, s.right, s.case, s.whole), (None, None, None, whole), "{m}");
        }
    }
}

#[test]
fn what_is_recorded_at_the_start_of_a_connection() {
    // Model, battery (all unknown) and address of Bose headphones: nothing to show, nothing to answer.
    assert_eq!(heard("03 01 00 03 0f bf e4 03 03 00 03 ff ff ff 03 02 00 06 67 cc e3 d4 05 95"), State::default());
    // Session nonce, noise control, ringing, an acknowledgement and an unknown group, then the battery.
    let s = heard("03 0a 00 08 01 02 03 04 05 06 07 08 08 13 00 04 02 e8 e8 40 04 01 00 02 01 3c ff 01 00 04 04 01 01 3c 77 01 00 00 03 03 00 03 57 41 7f");
    assert_eq!((s.left, s.right), (charge(87, false), charge(65, false)));
    assert!(s.controls.is_empty() && s.worn.is_none());
}

#[test]
fn the_last_battery_holds_while_they_answer() {
    let (mut t, mut state) = (talk(), State::default());
    t.read(&hex("03 06 00 01 03"), &mut state);
    assert_eq!(state, State::default());
    t.read(&hex("03 03 00 03 57 41 7f"), &mut state);
    // The connection takes the batteries out of the state once it has shown them.
    state = State::default();
    t.read(&hex("03 06 00 01 03"), &mut state);
    assert_eq!((state.left, state.right, state.case), (charge(87, false), charge(65, false), None));
}

#[test]
fn nothing_but_one_question_is_ever_sent() {
    let (mut t, mut state) = (talk(), State::default());
    assert_eq!(t.hello(), [hex("03 05 00 00")]);
    assert_eq!(t.ask(), [hex("03 05 00 00")]);
    t.read(&hex("08 13 00 04 02 e8 e8 40"), &mut state);
    for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
        for n in 0..300 {
            assert!(t.set(what, n, &state).is_empty());
        }
    }
    for group in 0..=255 {
        for code in 0..=255 {
            assert!(t.read(&[group, code, 0, 1, 1], &mut state).is_empty());
        }
    }
}

#[test]
fn pieces_cuts_and_several_at_once() {
    let all = hex("03 01 00 03 0f bf e4 03 03 00 03 57 41 64");
    for cut in 0..=all.len() {
        let (mut t, mut state) = (talk(), State::default());
        t.read(&all[..cut], &mut state);
        assert_eq!(state.left.is_some(), cut == all.len());
        t.read(&all[cut..], &mut state);
        assert_eq!((state.left, state.right, state.case), (charge(87, false), charge(65, false), charge(100, false)));
    }
    let (mut t, mut state) = (talk(), State::default());
    all.iter().for_each(|b| _ = t.read(&[*b], &mut state));
    assert_eq!(state.right, charge(65, false));
}

#[test]
fn a_long_message_is_passed_over() {
    for long in [33usize, 300, 65535] {
        let (mut t, mut state) = (talk(), State::default());
        let mut m = vec![3, 3];
        m.extend((long as u16).to_be_bytes());
        m.extend(std::iter::repeat_n(3, long));
        m.extend(hex("03 03 00 03 57 41 7f"));
        for part in m.chunks(777) {
            t.read(part, &mut state);
        }
        assert_eq!((state.left, state.right), (charge(87, false), charge(65, false)), "{long}");
    }
}

#[test]
fn flipped_bits_and_rubbish() {
    let good = hex("03 03 00 03 57 41 64");
    for bit in 0..good.len() * 8 {
        let mut m = good.clone();
        m[bit / 8] ^= 1 << (bit % 8);
        let mut state = State::default();
        assert!(talk().read(&m, &mut state).is_empty());
        assert!([state.left, state.right, state.case, state.whole].iter().flatten().all(|c| c.percent <= 100));
        if bit < 32 {
            assert_eq!((state.left, state.right, state.case), (None, None, None), "bit {bit}");
        }
    }
    let (mut t, mut state, mut x) = (talk(), State::default(), 1u32);
    for _ in 0..100 {
        let junk: Vec<u8> = (0..1024).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect();
        assert!(t.read(&junk, &mut state).is_empty());
        assert!([state.left, state.right, state.case, state.whole].iter().flatten().all(|c| c.percent <= 100));
    }
}
