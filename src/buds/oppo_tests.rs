//! "Recorded" messages come from real earphones, as published in the tests and device notes of oneplus-buds-omarchy, MacMelody,
//! OPPO-Earbuds-Mac-Controller, QuickBuds, realme-buds-t200 and Gadgetbridge; the meaning beside them is what those projects say.
use super::*;
use crate::buds::{Charge, Control};

/// Names with the product number each one tells; None for those that never answer that question.
const MODELS: &[(&str, Option<u32>)] = &[
    ("OnePlus Buds 3", Some(0x063C14)), ("OnePlus Buds 4", Some(0x065414)), ("OnePlus Buds Pro", Some(0x060C14)), ("OnePlus Buds Pro 2", Some(0x062014)),
    ("OnePlus Buds Pro 2R", Some(0x063414)), ("OnePlus Buds Pro 3", Some(0x064014)), ("OnePlus Buds Pro 4", Some(0x067814)), ("OnePlus Buds Z2", Some(0x061014)),
    ("OnePlus Buds Ace", Some(0x062814)), ("OnePlus Buds Clip", Some(0x06E410)), ("OnePlus Nord Buds 2", Some(0x062414)), ("OnePlus Nord Buds 2r", None),
    ("OnePlus Nord Buds 3", Some(0x065014)), ("OnePlus Nord Buds 3 Pro", Some(0x064414)), ("OnePlus Nord Buds 3r", None), ("OnePlus Nord Buds 4", None),
    ("OnePlus Nord Buds 4 Pro", Some(0x066814)), ("OnePlus BulletsWireless Z2 ANC", Some(0x050C14)), ("OnePlus Bullets Wireless Z3", Some(0x051014)),
    ("OPPO Enco Air2 Pro", Some(0x063810)), ("OPPO Enco Air3 Pro", Some(0x065C10)), ("OPPO Enco Air3i", None), ("OPPO Enco Air5", None),
    ("OPPO Enco Air5 Pro", Some(0x06C410)), ("OPPO Enco Buds", Some(0x062410)), ("OPPO Enco Buds2", Some(0x060C12)), ("OPPO Enco Buds2 Pro", None),
    ("OPPO Enco Buds3 Pro", None), ("OPPO Enco Free2", Some(0x062010)), ("OPPO Enco Free3", Some(0x066010)), ("OPPO Enco Free4", Some(0x068C10)),
    ("OPPO Enco X", Some(0x061410)), ("OPPO Enco X4", Some(0x06EC10)),
    ("realme Buds Air 3 Neo", Some(0x061812)), ("realme Buds Air 3S", Some(0x200006)), ("realme Buds Air 5", Some(0x062414)), ("realme Buds Air 5 Pro", Some(0x060C12)),
    ("realme Buds Air6", Some(0x063412)), ("realme Buds Air6 Pro", Some(0x063012)), ("realme Buds Air7", Some(0x064812)), ("realme Buds Air7 Pro", Some(0x064C12)),
    ("realme Buds Air8", Some(0x066812)), ("realme Buds Air8 Pro", Some(0x066C12)), ("realme Buds Clip", Some(0x065C12)), ("realme Buds T100", Some(0x060020)),
    ("realme Buds T110", Some(0x062812)), ("realme Buds T200", Some(0x065452)), ("realme Buds T200 Lite", Some(0x065052)), ("realme Buds T200x", Some(0x065852)),
    ("realme Buds T300", None), ("realme Buds T310", Some(0x063C12)), ("realme Buds T500", Some(0x067052)), ("realme Buds T500 Pro", Some(0x066452)),
    ("realme Buds Wireless 3", Some(0x200005)), ("realme Buds Wireless 5 ANC", Some(0x051412)),
];

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    assert_eq!(digits.len() % 2, 0, "{text}");
    digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect()
}

fn known(name: &str) -> Box<dyn Talk> {
    find(name, &[]).unwrap_or_else(|| panic!("{name}"))
}

fn product(id: u32) -> Vec<u8> {
    let b = id.to_le_bytes();
    frame(0x8103, 1, &[0, b[0], b[1], b[2]])
}

/// Talking, and past the question which model it is.
fn open(name: &str) -> (Box<dyn Talk>, State) {
    let (mut talk, mut state) = (known(name), State::default());
    talk.hello();
    if let Some(id) = MODELS.iter().find(|m| m.0 == name).unwrap().1 {
        talk.read(&product(id), &mut state);
    }
    (talk, state)
}

fn now(state: &State, what: What) -> Option<&'static str> {
    let control = state.controls.iter().find(|c| c.what == what)?;
    control.now.map(|i| control.choices[i])
}

fn choices(state: &State, what: What) -> Vec<&'static str> {
    state.controls.iter().find(|c| c.what == what).map(|c| c.choices.clone()).unwrap_or_default()
}

fn full(percent: u8) -> Option<Charge> {
    Some(Charge { percent, charging: false })
}

fn command(message: &[u8]) -> u16 {
    u16::from_le_bytes([message[4], message[5]])
}

