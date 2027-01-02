//! OnePlus, OPPO and realme, which share one language. What is known about it, and from whom: `CREDITS.md`.
//!
//! A message: AA, length of the rest (7 bits per byte), control, 0, command (2 bytes), number, length of the contents (2), contents;
//! all little-endian. An answer has the command of its question with the highest bit set, and begins with 0 when all is well.
//! There is no checksum. Only the commands in this file are ever sent: others find, restart, pair or update the earphones.
use super::{Charge, Control, State, Talk, What};
use std::time::{Duration, Instant, UNIX_EPOCH};

const MAIN: u128 = 0x0000079a_d102_11e1_9b23_00025b00a5a5;
/// Nothing, CMF and others use this one too, so it doesn't tell whose earphones these are.
const OLDER: u128 = 0x00001107_d102_11e1_9b23_00025b00a5a5;
/// The plain serial port: only some of realme talk there. On OnePlus it is the chip maker's own tool.
const SERIAL: u128 = 0x00001101_0000_1000_8000_00805f9b34fb;

const START: u8 = 0xAA;
const LONGEST: usize = 1024;
const MOST_ANSWERS: usize = 8;
/// Orders waiting for their confirmation.
const MOST_ORDERS: usize = 16;

/// The highest bit makes an answer of a question.
const ANSWER: u16 = 0x8000;
// What the earphones have and how it is set.
const ASK_MODEL: u16 = 0x0103;
const ASK_CHARGE: u16 = 0x0106;
const ASK_NOISE: u16 = 0x010C;
const ASK_TONE: u16 = 0x010F;
const ASK_SWITCH: u16 = 0x010D;
const ASK_EARS: u16 = 0x0109;
const ASK_COMMANDS: u16 = 0x0100;
// Their news: what there is, asking for it, and how it comes.
const ASK_NEWS: u16 = 0x0200;
const WANT_SOME: u16 = 0x0205;
const WANT_ONE: u16 = 0x0201;
const NEWS: u16 = 0x0204;
const NEWS_OF_SWITCH: u16 = 0x0503;
const NEWS_OF_TONE: u16 = 0x0504;
// Orders, and the one thing they ask of us.
const ORDER_NOISE: u16 = 0x0404;
const ORDER_TONE: u16 = 0x0406;
const ORDER_SWITCH: u16 = 0x0403;
const WHAT_TIME: u16 = 0x0500;

const IN_EAR: u8 = 0x04;
const LOW_DELAY: u8 = 0x06;
const TWO_DEVICES: u8 = 0x11;

const SWITCH: [&str; 2] = ["Off", "On"];
const OFF: &str = "Off";
const CANCELLING: &str = "Noise cancelling";
const TRANSPARENCY: &str = "Transparency";
const ADAPTIVE: &str = "Adaptive";
const AUTO: &str = "Auto";

/// A choice and its number on the air; for noise the number of the bit.
type Choices = &'static [(&'static str, u8)];

struct Noise {
    modes: Choices,
    strengths: Choices,
    /// Bits that are only told, never set.
    told: Choices,
}

const NEW: Noise = Noise { modes: &[(OFF, 0), (CANCELLING, 1), (TRANSPARENCY, 2)], strengths: &[("Low", 6), ("Medium", 5), ("High", 4), (AUTO, 7)], told: &[(OFF, 3), (TRANSPARENCY, 8)] };
const NEW_ADAPTIVE: Noise = Noise { modes: &[(OFF, 0), (CANCELLING, 1), (TRANSPARENCY, 2), (ADAPTIVE, 11)], ..NEW };
const SIMPLE: Noise = Noise { modes: &[(OFF, 1), (CANCELLING, 0), (TRANSPARENCY, 2)], strengths: &[], told: &[(TRANSPARENCY, 3)] };
const OLD: Noise = Noise { modes: &[(OFF, 0), (CANCELLING, 3), (TRANSPARENCY, 1)], strengths: &[("Low", 2), ("High", 3)], told: &[] };
const OLD_AUTO: Noise = Noise { strengths: &[("Low", 2), ("High", 3), (AUTO, 4)], ..OLD };
const REALME: Noise = Noise { strengths: &[("Low", 2), ("Medium", 4), ("High", 3), (AUTO, 5)], ..OLD };
const REALME_THREE: Noise = Noise { strengths: &[("Low", 2), ("Medium", 4), ("High", 3)], ..OLD };
const REALME_ONE: Noise = Noise { strengths: &[], told: &[(CANCELLING, 2), (CANCELLING, 4), (CANCELLING, 5)], ..OLD };

