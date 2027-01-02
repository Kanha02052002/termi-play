//! Earphones and other outputs: what kind it is, the battery of each part, and the switches the earphones have themselves.
//! Each brand speaks its own language over Bluetooth. Here is what they have in common; `buds/<brand>.rs` only turns bytes
//! into a `State` and wishes into bytes, so all of it can be tested without earphones.
#![allow(dead_code)] // Until the connection and the page use it.

#[cfg(not(alone))]
pub mod air;
pub mod apple;
pub mod nothing;
pub mod oppo;
#[cfg(not(alone))]
pub mod podpc;
pub mod samsung;
pub mod sony;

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

/// One connection's language. Made anew for each connection.
pub trait Talk: Send {
    /// The RFCOMM service to connect to, as a UUID. More than one: tried in this order.
    fn services(&self) -> Vec<u128>;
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

/// The language of the earphones with this Bluetooth name and these services (UUIDs; may be empty when Windows doesn't say).
pub fn talk(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    nothing::find(name, services).or_else(|| oppo::find(name, services)).or_else(|| samsung::find(name, services)).or_else(|| sony::find(name, services))
}
