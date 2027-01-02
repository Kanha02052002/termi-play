//! Recorded messages of a MOMENTUM 4 and a MOMENTUM 5 from momentum-control and momentum-5-control (MIT). Others are marked.
use super::super::{Charge, State, Talk, What};
use super::find;

const GAIA: u128 = 0xa2129ff3_081b_4c45_8afe_469d9c4842ec;
const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}
/// A message in full, from the number of its command and the contents.
fn full(s: &str) -> Vec<u8> {
    let b = hex(s);
    [&[0xff, 3, 0, b.len() as u8 - 2, 4, 0x95], &b[..]].concat()
}
fn charge(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}
fn model(id: &str) -> Vec<u8> {
    [&[0xff, 3, 0, id.len() as u8 + 1, 4, 0x95, 0x13, 6], id.as_bytes(), &[0]].concat()
}

struct Pair {
    talk: Box<dyn Talk>,
    state: State,
    id: &'static str,
    answers: Vec<(String, String)>,
    sent: Vec<Vec<u8>>,
}

impl Pair {
    fn new(id: &'static str, answers: &[(&'static str, &'static str)]) -> Pair {
        let mut p = Pair { talk: find("MOMENTUM 4", &[GAIA]).unwrap(), state: State::default(), id, answers: answers.iter().map(|(q, a)| (q.to_string(), a.to_string())).collect(), sent: Vec::new() };
        let first = p.talk.hello();
        p.run(first);
        p
    }
    fn run(&mut self, mut out: Vec<Vec<u8>>) {
        for _ in 0..100 {
            assert!(out.len() <= 1, "one at a time");
            let Some(q) = out.pop() else { return };
            let a = match self.answers.iter().find(|(k, _)| full(k) == q) {
                _ if q == full("12 06") => model(self.id),
                Some((_, a)) => full(a),
                // Registering and switching are confirmed by an empty answer, everything else here is refused.
                None if [0, 7] == q[6..8] || SETS.contains(&u16::from_be_bytes([q[6], q[7]])) => vec![0xff, 3, 0, 0, 4, 0x95, q[6] + 1, q[7]],
                None => vec![0xff, 3, 0, 1, 4, 0x95, q[6] + 1, q[7] + 0x80, 1],
            };
            self.sent.push(q);
            out = self.talk.read(&a, &mut self.state);
        }
        panic!("it never ends");
    }
    fn control(&self, what: What) -> Option<(Vec<&'static str>, Option<usize>)> {
        self.state.controls.iter().find(|c| c.what == what).map(|c| (c.choices.clone(), c.now))
    }
    /// News, which they also answer with from now on.
    fn hear(&mut self, s: &str) {
        assert!(self.talk.read(&full(s), &mut self.state).is_empty());
        let b = hex(s);
        let id = u16::from_be_bytes([b[0], b[1]]) & !0x180;
        let [x, y] = (id + 0x100).to_be_bytes();
        let answer = format!("{x:02x} {y:02x}{}", b[2..].iter().map(|b| format!(" {b:02x}")).collect::<String>());
        let key = if id == 0x1002 { "10 03 00".to_string() } else { format!("{:02x} {:02x}", id >> 8, id & 255) };
        let answer = if id == 0x1002 { answer.replacen("11 02", "11 03", 1) } else { answer };
        self.answers.retain(|(k, _)| *k != key);
        self.answers.push((key, answer));
    }
    /// The steps of this switch, each after the last was confirmed. Then the values are asked again.
    fn set(&mut self, what: What, n: usize) -> Vec<Vec<u8>> {
        self.sent.clear();
        let first = self.talk.set(what, n, &self.state);
        self.run(first);
        let all = std::mem::take(&mut self.sent);
        let steps = all.iter().take_while(|m| SETS.contains(&u16::from_be_bytes([m[6], m[7]]))).count();
        assert!(all.is_empty() || steps < all.len(), "nothing was read back");
        self.sent = all[steps..].to_vec();
        all[..steps].to_vec()
    }
}

