//! The page of the headphones or speakers that play now: their batteries, and the switches earphones have themselves.
//! Everything comes from `crate::buds::link`, which looks and talks on its own threads.
use super::*;
use crate::buds::link::{Heard, Line, News, No, Order, View};
use crate::buds::output::Kind;
use crate::buds::{Charge, Control, What};

/// A battery that wasn't heard for longer than this, in seconds, is an old number. Earphones are asked every two minutes.
const OLD: u64 = 300;
/// Below this an earphone's battery is low, and above the second it is charged again.
const LOW: u8 = 15;
const FULL: u8 = 20;
/// How long a switch may stay without an answer, in seconds.
const PATIENCE: u64 = 15;
/// More choices than this are steps of one scale.
const STEPS: usize = 8;
const SIDES: [&str; 4] = ["Left", "Right", "Case", "Battery"];

#[derive(Default)]
pub struct Buds {
    pub view: View,
    /// Windows has answered once.
    known: bool,
    /// What was switched, and since when nothing is known of it.
    since: Option<((What, usize), u64)>,
    /// What was given up, until the link says so too.
    gave: Option<(What, usize)>,
    /// Left, right or the only one was told to be low.
    warned: [bool; 4],
    /// The link knows that the page is open.
    open: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BudsJob {
    /// Talk to the earphones at all, or leave them to other apps.
    Talk,
    Again,
    Set(What, usize),
    /// One step down or up a scale.
    Step(What, bool),
    /// Connect the paired one with this address, or disconnect it.
    Near(u64),
}

/// What the line of the sound says about the output.
pub struct Sign {
    pub kind: Kind,
    /// A Bluetooth device: there is a place for its batteries.
    pub wireless: bool,
    pub name: String,
    /// Left, right and case; or nothing, and then `whole`.
    pub sides: Option<[Option<Level>; 3]>,
    pub whole: Option<Level>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    pub percent: u8,
    pub charging: bool,
    pub low: bool,
    /// Heard a while ago.
    pub old: bool,
}

fn title(w: What) -> &'static str {
    match w {
        What::Noise => "Noise control",
        What::Strength => "Strength of the noise cancelling",
        What::Ambient => "Sounds around you",
        What::Tone => "Equalizer of the earphones",
        What::Bass => "Bass",
        What::LowDelay => "Low delay, for videos and games",
        What::InEar => "Pause when you take one out",
        What::TwoDevices => "Connected to two devices at once",
    }
}

/// What to know before it is changed.
fn beware(w: What) -> Option<&'static str> {
    Some(match w {
        What::Strength => "Choosing one can also turn noise cancelling on.",
        What::Ambient => "Choosing one can also switch to ambient sound.",
        What::TwoDevices => "The next switch can stop the music for a few seconds. Some, such as SoundPEATS, also turn LDAC off, the better sound.",
        _ => return None,
    })
}

fn ago(secs: u64) -> String {
    match secs / 60 {
        m @ 0..60 => count(m.max(1) as usize, "minute"),
        m => count((m / 60) as usize, "hour"),
    }
}

fn low(c: Charge) -> bool {
    c.percent < LOW && !c.charging
}

impl App {
    fn old(&self, h: &Heard) -> bool {
        self.clock > h.at + OLD
    }

    /// None until Windows has said what the output is.
    pub fn buds_sign(&self) -> Option<Sign> {
        let v = &self.buds.view;
        let o = v.output.as_ref()?;
        let level = |h: Option<Heard>| h.map(|h| Level { percent: h.charge.percent, charging: h.charge.charging, low: low(h.charge), old: self.old(&h) });
        let sides = v.parts[..3].iter().any(Option::is_some).then(|| [level(v.parts[0]), level(v.parts[1]), level(v.parts[2])]);
        let whole = level(v.parts[3]).or_else(|| o.battery.map(|percent| Level { percent, charging: false, low: percent < LOW, old: false }));
        Some(Sign { kind: v.kind()?, wireless: o.address.is_some(), name: o.name.clone(), sides, whole })
    }

    // ---- the page ----