/// Command and contents; the number in between is counted by whoever sends.
fn parts(message: &[u8]) -> (u16, Vec<u8>) {
    assert_eq!((message[0], message[1] as usize, message[2], message[3]), (0xAA, message.len() - 2, 0, 0));
    assert_eq!(message[7] as usize | (message[8] as usize) << 8, message.len() - 9);
    (command(message), message[9..].to_vec())
}

/// Asserts that this is a message TermiPlay may send, and is well formed.
fn allowed(message: &[u8]) {
    let (command, contents) = parts(message);
    let fine = match command {
        0x0100 | 0x0103 | 0x0106 | 0x0109 | 0x010F | 0x0200 => contents.is_empty(),
        0x010C => contents == [1, 1],
        0x010D => matches!(contents[..], [1, 4 | 6 | 0x11]),
        0x0201 => matches!(contents[..], [1..=3]),
        0x0205 => contents.len() == contents[0] as usize + 1 && contents[1..].iter().all(|e| (1..=3).contains(e)),
        0x0403 => matches!(contents[..], [4 | 6 | 0x11, 0 | 1]),
        0x0404 => matches!(contents[..], [1, 1, one] if one.count_ones() == 1) || contents == [1, 1, 0, 8],
        0x0406 => matches!(contents[..], [0..=5]),
        0x8500 => contents.len() == 5 && contents[0] == 0,
        _ => false,
    };
    assert!(fine, "not allowed: {message:02x?}");
}

/// Everything earphones can answer.
fn answers() -> Vec<Vec<u8>> {
    vec![
        hex("AA0F000006810208000003016402640346"), frame(0x810C, 1, &[0, 1, 1, 1]), frame(0x810F, 1, &[0, 0]), frame(0x810D, 1, &[0, 1, 4, 1]),
        frame(0x810D, 1, &[0, 1, 6, 0]), frame(0x810D, 1, &[0, 1, 0x11, 1]), frame(0x8109, 1, &[0, 2, 1, 7, 2, 5]),
    ]
}

fn talked(name: &str) -> (Box<dyn Talk>, State) {
    let (mut talk, mut state) = open(name);
    for answer in answers() {
        talk.read(&answer, &mut state);
    }
    (talk, state)
}

#[test]
fn only_their_own_names_are_claimed() {
    for (name, _) in MODELS {
        assert!(find(name, &[]).is_some(), "{name}");
        assert!(find(&name.to_uppercase(), &[MAIN]).is_some(), "{name}");
    }
    for name in ["realme Buds Air 7 Pro", "Realme Buds Air 6", "OPPO Enco Air 5 Pro", "Enco Air5 Pro"] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for name in [
        "OnePlus 12", "OnePlus Nord 4", "OnePlus Watch 2", "OPPO Find X8", "OPPO Reno 12", "realme GT 6", "realme 12 Pro", "Buds 3", "Buds Pro", "Galaxy Buds3 Pro", "CMF Buds Pro 2",
        "OnePlus Buds", "Somebody's OnePlus Buds 3", "", "OPPO", "Jabra Encore",
    ] {
        assert!(find(name, &[]).is_none(), "{name}");
    }
    for name in ["OnePlus 12", "OPPO Find X8", "realme GT 6", "Living room", "Galaxy Buds3 Pro"] {
        assert!(find(name, &[MAIN, OLDER]).is_none(), "{name}");
    }
    // Only whole words count, and a service that other makers use too proves nothing.
    for name in ["Jabra Encore", "Encore Buds", "OnePlus Rosebuds", "Shopposite Buds", "realmex Buds"] {
        assert!(find(name, &[MAIN, OLDER]).is_none(), "{name}");
    }
    for name in ["OnePlus Buds 9", "OPPO Enco Z", "realme Buds Air9"] {
        assert!(find(name, &[OLDER, SERIAL]).is_none(), "{name}");
        assert!(find(name, &[MAIN]).is_some(), "{name}");
    }
    assert!(find("OPPO Enco Buds9", &[MAIN]).is_some() && find("OnePlus BulletsWireless Z9", &[MAIN]).is_some());
}

#[test]
fn unknown_models_are_only_asked_for_their_battery() {
    for name in ["OnePlus Buds 9", "OPPO Enco Z", "Somebody's realme Buds Air7"] {
        let mut talk = find(name, &[MAIN]).expect("their own service");
        let mut state = State::default();
        for sent in [talk.hello(), talk.ask()] {
            assert_eq!(sent.iter().map(|m| command(m)).collect::<Vec<_>>(), [0x0106]);
        }
        for answer in [vec![product(0x063C14)], answers(), vec![frame(0x0500, 1, &[])]].concat() {
            assert!(talk.read(&answer, &mut state).is_empty());
        }
        assert_eq!((state.left, state.model, state.controls, state.worn), (full(100), None, vec![], None));
    }
}

#[test]
fn another_model_under_this_name_only_tells_its_battery() {
    let (mut talk, mut state) = talked("OnePlus Buds 3");
    assert!(!state.controls.is_empty());
    talk.read(&product(0x065014), &mut state);
    assert_eq!((&state.controls[..], state.worn, &state.model), (&[][..], None, &None));
    for answer in answers() {
        assert!(talk.read(&answer, &mut state).is_empty());
    }
    assert!(state.controls.is_empty());
    assert_eq!(talk.ask().iter().map(|m| command(m)).collect::<Vec<_>>(), [0x0106]);
    assert_eq!(state.left, full(100));
}

