//! Earphones and other outputs: what kind it is, the battery of each part, and the switches the earphones have themselves.
//! Each brand speaks its own language over Bluetooth. Here is what they have in common; `buds/<brand>.rs` only turns bytes
//! into a `State` and wishes into bytes, so all of it can be tested without earphones.

#[cfg(not(alone))]
pub mod air;
pub mod apple;
pub mod bose;
pub mod fastpair;
pub mod habits;
pub mod huawei;
pub mod jbl;
#[cfg(not(alone))]
pub mod le;
#[cfg(not(alone))]
pub mod link;
#[cfg(not(alone))]
pub mod near;
#[cfg(not(alone))]
pub mod place;
pub mod more;
pub mod nothing;
pub mod oppo;
#[cfg(not(alone))]
pub mod output;
#[cfg(not(alone))]
pub mod podpc;
pub mod samsung;
pub mod sennheiser;
pub mod sony;
pub mod soundcore;
pub mod soundpeats;
pub mod xiaomi;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Charge {
    /// 0 to 100.
    pub percent: u8,
    pub charging: bool,
}

/// What can be switched. The page shows them in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum What {
    /// Off, noise cancelling, transparency and so on.
    Noise,
    /// How strong the noise cancelling is.
    Strength,
    /// How much of the surroundings is let in.
    Ambient,
    /// The equalizer inside the earphones.
    Tone,
    Bass,
    LowDelay,
    /// Pause when an earphone is taken out.
    InEar,
    /// Connected to two devices at once.
    TwoDevices,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Control {
    pub what: What,
    /// Short words in plain English, in the order of the earphones' own app.
    pub choices: Vec<&'static str>,
    /// None until the earphones said it.
    pub now: Option<usize>,
}

/// None everywhere means: not said. Nothing is ever guessed.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct State {
    /// The model in words, such as "CMF Buds Pro 2".
    pub model: Option<String>,
    pub left: Option<Charge>,
    pub right: Option<Charge>,
    pub case: Option<Charge>,
    /// Headphones with a single battery.
    pub whole: Option<Charge>,
    /// Left and right: whether each is in the ear.
    pub worn: Option<[bool; 2]>,
    pub controls: Vec<Control>,
}

/// Where earphones listen that use Bluetooth LE instead of RFCOMM.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Gatt {
    pub service: u128,
    /// We write here.
    pub write: u128,
    /// They answer here.
    pub notify: u128,
}

/// One connection's language. Made anew for each connection.
pub trait Talk: Send {
    /// The RFCOMM service to connect to, as a UUID. More than one: tried in this order.
    fn services(&self) -> Vec<u128>;
    /// Some: over Bluetooth LE, and `services` is not used.
    fn gatt(&self) -> Option<Gatt> {
        None
    }
    /// What to send first. It only asks, and changes nothing.
    fn hello(&mut self) -> Vec<Vec<u8>>;
    /// Bytes as they came: parts of a message, several at once, or rubbish. Returns what has to be answered.
    /// Never panics, and never keeps more than 8 KB.
    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>>;
    /// Switch `what` to this choice of `state.controls`. Empty when it can't.
    /// The state changes only when the earphones confirm it, or `ask` reads it back.
    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>>;
    /// Ask again for the battery and the switches; also keeps the connection alive.
    fn ask(&mut self) -> Vec<Vec<u8>>;
}

/// The languages these earphones may speak, by their Bluetooth name and services (UUIDs; may be empty when Windows doesn't say).
/// The first that connects and is understood is used. Fast Pair, which many brands share, comes last: it mostly tells only the battery.
pub fn talks(name: &str, services: &[u128]) -> Vec<Box<dyn Talk>> {
    let all = [nothing::find, oppo::find, samsung::find, sony::find, bose::find, sennheiser::find, soundcore::find, jbl::find, huawei::find, xiaomi::find, soundpeats::find, more::find, fastpair::find];
    all.iter().filter_map(|f| f(name, services)).collect()
}
