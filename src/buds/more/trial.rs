//! What every language has to stand, for the tests of each: broken, cut, joined and hostile bytes.
use super::super::{Charge, State, Talk, What};

pub const ALL: [What; 8] = [What::Noise, What::Strength, What::Ambient, What::Tone, What::Bass, What::LowDelay, What::InEar, What::TwoDevices];

pub fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u32> = text.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_digit(16).expect("hex")).collect();
    assert!(digits.len() % 2 == 0, "{text}");
    digits.chunks(2).map(|d| (d[0] * 16 + d[1]) as u8).collect()
}

pub fn full(percent: u8) -> Option<Charge> {
    Some(Charge { percent, charging: false })
}

/// What is switched on now, in words.
pub fn now(state: &State, what: What) -> Option<&'static str> {
    let control = state.controls.iter().find(|c| c.what == what)?;
    control.now.map(|n| control.choices[n])
}

/// Chooses by the word, as it stands in the state.
pub fn choose(talk: &mut dyn Talk, state: &State, what: What, word: &str) -> Vec<Vec<u8>> {
    let control = state.controls.iter().find(|c| c.what == what).expect("has the switch");
    let choice = control.choices.iter().position(|c| *c == word).expect("has the choice");
    talk.set(what, choice, state)
}

fn possible(state: &State) {
    for c in [state.left, state.right, state.case, state.whole].into_iter().flatten() {
        assert!((1..=100).contains(&c.percent), "{c:?}");
    }
    for c in &state.controls {
        assert!(!c.choices.is_empty() && c.now.is_none_or(|n| n < c.choices.len()), "{c:?}");
    }
    assert!(state.controls.windows(2).all(|w| w[0].what < w[1].what), "order: {:?}", state.controls);
}

/// Plays `messages` to new talks in every bad way. `want` is the state when all came well; `allowed` says whether
/// something may be sent at all.
pub fn trial(make: &dyn Fn() -> Box<dyn Talk>, messages: &[Vec<u8>], want: &State, allowed: &dyn Fn(&[u8]) -> bool) {
    let check = |sent: Vec<Vec<u8>>| {
        for s in sent {
            assert!(allowed(&s), "never to be sent: {s:02x?}");
        }
    };
    let all: Vec<u8> = messages.concat();
    let play = |portions: &[&[u8]]| {
        let (mut talk, mut state) = (make(), State::default());
        check(talk.hello());
        for p in portions {
            check(talk.read(p, &mut state));
            possible(&state);
        }
        for what in ALL {
            for choice in 0..20 {
                check(talk.set(what, choice, &state));
            }
            assert!(talk.set(what, usize::MAX, &state).is_empty());
        }
        check(talk.ask());
        (talk, state)
    };
    possible(want);
    assert_eq!(play(&messages.iter().map(|m| m.as_slice()).collect::<Vec<_>>()).1, *want, "one by one");
    assert_eq!(play(&[&all]).1, *want, "all at once");
    assert_eq!(play(&all.chunks(1).collect::<Vec<_>>()).1, *want, "byte by byte");
    assert_eq!(play(&all.chunks(7).collect::<Vec<_>>()).1, *want, "by seven");
    // Before anything was said, nothing can be switched.
    assert!(ALL.iter().all(|w| make().set(*w, 0, &State::default()).is_empty()));
    for message in messages {
        for n in 0..message.len() {
            play(&[&message[..n]]);
            play(&[&message[n..]]);
        }
        for bit in 0..message.len() * 8 {
            let mut bad = message.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            play(&[&bad, &all]);
        }
    }
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let rubbish: Vec<u8> = (0..100_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect();
    let mut starts = Vec::new();
    while starts.len() < 100_000 {
        starts.extend_from_slice(&all[..all.len().min(3)]);
        starts.push(0xff);
    }
    for bytes in [rubbish, starts, vec![0; 100_000], vec![0xff; 100_000]] {
        let (mut talk, mut state) = play(&[&bytes]);
        // The language is understood again soon after.
        let again = (0..200).any(|_| {
            check(talk.read(&all, &mut state));
            possible(&state);
            [state.left == want.left, state.right == want.right, state.case == want.case, state.whole == want.whole].iter().all(|b| *b)
        });
        assert!(again, "not understood again");
    }
}