#[test]
fn the_documented_messages() {
    assert_eq!(frame(0x0100, 1, &[]), hex("AA070000 0001 01 0000"));
    assert_eq!(frame(0x0106, 0xF0, &[]), hex("AA070000 0601 F0 0000"));
    assert_eq!(frame(0x0109, 0xF2, &[]), hex("AA070000 0901 F2 0000"));
    assert_eq!(frame(0x0404, 6, &[1, 1, 1]), hex("AA0A0000 0404 06 0300 010101"));
    assert_eq!(frame(0x0404, 1, &[1, 1, 8]), hex("AA0A0000 0404 01 0300 010108"));
    assert_eq!(frame(0x0404, 0xA4, &[1, 1, 0, 8])[3..], hex("AA0B0000 0404 A4 0400 01010008")[3..]);
    assert_eq!(frame(0x0403, 0xC1, &[6, 1]), hex("AA090000 0304 C1 0200 0601"));
    assert_eq!(time(0x41, 1772114101), hex("AA0C0000 0085 41 0500 00B550A069"));
}

#[test]
fn hello_first_asks_which_model_it_is() {
    let asked = |sent: Vec<Vec<u8>>| sent.iter().map(|m| command(m)).collect::<Vec<_>>();
    let (mut talk, mut state) = (known("OnePlus Buds 3"), State::default());
    assert_eq!(asked(talk.hello()), [0x0100, 0x0103, 0x0106]);
    assert!(state.model.is_none());
    // Recorded: a OnePlus Buds 3 says who it is.
    let next = talk.read(&hex("AA0B00000381020400 00143C06"), &mut state);
    assert_eq!(asked(next), [0x0200, 0x010C, 0x010F, 0x010D, 0x010D, 0x010D, 0x0109]);
    assert_eq!(state.model.as_deref(), Some("OnePlus Buds 3"));
    assert_eq!(asked(talk.ask()), [0x0106, 0x010C, 0x010F, 0x010D, 0x010D, 0x010D, 0x0109]);
    // These never say it, so their name has to do.
    assert_eq!(asked(known("OnePlus Nord Buds 3r").hello()), [0x0100, 0x0103, 0x0106, 0x0200, 0x010F, 0x010D, 0x010D]);
}

#[test]
fn services_in_order() {
    assert_eq!(known("OnePlus Buds 3").services(), [MAIN, OLDER]);
    assert_eq!(known("realme Buds T200").services(), [MAIN, OLDER, SERIAL]);
    assert_eq!(find("OnePlus Buds Pro", &[SERIAL, OLDER]).unwrap().services(), [OLDER]);
    assert_eq!(find("realme Buds T200", &[SERIAL, 5]).unwrap().services(), [SERIAL]);
    // Never the plain serial port of OnePlus: behind it is the chip maker's own tool.
    assert_eq!(find("OnePlus Buds 3", &[SERIAL]).unwrap().services(), [MAIN, OLDER]);
}

#[test]
fn recorded_batteries() {
    let (mut talk, mut state) = open("OnePlus Buds Pro");
    // Gadgetbridge: 100, 100, case 70.
    talk.read(&hex("AA0F0000068102080000 03016402640346"), &mut state);
    assert_eq!((state.left, state.right, state.case, state.whole), (full(100), full(100), full(70), None));
    // OnePlus Buds Pro in their case: both charging; right is told first.
    talk.read(&hex("aa0f0000068103080000 0302e401e40350"), &mut state);
    let charging = Some(Charge { percent: 100, charging: true });
    assert_eq!((state.left, state.right, state.case), (charging, charging, full(80)));
    // realme-buds-t200: left 50, right 60, the case says nothing (0).
    talk.read(&frame(0x8106, 3, &[0, 3, 2, 0x3C, 1, 0x32, 3, 0]), &mut state);
    assert_eq!((state.left, state.right, state.case), (full(50), full(60), full(80)));
    // Pushed by themselves; one only tells of the right one.
    talk.read(&hex("aa0f00000402 4f 0800 01 0301e4 0264 031e"), &mut state);
    assert_eq!((state.left, state.right, state.case), (charging, full(100), full(30)));
    talk.read(&hex("aa0d00000402 97 0600 01 02 0264 0300"), &mut state);
    assert_eq!((state.left, state.right, state.case), (charging, full(100), full(30)));
    for unknown in [0xFF, 0x7F, 101, 0, 0x80] {
        talk.read(&frame(0x8106, 3, &[0, 2, 1, unknown, 2, 9]), &mut state);
        assert_eq!((state.left, state.right, state.case), (None, full(9), full(30)), "{unknown}");
    }
    // The answer names everything that is there, so what it leaves out is gone; only the closed case is silent. A push may be partial.
    talk.read(&frame(0x8106, 3, &[0, 1, 1, 50]), &mut state);
    assert_eq!((state.left, state.right, state.case), (full(50), None, full(30)));
    talk.read(&frame(0x0204, 3, &[1, 1, 2, 60]), &mut state);
    assert_eq!((state.left, state.right, state.case), (full(50), full(60), full(30)));
    talk.read(&frame(0x8106, 3, &[0, 1, 2, 61]), &mut state);
    assert_eq!((state.left, state.right, state.case), (None, full(61), full(30)));
    for invalid in [0xFF, 0x7F, 101] {
        talk.read(&frame(0x0204, 3, &[1, 1, 3, 30]), &mut state);
        assert_eq!(state.case, full(30));
        talk.read(&frame(0x8106, 3, &[0, 2, 2, 61, 3, invalid]), &mut state);
        assert_eq!((state.right, state.case), (full(61), None), "{invalid}");
    }
    let before = state.clone();
    for lie in [vec![], vec![0], vec![0, 0], vec![0, 3, 1, 50], vec![0, 255, 1, 50], vec![1, 1, 1, 50], vec![0, 1, 9, 50], vec![0, 2, 1, 50, 1, 60]] {
        talk.read(&frame(0x8106, 3, &lie), &mut state);
        assert_eq!(state, before, "{lie:?}");
    }
    // A neckband has a single one, which it calls the left.
    let (mut talk, mut state) = open("realme Buds Wireless 5 ANC");
    talk.read(&frame(0x8106, 3, &[0, 1, 1, 0x1E]), &mut state);
    assert_eq!((state.whole, state.left), (full(30), None));
}

