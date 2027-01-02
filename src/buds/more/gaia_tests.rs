use super::super::trial::{choose, full, hex, now, trial};
use super::*;

fn talk(name: &str) -> Box<dyn Talk> {
    find(name, &[]).expect("known")
}

fn allowed(f: &[u8]) -> bool {
    let commands = [0x0306, 0x0307, 0x0317, 0x0312, 0x0313, 0x0314, 0x0315, 0x033c, 0x033d, 0x0326, 0x0327, 0x0349, 0x034a];
    f[..6] == [0xff, 4, 0, (f.len() - 8) as u8, 0, 0x0a] && commands.contains(&u16::from_be_bytes([f[6], f[7]])) && f.len() <= 9
}

#[test]
fn only_known_earfun_models() {
    assert!(find("EarFun Free Pro 3", &[]).is_some());
    assert!(find("earfun air pro 4+", &[]).is_some());
    for other in ["EarFun Air Pro 4i", "EarFun Air 2 NC", "EarFun", "Free Pro 3", "Air S", "SOUNDPEATS H3", "EarFun UBOOM L", ""] {
        assert!(find(other, &[SERIAL]).is_none(), "{other}");
    }
}

#[test]
fn earfun_is_read_and_switched() {
    let heard = ["FF04000200 0A83060050", "FF04000200 0A83070046", "FF04000200 0A8317003C"];
    let mut t = talk("EarFun Free Pro 3");
    let mut s = State::default();
    assert_eq!(t.hello()[0], hex("FF 04 00 00 00 0A 03 06"));
    for m in heard {
        t.read(&hex(m), &mut s);
    }
    assert_eq!((s.left, s.right, s.case), (full(80), full(70), full(60)));
    t.read(&hex("FF04000200 0A83150001"), &mut s);
    t.read(&hex("FF04000200 0A83130000"), &mut s);
    assert_eq!((now(&s, What::Noise), now(&s, What::LowDelay)), (Some("Noise cancelling"), Some("Off")));
    for (word, sent) in [("Noise cancelling", "ff040001000a031401"), ("Transparency", "ff040001000a031402"), ("Off", "ff040001000a031400")] {
        assert_eq!(choose(&mut *t, &s, What::Noise, word)[0], hex(sent));
    }
    assert_eq!(choose(&mut *t, &s, What::LowDelay, "On")[0], hex("ff040001000a031201"));
    assert_eq!(choose(&mut *t, &s, What::LowDelay, "Off")[0], hex("ff040001000a031200"));
    // It changes only when they say so.
    assert_eq!(now(&s, What::LowDelay), Some("Off"));
    assert!(t.set(What::TwoDevices, 1, &s).is_empty(), "not heard of yet");
}

#[test]
fn in_ear_of_the_air_pro_4_is_the_other_way_round() {
    let (mut t, mut s) = (talk("EarFun Air Pro 4"), State::default());
    t.read(&hex("FF04000200 0A834A0000"), &mut s);
    assert_eq!(now(&s, What::InEar), Some("On"));
    assert_eq!(choose(&mut *t, &s, What::InEar, "Off")[0], hex("ff040001000a034901"));
}

#[test]
fn charging_only_where_it_is_said() {
    for (name, want) in [("EarFun Air Pro 5", Some(super::super::super::Charge { percent: 60, charging: true })), ("EarFun Air Pro 3", None)] {
        let (mut t, mut s) = (talk(name), State::default());
        t.read(&hex("FF04000200 0A831700BC"), &mut s);
        assert_eq!(s.case, want, "{name}");
    }
}

#[test]
fn stands_everything() {
    let messages: Vec<Vec<u8>> = ["FF04000200 0A83060050", "FF04000200 0A83070046", "FF04000200 0A8317003C", "FF04000200 0A83150002", "FF04000200 0A83130001", "FF04000200 0A833D0001", "FF04000200 0A83260001", "FF04000200 0A834A0000"].iter().map(|m| hex(m)).collect();
    for (name, _, _) in EARFUN {
        let make = || talk(&format!("EarFun {name}"));
        let mut want = State::default();
        make().read(&messages.concat(), &mut want);
        assert_eq!((want.left, want.right, want.case), (full(80), full(70), full(60)));
        trial(&make, &messages, &want, &allowed);
    }
}
