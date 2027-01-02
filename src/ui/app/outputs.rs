//! What happens by itself around headphones: a pause when one is taken out or when they are gone, a volume for each output,
//! the time their battery lasts, the key for the noise control, and connecting those that are paired.
use super::*;
use crate::buds::What;
use crate::buds::habits::{self, Act, Ears, Fall};
use crate::buds::link::{Line, Order};
use crate::buds::near::{self, Near, Why};
use crate::buds::output::Kind;
use crate::buds::place::Halt;
use super::buds::BudsJob;

/// Windows never needs this long to connect something, in ms.
const HANGS: f64 = 30_000.0;

#[derive(Default)]
pub struct Outputs {
    ears: Ears,
    /// Left, right, the only one; and Windows' own number, which is coarser than what the headphones say themselves.
    falls: [Fall; 4],
    /// When Windows' own number was last noted.
    noted: u64,
    /// What is paired. None until Windows said it.
    near: Option<Vec<Near>>,
    /// What is being connected or disconnected, and since when.
    turning: Option<(u64, bool, f64)>,
    /// The noise control that the key asked for, and the one that couldn't be had.
    mode: Option<usize>,
    failed: Option<usize>,
}

fn on(b: bool) -> String {
    if b { "on" } else { "off" }.into()
}

impl App {
    // ---- settings ----

    pub(super) fn habit_row(&self, r: SetRow) -> (&'static str, String, &'static str) {
        let h = &self.set.habits;
        match r {
            SetRow::EarOut => ("Earphone out", on(h.ears), "pause when you take one out, go on when it is back"),
            SetRow::Gone => ("Headphones gone", on(h.gone), "pause instead of playing from the speakers"),
            _ => ("Own volume", on(h.apart), "each output keeps its volume, equalizer and surround"),
        }
    }

    pub(super) fn habit_change(&mut self, r: SetRow) {
        let h = &mut self.set.habits;
        match r {
            SetRow::EarOut => h.ears = !h.ears,
            SetRow::Gone => h.gone = !h.gone,
            _ => h.split(!h.apart),
        }
        self.outputs.ears = Ears::default();
        self.cmds.push(Cmd::Habits);
    }

    // ---- pausing ----

    /// The user did something himself.
    pub(super) fn ears_touched(&mut self) {
        self.outputs.ears.touched();
    }

    /// Whether this play or pause key is the earphones' own, for what TermiPlay has just done anyway.
    pub fn ears_echo(&self) -> bool {
        self.outputs.ears.echo(self.t)
    }

    /// Something new was heard from the headphones.
    pub(super) fn outputs_view(&mut self) {
        let v = &self.buds.view;
        for (fall, h) in self.outputs.falls.iter_mut().zip([v.parts[0], v.parts[1], v.parts[3]]) {
            if let Some(h) = h {
                fall.hear(h.charge.percent, h.charge.charging, h.at);
            }
        }
        let (worn, playing) = (v.worn, self.means_to_play());
        if self.set.habits.ears {
            match self.outputs.ears.worn(worn, playing, self.t) {
                Some(Act::Pause) => {
                    self.play_or_not(false);
                    self.say("Paused: you took an earphone out.");
                }
                // Something that has ended begins anew only when somebody wants it.
                Some(Act::Play) if !self.ended && !self.means_to_play() => self.play_or_not(true),
                _ => {}
            }
        }
        self.mode_news();
    }

    /// The headphones are others now, or none.
    pub(super) fn outputs_moved(&mut self) {
        let o = &mut self.outputs;
        (o.ears, o.falls, o.mode, o.failed) = (Ears::default(), Default::default(), None, None);
        self.look_near();
    }