const M4: &[(&str, &str)] = &[
    ("06 02", "07 02 01 00"), ("06 03", "07 03 52"), ("1a 05", "1b 05 01"), ("1a 01", "1b 01 01 01 02 00 03 00"), ("1a 03", "1b 03 64"), ("18 05", "19 05 01"),
    ("08 04", "09 04 00 01"), ("10 00", "11 00 05 c4 3c 00 00"), ("10 03 00", "11 03 3c 3c 16 16 00"), ("10 09", "11 09 01"), ("04 01", "05 01 01"), ("08 0d", "09 0d 00"), ("04 02", "05 02 03"),
];
const M5: &[(&str, &str)] = &[
    ("06 02", "07 02 00 00"), ("06 03", "07 03 64"), ("1a 05", "1b 05 01"), ("1a 01", "1b 01 01 01 03 00 02 00"), ("1a 03", "1b 03 00"), ("18 05", "19 05 00"),
    ("08 04", "09 04 00 01"), ("10 00", "11 00 08 c4 3c 00 00"), ("10 03 00", "11 03 00 00 00 00 00 00 00 00"), ("10 09", "11 09 01"), ("04 01", "05 01 01"), ("08 0d", "09 0d 01"), ("04 02", "05 02 03"),
];
/// Put together from what the sources tell of earphones.
const TW4: &[(&str, &str)] = &[("06 03", "07 03 50 41 28"), ("1a 05", "1b 05 01"), ("18 05", "19 05 00"), ("08 0d", "09 0d 01"), ("04 02", "05 02 03 02")];

#[test]
fn only_known_names_and_their_own_service() {
    for n in ["MOMENTUM 4", "LE-MOMENTUM 4", "MOMENTUM 5", "MOMENTUM TW 3", "MOMENTUM TW4", "MOMENTUM True Wireless 4", "MOMENTUM Sport", "ACCENTUM", "ACCENTUM Plus", "ACCENTUM TW", "Sennheiser HDB 630"] {
        assert!(find(n, &[]).is_some() && find(n, &[SERIAL, GAIA]).is_some(), "{n}");
        assert!(find(n, &[SERIAL]).is_none(), "{n}");
    }
    for n in ["MOMENTUM 3", "MOMENTUM TW 2", "MOMENTUM TW", "HD 450BT", "CX Plus True Wireless", "AMBEO Soundbar", "Momentum", "MOMENTUMS 4", "ACCENTUM Clip", "My Phone", ""] {
        assert!(find(n, &[]).is_none() && find(n, &[GAIA]).is_none(), "{n}");
    }
    assert_eq!(find("MOMENTUM 4", &[]).unwrap().services(), [GAIA]);
}