#[test]
fn recorded_noise_modes() {
    // OnePlus and OPPO: what is told has other numbers than what is set.
    for name in ["OnePlus Buds 3", "OPPO Enco Air5 Pro", "OnePlus Nord Buds 4 Pro"] {
        let (mut talk, mut state) = open(name);
        talk.read(&hex("aa0c00000402 67 0500 030101 0800"), &mut state);
        assert_eq!(choices(&state, What::Noise), ["Off", "Noise cancelling", "Transparency"]);
        assert_eq!(choices(&state, What::Strength), ["Low", "Medium", "High", "Auto"]);
        assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some("Off"), None));
        talk.read(&hex("aa0c00000402 67 0500 030101 0001"), &mut state);
        assert_eq!(now(&state, What::Noise), Some("Transparency"));
        talk.read(&hex("aa0c00000402 60 0500 030101 2000"), &mut state);
        assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some("Noise cancelling"), Some("Medium")));
        // Which strength "auto" has picked just now, and the modes a long press goes through: not the mode.
        talk.read(&hex("aa0c00000402 64 0500 030401 4000"), &mut state);
        talk.read(&frame(0x0204, 1, &[3, 2, 1, 1]), &mut state);
        assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some("Noise cancelling"), Some("Medium")));
    }
    let (mut talk, mut state) = open("OnePlus Buds 4");
    talk.read(&hex("aa0c00000402 ff 0500 030101 0008"), &mut state);
    assert_eq!(now(&state, What::Noise), Some("Adaptive"));
    // realme: one byte, other numbers.
    let (mut talk, mut state) = open("realme Buds T500 Pro");
    for (value, noise, strength) in [(1, "Off", None), (2, "Transparency", None), (4, "Noise cancelling", Some("Low")), (0x10, "Noise cancelling", Some("Medium")), (8, "Noise cancelling", Some("High")), (0x20, "Noise cancelling", Some("Auto"))] {
        let mut message = hex("aa0b00000402 9b 0400 030101 00");
        *message.last_mut().unwrap() = value;
        talk.read(&message, &mut state);
        assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some(noise), strength));
    }
    // A mode TermiPlay has no name for is not shown as another one.
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!((now(&state, What::Noise), choices(&state, What::Noise).len()), (None, 3));
    // None or several bits are no mode TermiPlay knows: the old one must not stay.
    for (command, head) in [(0x810C, [0, 1, 1]), (0x0204, [3, 1, 1])] {
        for mask in [&[0u8][..], &[3], &[0, 0], &[1, 8], &[0x80, 1, 0, 0]] {
            talk.read(&frame(0x0204, 1, &[3, 1, 1, 1]), &mut state);
            assert_eq!(now(&state, What::Noise), Some("Off"));
            talk.read(&frame(command, 1, &[&head, mask].concat()), &mut state);
            assert_eq!((now(&state, What::Noise), choices(&state, What::Noise).len()), (None, 3), "{command:04x} {mask:02x?}");
        }
    }
    // Some realme leave out one byte; "1" is then the mode, not the kind.
    for (value, noise) in [(1, "Off"), (2, "Transparency"), (8, "Noise cancelling")] {
        talk.read(&frame(0x0204, 1, &[3, 1, value]), &mut state);
        assert_eq!(now(&state, What::Noise), Some(noise), "{value}");
    }
    let (mut other, mut stays) = open("OnePlus Buds 3");
    other.read(&frame(0x0204, 1, &[3, 1, 1, 4]), &mut stays);
    other.read(&frame(0x0204, 1, &[3, 1, 1]), &mut stays);
    assert_eq!(now(&stays, What::Noise), Some("Transparency"), "only realme");
    // OnePlus Nord Buds 2 and others count from noise cancelling.
    let (mut talk, mut state) = open("OnePlus Nord Buds 2");
    for (value, noise) in [(1, "Noise cancelling"), (2, "Off"), (4, "Transparency")] {
        talk.read(&frame(0x810C, 1, &[0, 1, 1, value]), &mut state);
        assert_eq!(now(&state, What::Noise), Some(noise));
    }
}

