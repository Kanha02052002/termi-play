//! "Recorded" messages come from real earphones, as published in kde-headphones' and Gadgetbridge's tests and in RePods;
//! the meaning beside them is what those projects say about them.
use super::*;
use crate::buds::{Charge, Control};

const NAMES: &[&str] = &[
    "Nothing ear (1)", "Ear (stick)", "Ear (2)", "Nothing Ear", "Nothing Ear (a)", "Nothing Ear (open)", "Nothing Ear (3)", "Nothing Ear (3a)",
    "Nothing Headphone (1)", "Nothing Headphone (1) Pro", "Nothing Headphone (a)", "CMF Headphone Pro", "CMF Buds", "CMF Buds Pro",
    "CMF Buds Pro 2", "CMF Buds 2", "CMF Buds 2 Plus", "CMF Buds 2a", "CMF Neckband Pro", "CMF Buds Neo", "CMF Clip Pro",
];

// Recorded: a CMF Buds 2.
const BATTERY: &str = "556001074005000102026403643289";
const NOISE_OFF: &str = "5560011e40060001010500020100b62a";
const DELAY_OFF: &str = "5560014140010001025038";
const DELAY_ON: &str = "5560014140010001011039";
const CODEC: &str = "556001294001000100d911";
const PUSH_BATTERY: &str = "55200101e0070000030264036404552d75";
const PUSH_NOISE_LOW: &str = "55200103e0060000010300020300b8a4";
// Recorded: a CMF Headphone Pro.
const PRO_DELAY: &str = "55600141400100ff009199";
const PRO_ERROR: &str = "556006097c0300ff000400717d";
const PRO_DOCK: &str = "55000319e00200000100";
const PRO_ADAPTIVE: &str = "55000303e0060000010400020400";
const PRO_BATTERY: &str = "556001074003000101060f0b8e";

fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    assert_eq!(digits.len() % 2, 0, "{text}");
    digits.chunks(2).map(|p| p[0] << 4 | p[1]).collect()
}

fn crc(bytes: &[u8]) -> [u8; 2] {
    let mut crc = 0xFFFFu16;
    for byte in bytes {
        crc ^= *byte as u16;
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0xA001 } else { crc >> 1 };
        }
    }
    crc.to_le_bytes()
}

/// An answer as newer firmware sends it: the checksum goes over everything.
fn says(command: u16, payload: &[u8]) -> Vec<u8> {
    let mut message = vec![0x55, 0x60, 1, command as u8, (command >> 8) as u8, payload.len() as u8, 0, 9];
    message.extend(payload);
    let sum = crc(&message);
    message.extend(sum);
    message
}

fn known(name: &str) -> Box<dyn Talk> {
    find(name, &[]).unwrap_or_else(|| panic!("{name}"))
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
    u16::from_le_bytes([message[3], message[4]])
}

/// Asserts that this is a message TermiPlay may send, and is well formed.
fn allowed(message: &[u8]) {
    assert_eq!(message[..3], [0x55, 0x60, 1]);
    let (head, sum) = message.split_at(message.len() - 2);
    assert_eq!(crc(head), sum);
    let payload = &head[8..];
    assert_eq!(head[5] as usize | (head[6] as usize) << 8, payload.len());
    let fine = match command(message) {
        0xC007 | 0xC00E | 0xC01E | 0xC01F | 0xC041 | 0xC04E | 0xC050 => payload.is_empty(),
        0xF004 => matches!(payload, [1, 1, 0 | 1]),
        0xF00F => matches!(payload, [1, 1..=5 | 7, 0]),
        0xF010 => matches!(payload, [0..=5, 0]),
        0xF01D => matches!(payload, [0..=7, 0]),
        0xF040 => matches!(payload, [1 | 2]),
        0xF051 => matches!(payload, [0 | 1, 0..=10]),
        _ => false,
    };
    assert!(fine, "not allowed: {message:02x?}");
}

/// Everything the earphones of this name can answer.
fn answers() -> Vec<Vec<u8>> {
    vec![
        hex(BATTERY), hex(NOISE_OFF), hex(DELAY_OFF), says(0x401F, &[0]), says(0x4050, &[3, 0]), says(0x404E, &[1, 4]), says(0x400E, &[1, 1, 1]),
    ]
}

fn talked(name: &str) -> (Box<dyn Talk>, State) {
    let (mut talk, mut state) = (known(name), State::default());
    talk.hello();
    for answer in answers() {
        talk.read(&answer, &mut state);
    }
    (talk, state)
}

