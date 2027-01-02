//! AirPods say their battery by Bluetooth LE to everybody around. Their other functions need a channel Windows doesn't give to programs.
use super::State;

/// Apple's part (company 0x004C) of a Bluetooth LE message. None when it isn't from AirPods or Beats, or is damaged.
pub fn heard(_data: &[u8]) -> Option<State> {
    None
}