    /// The sound is about to go to another output: nothing is heard until this is done.
    pub fn output_moved(&mut self, halt: Halt, key: Option<String>) {
        self.outputs.ears = Ears::default();
        if halt != Halt::No && (self.more || self.sounding() || self.means_to_play() || self.room_plays()) {
            // Without the switch it only stays silent, and is heard again with the answer.
            let pause = halt == Halt::Gone || self.set.habits.gone;
            if pause {
                self.set_playing(false);
            }
            match halt {
                Halt::Gone => self.say("Paused: the headphones are gone. Press space to go on."),
                _ if pause => self.say("Paused: Windows doesn't answer. Press space, and the music goes on when it does."),
                _ => self.no_answer(),
            }
        }
        let Some(key) = key else { return };
        let s = &mut self.set;
        let was = (s.equalizer.clone(), s.habits.last.clone());
        if s.habits.come(&key, &mut s.volume, &mut s.equalizer, &mut s.surround) {
            if self.set.equalizer != was.0 {
                // A step back would bring the other output's equalizer here.
                self.undo.retain(|s| !matches!(s, Step::Equalizer(_)));
            }
            self.send_volume();
            self.cmds.extend([Cmd::Equalizer, Cmd::Surround]);
        }
        if self.set.habits.last != was.1 {
            self.cmds.push(Cmd::Save);
        }
    }

    /// It plays, and nothing is heard.
    pub fn no_answer(&mut self) {
        self.say("Windows doesn't answer. The music goes on when it does; if not, restart TermiPlay.");
    }

    // ---- time left ----

    /// One line, always there when a battery is known.
    pub(super) fn lasts_row(&self, windows: Option<u8>) -> Option<String> {
        let (p, f) = (&self.buds.view.parts, &self.outputs.falls);
        let parts = [p[0], p[1], p[3]];
        let any = parts.iter().any(Option::is_some);
        if !any && windows.is_none() {
            return None;
        }
        if parts.iter().flatten().any(|h| h.charge.charging) {
            return Some(format!("{:<8}charging", "Lasts"));
        }
        // The one that is empty first counts.
        let left = (0..4).filter(|i| if any { parts.get(*i).is_some_and(Option::is_some) } else { *i == 3 }).filter_map(|i| f[i].left(self.clock)).min();
        Some(format!("{:<8}{}", "Lasts", left.map_or("not known yet".into(), habits::about)))
    }

    pub(super) fn outputs_tick(&mut self) {
        let v = &self.buds.view;
        // Windows tells no time with its number.
        if let Some(p) = v.output.as_ref().and_then(|o| o.battery).filter(|_| v.parts.iter().all(Option::is_none) && self.clock.abs_diff(self.outputs.noted) >= 20) {
            self.outputs.noted = self.clock;
            self.outputs.falls[3].hear(p, false, self.clock);
        }
        if self.outputs.turning.is_some_and(|x| self.t - x.2 > HANGS) {
            self.held(1, |a| a.outputs.turning = None);
            self.warn("Windows didn't answer. Try it in Windows' own Bluetooth settings.");
        }
    }

    // ---- the noise control ----

    /// The key for the next one of what these headphones have.
    pub(super) fn next_mode(&mut self) {
        let v = &self.buds.view;
        let c = v.controls.iter().find(|c| c.what == What::Noise);
        let why = match (&v.output, v.line) {
            (None, _) => "No headphones are connected.",
            (Some(o), _) if o.address.is_none() => "Only Bluetooth headphones have a noise control to switch here.",
            (_, Line::Off) => "TermiPlay leaves these headphones alone. Press U to change that.",
            (_, Line::None) => "TermiPlay doesn't know how to switch these headphones.",
            (_, Line::Connecting) => "Still connecting to the headphones. Try again in a moment.",
            (_, Line::Waiting(_)) => "There is no connection to the headphones. Press U to see why.",
            (_, Line::Listening) if c.is_none() => "AirPods can't be switched from here. Press U to see why.",
            _ if c.is_none() => "These headphones haven't told of a noise control.",
            _ => "",
        };
        let Some(c) = c.filter(|_| why.is_empty()) else { return self.say(why) };
        let wish = v.wish.filter(|w| w.0 == What::Noise).map(|w| w.1);
        // AirPods never tell which one is on: it goes on from the one that was sent last.
        let silent = v.line == Line::Listening;
        let now = wish.or(c.now).or(self.outputs.mode.filter(|_| silent));
        let Some(to) = habits::next(c.choices.len(), now, self.outputs.failed.take()) else { return self.say("These headphones have only one noise control.") };
        self.say("Switching the noise control...");
        self.outputs.mode = Some(to);
        self.buds_job(BudsJob::Set(What::Noise, to));
    }

