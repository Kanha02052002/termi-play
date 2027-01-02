use super::super::{Charge, State, Talk, What};
use super::find;

const ONE: u128 = 0x96cc203e_5068_46ad_b32d_e316f5e069ba;
const TWO: u128 = 0x956c7b26_d49a_4ba8_b03f_b17d393cb6e2;
/// Answers to the first message, recorded from a WH-1000XM4 and (Gadgetbridge) a WH-1000XM5.
const V1: &str = "01007000";
const V2: &str = "0100030000000000";

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

/// A message written independently of the program's own code.
fn frame(kind: u8, number: u8, content: &[u8]) -> Vec<u8> {
    let mut b = vec![kind, number, 0, 0, (content.len() >> 8) as u8, content.len() as u8];
    b.extend(content);
    b.push(b.iter().fold(0, |a: u8, x| a.wrapping_add(*x)));
    let mut m = vec![0x3e];
    for x in b {
        if (0x3c..=0x3e).contains(&x) { m.extend([0x3d, x & 0xef]) } else { m.push(x) }
    }
    m.push(0x3c);
    m
}

/// Kind, number and content, or None.
fn open(m: &[u8]) -> Option<(u8, u8, Vec<u8>)> {
    let mut b = Vec::new();
    let mut it = m[1..m.len() - 1].iter();
    while let Some(x) = it.next() {
        b.push(if *x == 0x3d { it.next()? | 0x10 } else { *x });
    }
    (frame(b[0], b[1], &b[6..b.len() - 1]) == m).then(|| (b[0], b[1], b[6..b.len() - 1].to_vec()))
}

/// Earphones that acknowledge as real ones do and answer from a list of (question, answer).
struct Phones {
    talk: Box<dyn Talk>,
    state: State,
    answers: Vec<(Vec<u8>, Vec<u8>)>,
    /// The number the next new message must have.
    expect: u8,
    /// Everything that was asked or ordered.
    sent: Vec<Vec<u8>>,
}

impl Phones {
    fn new(name: &str, answers: &[(&str, &str)]) -> Phones {
        let answers = answers.iter().map(|(q, a)| (hex(q), hex(a))).collect();
        let mut p = Phones { talk: find(name, &[]).unwrap(), state: State::default(), answers, expect: 0, sent: Vec::new() };
        let out = p.talk.hello();
        p.deliver(out);
        p
    }

    fn deliver(&mut self, mut out: Vec<Vec<u8>>) {
        while !out.is_empty() {
            let mut orders = 0;
            let mut back = Vec::new();
            for m in out {
                let (kind, number, content) = open(&m).unwrap();
                if kind == 1 {
                    continue;
                }
                orders += 1;
                assert_eq!((kind, number), (0x0c, self.expect));
                self.expect = 1 - self.expect;
                back.extend(frame(1, self.expect, &[]));
                if let Some((_, a)) = self.answers.iter().find(|(q, _)| *q == content) {
                    back.extend(frame(0x0c, 0, a));
                }
                self.sent.push(content);
            }
            assert!(orders < 2, "the next one only after the acknowledgement");
            out = if back.is_empty() { Vec::new() } else { self.talk.read(&back, &mut self.state) };
        }
    }

    fn say(&mut self, content: &str) {
        let out = self.talk.read(&frame(0x0c, 1, &hex(content)), &mut self.state);
        assert_eq!(out[0], frame(1, 0, &[]));
        self.deliver(out);
    }

    fn set(&mut self, what: What, choice: usize) -> Vec<String> {
        let n = self.sent.len();
        let out = self.talk.set(what, choice, &self.state);
        self.deliver(out);
        self.sent[n..].iter().map(|m| m.iter().map(|b| format!("{b:02x}")).collect()).collect()
    }

    fn now(&self, what: What) -> Option<usize> {
        self.state.controls.iter().find(|c| c.what == what).unwrap_or_else(|| panic!("no {what:?}")).now
    }
}

fn full(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}

/// Recorded from a WH-1000XM4 with firmware 2.9.0 (xm4-control).
fn xm4() -> Phones {
    Phones::new("WH-1000XM4", &[("0000", V1), ("1000", "11003c00"), ("6602", "670201020001010f"), ("5601", "570100060a0a0a0a0a0a")])
}