#[test]
fn auto_stays_auto_when_asked_again() {
    // Measured on a Nord Buds 3 Pro: pushed as auto, but the answer names the strength it picked.
    let (mut talk, mut state) = open("OnePlus Nord Buds 3 Pro");
    talk.read(&frame(0x0204, 1, &[3, 1, 1, 0x80]), &mut state);
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Auto"));
    talk.read(&frame(0x0204, 1, &[3, 1, 1, 0x20]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Medium"));
    // Ordered but refused, or not answered yet: still auto.
    talk.read(&frame(0x0204, 1, &[3, 1, 1, 0x80]), &mut state);
    let order = talk.set(What::Strength, 0, &state);
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Auto"), "not confirmed yet");
    talk.read(&frame(0x8404, order[0][6], &[0x0E]), &mut state);
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Auto"), "refused");
    let order = talk.set(What::Strength, 0, &state);
    talk.read(&frame(0x8404, order[0][6], &[0]), &mut state);
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Low"));
    // Auto ordered again while it is auto doesn't end it; another mode does, even when only an answer tells.
    talk.read(&frame(0x0204, 1, &[3, 1, 1, 0x80]), &mut state);
    let order = talk.set(What::Strength, 3, &state);
    talk.read(&frame(0x8404, order[0][6], &[0]), &mut state);
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Auto"));
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 1]), &mut state);
    talk.read(&frame(0x810C, 1, &[0, 1, 1, 0x40]), &mut state);
    assert_eq!(now(&state, What::Strength), Some("Low"));
}

#[test]
fn recorded_switches_and_equalizer() {
    let (mut talk, mut state) = open("OnePlus Buds 3");
    talk.read(&hex("aa0b00000d81 03 0400 00 01 0600"), &mut state);
    assert_eq!((choices(&state, What::LowDelay), now(&state, What::LowDelay)), (vec!["Off", "On"], Some("Off")));
    talk.read(&hex("AA0A00000305 FF 0300 01 0601"), &mut state);
    assert_eq!(now(&state, What::LowDelay), Some("On"));
    talk.read(&hex("aa0d00000d81 02 0600 00 02 0600 2800"), &mut state);
    assert_eq!(now(&state, What::LowDelay), Some("Off"));
    talk.read(&hex("AA0900000402 FF 0200 05 01"), &mut state);
    assert_eq!(now(&state, What::LowDelay), Some("On"));
    // Nord Buds 3 Pro and others: several at once, and a count of everything that was asked instead of what follows.
    talk.read(&hex("aa1500000d81 00 0e00 00 06 0501 0401 0b01 1100 1800 0600"), &mut state);
    assert_eq!((now(&state, What::InEar), now(&state, What::TwoDevices), now(&state, What::LowDelay)), (Some("On"), Some("Off"), Some("Off")));
    talk.read(&frame(0x810D, 1, &[0, 3, 4, 0, 0, 0]), &mut state);
    assert_eq!(now(&state, What::InEar), Some("Off"));
    // Sent one byte too short by Buds Z2: the value is behind the length they say.
    let (mut old, mut other) = open("OnePlus Buds Z2");
    old.read(&hex("AA0B00000D81 01 0300 00 01 0601"), &mut other);
    assert_eq!(now(&other, What::LowDelay), Some("On"));

    talk.read(&hex("aa0900000f81 01 0200 00 00"), &mut state);
    assert_eq!((choices(&state, What::Tone), now(&state, What::Tone)), (vec!["Balanced", "Bass", "Vocals"], Some("Balanced")));
    talk.read(&frame(0x0504, 1, &[2]), &mut state);
    assert_eq!(now(&state, What::Tone), Some("Vocals"));
    talk.read(&frame(0x0504, 1, &[5]), &mut state);
    assert_eq!((now(&state, What::Tone), choices(&state, What::Tone).len()), (None, 3), "one's own setting has no name here");
}

