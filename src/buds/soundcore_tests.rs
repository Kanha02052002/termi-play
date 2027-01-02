use super::*;

/// Recorded from a Space 2 (soundcorebridge, MIT; the address in it is a made-up one).
const SPACE2: &str = "040030312E3539313430323834394434424230373938460100A0828C8CA0A0A08C00001EFF00FFFFFFFFFFFFFFFF00000000000000FFFFFFFFFFFFFFFF00000000060407FF0705005FFF00000132000000010100010100005A000001000100000000FFFFFFFFFF";
/// A Space One Pro (mabel, MIT).
const PRO: &str = "04ff30332e3337333036324442323132433133453937430500 5a8ca0a0968c786478001eff00ffffffffffffffffff000000000000ffffffffffffffffff0000040407030150010100053101010001010100 5a0000010000000000000000";
/// Answers of real earphones, as listed in PairFree; the serial numbers are zeros.
const A40: &str = "01010505000030362e343330362e34333339333630303030303030303030303000000000000000000000000000000000000000000000ff00ffffffffffffffffff00ffffffffffffffffff000000000000ffffffffffffffffff00ffffffffffffffffff0000000e11110100116311661144114405023001000100000f31010001000000ffffffffffffffffffffff";
const P30I: &str = "00010706ffff30312e363530312e363530303030303030303030303030303030fefeb4647d8287968796787800000000000000000000 0affff636fffff4444350251000100ff0031010000010201000000000000000000000000 0000";
const NOTE3I: &str = "01010505010133302e313733302e313730303030303030303030303030303030 1200a0968278645a50507800a0968278645a50507800 ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff 01620154016301540106010607 01000000ffff 01000063003201ffffff";
const Q20I: &str = "020030352e3038000000000000000000000000000000001100968c6e6e8296a0aa787801000000 01fc0100010003040700000000000000000000000000";
const P40I: &str = "01000505ff00ffffffffff30312e373230303030303030303030303030303030302e312e3805000078787878787878787800ffffffffffffffffffff05008a918e8e7b6e66613c3c8a918e8e7b6e66613c3c699686f1008a918e8e7b6e66613c3c8a918e8e7b6e66613c3c00000affff6366ffff4444330251000001ff0000000000ffff0031010100550001020101ffffffffffffffffffff";
const AEROCLIP: &str = "0101090930322e343930322e343900000000000000000000000000000000bdc3ec51be0907666631305555310001010100010200a0968278787878787800010000ff";

fn hex(s: &str) -> Vec<u8> {
    let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    s.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
}

fn from(what: [u8; 2], body: &[u8]) -> Vec<u8> {
    let mut m = message(what, body);
    (m[0], m[1], m[4]) = (9, 0xff, 1);
    let n = m.len() - 1;
    m[n] = sum(&m[..n]);
    m
}

fn with(name: &str, state: &str) -> (Box<dyn Talk>, State) {
    let mut t = find(name, &[]).unwrap();
    let mut s = State::default();
    assert!(t.read(&from(STATE, &hex(state)), &mut s).is_empty());
    (t, s)
}

fn charge(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}

fn now(s: &State, what: What) -> Option<&'static str> {
    let c = s.controls.iter().find(|c| c.what == what)?;
    c.now.map(|n| c.choices[n])
}

fn has(s: &State) -> Vec<What> {
    s.controls.iter().map(|c| c.what).collect()
}

#[test]
fn the_question_and_the_recorded_answer() {
    let mut t = find("soundcore Space 2", &[OWN | 0xd1402]).unwrap();
    assert_eq!(t.services(), [0x0cf12d31_fac3_4553_bd80_d6832e7d1402]);
    assert_eq!(t.hello(), [hex("08EE00000001010A0002")]);
    let mut s = State::default();
    let mut body = hex(SPACE2);
    body[0] = 5;
    let m = from(STATE, &body);
    assert_eq!((m.len(), m[0x70]), (113, 0xc0), "as recorded");
    t.read(&m, &mut s);
    assert_eq!((s.whole, s.left, s.model.as_deref()), (charge(60, false), None, Some("Soundcore Space 2")));
    assert!(s.controls.is_empty(), "it only takes changes after commands nobody knows the meaning of");
}