/// The battery is recorded from a WF-1000XM5 (SonyBridge); the other answers have its documented layout.
fn xm5() -> Phones {
    Phones::new(
        "WF-1000XM5",
        &[("0000", V2), ("2209", "2309640064006464"), ("220a", "230a64001e"), ("6617", "6717010101000a"), ("5600", "570016060a0a0a0a0a0a")],
    )
}

#[test]
fn first_version_recorded() {
    let p = xm4();
    assert_eq!(p.sent, ["0000", "1000", "6602", "5601"].map(hex));
    assert_eq!((p.state.whole, p.state.left, p.state.right, p.state.case, p.state.worn), (full(60, false), None, None, None, None));
    assert_eq!(p.state.model.as_deref(), Some("Sony WH-1000XM4"));
    assert_eq!((p.now(What::Noise), p.now(What::Ambient), p.now(What::Tone)), (Some(2), Some(14), Some(0)));
    assert_eq!(p.state.controls[0].choices, ["Off", "Noise cancelling", "Ambient"]);
    assert_eq!((p.state.controls[1].choices[0], p.state.controls[1].choices[19], p.state.controls[1].choices.len()), ("1", "20", 20));
    for (content, noise, level) in [
        ("6702010202010000", Some(1), Some(14)), // The level is not said, so the last one stays.
        ("690201020101000f", None, Some(14)),    // Against wind: not one of the choices.
        ("670200020001010f", Some(0), Some(14)),
        ("6902110200010001", Some(2), Some(0)),
    ] {
        let mut p = xm4();
        p.say(content);
        assert_eq!((p.now(What::Noise), p.now(What::Ambient)), (noise, level), "{content}");
    }
}

#[test]
fn second_version_recorded() {
    let mut p = xm5();
    assert_eq!(p.sent, ["0000", "2209", "2201", "220a", "2202", "6617", "5600"].map(hex));
    assert_eq!((p.state.left, p.state.right, p.state.case, p.state.whole), (full(100, false), full(100, false), full(100, false), None));
    assert_eq!((p.now(What::Noise), p.now(What::Ambient), p.now(What::Tone)), (Some(2), Some(9), Some(7)));
    // Recorded while the right one was laid into the case.
    p.say("2309640000006464");
    assert_eq!((p.state.left, p.state.right), (full(100, false), None));
    // Headphones have one battery.
    let p = Phones::new("WH-CH720N", &[("0000", V2), ("2200", "23005a01")]);
    assert_eq!(p.sent, ["0000", "2200", "6617", "5600"].map(hex));
    assert_eq!((p.state.whole, p.state.left, p.state.controls.len()), (full(90, true), None, 0));
}

#[test]
fn left_right_and_case_are_not_mixed_up() {
    let mut p = xm5();
    for sub in ["09", "01"] {
        p.say(&format!("25{sub}0a011400"));
        assert_eq!((p.state.left, p.state.right), (full(10, true), full(20, false)));
        p.say(&format!("25{sub}0a001401"));
        assert_eq!((p.state.left, p.state.right), (full(10, false), full(20, true)));
    }
    p.say("250a1e01");
    assert_eq!((p.state.left, p.state.right, p.state.case), (full(10, false), full(20, true), full(30, true)));
}

#[test]
fn unknown_batteries_stay_unknown() {
    for (value, want) in [("00", None), ("01", full(1, false)), ("64", full(100, false)), ("65", None), ("ff", None)] {
        let mut p = xm5();
        p.say(&format!("2509{value}003200"));
        assert_eq!((p.state.left, p.state.right), (want, full(50, false)));
        p.say(&format!("25093200{value}00"));
        assert_eq!((p.state.left, p.state.right), (full(50, false), want));
        // The case is only heard with an earphone inside: what it said last stays.
        p.say("250a2800");
        p.say(&format!("250a{value}00"));
        assert_eq!(p.state.case, if value == "00" { full(40, false) } else { want });
    }
    let mut p = xm4();
    p.say("1300ff00");
    assert_eq!(p.state.whole, None);
    p.say("13000000");
    assert_eq!(p.state.whole, full(0, false));
}