#[test]
fn recorded_worn() {
    let (mut talk, mut state) = open("OPPO Enco Air5 Pro");
    for (message, worn) in [
        ("aa0f00000402 5a 0800 02 03 0105 0207 0304", [false, true]), ("aa0f00000402 5b 0800 02 03 0105 0204 0304", [false, false]),
        ("aa0f00000402 98 0800 02 03 0100 0203 0304", [false, true]), ("aa0f00000402 01 0b00 02 03 0104 0204 0304", [false, false]),
        // OnePlus Buds 4, one fell out: the other still is in the ear.
        ("aa0f00000402 01 0800 02 03 010f 0200 0304", [true, false]), ("aa0f00000981 01 0800 00 03 0107 0207 0304", [true, true]),
    ] {
        // One of them says 11 and brings 8: the length of the whole message counts.
        let message = hex(message);
        talk.read(&message, &mut state);
        assert_eq!(state.worn, Some(worn), "{message:02x?}");
    }
    talk.read(&frame(0x0204, 1, &[2, 1, 2, 5]), &mut state);
    assert_eq!(state.worn, Some([true, false]), "only the right one was told");
    for strange in [vec![2, 1, 1, 0x40], vec![2, 1, 4, 5], vec![2, 0], vec![2, 3, 1, 5], vec![2]] {
        talk.read(&frame(0x0204, 1, &strange), &mut state);
        assert_eq!(state.worn, Some([true, false]), "{strange:?}");
    }
    // Half known is not known.
    let (mut talk, mut state) = open("OnePlus Buds 3");
    talk.read(&frame(0x0204, 1, &[2, 1, 1, 7]), &mut state);
    assert_eq!(state.worn, None);
    // Without the sensor they always say "out", which would stop the music for ever.
    for name in ["realme Buds T200", "realme Buds T310", "OnePlus Nord Buds 3r"] {
        assert_eq!(talked(name).1.worn, None, "{name}");
    }
}

#[test]
fn they_are_told_the_time_and_asked_what_they_push() {
    let (mut talk, mut state) = open("OnePlus Nord Buds 3 Pro");
    let answer = talk.read(&frame(0x0500, 0x41, &[0, 0, 0, 0]), &mut state);
    assert_eq!(answer.len(), 1, "without it they close the connection");
    assert_eq!((answer[0][..9].to_vec(), answer[0][9]), (hex("AA0C0000 0085 41 0500"), 0));
    assert!(talk.read(&[frame(0x0500, 1, &[]), frame(0x0500, 2, &[])].concat(), &mut state).is_empty(), "once a second is enough");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(talk.read(&[frame(0x0500, 7, &[]), frame(0x0500, 8, &[])].concat(), &mut state).iter().map(|m| m[6]).collect::<Vec<_>>(), [7]);
    // Recorded: OnePlus Buds 4 offer nine; battery, ears and noise are wanted.
    let (mut talk, mut state) = open("OnePlus Buds 4");
    let offer = hex("aa1200000082 05 0b00 00 09 01020304080bf1f2f3");
    let sent = talk.read(&offer, &mut state);
    assert_eq!(sent.iter().map(|m| parts(m)).collect::<Vec<_>>(), [(0x0205, vec![3, 1, 2, 3])]);
    assert!(talk.read(&offer, &mut state).is_empty(), "once is enough");
    // Without the command for several at once (bit 22 of what they can do), one by one.
    let (mut talk, mut state) = open("realme Buds Air 3S");
    talk.read(&frame(0x8100, 1, &[0, 0xFF, 0xFF]), &mut state);
    let sent = talk.read(&frame(0x8200, 1, &[0, 2, 2, 1]), &mut state);
    assert_eq!(sent.iter().map(|m| parts(m)).collect::<Vec<_>>(), [(0x0201, vec![1]), (0x0201, vec![2])]);
}

#[test]
fn every_switch_byte_for_byte() {
    let sent = |name: &str, what, choice| {
        let (mut talk, state) = talked(name);
        let before = state.clone();
        let sent = talk.set(what, choice, &state);
        assert_eq!((state, sent.len()), (before, 1), "{name} {what:?} {choice}: nothing is confirmed yet");
        parts(&sent[0])
    };
    // As captured from HeyMelody on Buds 4, and written and read back on Buds 3, 4, Pro 2 and Nord Buds 3 Pro.
    for (what, choice, bits) in [
        (What::Noise, 0, &[1u8][..]), (What::Noise, 1, &[2]), (What::Noise, 2, &[4]), (What::Noise, 3, &[0, 8]), (What::Strength, 0, &[0x40]), (What::Strength, 1, &[0x20]),
        (What::Strength, 2, &[0x10]), (What::Strength, 3, &[0x80]),
    ] {
        assert_eq!(sent("OnePlus Buds 4", what, choice), (0x0404, [&[1, 1], bits].concat()));
    }
    // OnePlus Buds Pro, measured: transparency 02, on 08.
    for (choice, bits) in [(0, 1), (1, 8), (2, 2)] {
        assert_eq!(sent("OnePlus Buds Pro", What::Noise, choice), (0x0404, vec![1, 1, bits]));
    }
    // realme T200, T500 Pro and Air6 Pro, measured.
    for (choice, bits) in [(0, 1), (1, 8), (2, 2)] {
        assert_eq!(sent("realme Buds T200", What::Noise, choice), (0x0404, vec![1, 1, bits]));
    }
    for (choice, bits) in [(0, 4), (1, 0x10), (2, 8), (3, 0x20)] {
        assert_eq!(sent("realme Buds T500 Pro", What::Strength, choice), (0x0404, vec![1, 1, bits]));
    }
    for (choice, bits) in [(0, 2), (1, 1), (2, 4)] {
        assert_eq!(sent("OnePlus Nord Buds 3", What::Noise, choice), (0x0404, vec![1, 1, bits]));
    }
    for (what, id) in [(What::InEar, 4), (What::LowDelay, 6), (What::TwoDevices, 0x11)] {
        for on in 0..2 {
            assert_eq!(sent("OnePlus Buds 3", what, on), (0x0403, vec![id, on as u8]));
        }
    }
    // The same words have other numbers on other models.
    for (name, ids) in [("OnePlus Buds 3", [0, 1, 2]), ("OnePlus Buds 4", [0, 2, 1]), ("OnePlus Nord Buds 3 Pro", [3, 5, 4])] {
        for (choice, id) in ids.into_iter().enumerate() {
            assert_eq!(sent(name, What::Tone, choice), (0x0406, vec![id]), "{name}");
        }
    }
}