#[test]
fn batteries() {
    let p = Pair::new("M4AEBT Black", M4);
    assert_eq!((p.state.whole, p.state.left, p.state.right, p.state.case), (charge(82, true), None, None, None));
    assert_eq!(p.sent[0], hex("FF 03 00 00 04 95 12 06"));
    assert!(p.sent.contains(&hex("FF 03 00 00 04 95 06 03")));
    let mut p = Pair::new("M5AEBT Black", M5);
    assert_eq!(p.state.whole, charge(100, false));
    p.hear("06 82 01");
    assert_eq!(p.state.whole, charge(100, true));
    p.hear("06 83 29");
    assert_eq!(p.state.whole, charge(41, true));
    p.hear("06 83 ff");
    assert_eq!(p.state.whole, None);
    p.hear("06 83 65");
    assert_eq!(p.state.whole, None);
    let mut p = Pair::new("MTW4 Black", TW4);
    assert_eq!((p.state.left, p.state.right, p.state.case, p.state.whole), (charge(80, false), charge(65, false), charge(40, false), None));
    // 0 and 255: an earphone that says nothing.
    p.hear("06 83 50 00 ff");
    assert_eq!((p.state.left, p.state.right, p.state.case), (charge(80, false), None, None));
    p.hear("06 83 50 41");
    assert_eq!((p.state.left, p.state.right, p.state.case), (charge(80, false), charge(65, false), None));
    // One state for each earphone. Nothing is told of the case.
    p.hear("06 82 00 01");
    p.hear("06 83 50 41 28");
    assert_eq!((p.state.left, p.state.right, p.state.case), (charge(80, false), charge(65, true), charge(40, false)));
    p.hear("06 82 01 02");
    assert_eq!((p.state.left, p.state.right), (charge(80, true), charge(65, false)));
    // Of headphones the second state means nothing.
    let mut p = Pair::new("M5AEBT", M5);
    p.hear("06 82 00 01");
    assert_eq!(p.state.whole, charge(100, false));
    // What is no longer told goes.
    for (m, whole) in [("07 83 01", None), ("07 03", None), ("07 03 01 02 03 04", None), ("07 03 32", charge(50, false))] {
        let mut p = Pair::new("MTW4", TW4);
        p.talk.read(&full(m), &mut p.state);
        assert_eq!((p.state.left, p.state.right, p.state.case, p.state.whole), (None, None, None, whole), "{m}");
        p.talk.read(&full("06 82 01 01"), &mut p.state);
        assert_eq!(p.state.left, None, "{m}");
    }
}

/// Put together from the layout: none of the recordings has a checksum or a long length.
#[test]
fn a_checksum_and_a_long_length() {
    let read = |m: &[u8]| {
        let (mut t, mut state) = (find("MOMENTUM 4", &[]).unwrap(), State::default());
        t.read(&model("other"), &mut state);
        t.read(m, &mut state);
        state.whole
    };
    let mut m = hex("ff 03 01 01 04 95 07 03 52");
    m.push(m.iter().fold(0, |x, b| x ^ b));
    assert_eq!(read(&m), charge(82, false));
    for bit in 0..m.len() * 8 {
        let mut bad = m.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        // Only the flag that says there is a checksum can hide it.
        assert!(read(&bad).is_none() || bit == 16, "bit {bit}");
    }
    assert_eq!(read(&hex("ff 04 02 00 01 04 95 07 03 52")), charge(82, false));
    assert_eq!(read(&[hex("ff 03 02 ff ff 04 95"), full("07 03 52")].concat()), charge(82, false), "too long to be true");
}

#[test]
fn whether_they_are_worn() {
    let mut p = Pair::new("M4AEBT", M4);
    assert_eq!(p.state.worn, Some([true, true]));
    p.hear("04 82 02");
    assert_eq!(p.state.worn, Some([false, false]));
    p.hear("04 82 00");
    assert_eq!(p.state.worn, None);
    // Of earphones only one source knows which comes first.
    assert_eq!(Pair::new("MTW4", TW4).state.worn, None);
}