const SOUND: Choices = &[("Natural", 0), ("Bass", 1), ("Vocals", 2), ("Clear bass", 3)];
const ORIGINAL: Choices = &[("Original", 0), ("Bass", 1), ("Vocals", 2)];
const ORIGINAL_TWO: Choices = &[("Original", 0), ("Bass", 1)];
const BALANCED: Choices = &[("Balanced", 0), ("Bass", 1), ("Vocals", 2)];
const BALANCED_NORD: Choices = &[("Balanced", 3), ("Bass", 5), ("Vocals", 4)];
const BALANCED_BOLD: Choices = &[("Balanced", 0), ("Bass", 1), ("Bold", 2), ("Vocals", 3)];
const BALANCED_TURNED: Choices = &[("Balanced", 0), ("Bass", 2), ("Vocals", 1)];

struct Model {
    name: &'static str,
    /// The product numbers it tells. Some tell that of another model.
    ids: &'static [u32],
    /// It never tells its number, so its name has to do.
    silent: bool,
    noise: Option<Noise>,
    tone: Choices,
    switches: &'static [u8],
    /// It has the sensor that tells whether it is in the ear. Without it they say "out" for ever.
    sensor: bool,
    /// A neckband with one battery.
    single: bool,
    serial: bool,
}

const PLAIN: Model = Model { name: "", ids: &[], silent: false, noise: None, tone: &[], switches: &[], sensor: false, single: false, serial: false };
const SILENT: Model = Model { silent: true, ..PLAIN };
const OF_REALME: Model = Model { serial: true, ..PLAIN };
const ALL: &[u8] = &[IN_EAR, LOW_DELAY, TWO_DEVICES];