#[test]
fn what_was_switched_is_read_back() {
    let (mut talk, mut state) = talked("OnePlus Buds 3");
    let before = state.clone();
    for (what, acknowledged, question) in [(What::Noise, 0x8404, (0x010C, vec![1, 1])), (What::Tone, 0x8406, (0x010F, vec![])), (What::TwoDevices, 0x8403, (0x010D, vec![1, 0x11]))] {
        // 0E: refused, no earphone is in an ear. Nobody ordered anything: nothing to read back.
        for status in [0, 0x0E] {
            assert!(talk.read(&frame(acknowledged, 1, &[status]), &mut state).is_empty());
            let order = talk.set(what, 1, &state);
            let sent = talk.read(&frame(acknowledged, order[0][6], &[status]), &mut state);
            assert_eq!((parts(&sent[0]), sent.len()), (question.clone(), 1));
            assert!(talk.read(&frame(acknowledged, order[0][6], &[status]), &mut state).is_empty(), "once per order");
            assert_eq!(state, before);
        }
    }
}

#[test]
fn two_quick_switches_are_both_read_back() {
    let asked = |talk: &mut Box<dyn Talk>, state: &mut State, numbers: [u8; 2]| {
        let sent = talk.read(&numbers.map(|n| frame(0x8403, n, &[0])).concat(), state);
        sent.iter().map(|m| parts(m)).collect::<Vec<_>>()
    };
    let question = |id| (0x010D, vec![1, id]);
    for turned in [false, true] {
        let (mut talk, mut state) = talked("OnePlus Buds 3");
        let mut numbers = [What::LowDelay, What::InEar].map(|what| talk.set(what, 1, &state)[0][6]);
        let mut wanted = [question(6), question(4)];
        if turned {
            numbers.reverse();
            wanted.reverse();
        }
        assert_eq!(asked(&mut talk, &mut state, numbers), wanted);
    }
    // Some realme answer with a number of their own: then the order sent first is meant.
    let (mut talk, mut state) = talked("realme Buds Air7");
    talk.set(What::LowDelay, 1, &state);
    talk.set(What::InEar, 1, &state);
    assert_eq!(asked(&mut talk, &mut state, [0xF0, 0xF1]), [question(6), question(4)]);
    assert!(asked(&mut talk, &mut state, [0xF0, 0xF1]).is_empty());
    // Orders that are never confirmed don't pile up.
    for _ in 0..1000 {
        talk.set(What::LowDelay, 1, &state);
    }
    let sent: usize = (0..1000).map(|_| talk.read(&frame(0x8403, 0xFF, &[0]), &mut state).len()).sum();
    assert!(sent <= 16, "{sent}");
}

#[test]
fn every_cut_and_every_flipped_bit() {
    for text in ["AA0F000006810208000003016402640346", "aa0c00000402600500030101 2000", "aa0b00000d81030400000106 00", "aa0f000004025a080002030105 02070304", "aa0900000f810102000000"] {
        let message = hex(text);
        let (mut talk, mut right) = open("OnePlus Buds 3");
        let empty = right.clone();
        talk.read(&message, &mut right);
        assert_ne!(empty, right);
        for cut in 0..message.len() {
            let (mut talk, mut state) = open("OnePlus Buds 3");
            talk.read(&message[..cut], &mut state);
            assert_eq!(state, empty, "{text} cut at {cut}");
            talk.read(&message[cut..], &mut state);
            assert_eq!(state, right, "{text} in two pieces at {cut}");
        }
        // There is no checksum, so a flipped bit can't always be noticed; but it must never lead to nonsense or stop the talk.
        for bit in 0..message.len() * 8 {
            let mut broken = message.clone();
            broken[bit / 8] ^= 1 << (bit % 8);
            let (mut talk, mut state) = open("OnePlus Buds 3");
            talk.read(&broken, &mut state).iter().for_each(|m| allowed(m));
            sane(&state);
            for _ in 0..140 {
                talk.read(&message, &mut state);
            }
            let (mut a, mut b) = (state, right.clone());
            for state in [&mut a, &mut b] {
                state.case = None; // kept from the broken one when the good one says nothing of it
                state.controls.clear();
            }
            if text.starts_with("AA0F") {
                assert_eq!((a.left, a.right), (b.left, b.right), "{text} after bit {bit}");
            }
        }
    }
}

fn sane(state: &State) {
    for charge in [state.left, state.right, state.case, state.whole].into_iter().flatten() {
        assert!((1..=100).contains(&charge.percent));
    }
    for control in &state.controls {
        assert!(control.now.is_none_or(|n| n < control.choices.len()));
    }
}