#[test]
fn only_their_own_names_are_claimed() {
    for name in NAMES {
        assert!(find(name, &[]).is_some(), "{name}");
        assert!(find(&name.to_uppercase(), &[SERVICE]).is_some(), "{name}");
    }
    for name in [
        "Nothing Phone (2)", "CMF Phone 1", "CMF Watch Pro", "CMF Watch Pro 2", "Nothing", "Ear", "Buds Pro", "Buds Pro 2", "Buds 2", "Headphone (1)", "Nothing Ear (9)",
        "Galaxy Buds2 Pro", "OnePlus Buds 3", "", "ear (2) of somebody", "CMF Speaker S",
    ] {
        assert!(find(name, &[]).is_none(), "{name}");
    }
    // With their own service a name without the brand is enough, but a phone or a watch still isn't.
    assert!(find("Buds Pro", &[SERVICE]).is_some());
    assert!(find("Headphone (1)", &[SERVICE]).is_some());
    for name in ["Nothing Phone (2)", "CMF Watch Pro 2", "CMF Speaker S", "Living room", "Nothing Gear", "Nothing Bear (2)", "CMF Clipper", "Nothingness Ear"] {
        assert!(find(name, &[SERVICE]).is_none(), "{name}");
    }
    assert!(find("Buds Pro", &[0x1101]).is_none());
}

#[test]
fn unknown_models_are_only_asked_for_their_battery() {
    let mut talk = find("Nothing Ear (9)", &[SERVICE]).expect("their own service");
    let mut state = State::default();
    for sent in [talk.hello(), talk.ask()] {
        assert_eq!(sent.iter().map(|m| command(m)).collect::<Vec<_>>(), [0xC007]);
    }
    for answer in answers() {
        assert!(talk.read(&answer, &mut state).is_empty());
    }
    assert_eq!((state.left, state.model, state.controls), (full(100), None, vec![]));
}

#[test]
fn the_documented_requests() {
    assert_eq!(frame(0xC007, 1, &[]), hex("55600107c0000001acdf"));
    assert_eq!(frame(0xC01E, 1, &[]), hex("5560011ec0000001b11d"));
    assert_eq!(frame(0xC041, 1, &[]), hex("55600141c00000012510"));
    // Recorded from the maker's own app, on Ear (2) and others.
    assert_eq!(frame(0xF004, 0x25, &[1, 1, 0]), hex("55600104f0030025010100b294"));
    assert_eq!(frame(0xF004, 0x26, &[1, 1, 1]), hex("55600104f00300260101017310"));
    assert_eq!(frame(0xF040, 0x34, &[1]), hex("55600140f0010034014762"));
    assert_eq!(frame(0xF01D, 0x14, &[2, 0]), hex("5560011df00200140200ebcd"));
    assert_eq!(frame(0xF051, 0x70, &[1, 4]), hex("55600151f0020070010426e5"));
}

#[test]
fn hello_asks_what_the_model_has() {
    let asked = |name| known(name).hello().iter().map(|m| command(m)).collect::<Vec<_>>();
    assert_eq!(asked("CMF Buds Pro 2"), [0xC007, 0xC01E, 0xC050, 0xC04E, 0xC041, 0xC00E]);
    assert_eq!(asked("Ear (2)"), [0xC007, 0xC01E, 0xC01F, 0xC041, 0xC00E]);
    assert_eq!(asked("Nothing Ear (open)"), [0xC007, 0xC041]);
    assert_eq!(known("Ear (2)").services(), [SERVICE]);
}

#[test]
fn recorded_from_cmf_buds_2() {
    let (mut talk, mut state) = (known("CMF Buds 2"), State::default());
    // All at once, as they came.
    let all: Vec<u8> = [BATTERY, NOISE_OFF, DELAY_OFF, CODEC].iter().flat_map(|m| hex(m)).collect();
    assert!(talk.read(&all, &mut state).is_empty());
    assert_eq!(state.model.as_deref(), Some("CMF Buds 2"));
    assert_eq!((state.left, state.right, state.case, state.whole), (full(100), full(100), None, None));
    assert_eq!(choices(&state, What::Noise), ["Off", "Noise cancelling", "Transparency"]);
    assert_eq!(choices(&state, What::Strength), ["Low", "Medium", "High", "Adaptive"]);
    assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some("Off"), Some("High")));
    assert_eq!(now(&state, What::LowDelay), Some("Off"));
    assert!(choices(&state, What::Tone).is_empty(), "the equalizer hasn't answered");

    talk.read(&hex(PUSH_BATTERY), &mut state);
    assert_eq!(state.case, full(85));
    talk.read(&hex(PUSH_NOISE_LOW), &mut state);
    assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some("Noise cancelling"), Some("Low")));
    talk.read(&hex(DELAY_ON), &mut state);
    assert_eq!(now(&state, What::LowDelay), Some("On"));
    // The closed case isn't in the answer: what it said last stays.
    talk.read(&hex(BATTERY), &mut state);
    assert_eq!(state.case, full(85));
    assert_eq!(state.worn, None, "no source says how they tell it");
}