/// What two lists of models agree on and somebody has tried on real ones (not on Buds Pro 2R, which the lists give the same
/// numbers as Buds Pro 2). The rest is left out, even where the earphones would answer. The two lists (QuickBuds, Amplura) aren't
/// independent: both go back to the data of the maker's app HeyMelody, and the second also took from the first. Where they agree
/// it may be one source; the trials on real earphones are the second.
const MODELS: &[Model] = &[
    Model { name: "OnePlus Buds 3", ids: &[0x063C14], noise: Some(NEW), tone: BALANCED, switches: ALL, sensor: true, ..PLAIN },
    Model { name: "OnePlus Buds 4", ids: &[0x065414], noise: Some(NEW_ADAPTIVE), tone: BALANCED_TURNED, switches: ALL, sensor: true, ..PLAIN },
    Model { name: "OnePlus Buds Pro", ids: &[0x060C14], noise: Some(OLD_AUTO), tone: &[("Balanced", 0), ("Bass", 1), ("Vocals", 2), ("Bright", 3)], ..PLAIN },
    Model { name: "OnePlus Buds Pro 2", ids: &[0x062014], noise: Some(NEW), tone: &[("Balanced", 0), ("Bass", 1), ("Vocals", 2), ("Bold", 3)], sensor: true, ..PLAIN },
    Model { name: "OnePlus Buds Pro 2R", ids: &[0x063414], noise: Some(NEW), tone: &[("Balanced", 0), ("Bass", 1), ("Vocals", 2), ("Bold", 3)], ..PLAIN },
    Model { name: "OnePlus Buds Pro 3", ids: &[0x064014], noise: Some(NEW), tone: &[("Balanced", 0), ("Bass", 3), ("Vocals", 2), ("Bold", 1)], switches: &[IN_EAR, TWO_DEVICES], sensor: true, ..PLAIN },
    Model { name: "OnePlus Buds Pro 4", ids: &[0x067814], noise: Some(NEW), switches: ALL, sensor: true, ..PLAIN },
    Model { name: "OnePlus Buds Z2", ids: &[0x061014], noise: Some(OLD), switches: &[IN_EAR, LOW_DELAY], sensor: true, ..PLAIN },
    Model { name: "OnePlus Buds Ace", ids: &[0x062814], noise: Some(SIMPLE), switches: &[LOW_DELAY], ..PLAIN },
    Model { name: "OnePlus Buds Clip", ids: &[0x06E410], switches: ALL, ..PLAIN },
    Model { name: "OnePlus Nord Buds 2", ids: &[0x062414], noise: Some(SIMPLE), tone: BALANCED_BOLD, switches: &[LOW_DELAY], ..PLAIN },
    Model { name: "OnePlus Nord Buds 2r", ids: &[0x062C14], tone: &[("Balanced", 0), ("Bass", 2), ("Bold", 1)], switches: &[LOW_DELAY], ..SILENT },
    Model { name: "OnePlus Nord Buds 3", ids: &[0x065014], noise: Some(SIMPLE), tone: BALANCED_NORD, switches: &[LOW_DELAY, TWO_DEVICES], ..PLAIN },
    Model { name: "OnePlus Nord Buds 3 Pro", ids: &[0x064414], noise: Some(NEW), tone: BALANCED_NORD, switches: ALL, sensor: true, ..PLAIN },
    Model { name: "OnePlus Nord Buds 3r", ids: &[0x065854], tone: BALANCED, switches: &[LOW_DELAY, TWO_DEVICES], ..SILENT },
    Model { name: "OnePlus Nord Buds 4", ids: &[0x067014], noise: Some(NEW), tone: BALANCED_TURNED, switches: ALL, sensor: true, ..SILENT },
    Model { name: "OnePlus Nord Buds 4 Pro", ids: &[0x066814], noise: Some(NEW), tone: BALANCED, switches: ALL, sensor: true, ..PLAIN },
    Model { name: "OnePlus BulletsWireless Z2 ANC", ids: &[0x050C14], noise: Some(SIMPLE), tone: BALANCED_BOLD, single: true, ..PLAIN },
    Model { name: "OnePlus Bullets Wireless Z3", ids: &[0x051014], tone: BALANCED_BOLD, single: true, ..PLAIN },
    Model { name: "OPPO Enco Air2 Pro", ids: &[0x063810], noise: Some(SIMPLE), tone: ORIGINAL, switches: &[IN_EAR], sensor: true, ..PLAIN },
    Model { name: "OPPO Enco Air3 Pro", ids: &[0x065C10], noise: Some(NEW), tone: ORIGINAL_TWO, switches: ALL, ..PLAIN },
    Model { name: "OPPO Enco Air3i", ids: &[0x067010], tone: ORIGINAL, switches: &[LOW_DELAY], ..SILENT },
    Model { name: "OPPO Enco Air5", ids: &[0x06D810], noise: Some(NEW), tone: &[("Original", 0), ("Bass", 2), ("Vocals", 1)], switches: ALL, sensor: true, ..SILENT },
    Model { name: "OPPO Enco Air5 Pro", ids: &[0x06C410], noise: Some(NEW), tone: ORIGINAL, switches: &[IN_EAR, TWO_DEVICES], sensor: true, ..PLAIN },
    Model { name: "OPPO Enco Buds", ids: &[0x062410], switches: &[LOW_DELAY], ..PLAIN },
    Model { name: "OPPO Enco Buds2", ids: &[0x060C12, 0x064810], tone: ORIGINAL, switches: &[LOW_DELAY], ..PLAIN },
    Model { name: "OPPO Enco Buds2 Pro", ids: &[0x068010], tone: &[("Balanced", 0), ("Bass", 2), ("Bold", 1)], ..SILENT },
    Model { name: "OPPO Enco Buds3 Pro", ids: &[0x06A850], switches: &[LOW_DELAY, TWO_DEVICES], ..SILENT },
    Model { name: "OPPO Enco Free2", ids: &[0x062010], noise: Some(SIMPLE), tone: ORIGINAL, switches: &[IN_EAR, TWO_DEVICES], ..PLAIN },
    Model { name: "OPPO Enco Free3", ids: &[0x066010], noise: Some(NEW), tone: ORIGINAL_TWO, switches: &[IN_EAR, LOW_DELAY], sensor: true, ..PLAIN },
    Model { name: "OPPO Enco Free4", ids: &[0x068C10], noise: Some(NEW), ..PLAIN },
    Model { name: "OPPO Enco X", ids: &[0x061410], noise: Some(OLD), switches: &[IN_EAR], sensor: true, ..PLAIN },
    Model { name: "OPPO Enco X4", ids: &[0x06EC10], noise: Some(NEW), switches: ALL, sensor: true, ..PLAIN },
    Model { name: "realme Buds Air 3 Neo", ids: &[0x061812], switches: &[LOW_DELAY], ..OF_REALME },
    Model { name: "realme Buds Air 3S", ids: &[0x061012, 0x200006], tone: SOUND, ..OF_REALME },
    Model { name: "realme Buds Air 5", ids: &[0x062012, 0x062414], noise: Some(REALME_ONE), tone: SOUND, switches: &[IN_EAR, LOW_DELAY], sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air 5 Pro", ids: &[0x061C12, 0x060C12], noise: Some(REALME), sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air6", ids: &[0x063412], noise: Some(REALME), tone: SOUND, switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air6 Pro", ids: &[0x063012], noise: Some(REALME), tone: SOUND, switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air7", ids: &[0x064812], noise: Some(REALME), tone: SOUND, switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air7 Pro", ids: &[0x064C12], noise: Some(REALME), tone: SOUND, switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air8", ids: &[0x066812, 0x065812], noise: Some(REALME), tone: SOUND, switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Air8 Pro", ids: &[0x066C12], noise: Some(REALME), switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Clip", ids: &[0x065C12], tone: SOUND, ..OF_REALME },
    Model { name: "realme Buds T100", ids: &[0x060020, 0x061412], switches: &[LOW_DELAY], ..OF_REALME },
    Model { name: "realme Buds T110", ids: &[0x062812], switches: &[LOW_DELAY], ..OF_REALME },
    Model { name: "realme Buds T200", ids: &[0x065452], noise: Some(REALME_ONE), tone: SOUND, switches: &[LOW_DELAY, TWO_DEVICES], ..OF_REALME },
    Model { name: "realme Buds T200 Lite", ids: &[0x065052], tone: SOUND, switches: &[LOW_DELAY, TWO_DEVICES], ..OF_REALME },
    Model { name: "realme Buds T200x", ids: &[0x065852], noise: Some(REALME_ONE), tone: SOUND, switches: &[LOW_DELAY, TWO_DEVICES], ..OF_REALME },
    Model { name: "realme Buds T300", ids: &[0x062412], silent: true, noise: Some(REALME_ONE), tone: SOUND, switches: &[LOW_DELAY], ..OF_REALME },
    Model { name: "realme Buds T310", ids: &[0x063C12], noise: Some(REALME_THREE), tone: SOUND, switches: &[LOW_DELAY, TWO_DEVICES], ..OF_REALME },
    Model { name: "realme Buds T500", ids: &[0x067052], tone: SOUND, switches: &[LOW_DELAY], ..OF_REALME },
    Model { name: "realme Buds T500 Pro", ids: &[0x066452], noise: Some(REALME), tone: SOUND, switches: ALL, sensor: true, ..OF_REALME },
    Model { name: "realme Buds Wireless 3", ids: &[0x050812, 0x200005], noise: Some(REALME_ONE), tone: SOUND, switches: &[LOW_DELAY, TWO_DEVICES], single: true, ..OF_REALME },
    Model { name: "realme Buds Wireless 5 ANC", ids: &[0x051412], noise: Some(REALME), tone: SOUND, switches: &[LOW_DELAY, TWO_DEVICES], single: true, ..OF_REALME },
];