/// In the first version 0x22 switches the headphones off; in the second it asks for the battery.
#[test]
fn the_versions_are_never_mixed_up() {
    for name in ["WH-1000XM4", "WF-1000XM5", "WH-CH999", "WF-C999"] {
        for answer in ["", "01", "010070", "0100700000", "01000000000000", "010000000000000000", "02007000", V1, V2] {
            let mut p = Phones::new(name, &[("0000", answer)]);
            let out = p.talk.ask();
            p.deliver(out);
            let second = p.sent.iter().any(|m| m[0] == 0x22);
            let first = p.sent.iter().any(|m| m[0] == 0x10);
            assert!(!first || p.sent.iter().all(|m| m[0] != 0x22));
            assert_eq!((first, second), (answer == V1, answer == V2), "{name} {answer}");
            if !first && !second {
                assert!(p.sent.iter().all(|m| m == &[0, 0]));
            }
            // Another answer later changes nothing.
            if first {
                p.say(V2);
                let out = p.talk.ask();
                p.deliver(out);
                assert!(!p.sent.iter().any(|m| m[0] == 0x22));
            }
        }
    }
    // Windows names only one service, and the answer doesn't fit: nothing more is asked.
    for (service, answer) in [(ONE, V2), (TWO, V1)] {
        let mut t = find("WH-1000XM4", &[service]).unwrap();
        t.hello();
        let out = t.read(&[frame(1, 1, &[]), frame(0x0c, 0, &hex(answer))].concat(), &mut State::default());
        assert_eq!(out, [frame(1, 1, &[])]);
    }
}

#[test]
fn every_switch_byte_for_byte() {
    use What::*;
    // The contents are recorded (xm4-control); the frames around them are as in the worked examples of SonyBridge.
    for (what, choice, bytes) in [
        (Noise, 1, "3e0c000000000868021102020100 00943c"),
        (Ambient, 0, "3e0c0000000008680211020001010194 3c"),
        (Tone, 1, "3e0c000000000458011000793c"),
        (Noise, 0, "3e0c000000000868020002000100 0f903c"),
        (Noise, 2, "3e0c0000000008680211020001010fa23c"),
    ] {
        let (mut t, mut s) = (find("WH-1000XM4", &[]).unwrap(), State::default());
        t.hello();
        // Four messages were acknowledged, so this one has the number 0 again.
        for (ack, content) in [(1, V1), (0, "11003c00"), (1, "670201020001010f"), (0, "570100060a0a0a0a0a0a")] {
            t.read(&frame(1, ack, &[]), &mut s);
            t.read(&frame(0x0c, 0, &hex(content)), &mut s);
        }
        assert_eq!(t.set(what, choice, &s), [hex(bytes)], "{what:?} {choice}");
    }
    let mut p = xm4();
    assert_eq!(p.set(Noise, 1), ["6802110202010000", "6602"]);
    assert_eq!(p.set(Tone, 8), ["58011700", "5601"]);
    assert_eq!(p.set(Ambient, 19), ["6802110200010114", "6602"]);

    // Both sources of the second version write these.
    let mut p = xm5();
    assert_eq!(p.set(Noise, 0), ["6817010001000a", "6617"]);
    assert_eq!(p.set(Noise, 1), ["6817010100000a", "6617"]);
    assert_eq!(p.set(Noise, 2), ["6817010101000a", "6617"]);
    assert_eq!(p.set(Ambient, 19), ["68170101010014", "6617"]);
    assert_eq!(p.set(Tone, 7), ["58001600", "5600"]);
    assert_eq!(p.set(Tone, 9), ["5800a000", "5600"]);
    // The focus on voices is kept as it was.
    p.say("69170101010105");
    assert_eq!(p.set(Noise, 2)[0], "68170101010105");
    p.say("69170101000105");
    assert_eq!(p.set(Noise, 0)[0], "68170100000105");
}

#[test]
fn a_switch_counts_when_it_is_read_back() {
    let mut p = xm5();
    p.set(What::Noise, 0);
    assert_eq!(p.now(What::Noise), Some(2)); // These answer that nothing changed.
    p.answers.iter_mut().find(|(q, _)| *q == hex("6617")).unwrap().1 = hex("6717010001000a");
    p.set(What::Noise, 0);
    assert_eq!(p.now(What::Noise), Some(0));
    p.say("59001106141414141414");
    assert_eq!(p.now(What::Tone), Some(2));
    p.say("59003006141414141414");
    assert_eq!(p.now(What::Tone), None);
}