#[test]
fn momentum_4() {
    let mut p = Pair::new("M4AEBT Black", M4);
    assert_eq!(p.state.model.as_deref(), Some("Sennheiser MOMENTUM 4"));
    assert_eq!(p.control(What::Noise), Some((vec!["Adaptive", "Noise cancelling", "Transparency", "Off"], Some(2))));
    assert_eq!(p.control(What::Ambient), None, "only without transparency and adaptive");
    assert_eq!(p.control(What::Bass), Some((vec!["Off", "On"], Some(1))));
    assert_eq!(p.control(What::InEar), Some((vec!["Off", "On"], Some(0))));
    assert_eq!(p.control(What::Tone).unwrap().1, None, "a curve of one's own");

    assert_eq!(p.set(What::Noise, 3), [full("1a 04 00")]);
    assert_eq!(p.control(What::Noise).unwrap().1, Some(2), "not before they say it");
    p.hear("1a 85 00");
    assert_eq!(p.control(What::Noise).unwrap().1, Some(3));
    assert_eq!(p.set(What::Noise, 2), [full("1a 04 01"), full("18 04 01")]);
    p.hear("1a 85 01");
    assert_eq!(p.set(What::Noise, 2), [full("18 04 01")]);
    assert_eq!(p.set(What::Noise, 0), [full("18 04 00"), full("1a 04 01"), full("1a 00 03 01")]);
    p.hear("18 85 00");
    p.hear("1a 81 01 01 02 00 03 01");
    assert_eq!(p.control(What::Noise).unwrap().1, Some(0));
    assert_eq!(p.set(What::Noise, 1), [full("1a 00 03 00"), full("1a 04 01")]);
    p.hear("1a 81 01 01 02 00 03 00");
    p.hear("1a 83 1e");
    assert_eq!(p.control(What::Noise).unwrap().1, Some(1));
    let a = p.control(What::Ambient).unwrap();
    assert_eq!((a.0.len(), a.0[0], a.0[20], a.1), (21, "0%", "100%", Some(6)));
    assert_eq!(p.set(What::Ambient, 20), [full("1a 02 64")]);
    assert_eq!(p.set(What::Ambient, 0), [full("1a 02 00")]);
    assert_eq!(p.set(What::Bass, 0), [hex("FF 03 00 01 04 95 10 08 00")]);
    assert_eq!(p.set(What::InEar, 1), [hex("FF 03 00 01 04 95 08 0C 01")]);
}

#[test]
fn equalizer_of_the_momentum_4() {
    let mut p = Pair::new("M4AEBT", M4);
    assert_eq!(p.control(What::Tone).unwrap().0, ["Neutral", "Rock", "Pop", "Dance", "Hip-Hop", "Classical", "Movie", "Jazz"]);
    let rock = ["10 01 00 00", "10 01 01 14", "10 01 02 19", "10 01 03 0f", "10 01 04 ec"].map(full);
    assert_eq!(p.set(What::Tone, 1), rock);
    p.hear("10 82 00 14 19 0f ec");
    assert_eq!(p.control(What::Tone).unwrap().1, Some(1));
    // The equalizer is off: a curve alone wouldn't be heard.
    p.hear("08 84 00 00");
    assert_eq!(p.control(What::Tone).unwrap().1, None);
    assert_eq!(p.set(What::Tone, 1).last(), Some(&full("08 03 00 01")));
    // Speech or the sound made for one person: that isn't taken away.
    for m in ["08 84 00 02", "08 84 00 03"] {
        p.hear(m);
        assert_eq!(p.control(What::Tone), None);
        assert!(p.set(What::Tone, 1).is_empty());
    }
    // Eight bands have other frequencies.
    assert_eq!(Pair::new("M5AEBT", M5).control(What::Tone), None);
    // With older firmware the same numbers mean something else, so nothing is asked or switched.
    let old: Vec<_> = M4.iter().copied().filter(|a| a.0 != "10 00").collect();
    let p = Pair::new("M4AEBT", &old);
    assert!(p.control(What::Tone).is_none() && p.control(What::Bass).is_none());
    assert!(p.sent.iter().all(|m| m[6] != 0x10 || m[7] == 0));
}

#[test]
fn momentum_5_as_its_app_does_it() {
    let mut p = Pair::new("M5AEBT Black", M5);
    assert_eq!(p.control(What::Noise), Some((vec!["Adaptive", "By hand", "Off"], Some(1))));
    assert_eq!(p.control(What::Ambient).unwrap().1, Some(0));
    assert_eq!(p.set(What::Noise, 0), [hex("FF 03 00 01 04 95 1A 04 01"), hex("FF 03 00 02 04 95 1A 00 03 01")]);
    assert_eq!(p.set(What::Noise, 1), [hex("FF 03 00 02 04 95 1A 00 03 00"), hex("FF 03 00 01 04 95 1A 04 01")]);
    assert_eq!(p.set(What::Noise, 2), [hex("FF 03 00 01 04 95 1A 04 00")]);
    assert_eq!(p.set(What::Ambient, 10), [hex("FF 03 00 01 04 95 1A 02 32")]);
    p.hear("1a 81 01 01 03 01 02 00");
    assert_eq!((p.control(What::Noise).unwrap().1, p.control(What::Ambient)), (Some(0), None));
}