struct Oppo {
    /// None: only the battery is asked for.
    model: Option<&'static Model>,
    /// The earphones said that they are this model, or are known never to say it.
    sure: bool,
    services: Vec<u128>,
    next: u8,
    kept: Vec<u8>,
    /// They can't take the command for several kinds of news at once.
    one_by_one: bool,
    told_what: bool,
    strength: Option<&'static str>,
    /// They said "auto" by themselves. Asked again, some name the strength that auto has picked.
    auto: bool,
    ears: [Option<bool>; 2],
    /// Orders that aren't confirmed yet, the oldest first.
    orders: Vec<Order>,
    told_time: Option<Instant>,
}

struct Order {
    command: u16,
    number: u8,
    /// Which switch; the confirmation doesn't say it.
    switch: u8,
    /// Once it is done, "auto" is over.
    ends_auto: bool,
}

/// Models are written with and without a space ("Air 5", "Air5"), and without "OPPO".
fn plain(name: &str) -> String {
    let name: String = name.to_lowercase().split_whitespace().collect();
    name.strip_prefix("oppo").map(str::to_string).unwrap_or(name)
}

pub fn find(name: &str, services: &[u128]) -> Option<Box<dyn Talk>> {
    let short = plain(name);
    let model = MODELS.iter().find(|m| plain(m.name) == short);
    if model.is_none() {
        let name = name.to_lowercase();
        // Letters only, so that "Buds9" is "buds", but "Encore" isn't "enco".
        let has = |known: &[&str]| name.split(|c: char| !c.is_alphabetic()).any(|word| known.contains(&word));
        if !(has(&["oneplus", "oppo", "realme", "enco"]) && has(&["buds", "enco", "bullets", "bulletswireless"]) && services.contains(&MAIN)) {
            return None;
        }
    }
    let mut ours = vec![MAIN, OLDER];
    ours.extend(Some(SERIAL).filter(|_| model.is_some_and(|m| m.serial)));
    if ours.iter().any(|s| services.contains(s)) {
        ours.retain(|s| services.contains(s));
    }
    let sure = model.is_some_and(|m| m.silent);
    Some(Box::new(Oppo {
        model, sure, services: ours, next: 1, kept: Vec::new(), one_by_one: false, told_what: false, strength: None, auto: false, ears: [None; 2], orders: Vec::new(), told_time: None,
    }))
}