#[test]
fn rubbish_does_no_harm() {
    let mut seed = 0x2545F491u32;
    let rubbish: Vec<u8> = (0..100_000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            match seed % 13 { 0 => 0xAA, 1..=4 => 0, 5 => 0x81, 6 => 9, _ => (seed >> 8) as u8 }
        })
        .collect();
    let requests: Vec<u8> = (0..10_000).flat_map(|_| frame(0x0500, 1, &[])).collect();
    for (name, _) in MODELS {
        for bytes in [&rubbish[..], &requests, &[0xAA; 100_000], &[0xFF; 20_000], &[0; 20_000]] {
            let (mut talk, mut state) = open(name);
            let sent = talk.read(bytes, &mut state);
            assert!(sent.len() <= 8, "{}", sent.len());
            sent.iter().for_each(|m| allowed(m));
            sane(&state);
            for _ in 0..140 {
                talk.read(&frame(0x0204, 1, &[1, 1, 1, 77]), &mut state);
            }
            assert_eq!(state.left.or(state.whole), full(77), "{name}");
        }
    }
    // Byte by byte, with a real one behind it.
    let (mut talk, mut state) = open("OnePlus Buds 3");
    for byte in rubbish[..3000].iter().chain(&[0; 1200]).chain(&frame(0x0204, 1, &[1, 1, 1, 77])) {
        talk.read(&[*byte], &mut state);
    }
    assert_eq!(state.left, full(77));
}

#[test]
fn other_messages_and_slices_are_passed_over() {
    let (mut talk, mut state) = talked("OnePlus Buds 3");
    let before = state.clone();
    let mut long = vec![0xAA, 0x8D, 0x01, 0, 0, 0x22, 0x81, 0x0E, 0x86, 0];
    long.extend([0x41; 0x86]);
    for strange in [
        long, hex("AA3700000402033500F47B22636D64223A22666163746F72795F7265736574222C2265617273696465223A2252222C22636F756E74223A327D"),
        hex("aa0a 01 00 00 0581 01 0300 00"), frame(0x8105, 1, b"\0\x01138"), frame(0x810C, 1, &[0, 1]),
        frame(0x810C, 1, &[0]), frame(0x810F, 1, &[]), frame(0x810F, 1, &[1, 1]), frame(0x810D, 1, &[0, 1, 6, 2]), frame(0x810D, 1, &[0, 1, 0x18, 1]), frame(0x0503, 1, &[9]),
        frame(0x0204, 1, &[5, 0, 0, 1]), frame(0x0204, 1, &[]),
    ] {
        talk.read(&strange, &mut state);
        assert_eq!(state, before, "{strange:02x?}");
        talk.read(&frame(0x810F, 1, &[0, 0]), &mut state);
        assert_eq!(state, before);
    }
}

#[test]
fn what_a_model_lacks_is_not_offered() {
    use What::*;
    let has = |name| talked(name).1.controls.iter().map(|c| c.what).collect::<Vec<_>>();
    assert_eq!(has("OnePlus Buds 3"), [Noise, Strength, Tone, LowDelay, InEar, TwoDevices]);
    assert_eq!(has("OnePlus Nord Buds 3r"), [Tone, LowDelay, TwoDevices]);
    assert_eq!(has("OnePlus Buds Pro 2"), [Noise, Strength, Tone]);
    assert_eq!(has("realme Buds T200"), [Noise, Tone, LowDelay, TwoDevices]);
    assert_eq!(has("realme Buds T110"), [LowDelay]);
    assert_eq!(choices(&talked("realme Buds T310").1, Strength), ["Low", "Medium", "High"]);
    assert_eq!(choices(&talked("OPPO Enco X").1, Strength), ["Low", "High"]);
    assert_eq!(choices(&talked("OnePlus Buds 4").1, Noise), ["Off", "Noise cancelling", "Transparency", "Adaptive"]);
}

#[test]
fn nothing_else_is_ever_sent() {
    for (name, id) in MODELS {
        let (mut talk, state) = talked(name);
        let mut sent = [known(name).hello(), talk.ask()].concat();
        if let Some(id) = id {
            sent.extend(known(name).read(&product(*id), &mut State::default()));
        }
        for control in &state.controls {
            for choice in 0..control.choices.len() {
                let messages = talk.set(control.what, choice, &state);
                assert!(!messages.is_empty(), "{name} {:?} {choice}", control.what);
                sent.extend(messages);
            }
            assert!(talk.set(control.what, control.choices.len(), &state).is_empty());
            assert!(talk.set(control.what, usize::MAX, &state).is_empty());
        }
        // Nothing heard, or not sure which model it is: nothing switched, whatever the page believes.
        let mut fresh = known(name);
        for control in &state.controls {
            let made_up = State { controls: vec![Control { what: control.what, choices: vec!["?"; 300], now: Some(299) }], ..State::default() };
            assert!(id.is_none() || fresh.set(control.what, 0, &state).is_empty());
            assert!((0..300).all(|choice| talk.set(control.what, choice, &made_up).is_empty()));
        }
        assert!(talk.set(What::Ambient, 0, &state).is_empty() && talk.set(What::Bass, 0, &state).is_empty());
        sent.iter().for_each(|m| allowed(m));
    }
}