#[test]
fn recorded_from_cmf_headphone_pro() {
    let (mut talk, mut state) = (known("CMF Headphone Pro"), State::default());
    let all: Vec<u8> = [PRO_DELAY, PRO_ERROR, PRO_DOCK, PRO_ADAPTIVE, PRO_BATTERY].iter().flat_map(|m| hex(m)).collect();
    talk.read(&all, &mut state);
    assert_eq!((state.whole, state.left, state.right), (full(15), None, None));
    assert_eq!((now(&state, What::Noise), now(&state, What::Strength)), (Some("Noise cancelling"), Some("Adaptive")));
    assert_eq!(now(&state, What::LowDelay), Some("Off"));
}

#[test]
fn older_firmware_sums_up_only_the_contents() {
    // Recorded, in Gadgetbridge's tests: listening mode "classical", and bass off at level 1.
    let (mode, bass) = (hex("5560015040010006057f43"), hex("5560014e4002001b00028071"));
    let (mut talk, mut state) = (starting_at("CMF Buds 2a", 6 - 2), State::default());
    talk.read(&mode, &mut state);
    assert!(state.controls.is_empty(), "nobody asked yet, so the unprotected header is not believed");
    let asked = talk.ask();
    assert!(asked.contains(&frame(0xC050, 6, &[])), "{asked:02x?}");
    talk.read(&mode, &mut state);
    assert_eq!(now(&state, What::Tone), Some("Classical"));
    let mut talk = starting_at("CMF Buds 2a", 0x1B - 3);
    talk.ask();
    talk.read(&bass, &mut state);
    assert_eq!(now(&state, What::Bass), Some("Off"));
    // Flipped bits in the header or anywhere else change nothing.
    for bit in 0..mode.len() * 8 {
        let (mut talk, mut state) = (starting_at("CMF Buds 2a", 4), State::default());
        talk.ask();
        let mut broken = mode.clone();
        broken[bit / 8] ^= 1 << (bit % 8);
        talk.read(&broken, &mut state);
        assert!(state.controls.is_empty() || now(&state, What::Tone) == Some("Classical"), "bit {bit}: {state:?}");
    }
}

#[test]
fn left_and_right_charging_and_unknown() {
    let (mut talk, mut state) = (known("Ear (2)"), State::default());
    talk.read(&says(0x4007, &[3, 2, 0x85, 3, 60, 4, 0xE4]), &mut state);
    assert_eq!(state.left, Some(Charge { percent: 5, charging: true }));
    assert_eq!(state.right, full(60));
    assert_eq!(state.case, Some(Charge { percent: 100, charging: true }));
    for wrong in [0xFF, 0x7F, 101, 101 | 0x80] {
        talk.read(&says(0x4007, &[2, 2, wrong, 3, 60]), &mut state);
        assert_eq!((state.left, state.right), (None, full(60)), "{wrong}");
    }
    // The answer names everything that is there, except the closed case; what is pushed may be a part of it.
    talk.read(&says(0x4007, &[3, 2, 50, 3, 60, 4, 70]), &mut state);
    talk.read(&says(0x4007, &[1, 2, 51]), &mut state);
    assert_eq!((state.left, state.right, state.case), (full(51), None, full(70)));
    talk.read(&says(0xE001, &[1, 3, 61]), &mut state);
    assert_eq!((state.left, state.right, state.case), (full(51), full(61), full(70)));
    talk.read(&says(0x4007, &[2, 3, 62, 4, 0xFF]), &mut state);
    assert_eq!((state.left, state.right, state.case), (None, full(62), None));
    // A count that isn't true: nothing of it is believed.
    let before = state.clone();
    for lie in [vec![], vec![0], vec![3, 2, 50], vec![1, 2, 50, 3, 50], vec![255, 2, 50]] {
        talk.read(&says(0x4007, &lie), &mut state);
        assert_eq!(state, before, "{lie:?}");
    }
}

