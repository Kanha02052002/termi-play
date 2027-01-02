use super::*;

/// Recorded between JBL's own program and a Live 770NC (jblcli, Unlicense).
const CURVES: [(&str, &str); 6] = [
    ("Extreme Bass", "aaa274000309000000003000000000000000000a0100008040000000420a0100009040000080420a01000090400000fa420a010000604000007a430a01000080bf0000fa430a010000000000007a440a01000000000000fa440a010000004000007a450a01000000400000fa450a010000000000007a460a"),
    ("Vocal", "aaa274000302000000003000000000000000000a010000c0bf000000420a01000040c0000080420a01000040c00000fa420a010000803f00007a430a01000060400000fa430a010000604000007a440a01000040400000fa440a010000c03f00007a450a01000000000000fa450a010000c0bf00007a460a"),
    ("Jazz", "aaa274000301000000003000000000000000000a0100008040000000420a0100004040000080420a010000803f0000fa420a010000204000007a430a010000c0bf0000fa430a010000c0bf00007a440a01000000000000fa440a010000803f00007a450a01000040400000fa450a010000804000007a460a"),
    ("Club", "aaa274000306000000003000000000000000000a0100000040000000420a010000c03f000080420a010000803f0000fa420a010000000000007a430a01000000000000fa430a010000000000007a440a01000000000000fa440a010000803f00007a450a010000803f0000fa450a010000004000007a460a"),
    ("Bass", "aaa274000303000000003000000000000000000a0100008040000000420a0100008040000080420a01000040400000fa420a010000204000007a430a010000003f0000fa430a010000000000007a440a01000000000000fa440a010000000000007a450a01000000000000fa450a010000000000007a460a"),
    ("Studio", "aaa274000307000000003000000000000000000a01000000c0000000420a01000080bf000080420a01000080bf0000fa420a01000000bf00007a430a01000000000000fa430a010000000000007a440a01000000000000fa440a010000000000007a450a01000000000000fa450a010000000000007a460a"),
];
/// Recorded from a Wave Buds 2, the left one in the ear and the right one in its case (jbl-control, MIT).
const WAVE: [&str; 5] = [
    "aa12254a424c205761766520427564732032000021 0064ff2d2f6a1b50020700 64f29610ffff0200",
    "aa0605000200 1f0100",
    "aa910712010002010300",
    "aa064100020001104a424c205761766520427564732032000005030207000006010600 0b03000000000c020000000d02000200 1a020064001b0200ff001c02006400200100",
    "aaa2740004000000000000000000000000000000",
];
const LIVE: [&str; 3] = ["aa12254a424c204c697665203737304e432d00ce2000ff000000000000040900ffff080000000101", "aa250d0100005a5a0000000000000000", "aa910712010102000300"];

fn hex(s: &str) -> Vec<u8> {
    let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    s.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect()
}

fn with(name: &str, all: &[&str]) -> (Box<dyn Talk>, State) {
    let mut t = find(name, &[]).unwrap();
    let mut s = State::default();
    for m in all {
        assert!(t.read(&hex(m), &mut s).is_empty());
    }
    (t, s)
}

fn charge(percent: u8, charging: bool) -> Option<Charge> {
    Some(Charge { percent, charging })
}

fn now(s: &State, what: What) -> Option<&'static str> {
    let c = s.controls.iter().find(|c| c.what == what)?;
    c.now.map(|n| c.choices[n])
}

#[test]
fn questions_as_recorded() {
    let mut t = find("JBL Live 770NC", &[]).unwrap();
    assert_eq!(t.hello(), [hex("aa250100"), hex("aa910111"), hex("aaa20201ff")]);
    assert_eq!(t.gatt(), Some(GATT));
    assert_eq!(find("JBL Wave Buds 2", &[]).unwrap().hello(), [hex("aa06070001001a001b001c"), hex("aa910111"), hex("aaa20201ff")]);
    assert_eq!(find("JBL Tune 720BT", &[]).unwrap().hello(), [hex("aa250100")]);
}

#[test]
fn recorded_answers() {
    let (mut t, mut s) = with("JBL Wave Buds 2", &WAVE);
    assert_eq!((s.left, s.right, s.case, s.whole), (charge(100, false), None, charge(100, false), None));
    assert_eq!((s.model.as_deref(), now(&s, What::Noise)), (Some("JBL Wave Buds 2"), Some("Ambient Aware")));
    // Its curve is cut short: it counts as soon as the next message begins.
    assert_eq!(now(&s, What::Tone), None);
    t.read(&hex("aa9302 0501"), &mut s);
    t.read(&hex(WAVE[2]), &mut s);
    assert_eq!(now(&s, What::Tone), Some("Off"));
    let (_, s) = with("JBL Live 770NC", &LIVE);
    assert_eq!((s.whole, s.left, s.right, s.case), (charge(90, false), None, None, None));
    assert_eq!(now(&s, What::Noise), Some("Noise cancelling"));
    let (_, s) = with("JBL Tune 720BT", &["aa250d0100005050ffffffffffffffff"]);
    assert_eq!((s.whole, s.controls.len()), (charge(80, false), 0));
}