#[test]
fn what_each_model_says() {
    let (_, s) = with("Soundcore Space One Pro", PRO);
    assert_eq!(s.whole, charge(50, false));
    let (_, s) = with("Soundcore Space A40", A40);
    assert_eq!((s.left, s.right, s.case), (charge(100, false), charge(100, false), charge(15, false)));
    assert_eq!(has(&s), [What::Noise, What::LowDelay, What::TwoDevices]);
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay), now(&s, What::TwoDevices)), (Some("Off"), Some("Off"), Some("Off")));
    let (_, s) = with("soundcore P30i", P30I);
    assert_eq!((s.left, s.right, s.case), (charge(70, false), charge(60, false), None));
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength), now(&s, What::LowDelay)), (Some("Off"), Some("Adaptive"), Some("Off")));
    let (_, s) = with("Soundcore Life Note 3i", NOTE3I);
    assert_eq!((s.left, s.right, s.case), (charge(100, true), charge(100, true), charge(99, false)));
    assert_eq!((now(&s, What::Noise), now(&s, What::Tone)), (Some("Transparency"), None));
    let (_, s) = with("soundcore Q20i", Q20I);
    assert_eq!((s.whole, now(&s, What::Tone), now(&s, What::Noise)), (charge(40, false), Some("Rock"), Some("Transparency")));
    let (_, s) = with("Soundcore AeroClip", AEROCLIP);
    assert_eq!((s.left, s.right, s.case), (charge(100, false), charge(100, false), charge(100, false)));
    // The left one isn't there: its old level is still in the answer.
    let (_, s) = with("Soundcore P40i", P40I);
    assert_eq!((s.left, s.right), (None, charge(100, false)));
}

#[test]
fn left_and_right_and_unknown_levels() {
    let (mut t, mut s) = with("Soundcore Space A40", A40);
    t.read(&from([1, 3], &[1, 4, 0x0f]), &mut s);
    assert_eq!((s.left, s.right), (charge(20, false), charge(80, false)));
    t.read(&from([1, 4], &[0, 1]), &mut s);
    assert_eq!((s.left, s.right), (charge(20, false), charge(80, true)));
    for bad in [6, 100, 127, 128, 254, 255] {
        t.read(&from([1, 3], &[1, 4]), &mut s);
        t.read(&from([1, 4], &[0, 1]), &mut s);
        t.read(&from([1, 3], &[bad, 4]), &mut s);
        assert_eq!((s.left, s.right), (None, charge(80, true)), "{bad}");
        let mut b = hex(A40);
        b[3] = bad;
        b[124] = if bad > 100 { bad } else { 101 };
        t.read(&from(STATE, &b), &mut s);
        assert_eq!((s.left, s.right, s.case), (charge(100, false), None, None), "{bad}");
    }
    assert_eq!((percent(0, (10, 1)), percent(9, (10, 1)), percent(10, (10, 1)), percent(255, (10, 1))), (Some(10), Some(100), None, None));
}

#[test]
fn noise_is_switched_as_recorded() {
    let (mut t, s) = with("Soundcore Space A40", A40);
    assert_eq!(t.set(What::Noise, 1, &s), [message(SET_NOISE, &hex("003001000100"))]);
    assert_eq!(t.set(What::Noise, 0, &s), [message(SET_NOISE, &hex("023001000100"))]);
    assert_eq!(message(SET_NOISE, &hex("003001000100")), hex("08ee00000006811000 003001000100 bf"));
    let (mut t, s) = with("soundcore P30i", P30I);
    assert_eq!(t.set(What::Noise, 0, &s), [message(SET_NOISE, &hex("02510001000000"))]);
    let mut s2 = s.clone();
    t.read(&from([6, 1], &hex("00550001000000")), &mut s2);
    assert_eq!((now(&s2, What::Noise), now(&s2, What::Strength)), (Some("Noise cancelling"), Some("Adaptive")));
    assert_eq!(t.set(What::Strength, 4, &s2), [message(SET_NOISE, &hex("00450000000000"))]);
    assert_eq!(t.set(What::Strength, 1, &s2), [message(SET_NOISE, &hex("00150000000000"))]);
    assert_eq!(t.set(What::Noise, 2, &s2), [message(SET_NOISE, &hex("01150000000000"))], "the strength asked for just before stays");
    let (mut t, s) = with("soundcore Q20i", Q20I);
    let mut s2 = s.clone();
    t.read(&from([6, 1], &hex("010000008dfc")), &mut s2);
    for (choice, sent) in [(1, "0000000001fc"), (0, "0200000001fc"), (2, "0100000001fc")] {
        assert_eq!(t.set(What::Noise, choice, &s2), [message(SET_NOISE, &hex(sent))]);
    }
}