fn frame(command: u16, number: u8, contents: &[u8]) -> Vec<u8> {
    let (c, n) = (command.to_le_bytes(), (contents.len() as u16).to_le_bytes());
    // Nothing TermiPlay sends is longer than a length of one byte can say.
    let mut message = vec![START, contents.len() as u8 + 7, 0, 0, c[0], c[1], number, n[0], n[1]];
    message.extend(contents);
    message
}

/// What they get when they want to know the time; left without it, some hang up.
fn time(number: u8, seconds: u32) -> Vec<u8> {
    let s = seconds.to_le_bytes();
    frame(WHAT_TIME | ANSWER, number, &[0, s[0], s[1], s[2], s[3]])
}

/// What the earphones said about `what`. `now` is None when it is a setting TermiPlay has no name for.
fn say(state: &mut State, what: What, choices: Vec<&'static str>, now: Option<usize>) {
    state.controls.retain(|c| c.what != what);
    state.controls.push(Control { what, choices, now });
    state.controls.sort_by_key(|c| c.what);
}

fn offer(state: &mut State, what: What, choices: Choices, now: Option<&str>) {
    say(state, what, choices.iter().map(|c| c.0).collect(), choices.iter().position(|c| Some(c.0) == now));
}

fn switch(id: u8) -> Option<What> {
    Some(match id {
        IN_EAR => What::InEar,
        LOW_DELAY => What::LowDelay,
        TWO_DEVICES => What::TwoDevices,
        _ => return None,
    })
}

/// A whole message from the earphones. `behind` also has what follows the contents: some say a length that is too short.
/// Buds Pro and others say one that is too long in their news; then `said` is what is there.
struct Heard {
    command: u16,
    number: u8,
    said: Vec<u8>,
    behind: Vec<u8>,
}

impl Oppo {
    fn send(&mut self, command: u16, contents: &[u8]) -> Vec<u8> {
        let number = self.next;
        // FF is what they use themselves.
        self.next = if self.next >= 0xFE { 1 } else { self.next + 1 };
        frame(command, number, contents)
    }

