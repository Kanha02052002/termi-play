//! SoundPEATS. Most models have a Qualcomm chip or speak as if they had; the language is in `more::gaia`. Every model answers
//! only what it has. The equalizer can be written but not read, so it is not here.
use super::more::gaia::{Gaia, Row};
use super::{Talk, What};

const ROWS: [Row; 7] = [
    Row { what: What::Noise, get: 0x0310, set: 0x0311, table: &[("Off", 0), ("Noise cancelling", 1), ("Transparency", 2), ("Adaptive", 3), ("Light", 4)], sure: 3, list: false },
    Row { what: What::Strength, get: 0x0324, set: 0x0325, table: &[("Adaptive", 0x11), ("Indoor", 0x12), ("Outdoor", 0x13), ("Traffic", 0x14), ("Wind", 0x16), ("Level 1", 1), ("Level 2", 2), ("Level 3", 3), ("Level 4", 4), ("Level 5", 5)], sure: 0, list: true },
    Row { what: What::Ambient, get: 0x034c, set: 0x034d, table: &[("Voices", 1), ("Standard", 2)], sure: 0, list: true },
    Row::switch(What::Bass, 0x033c, 0x033d),
    Row::switch(What::LowDelay, 0x030e, 0x030f),
    Row::switch(What::InEar, 0x030c, 0x030d),
    Row::switch(What::TwoDevices, 0x0314, 0x0315),
];

/// The models that their app has with this language. Another one is only asked for its battery.
const MODELS: &str = "a8 air3 air3deluxe air3deluxehs air3pro air4 air4lite air4pro air5 air5lite air5pro air5pro+ air6hs air6lite air6pro airclip arc auranebula breezy c1 c30 cc3pro chasers chatfree clear cleardot clearpods clip1 clipc10 \
    covepro cybergear echo engine4 f2 forcepro gofree gofree2 gofree2s gofree2+ h1 h3 hearfit hilistening life life3 linkfree minihs minipro miniprohs opera03 opera05 pearlclip pearlclippro popclip popclip2 q3pro q30hd+ q35hd+ q40hd \
    runfree runfreehs runfreelite runfreelite2 soft sonic sonicpro space spacelite spacepro t3pro trueair2 truengine3se wings2";

/// None when they are not of this brand, or a model that is not known well enough.
pub fn find(name: &str, _services: &[u128]) -> Option<Box<dyn Talk>> {
    let name = name.trim();
    let low = name.to_lowercase();
    // The Capsule3 Pro are made by QCY and speak its language.
    // "TrueFree2" and "TRUEFREE+" are names too.
    let brand = low.split_whitespace().next().unwrap_or_default().trim_end_matches(|c: char| c == '+' || c.is_ascii_digit());
    if !["soundpeats", "truefree"].contains(&brand) || low.replace(' ', "").contains("capsule3pro") || low.contains("watch") || low.contains("speaker") {
        return None;
    }
    let short: String = low.split_whitespace().skip(1).flat_map(str::chars).filter(|c| *c != '-').collect();
    let rows = if MODELS.split_whitespace().any(|m| m == short) { ROWS.to_vec() } else { Vec::new() };
    Some(Box::new(Gaia::new(name.to_string(), [0x0306, 0x0307, 0x0323], false, rows)))
}

#[cfg(test)]
#[path = "soundpeats_tests.rs"]
mod tests;