#[test]
fn nothing_to_switch_that_was_not_said() {
    let mut p = xm5();
    for (what, choice) in [(What::Noise, 3), (What::Ambient, 20), (What::Tone, 10), (What::Tone, usize::MAX), (What::InEar, 0), (What::Strength, 0), (What::TwoDevices, 1)] {
        assert!(p.set(what, choice).is_empty());
    }
    // An answer of nothing but zeros isn't "off", and another layout isn't ours.
    for answer in ["67170000000000", "67170102000000", "67170101020000", "67170101000200", "67170101000015", "671701010000"] {
        let mut p = Phones::new("WH-1000XM5", &[("0000", V2), ("6617", answer)]);
        assert!(p.state.controls.is_empty(), "{answer}");
        assert!(p.set(What::Noise, 1).is_empty());
    }
    for answer in ["6702010102010000", "6702010200000005", "6702010203010000", "6702010200010000", "6702030202010000", "6702010202010015"] {
        assert!(Phones::new("WH-1000XM4", &[("0000", V1), ("6602", answer)]).state.controls.is_empty(), "{answer}");
    }
}

/// Models with other languages, or that no source names: only the battery, whatever they answer.
#[test]
fn unknown_models_are_only_asked_for_the_battery() {
    for name in ["WH-1000XM6", "WH-1000XM9", "WF-C999", "LinkBuds Fit"] {
        let p = Phones::new(name, &[("0000", V2), ("6617", "6717010101000a"), ("5600", "570016060a0a0a0a0a0a")]);
        assert!(p.sent[1..].iter().all(|m| m[0] == 0x22), "{name}");
        let mut q = p;
        q.say("6717010101000a");
        assert!(q.state.controls.is_empty());
        let p = Phones::new(name, &[("0000", V1)]);
        let pair = name.starts_with("LinkBuds") || name.starts_with("WF");
        assert_eq!(p.sent, if pair { vec![hex("0000"), hex("1001"), hex("1002")] } else { vec![hex("0000"), hex("1000")] });
    }
    // No source read the equalizer of this one.
    let p = Phones::new("WH-1000XM3", &[("0000", V1)]);
    assert_eq!(p.sent, ["0000", "1000", "6602"].map(hex));
}

/// Gadgetbridge reads 8 bytes from the WF-1000XM4, with one more in the middle. Read as 7, its ambient level would be wrong.
#[test]
fn another_length_is_another_layout() {
    for answer in ["6717010101000112", "67170101010012000000"] {
        let p = Phones::new("WF-1000XM5", &[("0000", V2), ("6617", answer)]);
        assert!(p.state.controls.is_empty(), "{answer}");
    }
    let mut p = Phones::new("WF-1000XM4", &[("0000", V2), ("5600", "570016060a0a0a0a0a0a"), ("6617", "6717010101000a")]);
    assert_eq!(p.sent, ["0000", "2209", "2201", "220a", "2202", "5600"].map(hex));
    p.say("6917010101000a");
    assert_eq!(p.state.controls.iter().map(|c| c.what).collect::<Vec<_>>(), [What::Tone]);
    assert!(p.set(What::Noise, 1).is_empty());
}

#[test]
fn an_unknown_mode_is_not_the_old_one() {
    for content in ["6917010201000a", "6917010102000a", "6917010101020a", "69170101010015", "6917010101000112"] {
        let mut p = xm5();
        p.say(content);
        assert_eq!((p.now(What::Noise), p.now(What::Ambient)), (None, None), "{content}");
    }
    for content in ["690202020001010f", "690201020301010f", "6902010200010115", "690201000001010f", "6902010200010000"] {
        let mut p = xm4();
        p.say(content);
        assert_eq!((p.now(What::Noise), p.now(What::Ambient)), (None, None), "{content}");
    }
    for content in ["5901a0060a0a0a0a0a0a", "59011005aabbccddee"] {
        let mut p = xm4();
        p.say(content);
        assert_eq!(p.now(What::Tone), None, "{content}");
    }
}