    /// They told which one is on: that is said, not what was wished.
    fn mode_news(&mut self) {
        let v = &self.buds.view;
        if v.line != Line::On || v.wish.is_some() {
            return;
        }
        let Some((n, t)) = v.controls.iter().find(|c| c.what == What::Noise).and_then(|c| Some((c.now?, *c.choices.get(c.now?)?))) else { return };
        if self.outputs.mode == Some(n) {
            self.outputs.mode = None;
            self.say(format!("Noise control: {}.", t.to_lowercase()));
        }
    }

    /// The headphones didn't do it. The next press goes past it.
    pub(super) fn mode_failed(&mut self, what: What) {
        if what == What::Noise {
            self.outputs.failed = self.outputs.mode.take();
        }
    }

    // ---- paired ones ----

    pub(super) fn look_near(&mut self) {
        if self.mode == Mode::Buds {
            self.cmds.push(Cmd::Near(near::Order::Look));
        }
    }

    pub(super) fn near_rows<'a>(&self, all: &mut Vec<Row<'a>>) {
        let Some(near) = self.outputs.near.as_ref().filter(|n| !n.is_empty()) else { return };
        all.extend([Row::Blank, Row::Head("PAIRED WITH THIS PC".into(), String::new())]);
        for n in near {
            let name = if n.name.trim().is_empty() { if n.kind == Kind::Speakers { "Speaker" } else { "Headphones" } } else { &n.name };
            let now = match self.outputs.turning.filter(|t| t.0 == n.address) {
                Some((_, true, _)) => "connecting...",
                Some(_) => "disconnecting...",
                None if n.connected => "connected",
                None => "not connected",
            };
            all.push(Row::Do(Job::Buds(BudsJob::Near(n.address)), format!("{}: {now}", cut(name, 40)), None));
        }
        all.push(Row::Note("Enter connects one, or disconnects it. New headphones are paired in Windows' own settings.".into()));
    }

    pub(super) fn near_job(&mut self, to: u64) {
        if self.outputs.turning.is_some() {
            return self.say("Wait until the one before is done.");
        }
        let Some(n) = self.outputs.near.iter().flatten().find(|n| n.address == to) else { return };
        let (connect, name) = (!n.connected, cut(&n.name, 30));
        self.held(1, |a| a.outputs.turning = Some((to, connect, a.t)));
        self.cmds.push(Cmd::Near(near::Order::Turn(to, connect)));
        self.say(if connect { format!("Connecting {name}...") } else { format!("Disconnecting {name}...") });
    }

    pub(super) fn near_news(&mut self, n: near::News) {
        match n {
            near::News::All(v) => {
                let count = |a: &App| if a.mode == Mode::Buds { a.rows(1).len() } else { 0 };
                let was = count(self);
                self.held(1, |a| a.outputs.near = Some(v));
                if count(self) != was {
                    self.rows_moved();
                }
            }
            near::News::Done(to, connect, r) => {
                // An answer that comes after it was given up changes only the list.
                if self.outputs.turning.is_none_or(|t| (t.0, t.1) != (to, connect)) {
                    return;
                }
                self.held(1, |a| a.outputs.turning = None);
                match (r, connect) {
                    (Ok(()), true) => {
                        self.say("Connected.");
                        self.cmds.push(Cmd::Buds(Order::Again));
                    }
                    (Ok(()), false) if self.msg.starts_with("Paused") => {}
                    (Ok(()), false) => self.say("Disconnected."),
                    (Err(Why::Gone), _) => self.warn("It is no longer paired with this PC."),
                    (Err(Why::Refused), _) => self.warn("Windows' driver doesn't do that for this one. Use Windows' own Bluetooth settings."),
                    (Err(Why::Busy), _) => self.warn("Windows is still busy with the one before. Try again later."),
                    (Err(Why::Nothing), true) => self.warn("It didn't connect. Is it switched on, out of its case, and near?"),
                    (Err(Why::Nothing), false) => self.warn("It is still connected. Another program may be using it."),
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "outputs_tests.rs"]
mod tests;