    /// The model, once it is sure which one it is.
    fn sure(&self) -> Option<&'static Model> {
        self.model.filter(|_| self.sure)
    }

    /// Takes the first whole message out of `kept`.
    fn take(&mut self) -> Option<Heard> {
        let mut at = 0;
        let found = loop {
            match self.kept[at..].iter().position(|b| *b == START) {
                Some(next) => at += next,
                None => {
                    at = self.kept.len();
                    break None;
                }
            }
            let rest = &self.kept[at..];
            // The length needs one or two bytes up to LONGEST.
            let (length, head) = match rest {
                [_, short @ 0..=0x7F, ..] => (*short as usize, 2),
                [_, low, high @ 0..=0x7F, ..] => ((*low & 0x7F) as usize | (*high as usize) << 7, 3),
                [_] | [_, _] => break None,
                _ => (0, 0),
            };
            if !(7..=LONGEST).contains(&length) {
                at += 1;
                continue;
            }
            let Some(fields) = rest.get(head..head + 7) else { break None };
            let contents = fields[5] as usize | (fields[6] as usize) << 8;
            // 4 and 8 come with what they say by themselves. 1 to 3 is a message in slices, which none of these is.
            let known = matches!(fields[0], 0 | 4 | 8) && fields[1] == 0 && matches!(fields[3], 0x81 | 0x82 | 0x84 | 0x02 | 0x05);
            let news = u16::from_le_bytes([fields[2], fields[3]]) == NEWS;
            if !known || contents + 7 > length && !news {
                at += 1;
                continue;
            }
            let contents = contents.min(length - 7);
            let Some(behind) = rest.get(head + 7..head + length) else { break None };
            let heard = Heard { command: u16::from_le_bytes([fields[2], fields[3]]), number: fields[4], said: behind[..contents].to_vec(), behind: behind.to_vec() };
            at += head + length;
            break Some(heard);
        };
        self.kept.drain(..at);
        found
    }

    /// The questions for everything this model has.
    fn questions(&mut self) -> Vec<Vec<u8>> {
        let Some(model) = self.sure() else { return Vec::new() };
        let mut questions: Vec<(u16, Vec<u8>)> = Vec::new();
        questions.extend(model.noise.as_ref().map(|_| (ASK_NOISE, vec![1, 1])));
        questions.extend(Some((ASK_TONE, vec![])).filter(|_| !model.tone.is_empty()));
        // Each switch in a question of its own: asked for many together, some hang up.
        questions.extend(model.switches.iter().map(|id| (ASK_SWITCH, vec![1, *id])));
        questions.extend(Some((ASK_EARS, vec![])).filter(|_| model.sensor));
        questions.into_iter().map(|(command, contents)| self.send(command, &contents)).collect()
    }

    fn product(&mut self, said: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let (Some(model), [0, a, b, c, ..]) = (self.model, said) else { return Vec::new() };
        if !model.ids.contains(&u32::from_le_bytes([*a, *b, *c, 0])) {
            // Another model under this name: its numbers may mean something else.
            (self.model, self.sure) = (None, false);
            (state.model, state.worn) = (None, None);
            state.controls.clear();
            return Vec::new();
        }
        state.model = Some(model.name.to_string());
        if std::mem::replace(&mut self.sure, true) {
            return Vec::new();
        }
        let mut next = vec![self.send(ASK_NEWS, &[])];
        next.extend(self.questions());
        next
    }

    /// `pairs`: how many, and then part and value of each. `whole`: an answer, which names all that is there; news may name one part.
    fn battery(&self, pairs: &[u8], whole: bool, state: &mut State) {
        let Some(parts) = all(pairs) else { return };
        if whole {
            (state.left, state.right, state.whole) = (None, None, None);
        }
        for (part, value) in parts {
            let charge = Some(Charge { percent: value & 0x7F, charging: value & 0x80 != 0 }).filter(|c| (1..=100).contains(&c.percent));
            match part {
                1 if self.model.is_some_and(|m| m.single) => state.whole = charge,
                1 => state.left = charge,
                2 => state.right = charge,
                // The closed case is left out, or 0: what it said last stays.
                _ if value & 0x7F == 0 => {}
                _ => state.case = charge,
            }
        }
    }

    /// Bits: 1 out of the case, 2 in the ear, 4 the case is open, 8 the other one fell out.
    fn worn(&mut self, pairs: &[u8], state: &mut State) {
        let Some(parts) = all(pairs).filter(|p| p.iter().all(|p| p.1 <= 0x0F)) else { return };
        for (part, value) in parts {
            if let Some(ear) = self.ears.get_mut(part as usize - 1) {
                *ear = Some(value & 2 != 0);
            }
        }
        if let [Some(left), Some(right)] = self.ears {
            state.worn = Some([left, right]);
        }
    }

    fn noise(&mut self, noise: &Noise, mask: &[u8], by_itself: bool, state: &mut State) {
        let mask = mask.iter().take(4).rev().fold(0u32, |all, byte| all << 8 | *byte as u32);
        // None or several at once: no mode known here, and the old one isn't true any more either.
        let bit = Some(mask.trailing_zeros() as u8).filter(|_| mask.count_ones() == 1);
        let of = |list: Choices| list.iter().find(|c| Some(c.1) == bit).map(|c| c.0);
        let strength = of(noise.strengths);
        let mode = strength.map(|_| CANCELLING).or(of(noise.modes)).or(of(noise.told));
        // An answer may name the strength that auto has picked, which doesn't end it; another mode does.
        if by_itself || mode != Some(CANCELLING) {
            self.auto = strength == Some(AUTO);
        }
        if mode == Some(CANCELLING) {
            self.strength = if self.auto && strength.is_some() { Some(AUTO) } else { strength };
        }
        offer(state, What::Noise, noise.modes, mode);
        if !noise.strengths.is_empty() {
            offer(state, What::Strength, noise.strengths, self.strength);
        }
    }

    fn switches(&self, model: &Model, pairs: &[u8], state: &mut State) {
        let Some((count, pairs)) = pairs.split_first() else { return };
        for pair in pairs.chunks_exact(2).take(*count as usize) {
            if let (Some(what), 0 | 1, true) = (switch(pair[0]), pair[1], model.switches.contains(&pair[0])) {
                say(state, what, SWITCH.to_vec(), Some(pair[1] as usize));
            }
        }
    }

    fn heard(&mut self, heard: Heard, state: &mut State) -> Vec<Vec<u8>> {
        let (command, said) = (heard.command, &heard.said[..]);
        match (command, said) {
            (c, [0, pairs @ ..]) if c == ASK_CHARGE | ANSWER => self.battery(pairs, true, state),
            (NEWS, [1, pairs @ ..]) => self.battery(pairs, false, state),
            (c, _) if c == ASK_MODEL | ANSWER => return self.product(said, state),
            // The time is the same for every model, so this one needn't be sure. Once a second is enough for any of them.
            (WHAT_TIME, _) if self.model.is_some() => {
                if self.told_time.is_some_and(|last| last.elapsed() < Duration::from_secs(1)) {
                    return Vec::new();
                }
                self.told_time = Some(Instant::now());
                return vec![time(heard.number, UNIX_EPOCH.elapsed().unwrap_or_default().as_secs() as u32)];
            }
            // The list is longer than some say it is.
            (c, [0, ..]) if c == ASK_COMMANDS | ANSWER => self.one_by_one = heard.behind.get(1 + 22 / 8).is_none_or(|b| b & 1 << (22 % 8) == 0),
            _ => {}
        }
        let Some(model) = self.sure() else { return Vec::new() };
        state.model = Some(model.name.to_string());
        let noise = model.noise.as_ref();
        let tone = |id: u8, state: &mut State| {
            if !model.tone.is_empty() {
                say(state, What::Tone, model.tone.iter().map(|t| t.0).collect(), model.tone.iter().position(|t| t.1 == id));
            }
        };
        match (command & !ANSWER, command & ANSWER != 0, said) {
            (ASK_NOISE, true, [0, 1, 1, mask @ ..]) if !mask.is_empty() => noise.into_iter().for_each(|n| self.noise(n, mask, false, state)),
            (NEWS, false, [3, 1, 1, mask @ ..]) if !mask.is_empty() => noise.into_iter().for_each(|n| self.noise(n, mask, true, state)),
            // realme also leaves out the kind.
            (NEWS, false, [3, 1, mask]) if model.serial => noise.into_iter().for_each(|n| self.noise(n, &[*mask], true, state)),
            (ASK_TONE, true, [0, id, ..]) | (NEWS_OF_TONE, false, [id, ..]) => tone(*id, state),
            (ASK_SWITCH, true, [0, ..]) => self.switches(model, &heard.behind[1..], state),
            (NEWS_OF_SWITCH, false, _) => self.switches(model, said, state),
            (NEWS, false, [5, on]) => self.switches(model, &[1, LOW_DELAY, *on], state),
            (ASK_EARS, true, [0, pairs @ ..]) | (NEWS, false, [2, pairs @ ..]) if model.sensor => self.worn(pairs, state),
            (ASK_NEWS, true, [0, _, offered @ ..]) if !self.told_what => {
                self.told_what = true;
                let wanted: Vec<u8> = [1, 2, 3].into_iter().filter(|kind| offered.contains(kind)).collect();
                if self.one_by_one {
                    return wanted.into_iter().map(|kind| self.send(WANT_ONE, &[kind])).collect();
                }
                if !wanted.is_empty() {
                    return vec![self.send(WANT_SOME, &[&[wanted.len() as u8], &wanted[..]].concat())];
                }
            }
            (ORDER_NOISE | ORDER_TONE | ORDER_SWITCH, true, _) => return self.confirmed(command & !ANSWER, heard.number, said).into_iter().collect(),
            _ => {}
        }
        Vec::new()
    }

    /// "Accepted" doesn't mean done, and a refusal has to be seen too: asks how it is now, once for each order.
    fn confirmed(&mut self, command: u16, number: u8, said: &[u8]) -> Option<Vec<u8>> {
        let same = |o: &Order| o.command == command;
        // Some realme confirm with a number of their own.
        let at = self.orders.iter().position(|o| same(o) && o.number == number).or_else(|| self.orders.iter().position(same))?;
        let order = self.orders.remove(at);
        if order.ends_auto && said.first() == Some(&0) {
            self.auto = false;
        }
        Some(match command {
            ORDER_NOISE => self.send(ASK_NOISE, &[1, 1]),
            ORDER_TONE => self.send(ASK_TONE, &[]),
            _ => self.send(ASK_SWITCH, &[1, order.switch]),
        })
    }

    /// The command and contents that switch `what` to the choice with this name.
    fn order(&self, model: &Model, what: What, choice: &str) -> Option<(u16, Vec<u8>)> {
        let of = |list: Choices| list.iter().find(|c| c.0 == choice).map(|c| c.1);
        let bit = |bit: u8| match bit {
            0..8 => vec![1, 1, 1 << bit],
            _ => vec![1, 1, 0, 1 << (bit - 8)],
        };
        let id = match what {
            What::Noise => {
                let noise = model.noise.as_ref()?;
                // The newer ones have a number for "as strong as last time"; for the others TermiPlay remembers it.
                let back = self.strength.filter(|_| choice == CANCELLING && noise.told.iter().all(|t| t.0 != OFF));
                let again = back.and_then(|back| noise.strengths.iter().find(|s| s.0 == back)).map(|s| s.1);
                return Some((ORDER_NOISE, bit(again.or(of(noise.modes))?)));
            }
            What::Strength => return Some((ORDER_NOISE, bit(of(model.noise.as_ref()?.strengths)?))),
            What::Tone => return Some((ORDER_TONE, vec![of(model.tone)?])),
            What::InEar => IN_EAR,
            What::LowDelay => LOW_DELAY,
            What::TwoDevices => TWO_DEVICES,
            _ => return None,
        };
        let on = SWITCH.iter().position(|c| *c == choice)? as u8;
        model.switches.contains(&id).then(|| (ORDER_SWITCH, vec![id, on]))
    }
}