#[test]
fn switches_as_recorded() {
    let (mut t, s) = with("soundcore P30i", P30I);
    assert_eq!(t.set(What::LowDelay, 1, &s), [message([1, 0x87], &[1])]);
    assert_eq!(t.set(What::TwoDevices, 1, &s), [hex("08EE0000000B840B000191")]);
    assert_eq!(t.set(What::TwoDevices, 0, &s), [hex("08EE0000000B840B000090")]);
    // An old version of the P30i has the byte but not the switch.
    let old = P30I.replace("30312e363530312e3635", "30312e353930312e3539");
    assert!(!has(&with("soundcore P30i", &old).1).contains(&What::LowDelay));
    // It asks again after the confirmation, and only then the state changes.
    t.set(What::LowDelay, 1, &s);
    let mut s2 = s.clone();
    assert_eq!(t.read(&from([1, 0x87], &[]), &mut s2), [hex("08EE00000001010A0002")]);
    assert_eq!(s, s2);
}

#[test]
fn tones_as_recorded() {
    let (mut t, s) = with("soundcore Q20i", Q20I);
    let choices = &s.controls.iter().find(|c| c.what == What::Tone).unwrap().choices;
    assert_eq!(choices.len(), 22);
    for (name, body) in [
        ("Signature", "00007878787878787878780078787878787878787800"),
        ("Acoustic", "0100a0828c8ca0a0a08c78007d767b787c7a7c797800"),
        ("Bass Booster", "7e7ea09682787878787878007b7a7878787878787800"),
        ("Bass Reducer", "0300505a6e7878787878780075767878787878787800"),
        ("Classical", "040096966464788c96a078007a7c7477787a797d7800"),
        ("Podcast", "05005a8ca0a0968c78647800747b7a7b797a78757800"),
        ("Deep", "07008c8296968c64504678007a777b797b7676737800"),
        ("Dance", "06008c5a6e828c8c825a78007c7378787a797b737800"),
        ("Flat", "090064646e7878786464780076777778787976767800"),
        ("Hip-Hop", "0a008c966e6e8c6e8c967800797c76767d747b7b7800"),
        ("Jazz", "0b008c8c6464788c96a07800797b7577787a797d7800"),
        ("Latin", "0c0078786464647896aa78007879767776787a7e7800"),
        ("Lounge", "0d006e8ca09678648c827800767a7b7a78747c787800"),
        ("Piano", "0e007896968ca0aa96a07800777b7a787b7c787d7800"),
        ("Pop", "0f006e829696826e645a780077797a7a797777757800"),
        ("Rock", "1100968c6e6e8296a0aa78007a7a7677797a7a7e7800"),
        ("R&B", "1000b48c64648c9696a078007e7976757b7a797d7800"),
        ("Small Speakers", "1200a0968278645a505078007b7a7879767675747800"),
        ("Spoken Word", "13005a64828c8c82785a780076767a797a7879747800"),
        ("Treble Reducer", "1500787878645a50503c780078787976777577717800"),
        ("Treble Booster", "14006464646e828c8ca0780076777777797a787d7800"),
    ] {
        let i = choices.iter().position(|c| *c == name).unwrap();
        assert_eq!(t.set(What::Tone, i, &s), [message(SET_TONE, &hex(body))], "{name}");
    }
    // Two earphones: each curve twice. Only what was recorded from them is offered.
    let (mut t, s) = with("Soundcore Life Note 3i", NOTE3I);
    let c = s.controls.iter().find(|c| c.what == What::Tone).unwrap();
    assert_eq!(c.choices, ["Lounge", "Piano", "R&B", "Spoken Word", "Treble Reducer"]);
    assert_eq!(t.set(What::Tone, 1, &s), [message(SET_TONE, &hex("0e007896968ca0aa96a078007896968ca0aa96a07800777b7a787b7c787d7800777b7a787b7c787d7800"))]);
}

