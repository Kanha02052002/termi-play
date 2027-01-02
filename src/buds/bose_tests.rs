//! Recorded messages from bosectl (MIT) and bose-rfcomm (CC BY 4.0). Messages put together here are marked so.
use super::super::{Charge, State, Talk, What};
use super::find;

const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;
const IAP: u128 = 0x00000000_deca_fade_deca_deafdecacaff;

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}
fn charge(percent: u8) -> Option<Charge> {
    Some(Charge { percent, charging: false })
}
/// A mode as it comes: number, its word, whether the user made it, whether there is one, and the rest as recorded from
/// QuietComfort Headphones ("Music", 47 bytes).
fn mode_of(n: u8, word: u8, user: u8, there: u8) -> Vec<u8> {
    let mut m = vec![31, 6, 3, 47, n, 0, word, user, there, 0];
    m.resize(4 + 41, 0);
    m.extend([9, 5, 0, 0, 0, 0]);
    m
}

fn mode(n: u8, word: u8) -> Vec<u8> {
    mode_of(n, word, (n > 3) as u8, (word > 0) as u8)
}

/// Headphones that answer the given questions, and refuse the others with "not there".
struct Pair {
    talk: Box<dyn Talk>,
    state: State,
    answers: Vec<(&'static str, Vec<u8>)>,
    sent: Vec<Vec<u8>>,
}

impl Pair {
    fn new(answers: &[(&'static str, &str)]) -> Pair {
        let mut p = Pair { talk: find("Bose QC Headphones", &[SERIAL]).unwrap(), state: State::default(), answers: answers.iter().map(|(q, a)| (*q, hex(a))).collect(), sent: Vec::new() };
        let first = p.talk.hello();
        p.run(first);
        p
    }
    fn run(&mut self, mut out: Vec<Vec<u8>>) {
        for _ in 0..100 {
            assert!(out.len() <= 1, "one question at a time");
            let Some(q) = out.pop() else { return };
            let a = self.answers.iter().find(|(k, _)| hex(k) == q).map_or_else(|| vec![q[0], q[1], 4, 1, 4], |(_, a)| a.clone());
            self.sent.push(q);
            out = self.talk.read(&a, &mut self.state);
        }
        panic!("it never ends");
    }
    fn control(&self, what: What) -> Option<(Vec<&'static str>, Option<usize>)> {
        self.state.controls.iter().find(|c| c.what == what).map(|c| (c.choices.clone(), c.now))
    }
    fn set(&mut self, what: What, n: usize) -> Vec<Vec<u8>> {
        self.talk.set(what, n, &self.state)
    }
    fn read(&mut self, s: &str) -> Vec<Vec<u8>> {
        self.talk.read(&hex(s), &mut self.state)
    }
}

const ULTRA2: &[(&str, &str)] = &[
    ("00 01 01 00", "00 01 03 05 31 2e 32 2e 30"),
    ("00 03 01 00", "00 03 03 03 40 82 01"),
    ("02 02 01 00", "02 02 03 04 50 ff ff 00"),
    ("01 07 01 00", "01 07 03 0c f6 0a 00 00 f6 0a fe 01 f6 0a fa 02"),
    ("01 0a 01 00", "01 0a 03 01 07"),
    ("01 18 01 00", "01 18 03 01 01"),
    ("1f 03 01 00", "1f 03 03 01 00"),
    ("1f 0a 01 00", "1f 0a 03 05 05 00 02 00 01"),
];
const NC700: &[(&str, &str)] = &[
    ("00 01 01 00", "00 01 03 05 31 2e 30 2e 34"),
    ("00 03 01 00", "00 03 03 03 40 24 01"),
    ("02 02 01 00", "02 02 03 04 5a ff ff 00"),
    ("01 05 01 00", "01 05 03 03 0b 00 01"),
    ("01 07 01 00", "01 07 03 0c f6 0a 0a 00 f6 0a 00 01 f6 0a 00 02"),
    ("01 0a 01 00", "01 0a 03 01 03"),
];
const QC35: &[(&str, &str)] = &[
    ("00 01 01 00", "00 01 03 05 31 2e 30 2e 34"),
    ("00 03 01 00", "00 03 03 03 40 0c 02"),
    ("02 02 01 00", "02 02 03 01 46"),
    ("01 06 01 00", "01 06 03 02 01 0b"),
];

fn ultra2() -> Pair {
    let mut p = Pair::new(ULTRA2);
    let all: Vec<u8> = [mode(0, 1), mode(1, 2), mode(2, 0x22), mode(3, 0x24), mode(4, 10), mode(5, 0), mode(6, 0)].concat();
    p.talk.read(&all, &mut p.state);
    p
}

#[test]
fn only_headphones_by_name() {
    for n in ["Bose QC35 II", "LE-Bose QC35 II", "Bose QuietComfort 35", "Bose NC 700 Headphones", "Bose QC Ultra Earbuds", "Bose Sport Earbuds", "Bose SoundSport Free", "Bose Ultra Open Earbuds"] {
        assert!(find(n, &[]).is_some() && find(n, &[IAP, SERIAL]).is_some(), "{n}");
    }
    for n in ["Bose SoundLink Flex", "Bose Color II SoundLink", "Bose Home Speaker 500", "Bose Solo 5", "Bose", "QC35", "Jabra Headphones", "Bosean QC", "My Phone", ""] {
        assert!(find(n, &[SERIAL, IAP]).is_none(), "{n}");
    }
    assert!(find("Bose QC Earbuds", &[IAP]).is_none());
    // The earbuds of 2024 speak another language.
    assert!(find("Bose QuietComfort Earbuds", &[SERIAL, 0x5550f4bf_c9c6_4375_ab7d_8e5bb1173048]).is_none());
    // Never the channel for Apple devices: another brand's headphones switch off when it is used wrongly.
    assert_eq!(find("Bose QC45", &[IAP, SERIAL]).unwrap().services(), [SERIAL]);
}

#[test]
fn battery() {
    assert_eq!(ultra2().state.whole, charge(80));
    assert_eq!(Pair::new(QC35).state.whole, charge(70));
    // Recorded from QC Ultra Earbuds (2nd Gen): right, left, both, case. Here with different numbers, so that no side is swapped.
    let read = |s: &str| {
        let (mut t, mut state) = (find("Bose QC Earbuds", &[]).unwrap(), State::default());
        t.read(&hex(s), &mut state);
        (state.left, state.right, state.case, state.whole)
    };
    assert_eq!(read("02 02 03 10 3c ff ff 01 3c ff ff 02 3c ff ff 04 50 ff ff 03"), (charge(60), charge(60), charge(80), None));
    assert_eq!(read("02 02 03 0c 3d 00 20 01 3b ff ff 02 64 ff ff 03"), (charge(59), charge(61), charge(100), None));
    assert_eq!(read("02 02 03 08 ff ff ff 01 65 ff ff 02"), (None, None, None, None));
    assert_eq!(read("02 02 03 08 3c ff ff 01 3d ff ff 01"), (None, None, None, None));
    assert_eq!(read("02 02 03 05 3c ff ff 01 3d"), (None, None, None, None));
    assert_eq!(read("02 02 03 00"), (None, None, None, None));
    // A refusal isn't a battery.
    assert_eq!(read("02 02 04 01 04"), (None, None, None, None));
}

#[test]
fn modes_and_switches_of_a_new_model() {
    let mut p = ultra2();
    assert_eq!(p.state.model.as_deref(), Some("Bose QC Ultra Headphones (2nd Gen)"));
    assert_eq!(p.control(What::Noise), Some((vec!["Quiet", "Aware", "Immersion", "Cinema", "Home"], Some(0))));
    assert_eq!(p.control(What::Strength).unwrap().1, Some(5));
    let bass = p.control(What::Bass).unwrap();
    assert_eq!((bass.0[0], bass.0[10], bass.0[20], bass.1), ("-10", "0", "+10", Some(10)));
    assert_eq!(p.control(What::TwoDevices), Some((vec!["Off", "On"], Some(1))));
    assert_eq!(p.control(What::InEar), Some((vec!["Off", "On"], Some(1))));
    assert_eq!(p.state.controls.len(), 5);

    assert_eq!(p.set(What::Strength, 8), [hex("1f 0a 02 05 02 00 02 00 01")]);
    assert_eq!(p.control(What::Strength).unwrap().1, Some(5), "only when they confirm it");
    p.talk.read(&hex("1f 0a 03 05 02 00 02 00 01"), &mut p.state);
    assert_eq!(p.control(What::Strength).unwrap().1, Some(8));
    assert_eq!(p.set(What::Bass, 0), [hex("01 07 02 02 f6 00")]);
    assert_eq!(p.set(What::Bass, 20), [hex("01 07 02 02 0a 00")]);
    assert_eq!(p.set(What::TwoDevices, 0), [hex("01 0a 02 01 00")]);
    p.talk.read(&hex("01 0a 03 01 06"), &mut p.state);
    assert_eq!(p.control(What::TwoDevices).unwrap().1, Some(0));
    assert_eq!(p.set(What::InEar, 0), [hex("01 18 02 01 00")]);
    assert_eq!(p.set(What::Noise, 1), [hex("1f 03 05 02 01 00")]);
    assert_eq!(p.control(What::Noise).unwrap().1, Some(0));
    p.talk.read(&hex("1f 03 06 01 01"), &mut p.state);
    assert_eq!(p.control(What::Noise).unwrap().1, Some(1));
    // The strength belonged to the mode before, and is written together with that mode's sound.
    assert_eq!(p.control(What::Strength), None);
    assert!(p.set(What::Strength, 3).is_empty());
}

#[test]
fn a_refused_switch_changes_nothing_and_is_read_back() {
    for (what, n, refusal, question) in [
        (What::Strength, 8, "1f 0a 04 01 05", "1f 0a 01 00"),
        (What::Bass, 0, "01 07 04 01 06", "01 07 01 00"),
        (What::InEar, 0, "01 18 04 01 06", "01 18 01 00"),
        (What::TwoDevices, 0, "01 0a 04 01 06", "01 0a 01 00"),
        (What::Noise, 1, "1f 03 04 01 08", "1f 03 01 00"),
    ] {
        let mut p = ultra2();
        let before = p.state.clone();
        assert_eq!(p.set(what, n).len(), 1);
        assert_eq!(p.read(refusal), [hex(question)]);
        assert_eq!(p.state, before);
        assert!(!p.set(What::Strength, 8).is_empty(), "still the same mode");
    }
}

#[test]
fn a_switch_is_read_back() {
    let mut p = ultra2();
    p.set(What::Bass, 0);
    assert_eq!(p.read("01 07 03 0c f6 0a f6 00 f6 0a fe 01 f6 0a fa 02"), [hex("01 07 01 00")]);
    // QuietComfort Headphones only say that they are at it.
    let mut p = ultra2();
    assert_eq!(p.set(What::Noise, 1), [hex("1f 03 05 02 01 00")]);
    assert!(p.set(What::Strength, 3).is_empty(), "that would write the sound of the mode before");
    assert_eq!(p.read("1f 03 07 00"), [hex("1f 03 01 00")]);
    assert_eq!(p.read("1f 03 03 01 01"), [hex("1f 0a 01 00")]);
    assert_eq!(p.control(What::Noise).unwrap().1, Some(1));
    p.read("1f 0a 03 05 0a 00 00 00 01");
    assert_eq!(p.control(What::Strength).unwrap().1, Some(0));
}

#[test]
fn what_is_refused_or_not_understood_is_not_known_any_more() {
    for (what, m) in [
        (What::Strength, "1f 0a 04 01 04"), (What::Strength, "1f 0a 03 02 03 00"), (What::Bass, "01 07 04 01 04"), (What::Bass, "01 07 03 03 f6 0a 00"),
        (What::InEar, "01 18 04 01 04"), (What::InEar, "01 18 03 01 07"), (What::TwoDevices, "01 0a 04 01 04"), (What::TwoDevices, "01 0a 03 00"),
    ] {
        let mut p = ultra2();
        assert!(p.control(what).is_some());
        p.read(m);
        assert_eq!(p.control(what), None, "{m}");
    }
    for m in ["1f 03 04 01 04", "1f 03 03 00"] {
        let mut p = ultra2();
        p.read(m);
        assert_eq!((p.control(What::Noise).unwrap().1, p.control(What::Strength)), (None, None));
    }
    for m in ["01 05 04 01 04", "01 05 03 03 0b 28 01"] {
        let mut p = Pair::new(NC700);
        p.read(m);
        assert_eq!((p.control(What::Noise), p.control(What::Strength)), (None, None));
    }
    let mut p = Pair::new(QC35);
    p.read("01 06 04 01 04");
    assert_eq!(p.control(What::Noise), None);
}

#[test]
fn a_battery_goes_when_it_is_no_longer_told() {
    let three = "02 02 03 0c 3d ff ff 01 3b ff ff 02 64 ff ff 03";
    for (m, want) in [("02 02 03 04 3c ff ff 01", (None, charge(60), None, None)), ("02 02 03 01 32", (None, None, None, charge(50))), ("02 02 04 01 04", (None, None, None, None)), ("02 02 03 03 32 32 32", (None, None, None, None))] {
        let (mut t, mut s) = (find("Bose QC Earbuds", &[]).unwrap(), State::default());
        t.read(&hex(three), &mut s);
        t.read(&hex(m), &mut s);
        assert_eq!((s.left, s.right, s.case, s.whole), want, "{m}");
    }
}

#[test]
fn modes_the_user_made() {
    let mut p = Pair::new(ULTRA2);
    let all = [mode_of(0, 1, 0, 0), mode_of(4, 10, 1, 1), mode_of(5, 10, 1, 1), mode_of(6, 0, 1, 1), mode_of(7, 0, 1, 0), mode_of(8, 0, 1, 1)].concat();
    p.talk.read(&all, &mut p.state);
    assert_eq!(p.control(What::Noise).unwrap().0, ["Quiet", "Home", "Home 2", "Own mode", "Own mode 2"]);
    assert_eq!(p.set(What::Noise, 2), [hex("1f 03 05 02 05 00")]);
    // Nobody has looked what happens to a stored mode when its strength is changed.
    p.read("1f 03 06 01 05");
    p.read("1f 0a 03 05 05 00 02 00 01");
    assert_eq!(p.control(What::Strength), None);
    assert!(p.set(What::Strength, 3).is_empty());
}

#[test]
fn strength_hides_when_it_has_no_effect() {
    // Wind block on, automatic, or noise cancelling off.
    for m in ["1f 0a 03 05 05 00 02 01 01", "1f 0a 03 05 05 01 00 00 01", "1f 0a 03 05 05 00 00 00 00", "1f 0a 03 05 0b 00 00 00 01"] {
        let mut p = ultra2();
        p.talk.read(&hex(m), &mut p.state);
        assert_eq!(p.control(What::Strength), None);
        assert!(p.set(What::Strength, 1).is_empty());
    }
}

#[test]
fn noise_cancelling_headphones_700() {
    let mut p = Pair::new(NC700);
    assert_eq!(p.control(What::Noise), Some((vec!["Noise cancelling", "Off"], Some(0))));
    assert_eq!(p.control(What::Strength).unwrap().1, Some(10));
    assert_eq!(p.control(What::TwoDevices), None, "it can't be turned off there");
    assert!(p.set(What::TwoDevices, 0).is_empty());
    // It doesn't answer a write, so it is asked at once.
    assert_eq!(p.set(What::Strength, 7), [hex("01 05 02 02 03 01"), hex("01 05 01 00")]);
    assert_eq!(p.set(What::Noise, 1), [hex("01 05 02 02 00 00"), hex("01 05 01 00")]);
    assert_eq!(p.set(What::Bass, 0), [hex("01 07 02 02 f6 00"), hex("01 07 01 00")]);
    p.talk.read(&hex("01 05 03 03 0b 00 00"), &mut p.state);
    assert_eq!((p.control(What::Noise).unwrap().1, p.control(What::Strength)), (Some(1), None));
    assert!(p.set(What::Strength, 7).is_empty());
    p.talk.read(&hex("01 05 03 03 0b 04 00"), &mut p.state);
    // Recorded by bosectl: the first one turns it on with a stored strength, the second one brings back the user's.
    assert_eq!(p.set(What::Noise, 0), [hex("01 05 02 02 04 01"), hex("01 05 02 02 04 01"), hex("01 05 01 00")]);
    // Should it refuse, that is the write's, and the question still waits.
    let before = p.state.clone();
    assert!(p.read("01 05 04 01 06").is_empty());
    assert_eq!(p.state, before);
    p.read("01 05 03 03 0b 04 01");
    assert_eq!(p.control(What::Strength).unwrap().1, Some(6));
    assert_eq!(p.set(What::Noise, 0), [hex("01 05 02 02 04 01"), hex("01 05 01 00")], "it is on already");
    // It has no modes, and is never asked for them.
    assert!(p.sent.iter().all(|m| m[0] != 31));
}

#[test]
fn qc35() {
    let mut p = Pair::new(QC35);
    assert_eq!(p.state.model.as_deref(), Some("Bose QuietComfort 35"));
    assert_eq!(p.sent[0], hex("00 01 01 00"), "it answers nothing before this");
    assert_eq!(p.control(What::Noise), Some((vec!["High", "Low", "Off"], Some(0))));
    for (n, wire, reply) in [(0, "01 06 02 01 01", "01 06 03 02 01 0b"), (1, "01 06 02 01 03", "01 06 03 02 03 0b"), (2, "01 06 02 01 00", "01 06 03 02 00 0b")] {
        assert_eq!(p.set(What::Noise, n), [hex(wire)]);
        p.talk.read(&hex(reply), &mut p.state);
        assert_eq!(p.control(What::Noise).unwrap().1, Some(n));
    }
    // "Wind" isn't offered, so it isn't shown as another one.
    p.talk.read(&hex("01 06 03 02 02 0b"), &mut p.state);
    assert_eq!(p.control(What::Noise).unwrap().1, None);
}

#[test]
fn an_unknown_model_is_asked_for_its_battery_only() {
    // A SoundLink Flex, and something that doesn't tell what it is.
    for id in ["00 03 03 03 bc 59 01", "00 03 04 01 04"] {
        let mut a: Vec<(&str, &str)> = ULTRA2.to_vec();
        a[1].1 = id;
        let mut p = Pair::new(&a);
        let again = p.talk.ask();
        p.run(again);
        assert!(p.sent.iter().all(|m| ["00 01 01 00", "00 03 01 00", "02 02 01 00"].iter().any(|k| hex(k) == *m)), "{:x?}", p.sent);
        assert_eq!((p.state.whole, p.state.controls.len(), &p.state.model), (charge(80), 0, &None));
        p.talk.read(&hex("01 0a 03 01 07 1f 03 03 01 00"), &mut p.state);
        assert!(p.state.controls.is_empty() && p.set(What::TwoDevices, 0).is_empty());
    }
}

#[test]
fn a_question_without_an_answer_doesn_t_hold_up_the_others() {
    let (mut t, mut state) = (find("Bose QC45", &[]).unwrap(), State::default());
    t.hello();
    t.read(&hex("00 01 03 01 31"), &mut state);
    let mut out = t.read(&hex("00 03 03 03 40 39 01"), &mut state);
    // Bass and modes are never answered.
    let mut heard = Vec::new();
    for _ in 0..12 {
        while let Some(q) = out.pop() {
            heard.push((q[0], q[1]));
            if q[0] == 31 || q[1] == 7 {
                break;
            }
            out = t.read(&[q[0], q[1], 4, 1, 4], &mut state);
        }
        out = t.ask();
    }
    for all in [(2, 2), (1, 7), (1, 10), (1, 24), (31, 3), (31, 10), (31, 1)] {
        assert!(heard.contains(&all), "{all:?}");
    }
}

/// Every number of a function, with how it is used, that may ever be sent.
const ALLOWED: [(u8, u8, u8); 18] = [
    (0, 1, 1), (0, 3, 1), (2, 2, 1), (1, 5, 1), (1, 6, 1), (1, 7, 1), (1, 10, 1), (1, 24, 1), (31, 3, 1), (31, 10, 1),
    (31, 1, 5), (31, 3, 5), (1, 5, 2), (1, 6, 2), (1, 7, 2), (1, 10, 2), (1, 24, 2), (31, 10, 2),
];

fn allowed(all: &[Vec<u8>]) {
    for m in all {
        assert!(ALLOWED.contains(&(m[0], m[1], m[2])) && m.len() == 4 + m[3] as usize, "{m:x?}");
    }
}

#[test]
fn nothing_else_is_ever_sent() {
    let mut x = 7u32;
    let mut random = move || { x = x.wrapping_mul(1664525).wrapping_add(1013904223); x >> 16 };
    for id in [0x400cu16, 0x4020, 0x4024, 0x402f, 0x4039, 0x4062, 0x4064, 0x4066, 0x4068, 0x4072, 0x4075, 0x4082, 0x1234] {
        let (mut t, mut state) = (find("Bose QC", &[]).unwrap(), State::default());
        allowed(&t.hello());
        allowed(&t.read(&[0, 1, 3, 0, 0, 3, 3, 3, (id >> 8) as u8, id as u8, 1], &mut state));
        for _ in 0..3000 {
            let r = random();
            let (block, function) = [(1, 5), (1, 6), (1, 7), (1, 10), (1, 24), (31, 1), (31, 3), (31, 6), (31, 10), (2, 2), (r as u8, 3)][r as usize % 11];
            let n = [0, 1, 3, 5, 12, 47][random() as usize % 6];
            let mut m = vec![block, function, (random() % 8) as u8, n];
            m.extend((0..n).map(|_| (random() % 13) as u8));
            allowed(&t.read(&m, &mut state));
            for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
                allowed(&t.set(what, random() as usize % 24, &state));
            }
            if random() % 50 == 0 {
                allowed(&t.ask());
            }
            assert!(state.controls.iter().all(|c| c.now.is_none_or(|n| n < c.choices.len()) && c.choices.len() <= 21));
        }
    }
}

#[test]
fn cuts_pieces_flips_and_rubbish() {
    let all = [hex("00 01 03 00 00 03 03 03 40 82 01 02 02 03 04 50 ff ff 00 01 07 03 0c f6 0a 05 00 f6 0a fe 01 f6 0a fa 02 1f 03 03 01 01"), mode(0, 1), mode(1, 2)].concat();
    let whole = |parts: &[&[u8]]| {
        let (mut t, mut state) = (find("Bose QC", &[]).unwrap(), State::default());
        t.hello();
        parts.iter().for_each(|p| allowed(&t.read(p, &mut state)));
        state
    };
    let want = whole(&[&all]);
    assert_eq!((want.whole, want.controls.len()), (charge(80), 2));
    for cut in 0..all.len() {
        assert_eq!(whole(&[&all[..cut], &all[cut..]]), want, "{cut}");
    }
    assert_eq!(whole(&all.chunks(1).collect::<Vec<_>>()), want);
    for bit in 0..all.len() * 8 {
        let mut m = all.clone();
        m[bit / 8] ^= 1 << (bit % 8);
        let s = whole(&[&m]);
        assert!([s.left, s.right, s.case, s.whole].iter().flatten().all(|c| c.percent <= 100));
        assert!(s.controls.iter().all(|c| c.now.is_none_or(|n| n < c.choices.len())));
    }
    let mut x = 1u32;
    let junk: Vec<u8> = (0..100 << 10).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect();
    let s = whole(&junk.chunks(1000).collect::<Vec<_>>());
    assert!([s.left, s.right, s.case, s.whole].iter().flatten().all(|c| c.percent <= 100));
    // What the channel for Apple devices repeats all the time.
    let s = whole(&[&hex("ff 55 02 00 ee 10").repeat(300)]);
    assert_eq!(s, State::default());
}