#[test]
fn accentum_and_earphones() {
    let mut p = Pair::new("ACAEBT Black", &[("06 03", "07 03 2a"), ("1a 05", "1b 05 01"), ("18 05", "19 05 00")]);
    assert_eq!((p.state.whole, p.state.model.as_deref()), (charge(42, false), Some("Sennheiser ACCENTUM")));
    assert_eq!(p.control(What::Noise), Some((vec!["Noise cancelling", "Transparency"], Some(0))));
    assert_eq!(p.set(What::Noise, 1), [full("18 04 01")]);
    p.hear("18 85 01");
    assert_eq!(p.control(What::Noise).unwrap().1, Some(1));
    assert_eq!(p.set(What::Noise, 0), [full("18 04 00")]);
    assert!(p.set(What::Noise, 2).is_empty());
    let mut p = Pair::new("MTW4 Black", TW4);
    assert_eq!(p.control(What::Noise), Some((vec!["Noise cancelling", "Transparency", "Off"], Some(0))));
    assert_eq!(p.set(What::Noise, 1), [full("18 04 01")]);
    assert_eq!(p.set(What::Noise, 0), [full("18 04 00"), full("1a 04 01")]);
    assert_eq!(p.set(What::Noise, 2), [full("18 04 00"), full("1a 04 00")]);
    // ACCENTUM Plus can't be without noise control.
    let p = Pair::new("ACPAEBT", M4);
    assert_eq!(p.control(What::Noise).unwrap().0, ["Adaptive", "By hand"]);
}

#[test]
fn in_ear_needs_the_sensor() {
    let mut p = Pair::new("M5AEBT", M5);
    assert_eq!(p.control(What::InEar).unwrap().1, Some(1));
    p.hear("05 01 00");
    assert_eq!(p.control(What::InEar), None);
}

#[test]
fn a_refused_step_ends_the_switch() {
    let mut p = Pair::new("M5AEBT", M5);
    let before = p.state.clone();
    assert_eq!(p.talk.set(What::Noise, 0, &p.state), [full("1a 04 01")]);
    assert_eq!(p.talk.read(&full("1b 84 05"), &mut p.state), [full("1a 05")]);
    assert_eq!(p.state, before);
}

#[test]
fn all_noise_values_are_read_again_after_a_switch() {
    let noise = ["1a 05", "1a 01", "1a 03", "18 05"].map(full);
    let mut p = Pair::new("M4AEBT", M4);
    p.set(What::Noise, 0);
    assert_eq!(p.sent, noise);
    // The second step is refused: the first one counts all the same.
    let mut p = Pair::new("MTW4", TW4);
    p.hear("18 85 01");
    p.sent.clear();
    assert_eq!(p.talk.set(What::Noise, 2, &p.state), [full("18 04 00")]);
    assert_eq!(p.talk.read(&full("19 04"), &mut p.state), [full("1a 04 00")]);
    let next = p.talk.read(&full("1b 84 05"), &mut p.state);
    p.answers.retain(|a| a.0 != "18 05");
    p.answers.push(("18 05".into(), "19 05 00".into()));
    p.run(next);
    assert_eq!(p.sent, [full("1a 05"), full("18 05")]);
    assert_eq!(p.control(What::Noise).unwrap().1, Some(0));
}