#[test]
fn pieces_several_at_once_cuts_and_flipped_bits() {
    let m = from(STATE, &hex(A40));
    let (_, whole) = with("Soundcore Space A40", A40);
    for cut in 0..m.len() {
        let mut t = find("Soundcore Space A40", &[]).unwrap();
        let mut s = State::default();
        t.read(&m[..cut], &mut s);
        assert_eq!(s, State::default(), "{cut}");
        t.read(&m[cut..], &mut s);
        assert_eq!(s, whole, "{cut}");
    }
    let mut two = hex("00ff0913");
    two.extend(&m);
    two.extend(from([1, 3], &[2, 3, 15]));
    let (mut t, mut s) = (find("Soundcore Space A40", &[]).unwrap(), State::default());
    t.read(&two, &mut s);
    assert_eq!((s.left, s.right), (charge(40, false), charge(60, false)));
    for bit in 0..m.len() * 8 {
        let mut bad = m.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        let (mut t, mut s) = (find("Soundcore Space A40", &[]).unwrap(), State::default());
        t.read(&bad, &mut s);
        assert_eq!(s, State::default(), "bit {bit}");
        // What comes afterwards is understood again, at the latest when the wrong length is used up.
        for _ in 0..8 {
            t.read(&m, &mut s);
        }
        assert_eq!(s, whole, "bit {bit}");
    }
    // A checked message with a cut answer in it changes nothing.
    for n in 0..123 {
        let (mut t, mut s) = (find("Soundcore Space A40", &[]).unwrap(), State::default());
        t.read(&from(STATE, &hex(A40)[..n]), &mut s);
        assert_eq!(s, State::default(), "{n}");
    }
}

fn rubbish(n: usize) -> Vec<u8> {
    let mut x = 88172645463325252u64;
    (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
}

fn engine(m: Model) -> Soundcore {
    Soundcore { model: m, services: Vec::new(), buf: Vec::new(), block: Vec::new(), orders: Vec::new(), wish: None }
}

#[test]
fn rubbish_never_hurts_and_little_is_kept() {
    for m in MODELS {
        let mut t = engine(m);
        let mut s = State::default();
        for c in rubbish(100_000).chunks(777) {
            t.read(c, &mut s);
            assert!(t.buf.len() <= LONGEST);
        }
        t.read(&[9, 0xff].repeat(50_000), &mut s);
        t.read(&rubbish(100_000), &mut s);
        assert!(t.buf.len() <= LONGEST && t.buf.capacity() <= 8192 && s == State::default());
        // Rubbish in a good envelope.
        for n in 0..260 {
            for what in [STATE, [1, 3], [1, 4], [6, 1]] {
                t.read(&from(what, &rubbish(n)), &mut s);
                t.read(&from(what, &vec![0xff; n]), &mut s);
            }
        }
    }
}

#[test]
fn only_known_commands_are_ever_sent() {
    let mut sent = std::collections::BTreeSet::new();
    for m in MODELS {
        for fill in [0, 1] {
            let mut t = engine(m);
            let mut s = State::default();
            let mut body = vec![fill; 250];
            body[6..16].copy_from_slice(b"01.6001.60");
            let mut all = t.hello();
            all.extend(t.read(&from(STATE, &body), &mut s));
            for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
                for choice in 0..30 {
                    all.extend(t.set(what, choice, &s));
                }
            }
            for w in (0..0x2000u16).chain(0xff00..=0xffff) {
                all.extend(t.read(&from(w.to_be_bytes(), &[]), &mut s));
            }
            sent.extend(all.iter().map(|m| [m[5], m[6]]));
        }
    }
    assert_eq!(sent.into_iter().collect::<Vec<_>>(), [STATE, SET_GAME, SET_TONE, SET_NOISE, SET_TWO]);
}

#[test]
fn only_sure_ones_are_found() {
    for name in ["Soundcore Space A40", "soundcore space a40", " Anker Soundcore Q20i "] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for name in ["", "Space A40", "P3", "Tune", "Q30", "Anker", "Soundcore", "Soundcore Motion+", "soundcore Boom 2", "Soundcore Mini 3", "Anker PowerConf", "Soundcore Space A40 of Ann", "JBL Tune"] {
        assert!(find(name, &[]).is_none(), "{name}");
        assert!(find(name, &[SERIAL]).is_none(), "{name}");
    }
    // Renamed, but the service says it. A speaker's number is not asked at all, whatever it is called.
    assert_eq!(find("Ann's", &[SERIAL, OWN | 0xb3936]).unwrap().services(), [OWN | 0xb3936]);
    assert!(find("Soundcore Space A40", &[OWN | 0xb3116]).is_none());
    assert_eq!(find("Soundcore Space A40", &[]).unwrap().services(), [OWN | 0xb3936, SERIAL]);
    assert_eq!(find("Soundcore Liberty 2", &[SERIAL]).unwrap().services(), [SERIAL]);
    assert_eq!(find("x", &[OWN | 0xb394b]).unwrap().services(), [OWN | 0xb394b]);
}

