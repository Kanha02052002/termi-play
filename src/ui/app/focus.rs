//! Focus: what happens to the music when work and breaks take turns.
//! In a break the music fades down and waits, or a playlist of the user plays from a queue of its own. The queue
//! of the work is put aside whole for that time, so afterwards it goes on with the same song at the same place.
use super::*;
use crate::focus::{Length, Phase, Run, Turn};
use crate::queue::Context;

/// Milliseconds the music takes to fade down and up again.
const DOWN: f64 = 4000.0;
const UP: f64 = 2000.0;
/// The volume is down before the sound goes on, or its first moment would be heard at full volume.
const WAIT: f64 = 150.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fade {
    /// Ends with the break's music, or with the own one.
    Down(f64),
    /// The music that waited goes on after this.
    Wait(f64),
    Up(f64),
}

/// The music of the work, while a break has its own.
struct Aside {
    queue: Queue,
    at: f64,
    /// A song that was about to start.
    next: Option<Pending>,
    sleep: Option<Sleep>,
    undo: Vec<Step>,
    heard: (f64, bool),
}

#[derive(Default)]
pub struct Rounds {
    pub run: Option<Run>,
    fade: Option<Fade>,
    /// The volume that was asked for last in a fade.
    sent: Option<u16>,
    /// The break stopped the music, so its end starts it again. Whoever plays something meanwhile decides for himself.
    waits: bool,
    aside: Option<Box<Aside>>,
    /// The last song of the break before, so the next break goes on after it.
    last: Option<Arc<str>>,
    /// How much of a song was heard before the break. It counts as played only once.
    heard: Option<(Arc<str>, f64, bool)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FocusJob {
    Turn,
    Skip,
    List(Option<u64>),
}

fn minutes(n: u16) -> String {
    count(n as usize, "minute")
}

impl App {
    // ---- on the screen ----

    pub(super) fn focus_rows(&self) -> Vec<Row<'_>> {
        let plan = &self.set.focus;
        let head = |t: &str| Row::Head(t.into(), String::new());
        let job = |j, t: String| Row::Do(Job::Focus(j), t, None);
        let mut o = match self.rounds.run.map(|r| r.phase) {
            None => vec![job(FocusJob::Turn, format!("Start: {} of work, then a break", minutes(plan.minutes(Phase::Work))))],
            Some(p) => vec![job(FocusJob::Turn, "Turn the timer off".into()), job(FocusJob::Skip, if p == Phase::Work { "Take the break now" } else { "Back to work now" }.into())],
        };
        o.extend([Row::Blank, head("LENGTHS")]);
        o.extend([Length::Both, Length::Work, Length::Rest].map(|l| Row::Set(SetRow::Focus(l))));
        o.extend([Row::Blank, head("IN THE BREAK")]);
        let chosen = plan.list.filter(|id| self.own.get(*id).is_some());
        let mark = |on: bool| if on { "   chosen" } else { "" };
        o.push(job(FocusJob::List(None), format!("The music fades down and waits{}", mark(chosen.is_none()))));
        o.extend(self.own.all.iter().rev().map(|p| job(FocusJob::List(Some(p.id)), format!("Play {}   {}{}", cut(&p.name, 40), count(p.tracks.len(), "song"), mark(chosen == Some(p.id))))));
        o.extend([Row::Blank, Row::Note("After the break your music goes on with the same song at the same place. If nothing plays when a break begins, it stays quiet.".into())]);
        if self.own.all.is_empty() {
            o.push(Row::Note("A playlist made here can play in the break instead.".into()));
        }
        o
    }

    /// The word and the time for the player.
    pub fn focus_time(&self) -> Option<(&'static str, String)> {
        let r = self.rounds.run?;
        let s = r.left(self.clock);
        Some((if r.phase == Phase::Work { "work" } else { "break" }, format!("{}:{:02}", s / 60, s % 60)))
    }