#[test]
fn every_cut_and_every_flipped_bit() {
    for name in ["CMF Buds 2", "CMF Headphone Pro"] {
        for text in [BATTERY, NOISE_OFF, DELAY_OFF, DELAY_ON, PUSH_BATTERY, PUSH_NOISE_LOW, PRO_BATTERY, PRO_DELAY] {
            let message = hex(text);
            let (mut talk, mut right) = (known(name), State::default());
            talk.read(&message, &mut right);
            for cut in 0..message.len() {
                let (mut talk, mut state) = (known(name), State::default());
                talk.read(&message[..cut], &mut state);
                assert_eq!(state, State::default(), "{text} cut at {cut}");
                talk.read(&message[cut..], &mut state);
                assert_eq!(state, right, "{text} in two pieces at {cut}");
            }
            for bit in 0..message.len() * 8 {
                let mut broken = message.clone();
                broken[bit / 8] ^= 1 << (bit % 8);
                let (mut talk, mut state) = (known(name), State::default());
                talk.read(&broken, &mut state);
                assert!(state == State::default() || state == right, "{text} bit {bit}: {state:?}");
                // And the next good ones are understood again: a broken length may swallow some.
                for _ in 0..60 {
                    talk.read(&message, &mut state);
                }
                assert_eq!(state, right, "{text} after bit {bit}");
            }
        }
    }
}

#[test]
fn rubbish_does_no_harm() {
    let mut seed = 0x2545F491u32;
    let mut rubbish: Vec<u8> = (0..100_000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            if seed % 11 == 0 { 0x55 } else { (seed >> 8) as u8 }
        })
        .collect();
    for name in NAMES {
        for bytes in [&rubbish[..], &[0x55; 100_000], &[0xFF; 20_000], &[0; 20_000]] {
            let (mut talk, mut state) = (known(name), State::default());
            talk.read(bytes, &mut state).iter().for_each(|m| allowed(m));
            for charge in [state.left, state.right, state.case, state.whole].into_iter().flatten() {
                assert!(charge.percent <= 100);
            }
            for control in &state.controls {
                assert!(control.now.is_none_or(|n| n < control.choices.len()));
            }
            for _ in 0..60 {
                talk.read(&hex(PUSH_BATTERY), &mut state);
            }
            assert_eq!(state.left, full(100), "{name}");
        }
    }
    // Byte by byte, with a real one in the middle.
    rubbish.truncate(3000);
    rubbish.extend(vec![0; 600]);
    rubbish.extend(hex(BATTERY));
    let (mut talk, mut state) = (known("CMF Buds 2"), State::default());
    for byte in rubbish {
        talk.read(&[byte], &mut state);
    }
    assert_eq!(state.left, full(100));
}

#[test]
fn answers_with_contents_nobody_knows_are_left_alone() {
    let (mut talk, mut state) = talked("CMF Buds Pro 2");
    let before = state.clone();
    for strange in [
        says(0x401E, &[]), says(0x401E, &[1, 1]), says(0x401E, &[9, 1, 0]), says(0x4041, &[7]), says(0x4041, &[]), says(0x404E, &[1]),
        says(0x404E, &[1, 11]), says(0x404E, &[9, 4]), says(0x400E, &[1, 2, 0]), says(0x400E, &[1, 1, 9]), says(0x4050, &[]),
        says(0x401F, &[1]), says(0x4006, b"a serial number"),
    ] {
        talk.read(&strange, &mut state);
        assert_eq!(state, before, "{strange:02x?}");
    }
    // An error code in the control field: the contents mean nothing.
    let mut error = vec![0x55, 0x61, 1, 0x41, 0x40, 1, 0, 9, 1];
    error.extend(crc(&error.clone()));
    talk.read(&error, &mut state);
    assert_eq!(state, before);
}