/// The page may hand over a state of an earlier connection, or of other headphones.
#[test]
fn a_foreign_state_opens_nothing() {
    let (one, two) = (xm4().state, xm5().state);
    for name in ["WH-1000XM6", "WH-1000XM4", "WF-1000XM5", "WF-1000XM4"] {
        for version in [V1, V2] {
            let mut p = Phones::new(name, &[("0000", version)]);
            for s in [&one, &two] {
                p.state = s.clone();
                for what in [What::Noise, What::Ambient, What::Tone] {
                    assert!(p.set(what, 1).is_empty(), "{name} {what:?}");
                }
            }
        }
    }
    let mut p = xm4();
    p.talk.hello();
    assert!(p.talk.set(What::Noise, 1, &one).is_empty());
}

#[test]
fn batteries_of_earphones_in_the_first_version_and_of_other_cases() {
    let mut p = Phones::new("WF-1000XM3", &[("0000", "01004010"), ("1001", "11010a011400"), ("1002", "11021e01")]);
    assert_eq!(p.sent, ["0000", "1001", "1002"].map(hex));
    assert_eq!((p.state.left, p.state.right, p.state.case, p.state.whole), (full(10, true), full(20, false), full(30, true), None));
    p.say("130100001401");
    assert_eq!((p.state.left, p.state.right), (None, full(20, true)));
    p.say("13020000");
    assert_eq!(p.state.case, full(30, true));
    let p = Phones::new("WF-C999", &[("0000", V2), ("2201", "23010a001401"), ("2202", "23021e00")]);
    assert_eq!((p.state.left, p.state.right, p.state.case), (full(10, false), full(20, true), full(30, false)));
    // Once it is known which question is answered, only that one is asked.
    let mut p = p;
    p.sent.clear();
    let out = p.talk.ask();
    p.deliver(out);
    assert_eq!(p.sent, ["2201", "2202"].map(hex));
}

#[test]
fn no_ambient_level_is_made_up() {
    let mut p = Phones::new("WH-1000XM4", &[("0000", V1), ("6602", "6702010202010000")]);
    assert_eq!((p.now(What::Noise), p.now(What::Ambient)), (Some(1), None));
    assert!(p.set(What::Noise, 2).is_empty());
    assert_eq!(p.set(What::Ambient, 4)[0], "6802110200010005");
    p.say("6902010200010005");
    assert_eq!(p.set(What::Noise, 2)[0], "6802110200010005");
    // In the second version too, and a 0 while cancelling noise doesn't wipe out the level.
    let mut p = Phones::new("WH-1000XM5", &[("0000", V2), ("6617", "67170101000000")]);
    assert!(p.set(What::Noise, 2).is_empty());
    let mut p = xm5();
    p.say("69170101000000");
    assert_eq!(p.now(What::Ambient), Some(9));
    assert_eq!(p.set(What::Noise, 2)[0], "6817010101000a");
}

#[test]
fn quick_switches_are_read_back_and_unasked_news_is_not() {
    let mut p = xm5();
    let mut out = p.talk.set(What::Noise, 0, &p.state);
    out.extend(p.talk.set(What::Tone, 1, &p.state));
    out.extend(p.talk.set(What::Tone, 2, &p.state));
    p.sent.clear();
    p.deliver(out);
    assert_eq!(p.sent, ["6817010001000a", "58001100", "5600", "6617"].map(hex));
    // The same twice, the first already on its way: the last one is read back.
    let mut out = p.talk.set(What::Noise, 1, &p.state);
    out.extend(p.talk.set(What::Noise, 2, &p.state));
    p.sent.clear();
    p.deliver(out);
    assert_eq!(p.sent, ["6817010100000a", "6817010101000a", "6617"].map(hex));
    p.sent.clear();
    for _ in 0..50 {
        p.say("6917010101000a");
    }
    assert!(p.sent.is_empty());
}