    pub(super) fn buds_rows(&self) -> Vec<Row<'_>> {
        let mut all = self.output_rows();
        self.near_rows(&mut all);
        all
    }

    fn output_rows(&self) -> Vec<Row<'_>> {
        let v = &self.buds.view;
        let note = |t: &str| Row::Note(t.into());
        let head = |t: &str| Row::Head(t.into(), String::new());
        let job = |j, t: String| Row::Do(Job::Buds(j), t, None);
        if !self.buds.known {
            return vec![Row::Blank, note("Looking...")];
        }
        let (Some(o), Some(kind)) = (&v.output, v.kind()) else {
            return vec![Row::Blank, note("Windows has no speakers or headphones to play to.")];
        };
        let word = match kind {
            Kind::Speakers if o.address.is_some() => "BLUETOOTH SPEAKER",
            Kind::Speakers => "SPEAKERS",
            Kind::Wired => "WIRED HEADPHONES",
            Kind::Usb => "USB",
            Kind::Screen => "SCREEN OR TV",
            Kind::Wireless => "BLUETOOTH HEADPHONES",
            Kind::Buds => "EARPHONES WITH A CASE",
            Kind::Other => "SOUND OUTPUT",
        };
        let mut all = vec![head(word), Row::Note(v.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| o.name.clone()))];
        if o.address.is_none() {
            if kind == Kind::Speakers {
                all.push(note("If you hear this in headphones: Windows doesn't tell them apart from the speakers on this PC."));
            }
            all.extend([Row::Blank, note("With Bluetooth headphones, their battery and their own switches are here.")]);
            return all;
        }
        all.extend([Row::Blank, head("BATTERY")]);
        all.extend(self.battery_rows(o.battery).into_iter().map(Row::Note));
        all.push(Row::Blank);
        all.push(head("ITS OWN SWITCHES"));
        if v.line != Line::Off {
            v.controls.iter().for_each(|c| self.control_rows(c, &mut all));
        }
        match v.line {
            Line::None => all.push(note("TermiPlay doesn't know the language of this model, so it sends nothing to it. What you see here is what Windows knows. Use the maker's own app for its switches.")),
            Line::Off => all.push(note("TermiPlay leaves them alone. Their own app, for example on your phone, can have them.")),
            Line::Connecting => all.push(note("Connecting...")),
            Line::On if v.controls.is_empty() => all.push(note("They haven't told any switches.")),
            Line::On => {}
            Line::Listening if v.controls.is_empty() => all.extend([
                Row::Note(format!("TermiPlay only reads their battery. Windows doesn't let programs send them anything, so noise cancelling can't be switched from here.{}", if self.stem() { " Press and hold the stem of an AirPod instead." } else { "" })),
                note("It is possible with PodPC, a free program by somebody else. It moves the Bluetooth radio of this PC to another driver, which can upset other Bluetooth devices. TermiPlay doesn't install it. If you do, the switch appears here."),
            ]),
            Line::Listening => all.push(note("Switched through PodPC on this PC. Which one is on now can't be seen here, and not every model has all of them. \"Off\" may also change a setting in the AirPods themselves.")),
            Line::Waiting(no) => {
                all.push(Row::Warn(match no {
                    No::Refused => "They didn't take the connection. Another app may hold it, for example on your phone, or a second TermiPlay. Close that one. TermiPlay tries again by itself.",
                    No::Unknown => "They don't offer what TermiPlay needs to talk to them. Only what Windows knows is shown.",
                    No::Silent => "They didn't answer. TermiPlay tries again later.",
                    No::Lost => "The connection ended. TermiPlay tries again by itself.",
                }.into()));
                all.push(job(BudsJob::Again, "Try again now".into()));
            }
        }
        if v.line != Line::None {
            all.extend([Row::Blank, job(BudsJob::Talk, format!("Connect to the headphones: {}", if self.set.earphones { "on" } else { "off" })), note("TermiPlay keeps this connection while you listen with them, for the battery. With some models their app on the phone can't connect meanwhile: turn it off here then. The music isn't touched.")]);
        }
        all
    }

    /// Whether these are AirPods with a stem to press.
    fn stem(&self) -> bool {
        let v = &self.buds.view;
        let by_number = || crate::buds::apple::model(v.output.as_ref()?.product?.2);
        v.model.as_deref().or_else(by_number).is_some_and(|m| m.starts_with("AirPods") && !m.contains("Max"))
    }

    fn battery_rows(&self, windows: Option<u8>) -> Vec<String> {
        let v = &self.buds.view;
        let mut all = Vec::new();
        for (i, h) in v.parts.iter().enumerate() {
            let Some(h) = h else { continue };
            let worn = v.worn.and_then(|w| w.get(i).copied()).map_or("", |w| if w { ", in your ear" } else { ", taken out" });
            let more = if self.old(h) { format!(", heard {} ago", ago(self.clock - h.at)) } else { format!("{}{worn}", if h.charge.charging { ", charging" } else { "" }) };
            all.push(format!("{:<8}{:>3}%{more}", SIDES[i], h.charge.percent));
        }
        if v.parts[2].is_none() && v.parts[..2].iter().any(Option::is_some) {
            all.push(format!("{:<8}not heard yet. Most earphones tell it only while the case is open.", SIDES[2]));
        }
        let lasts = self.lasts_row(windows);
        match windows {
            Some(p) if all.is_empty() => all.push(format!("{:<8}{p:>3}%, as Windows knows it", SIDES[3])),
            None if all.is_empty() => all.push("Not known.".into()),
            _ => {}
        }
        all.extend(lasts);
        all
    }

    fn control_rows<'a>(&self, c: &Control, all: &mut Vec<Row<'a>>) {
        let wish = self.buds.view.wish.filter(|w| w.0 == c.what).map(|w| w.1);
        let job = |j, t: String| Row::Do(Job::Buds(j), t, None);
        let name = title(c.what);
        let now = match (wish.and_then(|w| c.choices.get(w)), c.now.and_then(|n| c.choices.get(n))) {
            (Some(w), _) => format!("{}...", w.to_lowercase()),
            (_, Some(n)) => n.to_lowercase(),
            _ => "not known".into(),
        };
        // This one is switched at once, so the warning comes before it.
        let first = c.what == What::TwoDevices;
        let warning = beware(c.what).map(|t| Row::Note(t.into()));
        let (before, after) = if first { (warning, None) } else { (None, warning) };
        all.extend(before);
        if c.choices.len() > STEPS {
            all.extend([Row::Note(format!("{name}: {now}")), job(BudsJob::Step(c.what, true), "  More".into()), job(BudsJob::Step(c.what, false), "  Less".into())]);
        } else if let (2, Some(n)) = (c.choices.len(), c.now) {
            all.push(job(BudsJob::Set(c.what, 1 - n.min(1)), format!("{name}: {now}")));
        } else {
            all.push(Row::Note(format!("{name}:")));
            all.extend(c.choices.iter().enumerate().map(|(i, t)| job(BudsJob::Set(c.what, i), format!("  {t}{}", if wish == Some(i) { "..." } else if wish.is_none() && c.now == Some(i) { "   on now" } else { "" }))));
        }
        all.extend(after);
    }

    pub(super) fn buds_job(&mut self, j: BudsJob) {
        match j {
            BudsJob::Talk => {
                self.set.earphones = !self.set.earphones;
                let on = self.set.earphones;
                self.cmds.extend([Cmd::Buds(Order::Talk(on)), Cmd::Save]);
                self.say(if on { "Connecting to the headphones." } else { "TermiPlay leaves the headphones to their own app. The music goes on." });
            }
            BudsJob::Again => {
                self.cmds.push(Cmd::Buds(Order::Again));
                self.say("Trying to connect...");
            }
            BudsJob::Set(what, n) => self.buds_set(what, n),
            BudsJob::Near(to) => self.near_job(to),
            BudsJob::Step(what, up) => {
                let Some(c) = self.buds.view.controls.iter().find(|c| c.what == what) else { return };
                let wish = self.buds.view.wish.filter(|w| w.0 == what).map(|w| w.1);
                match wish.or(c.now) {
                    Some(n) => {
                        let to = if up { (n + 1).min(c.choices.len() - 1) } else { n.saturating_sub(1) };
                        if to != n {
                            self.buds_set(what, to);
                        }
                    }
                    // Nobody knows where it stands, so it begins at the lowest.
                    None if up => self.buds_set(what, 0),
                    None => self.say("The headphones haven't told where it stands. \"More\" begins at the lowest."),
                }
            }
        }
    }

    fn buds_set(&mut self, what: What, n: usize) {
        // A key that is held down mustn't send the same again and again.
        if self.buds.view.wish != Some((what, n)) {
            self.held(1, |a| a.buds.view.wish = Some((what, n)));
            (self.buds.since, self.buds.gave) = (Some(((what, n), self.clock)), None);
            self.cmds.push(Cmd::Buds(Order::Set(what, n)));
        }
    }

    pub(super) fn buds_news(&mut self, n: News) {
        match n {
            News::View(mut v) => {
                self.buds.known = true;
                // The link still waits for what was given up here.
                if v.wish.is_some() && v.wish == self.buds.gave {
                    v.wish = None;
                } else {
                    self.buds.gave = None;
                }
                let count = |a: &App| if a.mode == Mode::Buds { a.rows(1).len() } else { 0 };
                let was = count(self);
                self.held(1, |a| a.buds.view = *v);
                if count(self) != was {
                    self.rows_moved();
                }
                self.outputs_view();
            }
            // The place for what follows a change of the output.
            News::Moved { .. } => {
                self.buds.warned = [false; 4];
                self.outputs_moved();
            }
            News::Unheeded(what) => {
                self.mode_failed(what);
                self.held(1, |a| a.buds.view.wish = None);
                self.warn("Not changed. Some earphones only switch while you wear them.");
            }
            News::Unsent(what) => {
                self.mode_failed(what);
                self.held(1, |a| a.buds.view.wish = None);
                let level = self.buds.view.controls.iter().any(|c| c.what == What::Ambient && c.now.is_none());
                self.warn(if what == What::Noise && level { format!("Choose a level under \"{}\" first.", title(What::Ambient)) } else { "Not changed. The headphones can't do that now.".into() });
            }
            News::Handed => self.say("Sent to PodPC. AirPods don't tell whether they did it."),
            News::Trouble(e) => {
                self.held(1, |a| a.buds.view.wish = None);
                self.warn(e);
            }
        }
    }

    /// Say once that a battery is low, when nothing else is said at that place.
    pub(super) fn buds_tick(&mut self) {
        // While the page is open they are asked more often.
        let open = self.mode == Mode::Buds;
        if std::mem::replace(&mut self.buds.open, open) != open {
            self.cmds.push(Cmd::Buds(Order::Page(open)));
            self.look_near();
        }
        self.outputs_tick();
        match (self.buds.view.wish, self.buds.since) {
            (None, _) => self.buds.since = None,
            (Some(w), Some((of, at))) if w == of => {
                if self.clock > at + PATIENCE {
                    (self.buds.since, self.buds.gave) = (None, Some(w));
                    self.held(1, |a| a.buds.view.wish = None);
                    self.mode_failed(w.0);
                    self.warn(format!("No answer for {PATIENCE} seconds, so TermiPlay stopped waiting: {}.", title(w.0)));
                }
            }
            (Some(w), _) => self.buds.since = Some((w, self.clock)),
        }
        let v = &self.buds.view;
        let now: [Option<Charge>; 4] = [0, 1, 2, 3].map(|i| match v.parts[i] {
            Some(h) if i != 2 => (!self.old(&h)).then_some(h.charge),
            None if i == 3 && v.parts[..3].iter().all(Option::is_none) => v.output.as_ref()?.battery.map(|percent| Charge { percent, charging: false }),
            _ => None,
        });
        for (i, c) in now.iter().enumerate() {
            let Some(c) = c else { continue };
            if c.charging || c.percent >= FULL {
                self.buds.warned[i] = false;
            } else if low(*c) && !self.buds.warned[i] && self.msg.is_empty() && self.work.is_none() && !self.testing() {
                self.buds.warned[i] = true;
                let p = c.percent;
                self.say(match i {
                    0 => format!("The battery of the left earphone is low: {p}%."),
                    1 => format!("The battery of the right earphone is low: {p}%."),
                    _ => format!("The battery of your headphones is low: {p}%."),
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "buds_tests.rs"]
mod tests;