#[test]
fn an_unknown_mode_is_not_the_old_one() {
    let (mut t, mut s) = with("soundcore P30i", P30I);
    t.read(&from([6, 1], &hex("00150000000000")), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength)), (Some("Noise cancelling"), Some("1")));
    t.read(&from([6, 1], &hex("03150000000000")), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::Strength)), (None, Some("1")));
    assert!(t.set(What::Strength, 2, &s).is_empty(), "that would send the unknown mode back");
    assert_eq!(t.set(What::Noise, 0, &s), [message(SET_NOISE, &hex("02150000000000"))]);
    let mut b = hex(P30I);
    (b[73], b[78]) = (7, 9);
    t.read(&from(STATE, &b), &mut s);
    assert_eq!((now(&s, What::TwoDevices), now(&s, What::LowDelay)), (None, None));
    assert_eq!(has(&s).len(), 4);
}

#[test]
fn a_full_answer_clears_what_it_leaves_out() {
    let (mut t, mut s) = with("Soundcore Space A40", A40);
    assert!(s.case.is_some());
    t.read(&from(STATE, &hex(A40)[..124]), &mut s);
    assert_eq!(s.case, None);
    t.read(&from([1, 4], &[1, 1]), &mut s);
    t.read(&from([1, 4], &[9, 1]), &mut s);
    assert_eq!((s.left, s.right), (charge(100, false), charge(100, true)));
    let mut b = hex(A40);
    b[5] = 0xff;
    t.read(&from(STATE, &b), &mut s);
    assert_eq!(s.right, charge(100, false), "not still charging from before");
}

#[test]
fn each_switch_is_read_back_once_and_nothing_else() {
    let (mut t, mut s) = with("Soundcore Space A40", A40);
    let (noise, two) = (from(SET_NOISE, &[]), from(SET_TWO, &[]));
    assert!(t.read(&noise.repeat(50), &mut s).is_empty(), "nobody ordered that");
    t.set(What::Noise, 1, &s);
    t.set(What::TwoDevices, 1, &s);
    for m in [&noise, &two] {
        assert_eq!(t.read(m, &mut s).len(), 1);
        assert!(t.read(m, &mut s).is_empty());
    }
    t.set(What::Noise, 1, &s);
    t.set(What::Noise, 0, &s);
    assert_eq!((t.read(&noise, &mut s).len(), t.read(&noise, &mut s).len(), t.read(&noise, &mut s).len()), (1, 1, 0));
}

#[test]
fn a_refused_order_is_not_sent_again_with_the_next_one() {
    let p30i = || {
        let mut t = engine(model("soundcore P30i", &[]).unwrap().0);
        let mut s = State::default();
        t.read(&from(STATE, &hex(P30I)), &mut s);
        t.set(What::Noise, 1, &s);
        (t, s)
    };
    let off = [message(SET_NOISE, &hex("02310000000000"))];
    let cancelling = [message(SET_NOISE, &hex("00310000000000"))];
    // Right after the other one both are wanted.
    let (mut t, s) = p30i();
    assert_eq!(t.set(What::Strength, 3, &s), cancelling);
    // They say how it is: still off.
    for status in [from(STATE, &hex(P30I)), from([6, 1], &hex("025100010000 00"))] {
        let (mut t, mut s) = p30i();
        t.read(&status, &mut s);
        assert_eq!(t.set(What::Strength, 3, &s), off);
    }
    // They say nothing.
    let (mut t, s) = p30i();
    t.wish.as_mut().expect("wish").1 -= std::time::Duration::from_secs(3);
    assert_eq!(t.set(What::Strength, 3, &s), off);
}

#[test]
fn environment_detection_stays_as_it_is() {
    let (mut t, mut s) = with("soundcore P30i", P30I);
    for (said, sent) in [("00", "00"), ("01", "01"), ("ff", "00")] {
        t.read(&from([6, 1], &hex(&format!("0255000100{said}00"))), &mut s);
        assert_eq!(t.set(What::Noise, 1, &s), [message(SET_NOISE, &hex(&format!("0055000100{sent}00")))]);
    }
}

#[test]
fn a_model_without_a_switch_never_gets_its_order() {
    let choices = vec!["Off", "On"];
    let s = State { controls: [What::LowDelay, What::TwoDevices].map(|what| Control { what, choices: choices.clone(), now: None }).into(), ..Default::default() };
    for m in MODELS {
        let mut t = engine(m);
        assert_eq!((t.set(What::LowDelay, 1, &s).len(), t.set(What::TwoDevices, 1, &s).len()), ((m.game > 0) as usize, (m.two > 0) as usize), "{}", m.names[0]);
    }
}