#[test]
fn numbers_and_acknowledgements() {
    let mut s = State::default();
    let mut t = find("WH-1000XM4", &[]).unwrap();
    assert_eq!(t.hello(), [hex("3e0c000000000200000e3c")]);
    // Nothing else before the acknowledgement, and not after a wrong one.
    assert_eq!(t.read(&frame(1, 0, &[]), &mut s), Vec::<Vec<u8>>::new());
    assert_eq!(t.read(&frame(0x0c, 1, &hex(V1)), &mut s), [hex("3e010000000000013c")]);
    assert_eq!(t.read(&hex("3e010100000000023c"), &mut s), [frame(0x0c, 1, &[0x10, 0])]);
    // Said twice: acknowledged twice, but not asked twice.
    for _ in 0..2 {
        assert_eq!(t.read(&frame(0x0c, 0, &hex("11003c00")), &mut s), [frame(1, 1, &[])]);
    }
    assert_eq!(t.read(&frame(1, 0, &[]), &mut s), [frame(0x0c, 0, &[0x66, 2])]);
    // The second table is acknowledged too, other kinds and other numbers are not.
    assert_eq!(t.read(&frame(0x0e, 0, &[0x47, 1, 1, 1]), &mut s), [frame(1, 1, &[])]);
    assert!(t.read(&[frame(0x0d, 0, &[1]), frame(0x0c, 2, &[0x11, 0, 9, 0]), frame(2, 0, &[])].concat(), &mut s).is_empty());
    assert_eq!(s.whole, full(60, false));
}

#[test]
fn what_gets_no_acknowledgement_is_repeated_but_no_switch_is() {
    let mut s = State::default();
    let mut t = find("WH-1000XM4", &[]).unwrap();
    let hello = t.hello();
    // Right after connecting the first message is often ignored.
    assert_eq!(t.ask(), hello);
    assert_eq!(t.ask(), hello);
    for (ack, content) in [(1, V1), (0, "11003c00"), (1, "670201020001010f"), (0, "570100060a0a0a0a0a0a")] {
        t.read(&frame(1, ack, &[]), &mut s);
        t.read(&frame(0x0c, 0, &hex(content)), &mut s);
    }
    assert_eq!(t.set(What::Noise, 1, &s), [frame(0x0c, 0, &hex("6802110202010000"))]);
    // Wishes while waiting: only the last of each kind is left.
    for choice in [1, 2, 3] {
        assert!(t.set(What::Tone, choice, &s).is_empty());
    }
    assert_eq!(t.ask(), [frame(0x0c, 0, &hex("58011200"))]);
    let mut asked = Vec::new();
    for n in 0..8 {
        for m in t.read(&frame(1, 1 - n % 2, &[]), &mut s) {
            asked.push(open(&m).unwrap().2);
        }
    }
    asked.sort();
    assert_eq!(asked, ["1000", "5601", "6602"].map(hex));
}

#[test]
fn every_cut_says_nothing_and_the_rest_completes_it() {
    for content in ["13003c01", "1300 3e00", "690201020001010f"] {
        let m = frame(0x0c, 0, &hex(content));
        for cut in 0..m.len() {
            let mut p = xm4();
            p.state = State::default();
            assert!(p.talk.read(&m[..cut], &mut p.state).is_empty());
            assert_eq!(p.state, State::default());
            assert_eq!(p.talk.read(&m[cut..], &mut p.state), [frame(1, 1, &[])]);
            assert_ne!(p.state, State::default());
            // Cut off for good, and the next one follows.
            let mut p = xm4();
            p.talk.read(&m[..cut], &mut p.state);
            p.say("13002a00");
            assert_eq!(p.state.whole, full(42, false));
        }
    }
}

#[test]
fn every_flipped_bit_is_noticed() {
    for (phones, content) in [(xm4 as fn() -> Phones, "13003c01"), (xm4, "690201020001010f"), (xm5, "2309640064006464"), (xm5, "230a64001e"), (xm5, "6717010101000a")] {
        let m = frame(0x0c, 0, &hex(content));
        for bit in 0..m.len() * 8 {
            let mut bad = m.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            let mut p = phones();
            p.state = State::default();
            assert!(p.talk.read(&bad, &mut p.state).is_empty(), "{content} {bit}");
            assert_eq!(p.state, State::default(), "{content} {bit}");
        }
    }
}

#[test]
fn several_at_once_and_rubbish() {
    let mut p = xm4();
    let mut many = vec![0x00, 0x7f, 0x3c, 0x3d];
    many.extend([frame(0x0c, 0, &hex("13000a00")), vec![9, 9], frame(0x0c, 1, &hex("13000b01"))].concat());
    assert_eq!(p.talk.read(&many, &mut p.state), [frame(1, 1, &[]), frame(1, 0, &[])]);
    assert_eq!(p.state.whole, full(11, true));
    let before = p.state.clone();
    let mut x = 7u32;
    for kind in 0..5 {
        let junk: Vec<u8> = (0..100_000)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                [(x >> 24) as u8, 0x3e, 0x3c, 0x3d, 0x00][kind]
            })
            .collect();
        for part in junk.chunks(977) {
            assert!(p.talk.read(part, &mut p.state).is_empty());
        }
        assert_eq!(p.state, before);
        // A start without an end, for ever.
        p.talk.read(&[&[0x3e][..], &vec![1; 100_000]].concat(), &mut p.state);
        assert_eq!(p.state, before);
    }
    p.say("13000c00");
    assert_eq!(p.state.whole, full(12, false));
}