#[test]
fn what_is_refused_or_not_understood_is_not_known_any_more() {
    for (what, m) in [
        (What::Noise, "1b 85 01"), (What::Noise, "1b 05 09"), (What::Noise, "1b 81 01"), (What::Noise, "1b 01 01 01 03"), (What::Ambient, "1b 83 01"), (What::Ambient, "1b 03 14 01"),
        (What::Ambient, "1b 03 65"), (What::Bass, "11 89 01"), (What::Bass, "11 80 01"), (What::InEar, "09 8d 01"), (What::InEar, "05 81 01"), (What::Tone, "11 83 01"), (What::Tone, "11 03 00"), (What::Tone, "09 84 01"),
    ] {
        let mut p = Pair::new("M4AEBT", M4);
        p.hear("18 85 00");
        assert!(p.control(what).is_some());
        p.talk.read(&full(m), &mut p.state);
        assert_eq!(p.control(what), None, "{m}");
    }
    let mut p = Pair::new("M4AEBT", M4);
    p.talk.read(&full("05 82 01"), &mut p.state);
    assert_eq!(p.state.worn, None);
}

#[test]
fn bass_and_curve_are_asked_once_in_a_round() {
    let mut p = Pair::new("M4AEBT", M4);
    for _ in 0..2 {
        let mut out = p.talk.ask();
        let mut sent = Vec::new();
        for _ in 0..500 {
            let Some(q) = out.pop() else { break };
            out = p.talk.read(&full("11 00 05 c4 3c 00 00"), &mut p.state);
            out.extend(p.talk.read(&full(&format!("{:02x} {:02x} 00", q[6] + 1, q[7])), &mut p.state));
            sent.push(q);
        }
        assert!(sent.len() < 20, "{}", sent.len());
        for q in ["10 09", "10 03 00"] {
            assert_eq!(sent.iter().filter(|m| **m == full(q)).count(), 1);
        }
    }
}

#[test]
fn a_round_of_questions_doesn_t_cut_a_switch_in_half() {
    let mut p = Pair::new("M4AEBT", M4);
    assert_eq!(p.talk.set(What::Tone, 1, &p.state), [full("10 01 00 00")]);
    assert_eq!(p.talk.ask(), [full("10 01 01 14")]);
    let next = p.talk.read(&full("11 01"), &mut p.state);
    assert_eq!(next, [full("10 01 02 19")]);
    p.run(next);
    assert_eq!(p.sent.iter().filter(|m| m[6..8] == [0x10, 1]).count(), 3);
}

#[test]
fn an_unknown_model_is_asked_for_its_battery_only() {
    for id in ["XY9", "M4AEBTX", ""] {
        let mut p = Pair::new(id, M4);
        let again = p.talk.ask();
        p.run(again);
        assert!(p.sent.iter().all(|m| *m == full("12 06") || *m == full("06 02") || *m == full("06 03")), "{id}");
        assert_eq!((p.state.whole, p.state.controls.len(), p.state.model.clone()), (charge(82, true), 0, None));
        p.hear("1a 85 01");
        assert!(p.state.controls.is_empty());
    }
}

const SETS: [u16; 8] = [0x1a00, 0x1a02, 0x1a04, 0x1804, 0x1001, 0x0803, 0x1008, 0x080c];
const GETS: [u16; 14] = [0x1206, 0x0602, 0x0603, 0x0401, 0x0402, 0x0804, 0x080d, 0x1000, 0x1003, 0x1009, 0x1805, 0x1a01, 0x1a03, 0x1a05];

fn allowed(all: &[Vec<u8>]) {
    for m in all {
        assert!(m[..3] == [0xff, 3, 0] && m.len() == 8 + m[3] as usize && m[4..6] == [4, 0x95], "{m:x?}");
        let (id, p) = (u16::from_be_bytes([m[6], m[7]]), &m[8..]);
        let good = match id {
            7 => [2, 3, 4, 8, 12, 13].contains(&p[0]) && p.len() == 1,
            0x1003 => p == [0],
            0x1a00 => p == [3, 0] || p == [3, 1],
            0x1a02 => p.len() == 1 && p[0] <= 100,
            0x1001 => p.len() == 2 && p[0] < 5 && (-60..=60).contains(&(p[1] as i8)),
            0x0803 => p == [0, 1],
            _ if SETS.contains(&id) => p == [0] || p == [1],
            _ => GETS.contains(&id) && p.is_empty(),
        };
        assert!(good, "{m:x?}");
    }
}