#[test]
fn left_and_right_and_impossible_values() {
    let (mut t, mut s) = with("JBL Tune Flex", &["aa250d01010014500028ffffffffffff"]);
    assert_eq!((s.left, s.right, s.case), (charge(20, true), charge(80, false), charge(40, false)));
    for bad in [101, 127, 128, 255] {
        t.read(&[0xaa, 0x25, 7, 1, 0, 1, bad, 50, 0, bad], &mut s);
        assert_eq!((s.left, s.right, s.case), (None, charge(50, true), None));
    }
    let (mut t, mut s) = with("JBL Wave Buds 2", &["aa060b00 02 001a020114 001b020050"]);
    assert_eq!((s.left, s.right), (charge(20, true), charge(80, false)));
    t.read(&hex("aa060b00 02 001a0200ff 001b020065"), &mut s);
    assert_eq!((s.left, s.right), (None, None));
}

#[test]
fn modes_as_recorded() {
    let (mut t, s) = with("JBL Live 770NC", &LIVE);
    for (i, m) in ["aa910113", "aa910710010102000300", "aa910710010002010300", "aa910710010002000301"].iter().enumerate() {
        assert_eq!(t.set(What::Noise, i, &s), [hex(m), hex("aa910111")]);
    }
    assert!(t.set(What::Noise, 4, &s).is_empty() && t.set(What::Tone, 0, &s).is_empty() && t.set(What::Bass, 0, &s).is_empty());
    assert!(t.set(What::Noise, 1, &State::default()).is_empty(), "not before they said they have it");
    let (mut t, mut s) = with("JBL Wave Flex 2", &["aa910712010002000301"]);
    assert_eq!(s.controls[0].choices, ["Off", "Ambient Aware", "TalkThru"]);
    assert_eq!((now(&s, What::Noise), t.set(What::Noise, 1, &s)), (Some("TalkThru"), vec![hex("aa910710010002010300"), hex("aa910111")]));
    t.read(&hex("aa910712010102010300"), &mut s);
    assert_eq!(now(&s, What::Noise), None, "two at once is none that is known");
}

#[test]
fn curves_as_recorded() {
    for (name, curve) in CURVES {
        let mut answer = hex(curve);
        answer[4] = 4;
        let (mut t, mut s) = with("JBL Live 770NC", &[]);
        t.read(&answer, &mut s);
        assert_eq!(now(&s, What::Tone), Some(name));
        assert_eq!(t.set(What::Tone, s.controls[0].now.unwrap(), &s), [hex(curve), hex("aaa20201ff")], "{name}");
    }
    let (mut t, mut s) = with("JBL Wave Buds 2", &[]);
    t.read(&hex(WAVE[4]), &mut s);
    t.read(&hex(WAVE[2]), &mut s);
    let m = &t.set(What::Tone, 2, &s)[0];
    assert_eq!((m.len(), &m[..9]), (120, &hex("aaa2740003030000 80")[..]));
}

#[test]
fn pieces_several_at_once_cuts_and_flipped_bits() {
    let all: Vec<u8> = [WAVE[3], WAVE[2]].iter().flat_map(|m| hex(m)).collect();
    let (_, whole) = with("JBL Wave Buds 2", &[WAVE[3], WAVE[2]]);
    for cut in 0..=all.len() {
        let (mut t, mut s) = with("JBL Wave Buds 2", &[]);
        t.read(&all[..cut], &mut s);
        t.read(&all[cut..], &mut s);
        assert_eq!(s, whole, "{cut}");
        // The rest is missing: nothing half is believed, and the next ones are understood.
        let (mut t, mut s) = with("JBL Wave Buds 2", &[]);
        t.read(&all[..cut.min(hex(WAVE[3]).len() - 1)], &mut s);
        assert_eq!(s, State::default());
        t.read(&all, &mut s);
        assert_eq!(s, whole, "{cut}");
    }
    for bit in 0..all.len() * 8 {
        let mut bad = all.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        let (mut t, mut s) = (find("JBL Wave Buds 2", &[]).unwrap(), State::default());
        t.read(&bad, &mut s);
        // Nothing protects these messages, so a wrong bit can give a wrong number, but never an impossible one.
        assert!([s.left, s.right, s.case].iter().flatten().all(|c| c.percent <= 100), "{bit}");
        for _ in 0..8 {
            t.read(&all, &mut s);
        }
        assert_eq!((s.left, s.case, now(&s, What::Noise)), (whole.left, whole.case, now(&whole, What::Noise)), "{bit}");
    }
}