#[test]
fn every_switch_byte_for_byte() {
    // As documented with their checksums (kde-headphones), with the number 1.
    let switch = |answers: &[Vec<u8>], what, choice| {
        let (mut talk, mut state) = (starting_at("Ear (2)", 1), State::default());
        for answer in answers {
            talk.read(answer, &mut state);
        }
        let before = state.clone();
        let sent = talk.set(what, choice, &state);
        assert_eq!(state, before, "nothing is confirmed yet");
        sent
    };
    let noise = [hex(NOISE_OFF)];
    for (what, choice, wanted) in [
        (What::Noise, 0, "5560010ff0030001010500fb17"), (What::Noise, 1, "5560010ff0030001010100f9d7"), (What::Noise, 2, "5560010ff0030001010700fa77"),
        (What::Strength, 0, "5560010ff0030001010300f8b7"), (What::Strength, 1, "5560010ff0030001010200f927"),
        (What::Strength, 2, "5560010ff0030001010100f9d7"), (What::Strength, 3, "5560010ff0030001010400fa87"),
    ] {
        assert_eq!(switch(&noise, what, choice), [hex(wanted), frame(0xC01E, 2, &[])], "{what:?} {choice}");
    }
    let delay = [hex(DELAY_OFF)];
    assert_eq!(switch(&delay, What::LowDelay, 1), [hex("55600140f0010001015032"), frame(0xC041, 2, &[])]);
    assert_eq!(switch(&delay, What::LowDelay, 0), [hex("55600140f0010001021033"), frame(0xC041, 2, &[])]);
    let ear = [says(0x400E, &[1, 1, 1])];
    assert_eq!(switch(&ear, What::InEar, 0), [frame(0xF004, 1, &[1, 1, 0]), frame(0xC00E, 2, &[])]);
    assert_eq!(switch(&ear, What::InEar, 1), [frame(0xF004, 1, &[1, 1, 1]), frame(0xC00E, 2, &[])]);
    let tone = [says(0x401F, &[0])];
    for (choice, id) in [(0, 0), (1, 3), (2, 2), (3, 1)] {
        assert_eq!(switch(&tone, What::Tone, choice), [frame(0xF010, 1, &[id, 0]), frame(0xC01F, 2, &[])]);
    }
}

#[test]
fn noise_cancelling_comes_back_as_strong_as_it_was() {
    let (mut talk, mut state) = (starting_at("CMF Buds 2", 1), State::default());
    talk.read(&hex(PUSH_NOISE_LOW), &mut state);
    talk.read(&says(0x401E, &[1, 7, 0, 2, 3, 0]), &mut state);
    assert_eq!(now(&state, What::Noise), Some("Transparency"));
    assert_eq!(talk.set(What::Noise, 1, &state)[0], frame(0xF00F, 1, &[1, 3, 0]));
}

#[test]
fn an_unknown_noise_mode_does_not_leave_the_old_one() {
    let (mut talk, mut state) = (starting_at("Ear (2)", 1), State::default());
    for command in [0x401E, 0xE003] {
        // 0 and FE are told by some, never sent. The second comes with the strength first.
        for (said, noise) in [(vec![1, 0, 0], Some("Off")), (vec![2, 3, 0, 1, 0xFE, 0], Some("Transparency")), (vec![1, 99, 0], None), (vec![1, 6, 0], None), (vec![1, 0xFF, 0, 2, 3, 0], None)] {
            talk.read(&says(command, &[1, 3, 0]), &mut state);
            assert_eq!(now(&state, What::Noise), Some("Noise cancelling"));
            talk.read(&says(command, &said), &mut state);
            assert_eq!((now(&state, What::Noise), choices(&state, What::Noise).len()), (noise, 3), "{said:02x?}");
            assert_eq!(now(&state, What::Strength), Some("Low"));
        }
    }
}

#[test]
fn listening_modes() {
    let (mut talk, mut state) = (starting_at("CMF Buds Pro 2", 1), State::default());
    talk.read(&says(0x4050, &[3, 0]), &mut state);
    assert_eq!(choices(&state, What::Tone), ["Pop", "Rock", "Electronic", "Vocals", "Classical", "Custom"]);
    assert_eq!(now(&state, What::Tone), Some("Pop"));
    assert_eq!(talk.set(What::Tone, 2, &state), [frame(0xF01D, 1, &[2, 0]), frame(0xC050, 2, &[])]);
    // Dirac has one number on some and another on others: offered once they said it themselves, with that number.
    for id in [0, 7] {
        let (mut talk, mut state) = (starting_at("CMF Buds Pro 2", 1), State::default());
        talk.read(&says(0x4050, &[id]), &mut state);
        assert_eq!(now(&state, What::Tone), Some("Dirac"));
        talk.read(&says(0x4050, &[1]), &mut state);
        assert_eq!((now(&state, What::Tone), choices(&state, What::Tone)[0]), (Some("Rock"), "Dirac"));
        assert_eq!(talk.set(What::Tone, 0, &state)[0], frame(0xF01D, 1, &[id, 0]));
    }
    // The same for the older equalizer's own setting. Only one project calls 6 that, so 6 is not named there.
    let (mut talk, mut state) = (starting_at("Ear (2)", 1), State::default());
    talk.read(&says(0x401F, &[3]), &mut state);
    talk.read(&says(0x401F, &[6]), &mut state);
    assert_eq!((now(&state, What::Tone), choices(&state, What::Tone).len()), (None, 4));
    for id in [5] {
        let (mut talk, mut state) = (starting_at("Ear (2)", 1), State::default());
        talk.read(&says(0x401F, &[id]), &mut state);
        assert_eq!(now(&state, What::Tone), Some("Custom"));
        talk.read(&says(0x401F, &[3]), &mut state);
        assert_eq!(now(&state, What::Tone), Some("More bass"));
        assert_eq!(talk.set(What::Tone, 4, &state)[0], frame(0xF010, 1, &[id, 0]));
    }
}