    /// For the title of the window.
    pub fn focus_word(&self) -> &'static str {
        match self.rounds.run.map(|r| r.phase) {
            None => "",
            Some(Phase::Work) => "Work",
            Some(Phase::Rest) => "Break",
        }
    }

    pub(super) fn focus_fades(&self) -> bool {
        self.rounds.fade.is_some()
    }

    /// Milliseconds after which the time or the volume has to be looked at again.
    pub(super) fn focus_due(&self) -> f64 {
        if self.focus_fades() { 50.0 } else if self.rounds.run.is_some() { 250.0 } else { 1000.0 }
    }

    // ---- chosen by hand ----

    pub(super) fn focus_job(&mut self, j: FocusJob) {
        match (j, self.rounds.run) {
            (FocusJob::Turn, None) => {
                self.close_overlay();
                self.focus_part(Run::start(&self.set.focus, Phase::Work, self.clock));
            }
            (FocusJob::Turn, Some(_)) => {
                self.close_overlay();
                self.focus_run(None);
                self.to_work();
                self.say("The focus timer is off.");
            }
            (FocusJob::Skip, Some(r)) => self.focus_part(r.next(&self.set.focus, self.clock)),
            (FocusJob::Skip, None) => {}
            (FocusJob::List(id), _) => {
                self.set.focus.list = id;
                self.cmds.push(Cmd::Save);
                let name = id.and_then(|id| self.own.get(id)).map(|p| cut(&p.name, 40));
                self.say(name.map_or("In breaks the music fades down and waits.".into(), |n| format!("{n} plays in breaks.")));
            }
        }
    }

    // ---- time passes ----

    pub(super) fn focus_tick(&mut self) {
        if self.pending.is_none() && self.loaded {
            if let Some((id, secs, counted)) = self.rounds.heard.take() {
                if self.now().is_some_and(|t| t.id == id) {
                    (self.listened, self.counted) = (self.listened + secs, counted);
                }
            }
        }
        if self.rounds.waits && self.means_to_play() {
            self.rounds.waits = false;
        }
        self.focus_fade();
        let Some(mut r) = self.rounds.run else { return };
        let turn = r.step(&self.set.focus, self.clock);
        self.rounds.run = Some(r);
        match turn {
            Turn::Same => {}
            Turn::Next(r) => self.focus_part(r),
            // Nobody was there. Music that starts by itself when the PC wakes would be a fright.
            Turn::Missed => {
                self.focus_end();
                self.say("The focus timer ended while the PC was asleep. Press N for a new round.");
            }
        }
    }

    fn focus_run(&mut self, r: Option<Run>) {
        self.held(1, |a| a.rounds.run = r);
    }

    /// Work or a break begins.
    fn focus_part(&mut self, r: Run) {
        self.focus_run(Some(r));
        let time = minutes(self.set.focus.minutes(r.phase));
        if r.phase == Phase::Work {
            self.to_work();
            return self.say(format!("Work for {time}."));
        }
        let plays = self.means_to_play() || self.more;
        self.still();
        let about = if self.rounds.aside.is_some() {
            String::new()
        } else if !plays {
            " It stays quiet.".into()
        } else {
            self.rounds.fade = Some(Fade::Down(self.t));
            match (self.break_list(), self.set.focus.list) {
                (Some((l, _)), _) => format!(" {} plays.", cut(&l.name, 40)),
                (None, Some(_)) => " Its playlist is gone or has no songs, so the music waits.".into(),
                _ => " The music waits for you.".into(),
            }
        };
        self.say(format!("Break for {time}.{about}"));
    }

    /// The music of the work goes on, if the break stopped it.
    fn to_work(&mut self) {
        self.still();
        if self.rounds.aside.is_some() {
            self.rounds.fade = Some(Fade::Down(self.t));
        } else if self.rounds.waits {
            self.rounds.fade = Some(Fade::Wait(self.t));
            self.soft(0.0);
        }
    }

    /// The sleep timer has stopped the music. That is for the night, so no end of a break may start it again.
    pub(super) fn sleep_won(&mut self) {
        if self.rounds.run.is_some() || self.rounds.aside.is_some() || self.rounds.waits {
            self.focus_end();
            self.say("The sleep timer stopped the music, and the focus timer is off too.");
        }
    }

    /// Everything about focus is over, and the music of the work is there again, paused if a break had it.
    fn focus_end(&mut self) {
        self.still();
        self.rounds.waits = false;
        self.focus_run(None);
        if let Some(a) = &mut self.rounds.aside {
            a.sleep = None;
        }
        self.bring_back(false);
    }

    // ---- the volume ----

    fn soft(&mut self, level: f64) {
        let v = (self.vol_goal() as f64 * level).round() as u16;
        if self.rounds.sent != Some(v) {
            self.rounds.sent = Some(v);
            self.cmds.push(Cmd::Volume(v));
        }
    }

    /// No fade any more, and the volume as the user set it.
    fn still(&mut self) {
        if self.rounds.fade.take().is_some() {
            self.soft(1.0);
        }
        self.rounds.sent = None;
    }

    fn focus_fade(&mut self) {
        let Some(f) = self.rounds.fade else { return };
        match f {
            Fade::Down(from) => {
                let left = 1.0 - (self.t - from) / DOWN;
                // Paused by hand: there is nothing to fade.
                if left > 0.0 && self.means_to_play() {
                    return self.soft(left);
                }
                self.rounds.fade = None;
                if self.rounds.aside.is_some() { self.bring_back(true) } else { self.begin_break() }
                // The sound has stopped by now, or stops with the next thing that is asked for.
                match self.rounds.fade {
                    Some(_) => self.soft(0.0),
                    None => {
                        self.soft(1.0);
                        self.rounds.sent = None;
                    }
                }
            }
            Fade::Wait(from) if self.t - from >= WAIT => {
                self.rounds.fade = Some(Fade::Up(self.t));
                self.rounds.waits = false;
                if !self.ended {
                    self.set_playing(true);
                } else if self.next_up().is_some() {
                    self.advance_song(true);
                }
            }
            Fade::Wait(_) => {}
            Fade::Up(from) if self.sounding() && self.t - from < UP => self.soft((self.t - from) / UP),
            // Still getting ready.
            Fade::Up(_) if !self.sounding() && self.means_to_play() => self.rounds.fade = Some(Fade::Up(self.t)),
            Fade::Up(_) => self.still(),
        }
    }

    // ---- two queues ----

    /// The playlist for the break, and where to begin: after the last song of the break before.
    fn break_list(&self) -> Option<(List, usize)> {
        let p = self.own.get(self.set.focus.list?)?;
        let n = p.tracks.len();
        let from = p.tracks.iter().position(|t| Some(&t.id) == self.rounds.last.as_ref()).map_or(0, |i| i + 1);
        let at = (0..n).map(|i| (from + i) % n).find(|i| !self.is_failed(&p.tracks[*i]))?;
        Some((List { from: ListId::Own(p.id).key(), name: p.name.clone(), tracks: p.tracks.clone() }, at))
    }

    /// The music has faded down.
    fn begin_break(&mut self) {
        if !self.means_to_play() && !self.more {
            return;
        }
        // A queue that has just ended waits for similar songs, and those belong to it.
        match self.break_list().filter(|_| !self.ended) {
            Some((l, at)) => self.held(0, |a| a.put_aside(l, at)),
            None => {
                self.set_playing(false);
                self.rounds.waits = true;
            }
        }
    }

    fn put_aside(&mut self, list: List, at: usize) {
        let first = list.tracks[at].clone();
        let order = Arc::new((0..list.tracks.len() as u32).collect());
        let queue = std::mem::replace(&mut self.queue, Queue::new(self.clock ^ self.t as u64));
        self.queue.restore(Vec::new(), Some(Context { list: Arc::new(list), order, pos: at }), Some(first.clone()));
        self.queue.repeat = Repeat::List;
        if queue.shuffle {
            self.queue.toggle_shuffle();
        }
        let sleep = self.sleep.take_if(|s| *s == Sleep::AfterSong);
        self.rounds.aside = Some(Box::new(Aside { queue, at: self.at, next: self.pending.take(), sleep, undo: std::mem::take(&mut self.undo), heard: (self.listened, self.counted) }));
        self.silence();
        self.launch(None, first, 0.0, true);
    }

    /// The queue of the work again. Songs that were added in the break come along.
    fn bring_back(&mut self, play: bool) {
        self.held(0, |a| a.bring_back_now(play));
    }

    fn bring_back_now(&mut self, play: bool) {
        let Some(own) = self.rounds.aside.take() else { return };
        // Paused by hand in the break: it stays quiet. A song that didn't start is no reason for that.
        let by_hand = self.pending.as_ref().map_or(self.loaded && self.paused && !self.ended, |p| p.hold);
        let play = play && !by_hand;
        self.rounds.last = self.now().map(|t| t.id.clone());
        self.pending = None;
        let theirs = std::mem::replace(&mut self.queue, own.queue);
        let since = std::mem::replace(&mut self.undo, own.undo);
        self.undo.extend(since.into_iter().filter(|s| !matches!(s, Step::Queue)));
        for e in theirs.added {
            self.queue.add(&e.track, false);
            self.undo.push(Step::Queue);
        }
        self.sleep = self.sleep.take().or(own.sleep);
        self.silence();
        (self.at, self.shown) = (own.at, own.at);
        let Some(now) = self.now().cloned() else { return };
        if own.at > 0.0 {
            self.rounds.heard = Some((now.id.clone(), own.heard.0, own.heard.1));
        }
        if let Some(p) = own.next {
            self.launch(p.pick, p.track, p.at, p.auto);
            if let Some(n) = self.pending.as_mut().filter(|_| p.hold || !play) {
                n.hold = true;
            }
        } else if play {
            self.launch(None, now, own.at, true);
        } else {
            self.cmds.push(Cmd::Cover(now));
        }
        if play {
            self.rounds.fade = Some(Fade::Up(self.t));
        }
    }

    /// Nothing is heard or held by the player, as after a start of the program.
    fn silence(&mut self) {
        self.cmds.push(Cmd::Stop);
        (self.loaded, self.paused, self.ended, self.over, self.more) = (false, true, false, false, false);
        (self.at, self.shown, self.prep, self.whole) = (0.0, 0.0, None, None);
        (self.lyrics, self.lit_was, self.faded) = (None, None, None);
        self.talk.clear();
        self.all_talk.clear();
    }

    /// What the program goes on with next time: never the break's queue.
    pub(super) fn own_session(&self) -> Session {
        let (q, at) = self.rounds.aside.as_ref().map_or((&self.queue, self.at), |a| (&a.queue, a.at));
        let mut added = q.added.clone();
        if self.rounds.aside.is_some() {
            let uid = added.iter().map(|e| e.uid).max().unwrap_or(0);
            added.extend(self.queue.added.iter().zip(uid + 1..).map(|(e, uid)| crate::queue::Entry { uid, track: e.track.clone() }));
        }
        Session { added, context: q.context.clone(), now: q.playing().cloned(), at, shuffle: q.shuffle, repeat: q.repeat, looped: true, focus: self.rounds.run }
    }
}

#[cfg(test)]
#[path = "focus_tests.rs"]
mod tests;