#[test]
fn only_harmless_messages_are_ever_sent() {
    for name in ["WH-1000XM4", "WH-1000XM3", "WF-1000XM5", "WH-CH720N", "WH-1000XM6", "LinkBuds S", "WF-1000XM4", "WH-CH999"] {
        for (version, noise, tone) in [(V1, "670201020001010f", "570100060a0a0a0a0a0a"), (V2, "6717010101000a", "570016060a0a0a0a0a0a")] {
            let mut p = Phones::new(name, &[("0000", version), ("6602", noise), ("6617", noise), ("5600", tone), ("5601", tone)]);
            for command in 2..=255u8 {
                for rest in [&[][..], &[0; 20], &[1; 20], &[2; 20]] {
                    let out = p.talk.read(&frame(0x0c, 0, &[&[command], rest].concat()), &mut p.state);
                    p.deliver(out);
                }
            }
            p.say(noise);
            for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
                for choice in 0..30 {
                    p.set(what, choice);
                }
            }
            let out = p.talk.ask();
            p.deliver(out);
            for m in &p.sent {
                let fine = match (version == V1, &m[..]) {
                    (_, [0, 0]) | (true, [0x10, 0 | 1 | 2] | [0x66, 2] | [0x56, 1]) | (false, [0x22, 0 | 1 | 2 | 9 | 10] | [0x66, 0x17] | [0x56, 0]) => true,
                    (true, [0x68, 2, 0 | 0x11, 2, 0 | 2, 1, 0 | 1, 0..=20]) | (false, [0x68, 0x17, 1, 0 | 1, 0 | 1, 0 | 1, 1..=20]) => true,
                    (true, [0x58, 1, 0 | 0x10..=0x17, 0]) | (false, [0x58, 0, 0 | 0x10..=0x17 | 0xa0, 0]) => true,
                    _ => false,
                };
                assert!(fine, "{name} sent {m:x?}");
            }
        }
    }
}

#[test]
fn whose_earphones() {
    let services = |name: &str, s: &[u128]| find(name, s).map(|t| t.services());
    for name in ["WH-1000XM4", "LE_WH-1000XM5", "Anna's WF-1000XM4", "WF-C500", "LinkBuds S", "LinkBuds", "ULT WEAR", "WH-ULT900N", "WH-CH520", "WF-SP800N", "WF-L900", "wh-xb910n"] {
        assert_eq!(services(name, &[]), Some(vec![ONE, TWO]), "{name}");
    }
    assert_eq!(services("WH-1000XM4", &[TWO, 5]), Some(vec![TWO]));
    assert_eq!(services("WH-1000XM4", &[TWO, ONE]), Some(vec![ONE, TWO]));
    assert_eq!(services("WH-1000XM4", &[5]), Some(vec![ONE, TWO]));
    assert_eq!(services("WI-C100", &[TWO]), Some(vec![TWO]));
    assert_eq!(services("MDR-XB950BT", &[ONE]), Some(vec![ONE]));
    for name in [
        "Xperia 1 V", "BRAVIA 4K", "SRS-XB43", "HT-A7000", "Wireless Controller", "DualSense Wireless Controller", "ULT FIELD 1", "LinkBuds Speaker", "SRS-NB10", "ATH-M50xBT",
        "ATWH-1000", "XWF-1000XM4", "WH-", "MDR-XB950BT", "WI-C100", "Galaxy Buds2 Pro", "", "WF-",
    ] {
        assert!(find(name, &[]).is_none(), "{name}");
    }
    for name in ["Xperia 1 V", "BRAVIA 4K", "SRS-XB43", "HT-A7000", "LinkBuds Speaker", "ULT FIELD 1", ""] {
        assert!(find(name, &[ONE, TWO]).is_none(), "{name}");
    }
}