#[test]
fn bass() {
    let (mut talk, mut state) = (starting_at("Nothing Ear (a)", 1), State::default());
    talk.read(&says(0x404E, &[1, 4]), &mut state);
    assert_eq!(choices(&state, What::Bass), ["Off", "1", "2", "3", "4", "5"]);
    assert_eq!(now(&state, What::Bass), Some("2"));
    assert_eq!(talk.set(What::Bass, 5, &state), [frame(0xF051, 1, &[1, 10]), frame(0xC04E, 2, &[])]);
    assert_eq!(talk.set(What::Bass, 0, &state)[0], frame(0xF051, 3, &[0, 4]), "the level stays for the next time");
    // A level between two: these count differently, so nothing is offered.
    talk.read(&says(0x404E, &[1, 5]), &mut state);
    assert!(choices(&state, What::Bass).is_empty());
    assert!(talk.set(What::Bass, 1, &state).is_empty());

    // CMF Buds Pro 2 and Buds 2 exist with five levels and with three, under one name: only their own level is ever sent.
    let (mut talk, mut state) = (starting_at("CMF Buds Pro 2", 1), State::default());
    talk.read(&says(0x404E, &[0, 5]), &mut state);
    assert_eq!((choices(&state, What::Bass), now(&state, What::Bass)), (vec!["Off", "On"], Some("Off")));
    assert_eq!(talk.set(What::Bass, 1, &state)[0], frame(0xF051, 1, &[1, 5]));
}

#[test]
fn what_a_model_lacks_is_not_offered() {
    let has = |name| talked(name).1.controls.iter().map(|c| c.what).collect::<Vec<_>>();
    use What::*;
    assert_eq!(has("Nothing ear (1)"), [Noise, Strength, Tone, LowDelay, InEar]);
    assert_eq!(has("Ear (stick)"), [Tone, LowDelay, InEar]);
    assert_eq!(has("Nothing Ear (open)"), [LowDelay]);
    assert_eq!(has("CMF Buds"), [Noise, Tone, Bass, LowDelay, InEar]);
    assert_eq!(has("CMF Buds 2a"), [Noise, Tone, Bass, LowDelay]);
    assert_eq!(has("CMF Buds Pro 2"), [Noise, Strength, Tone, Bass, LowDelay, InEar]);
    assert_eq!(choices(&talked("Nothing ear (1)").1, Strength), ["Low", "High"]);
    assert_eq!(choices(&talked("CMF Buds Pro").1, Strength), ["Low", "Medium", "High"]);
}

#[test]
fn nothing_else_is_ever_sent() {
    for name in NAMES {
        let (mut talk, state) = talked(name);
        let mut sent = [talk.hello(), talk.ask()].concat();
        for control in &state.controls {
            for choice in 0..control.choices.len() {
                let messages = talk.set(control.what, choice, &state);
                assert!(!messages.is_empty(), "{name} {:?} {choice}", control.what);
                sent.extend(messages);
            }
            assert!(talk.set(control.what, control.choices.len(), &state).is_empty());
            assert!(talk.set(control.what, usize::MAX, &state).is_empty());
        }
        assert!(talk.set(What::Ambient, 0, &state).is_empty() && talk.set(What::TwoDevices, 0, &state).is_empty());
        // Nothing heard, nothing switched, whatever the page believes.
        let mut fresh = known(name);
        for control in &state.controls {
            assert!(fresh.set(control.what, 0, &State::default()).is_empty());
            let made_up = State { controls: vec![Control { what: control.what, choices: vec!["?"; 300], now: Some(299) }], ..State::default() };
            sent.extend((0..300).flat_map(|choice| fresh.set(control.what, choice, &made_up)));
        }
        sent.iter().for_each(|m| allowed(m));
    }
}