#[test]
fn rubbish_never_hurts_and_little_is_kept() {
    let mut x = 88172645463325252u64;
    let mut noise: Vec<u8> = (0..100_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    for m in MODELS {
        let mut t = Jbl { model: m, buf: Vec::new() };
        let mut s = State::default();
        for c in noise.chunks(777) {
            t.read(c, &mut s);
            assert!(t.buf.len() <= LONGEST);
        }
        t.read(&[0xaa; 100_000], &mut s);
        t.read(&noise, &mut s);
        assert!(t.buf.capacity() <= 8192);
        t.read(&[0xaa, RECORDS].repeat(50_000), &mut s);
        assert!(t.buf.len() <= LONGEST);
        assert!([s.left, s.right, s.case, s.whole].iter().flatten().all(|c| c.percent <= 100));
        noise.rotate_left(1234);
    }
}

#[test]
fn only_known_commands_are_ever_sent() {
    let mut sent = std::collections::BTreeSet::new();
    for m in MODELS {
        let mut t = Jbl { model: m, buf: Vec::new() };
        let mut s = State::default();
        let mut all = t.hello();
        for what in 0..=255 {
            for first in 0..=255 {
                all.extend(t.read(&[0xaa, what, 7, first, 1, 0, 2, 0, 3, 1], &mut s));
                all.extend(t.read(&[0xaa, what, 7, 0, first, 1, 0, 2, 0, 3, 1], &mut s));
            }
        }
        for what in [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices] {
            for choice in 0..30 {
                all.extend(t.set(what, choice, &s));
            }
        }
        // The records are only read, and the curve only with the first byte for asking or setting.
        sent.extend(all.iter().map(|m| (m[1], if m[1] == RECORDS || m.len() > 100 { m[4] } else { m[3] })));
    }
    assert_eq!(sent.into_iter().collect::<Vec<_>>(), [(RECORDS, 1), (BATTERY, 0), (NOISE, 0x10), (NOISE, 0x11), (NOISE, 0x13), (TONE, 1), (TONE, 3)]);
}

#[test]
fn only_sure_ones_are_found() {
    for name in ["JBL Live 770NC", "jbl live 770nc", "JBL TUNE230NC TWS", "JBL Tune 230NC TWS", "JBL WAVE BUDS"] {
        assert!(find(name, &[]).is_some(), "{name}");
    }
    for name in ["", "JBL", "Live 770NC", "JBL Flip 6", "JBL Charge 5", "JBL GO 3", "JBL Bar 500", "JBL PartyBox 110", "JBLive 770NC", "JBLTune Flex", "JBL Tune Flexi", "JBL Tour OneX", "JBL Xtreme 4", "JBL Tune Buds 3", "Wave Buds 2", "JBL Quantum 910"] {
        assert!(find(name, &[GATT.service]).is_none(), "{name}");
    }
}

#[test]
fn nothing_old_stays_when_they_say_something_unknown() {
    let all = ["aa910712010102000300", "aaa2020004 07"];
    for bad in ["aa910712010102000304", "aa910712010202000300", "aa91051201010200"] {
        let (mut t, mut s) = with("JBL Live 770NC", &all);
        assert_eq!((now(&s, What::Noise), now(&s, What::Tone)), (Some("Noise cancelling"), Some("Studio")));
        t.read(&hex(bad), &mut s);
        t.read(&hex("aaa202000463"), &mut s);
        assert_eq!((now(&s, What::Noise), now(&s, What::Tone), s.controls.len()), (None, None, 2), "{bad}");
    }
}

#[test]
fn a_full_battery_answer_clears_what_it_leaves_out() {
    let old = "aa250701000014502864";
    let (mut t, mut s) = with("JBL Tune Flex", &["aa250701000014500028"]);
    assert_eq!((s.left, s.right, s.case), (charge(20, false), charge(80, false), charge(40, false)));
    t.read(&hex("aa25050100001450"), &mut s);
    assert_eq!((s.left, s.right, s.case), (charge(20, false), charge(80, false), None));
    // A wrong value of one says nothing about the other.
    t.read(&hex("aa250701070014500028"), &mut s);
    assert_eq!((s.left, s.right, s.case), (None, charge(80, false), charge(40, false)));
    t.read(&hex(old), &mut s);
    assert_eq!(s.case, None);
    let full = "aa060d00 02 001a020014 001b020050 001c020028".replace("0d00", "1000");
    let (mut t, mut s) = with("JBL Wave Buds 2", &[&full]);
    assert_eq!((s.left, s.right, s.case), (charge(20, false), charge(80, false), charge(40, false)));
    let (_, before) = (0, s.clone());
    t.read(&hex(WAVE[1]), &mut s);
    assert_eq!(s, before, "no battery in this one");
    t.read(&hex("aa060b00 02 001a0114 001b020050"), &mut s);
    t.read(&hex("aa060600 02 001b020050"), &mut s);
    assert_eq!((s.left, s.right, s.case), (None, charge(80, false), None));
}

#[test]
fn nothing_unasked_draws_a_question() {
    let (mut t, mut s) = with("JBL Live 770NC", &LIVE);
    for m in ["aa00029100", "aa910710010102000300", "aa910712010102000300", "aa0002a200"] {
        assert!(t.read(&hex(m).repeat(20), &mut s).is_empty());
    }
}