#[test]
fn nothing_else_is_ever_sent() {
    let mut x = 7u32;
    let mut random = move || { x = x.wrapping_mul(1664525).wrapping_add(1013904223); x >> 16 };
    for id in ["M4AEBT", "M5AEBT", "ACPAEBT", "ACAEBT", "ATW1", "MTW3", "MTW4", "MSPORT1", "HDB 630", "other"] {
        let (mut t, mut state) = (find("MOMENTUM 4", &[]).unwrap(), State::default());
        allowed(&t.hello());
        allowed(&t.read(&model(id), &mut state));
        for _ in 0..4000 {
            let of = if random() % 2 == 0 { GETS[random() as usize % 14] } else { SETS[random() as usize % 8] };
            let kind = [0x80, 0x100, 0x180, 0][random() as usize % 4];
            let n = [0, 1, 1, 2, 3, 5, 6, 8][random() as usize % 8];
            let mut m = vec![0xff, 3, 0, n, 4, 0x95];
            m.extend((of + kind).to_be_bytes());
            m.extend((0..n).map(|i| if random() % 3 == 0 { [1, 0, 2, 0, 3, 1, 0, 0][i as usize] } else { random() as u8 }));
            allowed(&t.read(&m, &mut state));
            for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
                allowed(&t.set(what, random() as usize % 24, &state));
            }
            if random() % 50 == 0 {
                allowed(&t.ask());
            }
            assert!(state.controls.iter().all(|c| c.now.is_none_or(|n| n < c.choices.len())));
        }
    }
}

#[test]
fn cuts_pieces_flips_and_rubbish() {
    let all = [model("M5AEBT Black"), full("07 03 52"), full("1b 05 01"), full("1b 01 01 01 03 00 02 00"), full("1b 03 32"), full("19 05 00"), full("05 02 03")].concat();
    let whole = |parts: &[&[u8]]| {
        let (mut t, mut state) = (find("MOMENTUM 5", &[]).unwrap(), State::default());
        t.hello();
        parts.iter().for_each(|p| allowed(&t.read(p, &mut state)));
        state
    };
    let want = whole(&[&all]);
    assert_eq!((want.whole, want.worn, want.controls.len()), (charge(82, false), Some([true, true]), 2));
    for cut in 0..all.len() {
        assert_eq!(whole(&[&all[..cut], &all[cut..]]), want, "{cut}");
    }
    assert_eq!(whole(&all.chunks(1).collect::<Vec<_>>()), want);
    assert_eq!(whole(&[&hex("00 11 ff 37 ff"), &all]), want, "rubbish before it is passed over");
    for bit in 0..all.len() * 8 {
        let mut m = all.clone();
        m[bit / 8] ^= 1 << (bit % 8);
        let s = whole(&[&m]);
        assert!([s.left, s.right, s.case, s.whole].iter().flatten().all(|c| c.percent <= 100));
        assert!(s.controls.iter().all(|c| c.now.is_none_or(|n| n < c.choices.len())));
    }
    // Another maker's command with the same number means nothing here.
    let mut other = full("07 03 52");
    other[4..6].copy_from_slice(&[0, 0x1d]);
    assert_eq!(whole(&[&other]), State::default());
    let mut x = 1u32;
    let junk: Vec<u8> = (0..100 << 10).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect();
    assert_eq!(whole(&junk.chunks(1000).collect::<Vec<_>>()), State::default());
    whole(&[&[0xff; 9000]]);
    whole(&[&hex("ff 03 00 ff").repeat(9000)]);
}