/// All pairs, if there are as many as the first byte says, and each part is there only once.
fn all(pairs: &[u8]) -> Option<Vec<(u8, u8)>> {
    let (count, pairs) = pairs.split_first()?;
    let pairs: Vec<(u8, u8)> = if pairs.len() == *count as usize * 2 { pairs.chunks_exact(2).map(|p| (p[0], p[1])).collect() } else { return None };
    let fine = (1..=3).contains(count) && (0..pairs.len()).all(|i| (1..=3).contains(&pairs[i].0) && pairs[..i].iter().all(|p| p.0 != pairs[i].0));
    fine.then_some(pairs)
}

impl Talk for Oppo {
    fn services(&self) -> Vec<u128> {
        self.services.clone()
    }

    fn hello(&mut self) -> Vec<Vec<u8>> {
        if self.model.is_none() {
            return self.ask();
        }
        let mut first: Vec<Vec<u8>> = [ASK_COMMANDS, ASK_MODEL, ASK_CHARGE].into_iter().map(|q| self.send(q, &[])).collect();
        if self.sure {
            first.push(self.send(ASK_NEWS, &[]));
        }
        first.extend(self.questions());
        first
    }

    fn read(&mut self, bytes: &[u8], state: &mut State) -> Vec<Vec<u8>> {
        let mut answers = Vec::new();
        for piece in bytes.chunks(1024) {
            self.kept.extend(piece);
            while let Some(heard) = self.take() {
                let more = self.heard(heard, state);
                // Nobody has that many questions at once.
                if answers.len() < MOST_ANSWERS {
                    answers.extend(more);
                }
            }
        }
        answers
    }

    fn set(&mut self, what: What, choice: usize, state: &State) -> Vec<Vec<u8>> {
        let chosen = state.controls.iter().find(|c| c.what == what).and_then(|c| c.choices.get(choice));
        let Some((command, contents)) = self.sure().zip(chosen).and_then(|(model, chosen)| self.order(model, what, chosen)) else { return Vec::new() };
        if self.orders.len() >= MOST_ORDERS {
            self.orders.remove(0);
        }
        // "On" of the newer ones goes back to what it was, which may be auto.
        let ends_auto = command == ORDER_NOISE && chosen.is_some_and(|chosen| ![AUTO, CANCELLING].contains(chosen));
        self.orders.push(Order { command, number: self.next, switch: contents[0], ends_auto });
        vec![self.send(command, &contents)]
    }

    fn ask(&mut self) -> Vec<Vec<u8>> {
        let mut questions = vec![self.send(ASK_CHARGE, &[])];
        if self.model.is_some() && !self.sure {
            questions.push(self.send(ASK_MODEL, &[]));
        }
        questions.extend(self.questions());
        questions
    }
}

#[cfg(test)]
#[path = "oppo_tests.rs"]
mod tests;
