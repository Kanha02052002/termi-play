//! Google Fast Pair, which earphones of many brands speak beside their own language. It tells the battery of each part.
//!
//! Just connecting registers nothing: that would take a key written over Bluetooth LE, which is never done here.
//! They tell their model, address and battery by themselves, and no answer is due. Their noise control can't be switched from
//! a PC: each such message is signed with the account key that only the phone they were set up with has. So it isn't shown.
use super::{Charge, State, Talk, What};

const SERVICE: u128 = 0xdf21fe2c_2515_4fdb_8886_f12c4d67927c;
/// The group of messages about the device, and the codes in it.
const DEVICE: u8 = 3;
const BATTERY: u8 = 3;
const PARTS: u8 = 6;
/// "Which parts are in use?" The one thing ever sent. It changes nothing, and keeps the connection alive.
const ASK: [u8; 4] = [DEVICE, 5, 0, 0];
/// No message that matters is longer. Others are passed over without being kept.
const LONGEST: usize = 32;

/// Only by the service, whatever the name is: a name doesn't tell who speaks Fast Pair.
pub fn find(_name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    services.contains(&SERVICE).then(|| Box::new(FastPair::default()) as Box<dyn Talk>)
}

#[derive(Default)]
struct FastPair {
    /// The message that is coming in.
    message: Vec<u8>,
    /// How much of a long one is still to be passed over.
    skip: usize,
    battery: Vec<u8>,
}

impl FastPair {
    /// A message, or only its first four bytes when it is too long to mean anything.
    fn heard(&mut self, state: &mut State) {
        match (self.message[0], self.message[1]) {
            (DEVICE, BATTERY) => {
                self.battery = self.message[4..].to_vec();
                // What is no longer told is gone.
                (state.left, state.right, state.case, state.whole) = (None, None, None, None);
            }
            // They tell each change, so while they answer the last battery holds.
            (DEVICE, PARTS) => {}
            _ => return,
        }
        // The top bit is charging. 127 is unknown, and the rest above 100 has no meaning.
        let charge = |b: u8| (b & 127 <= 100).then_some(Charge { percent: b & 127, charging: b > 127 });
        match self.battery[..] {
            [left, right, case] => (state.left, state.right, state.case) = (charge(left), charge(right), charge(case)),
            [one] => state.whole = charge(one),
            _ => {}
        }
    }
}

impl Talk for FastPair {
    fn services(&self) -> Vec<u128> {
        vec![SERVICE]
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        vec![ASK.to_vec()]
    }

    /// Group, code, length in two bytes, contents. There is no checksum.
    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        for b in bytes {
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            self.message.push(*b);
            let [_, _, high, low, ..] = self.message[..] else { continue };
            let length = u16::from_be_bytes([high, low]) as usize;
            if length > LONGEST {
                self.skip = length;
                self.heard(state);
            } else if self.message.len() < 4 + length {
                continue;
            } else {
                self.heard(state);
            }
            self.message.clear();
        }
        Vec::new()
    }

    fn set(&mut self, _what: What, _choice: usize, _state: &State) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        self.hello()
    }
}

#[cfg(test)]
#[path = "fastpair_tests.rs"]
mod tests;
