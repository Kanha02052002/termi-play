//! Focus: what happens to the music when work and breaks take turns.
//! In a break the music fades down and waits, or a playlist of the user plays from a queue of its own. The queue
//! of the work is put aside whole for that time, so afterwards it goes on with the same song at the same place.
use super::*;
use crate::focus::{Length, Phase, Run, Turn};
use crate::queue::Context;

/// Milliseconds the music takes to fade down and up again.
const DOWN: f64 = 4000.0;
const UP: f64 = 2000.0;
/// Seconds after which the end of a break is so late that the PC must have been asleep. Music that starts then is a fright.
const LATE: u64 = 10;
/// Queues that are put aside at most, when breaks end with something the user chose again and again.
const MOST: usize = 4;
/// Milliseconds in which a second enter was still meant for the page that closed.
const TWICE: f64 = 500.0;
const ROOM: &str = " The music is the room's.";
const GO_ON: &str = " Press space to go on with your music.";

/// The music of the work, while something else plays.
struct Aside {
    queue: Queue,
    at: f64,
    /// A song that was about to start.
    next: Option<Pending>,
    sleep: Option<Sleep>,
    undo: Vec<Step>,
    heard: (f64, bool),
    /// The same for sending it.
    listen: Option<crate::scrobble::Listen>,
    /// The repeated part of its song.
    part: Option<super::practice::Marked>,
    /// Where the list of the break says it is from.
    key: String,
    /// The user chose other music in the break, and that plays on. This queue waits until it is asked for.
    stays: bool,
    /// The music was stopped by hand, whatever became of the song.
    stopped: bool,
}

#[derive(Default)]
pub struct Rounds {
    pub run: Option<Run>,
    /// How far the music is faded down: 0 is the volume of the user, 1 is silence. Silence lasts until something plays,
    /// or the echo of a hall would be heard after the music.
    down: f64,
    falling: bool,
    /// When the fade was last looked at, and the volume it asked for.
    looked: f64,
    sent: Option<u16>,
    /// The break stopped the music, so its end starts it again. Whoever plays or stops something meanwhile decides for himself.
    waits: bool,
    /// Put aside, the newest last. Only the newest can belong to this break.
    aside: Vec<Aside>,
    /// The work queue was asked for, whatever plays now.
    leave: bool,
    /// The last song of the break before, so the next break goes on after it; and how its list was played.
    last: Option<Arc<str>>,
    modes: Option<(String, bool, Repeat)>,
    /// How much of a song was heard before the break. It counts as played only once.
    heard: Option<(Arc<str>, f64, bool)>,
    /// When something was last chosen on the page.
    pressed: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FocusJob {
    Turn,
    Skip,
    List(Option<u64>),
    Back,
}

fn minutes(n: u64) -> String {
    count(n as usize, "minute")
}

impl App {
    // ---- on the screen ----

    pub(super) fn focus_rows(&self) -> Vec<Row<'_>> {
        let plan = &self.set.focus;
        let head = |t: &str| Row::Head(t.into(), String::new());
        let job = |j, t: String| Row::Do(Job::Focus(j), t, None);
        let mut o = match self.rounds.run.map(|r| r.phase) {
            None => vec![job(FocusJob::Turn, format!("Start: {} of work, then a break", minutes(plan.minutes(Phase::Work) as u64)))],
            Some(p) => vec![job(FocusJob::Turn, "Turn the timer off".into()), job(FocusJob::Skip, if p == Phase::Work { "Take the break now" } else { "Back to work now" }.into())],
        };
        if self.rounds.aside.last().is_some_and(|a| a.stays) {
            o.push(job(FocusJob::Back, "Back to your work queue".into()));
        }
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

    /// A round of 100 minutes or more, whose time needs six cells.
    pub fn focus_long(&self) -> bool {
        self.rounds.run.is_some_and(|r| r.of >= 6000)
    }

    /// For the title of the window.
    pub fn focus_word(&self) -> &'static str {
        match self.rounds.run.map(|r| r.phase) {
            None => "",
            Some(Phase::Work) => "Work",
            Some(Phase::Rest) => "Break",
        }
    }

    /// The round that is under way, to be kept for the next start.
    pub fn focus_now(&self) -> Option<Run> {
        self.rounds.run
    }

    /// Go on with the round from before the program was closed.
    pub fn focus_go_on(&mut self, r: Run) {
        self.rounds.run = Some(r);
    }

    /// The volume is on its way down or up.
    pub(super) fn focus_fades(&self) -> bool {
        self.rounds.falling || (self.rounds.down > 0.0 && self.sounding())
    }

    /// Milliseconds until the time on the screen changes, or the volume has to be looked at again.
    pub fn focus_due(&self) -> f64 {
        if self.focus_fades() { 50.0 } else if self.rounds.run.is_some() && !self.small() { (1005.0 - self.second).clamp(5.0, 1005.0) } else { 1000.0 }
    }

    // ---- chosen by hand ----

    /// The second enter of two comes when the page may be gone already.
    pub(super) fn focus_twice(&self) -> bool {
        self.rounds.pressed.is_some_and(|p| self.t - p < TWICE)
    }

    pub(super) fn focus_job(&mut self, j: FocusJob) {
        if !matches!(j, FocusJob::List(_)) {
            self.rounds.pressed = Some(self.t);
            self.rows_moved();
        }
        match (j, self.rounds.run) {
            (FocusJob::Turn, None) => {
                self.close_overlay();
                self.focus_part(Run::start(&self.set.focus, Phase::Work, self.clock), 0);
            }
            (FocusJob::Turn, Some(_)) => {
                self.close_overlay();
                self.set_run(None);
                // Silence stays silence: nobody asked for music.
                let quiet = std::mem::take(&mut self.rounds.waits);
                let (about, lasts) = if quiet { (GO_ON.to_string(), true) } else { self.to_work(true) };
                self.tell(format!("The focus timer is off.{about}"), lasts);
            }
            (FocusJob::Skip, Some(r)) => self.focus_part(r.next(&self.set.focus, self.clock), 0),
            (FocusJob::Skip, None) => {}
            (FocusJob::Back, _) if self.in_room() => self.say("The music is the room's. Your work queue waits."),
            (FocusJob::Back, _) => {
                if self.rounds.aside.last().is_some_and(|a| a.stays) {
                    self.rounds.leave = true;
                    self.rounds.falling = true;
                    let about = if self.means_to_play() { "" } else { GO_ON };
                    self.tell(format!("Back to your work queue.{about}"), !about.is_empty());
                }
            }
            (FocusJob::List(id), _) => {
                self.set.focus.list = id;
                self.cmds.push(Cmd::Save);
                let name = id.and_then(|id| self.own.get(id)).map(|p| cut(&p.name, 40));
                self.say(name.map_or("In breaks the music fades down and waits.".into(), |n| format!("{n} plays in breaks.")));
            }
        }
    }

    /// Some things have to be there still when somebody comes back to the PC.
    fn tell(&mut self, m: String, lasts: bool) {
        if lasts { self.warn(m) } else { self.say(m) }
    }

    /// The music was stopped for certain: by a key of the keyboard, a headset or another terminal.
    pub(super) fn focus_stopped(&mut self) {
        self.rounds.waits = false;
        if let Some(a) = self.rounds.aside.last_mut() {
            a.stopped = true;
        }
    }

    /// A song that would start by itself now has to wait for the end of the break.
    pub(super) fn focus_holds(&self) -> bool {
        self.rounds.waits
    }

    // ---- time passes ----

    pub(super) fn focus_tick(&mut self) {
        // No other queue and no message in the middle of a hearing test. The time goes on, and what is due comes after it.
        if self.testing() {
            self.rounds.looked = self.t;
            return;
        }
        if self.pending.is_none() && self.loaded {
            if let Some((id, secs, counted)) = self.rounds.heard.take() {
                if self.now().is_some_and(|t| t.id == id) {
                    (self.listened, self.counted) = (self.listened + secs, counted);
                }
            }
        }
        if self.means_to_play() {
            self.rounds.waits = false;
            if let Some(a) = self.rounds.aside.last_mut() {
                a.stopped = false;
            }
        }
        self.focus_fade();
        let Some(mut r) = self.rounds.run else { return };
        let turn = r.step(&self.set.focus, self.clock);
        self.rounds.run = Some(r);
        match turn {
            Turn::Same => {}
            Turn::Next(r, late) => self.focus_part(r, late),
            Turn::Missed => {
                self.focus_end();
                self.warn("The focus timer ended while the PC was asleep. Press N for a new round.");
            }
        }
    }

    fn set_run(&mut self, r: Option<Run>) {
        self.held(1, |a| a.rounds.run = r);
        if self.mode == Mode::Focus {
            self.rows_moved();
        }
    }

    /// Work or a break begins, or began so many seconds ago.
    fn focus_part(&mut self, r: Run, late: u64) {
        self.set_run(Some(r));
        if r.phase == Phase::Work {
            let (about, lasts) = self.to_work(late <= LATE);
            let left = minutes(r.left(self.clock).div_ceil(60));
            let m = if late > LATE { format!("The break is over, and {left} of work are left.{about}") } else { format!("Work for {left}.{about}") };
            return self.tell(m, lasts);
        }
        if self.in_room() {
            return self.say(format!("Break for {}.{ROOM}", minutes(r.left(self.clock).div_ceil(60))));
        }
        (self.rounds.falling, self.rounds.leave) = (false, false);
        if self.lent() && self.picked() {
            self.stay();
        }
        let about = if self.lent() {
            String::new()
        } else if !self.means_to_play() && !self.more {
            " It stays quiet.".into()
        } else {
            self.rounds.falling = true;
            match (self.break_list(), self.set.focus.list) {
                (Some((l, _)), _) if self.rounds.aside.len() < MOST => format!(" {} plays.", cut(&l.name, 40)),
                (None, Some(_)) => " Its playlist is gone or has no songs, so the music waits.".into(),
                _ => " The music waits for you.".into(),
            }
        };
        self.say(format!("Break for {}.{about}", minutes(r.left(self.clock).div_ceil(60))));
    }

    /// The music of the work goes on if the break stopped it, or only gets ready for that. Returns what there is to
    /// say about it, and whether that has to wait for somebody.
    fn to_work(&mut self, play: bool) -> (String, bool) {
        if self.in_room() {
            return (ROOM.into(), false);
        }
        (self.rounds.falling, self.rounds.leave) = (false, false);
        if self.lent() {
            if self.picked() {
                self.stay();
                return (self.offer(), false);
            }
            let next = self.extra().map_or(String::new(), |t| format!(" {} is next in your queue.", cut(&t.title, 40)));
            if play && self.means_to_play() {
                self.rounds.falling = true;
                return (next, false);
            }
            let plays = self.bring_back(play);
            return (if plays { next } else { format!("{next}{GO_ON}") }, !plays);
        }
        if std::mem::take(&mut self.rounds.waits) {
            if !play {
                return (GO_ON.into(), true);
            }
            self.go_on();
        }
        (String::new(), false)
    }

    /// The music that a silent break stopped.
    fn go_on(&mut self) {
        if !self.ended {
            self.set_playing(true);
        } else if self.next_up().is_some() {
            self.advance_song(true);
        }
    }

    /// The sleep timer has stopped the music. That is for the night, so no end of a break may start it again.
    pub(super) fn sleep_won(&mut self) {
        if self.rounds.run.is_some() || self.lent() || self.rounds.waits {
            self.focus_end();
            self.say("The sleep timer stopped the music, and the focus timer is off too.");
        }
    }

    /// Everything about focus is over, and the music of the work is there again, paused if a break had it.
    fn focus_end(&mut self) {
        (self.rounds.falling, self.rounds.leave, self.rounds.waits) = (false, false, false);
        self.set_run(None);
        if self.in_room() {
            if let Some(a) = self.rounds.aside.last_mut() {
                a.sleep = None;
            }
        } else if self.lent() {
            if self.picked() {
                self.stay();
            } else {
                if let Some(a) = self.rounds.aside.last_mut() {
                    a.sleep = None;
                }
                self.bring_back(false);
            }
        }
    }

    // ---- a room in which others listen along ----

    pub(super) fn resting(&self) -> bool {
        self.rounds.run.is_some_and(|r| r.phase == Phase::Rest)
    }

    /// A room decides from now on, so the music of the work is there again to be put aside by it. Returns whether it
    /// would play, and how much of its song was heard.
    pub(super) fn focus_yields(&mut self) -> (bool, (f64, bool)) {
        let waited = std::mem::take(&mut self.rounds.waits) && !self.ended;
        let mut plays = waited || self.means_to_play();
        self.rounds.falling = false;
        let leave = std::mem::take(&mut self.rounds.leave);
        if self.lent() && !self.picked() {
            plays = !self.by_hand();
            self.bring_back(false);
        } else if leave {
            self.bring_back(false);
        } else if self.lent() {
            self.stay();
        }
        (plays, self.rounds.heard.take().map_or((self.listened, self.counted), |h| (h.1, h.2)))
    }

    /// The own song goes on after a room. What was heard of it before counts.
    pub(super) fn focus_heard(&mut self, id: Arc<str>, heard: (f64, bool)) {
        self.rounds.heard = Some((id, heard.0, heard.1));
    }

    /// The guest left a room in a break, and the own music would play if it were none.
    pub(super) fn focus_rests(&mut self) {
        match self.break_list().filter(|_| self.rounds.aside.len() < MOST) {
            Some((l, at)) => self.held(0, |a| a.focus_aside(l, at)),
            None => self.rounds.waits = true,
        }
    }

    /// The room that played the own queue is closed. What a round would have changed meanwhile happens now.
    pub(super) fn focus_after_room(&mut self) {
        if self.resting() {
            self.rounds.falling = !self.lent() && self.means_to_play();
        } else {
            self.to_work(true);
        }
    }

    // ---- the volume ----

    /// Every volume goes this way, so a key in the middle of a fade doesn't make it jump.
    pub(super) fn send_volume(&mut self) {
        let v = (self.vol_goal() as f64 * (1.0 - self.rounds.down)).round() as u16;
        self.rounds.sent = Some(v);
        self.cmds.push(Cmd::Volume(v));
    }

    fn fade_to(&mut self, down: f64) {
        self.rounds.down = down.clamp(0.0, 1.0);
        let v = (self.vol_goal() as f64 * (1.0 - self.rounds.down)).round() as u16;
        if self.rounds.sent != Some(v) {
            self.send_volume();
        }
    }

    fn focus_fade(&mut self) {
        let ms = self.t - std::mem::replace(&mut self.rounds.looked, self.t);
        if self.in_room() {
            (self.rounds.falling, self.rounds.leave) = (false, false);
        }
        if self.rounds.falling {
            // Paused by hand: there is nothing to fade.
            if self.means_to_play() {
                self.fade_to(self.rounds.down + ms / DOWN);
                if self.rounds.down < 1.0 {
                    return;
                }
            }
            self.rounds.falling = false;
            if std::mem::take(&mut self.rounds.leave) {
                self.bring_back(self.means_to_play());
            } else if !self.lent() {
                self.begin_break();
            } else if self.picked() {
                // Chosen in the last seconds.
                self.stay();
                let m = self.offer();
                self.say(m.trim_start());
            } else {
                self.bring_back(true);
            }
        } else if self.rounds.down > 0.0 && self.sounding() {
            self.fade_to(self.rounds.down - ms / UP);
        }
    }

    // ---- two queues ----

    /// The music of the work is put aside for this break.
    fn lent(&self) -> bool {
        self.rounds.aside.last().is_some_and(|a| !a.stays)
    }

    /// The list that plays, or the one just chosen that is still getting ready.
    fn chosen(&self) -> Option<&Arc<List>> {
        let coming = self.pending.as_ref().filter(|p| !p.auto).and_then(|p| p.pick.as_ref()?.list());
        coming.or(self.queue.context.as_ref().map(|c| &c.list))
    }

    /// The user has chosen another list than the one of the break. Similar songs come by themselves.
    fn picked(&self) -> bool {
        let Some(a) = self.rounds.aside.last() else { return false };
        self.chosen().is_none_or(|l| l.from != a.key && l.from != crate::queue::SIMILAR)
    }

    /// The songs the user added in the break, without the one that is about to play: `extra` has that.
    fn added_here(&self) -> Vec<Track> {
        let coming = self.pending.as_ref().filter(|p| !p.auto).and_then(|p| p.pick.as_ref()?.uid());
        self.queue.added.iter().filter(|e| Some(e.uid) != coming || self.extra().as_ref() != Some(&e.track)).map(|e| e.track.clone()).collect()
    }

    /// The song after a broken one waits if that one had to.
    pub(super) fn still_held(&mut self, hold: bool) {
        if let Some(p) = self.pending.as_mut().filter(|_| hold) {
            p.hold = true;
            self.cmds.push(Cmd::Fade(0.0));
        }
    }

    /// A single song the user chose, which isn't of the break's list.
    fn extra(&self) -> Option<Track> {
        let t = self.pending.as_ref().filter(|p| !p.auto).map(|p| &p.track).or(self.now())?;
        let own = self.queue.context.as_ref().is_some_and(|c| c.list.tracks.contains(t));
        (!own).then(|| t.clone())
    }

    fn stay(&mut self) {
        if let Some(a) = self.rounds.aside.last_mut() {
            a.stays = true;
        }
    }

    fn offer(&self) -> String {
        let name = self.chosen().map_or(String::new(), |l| cut(&l.name, 24));
        format!(" {} stays. Press N for \"Back to your work queue\".", if name.is_empty() { "What you chose".into() } else { name })
    }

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
        match self.break_list().filter(|_| !self.ended && self.rounds.aside.len() < MOST) {
            Some((l, at)) => self.held(0, |a| a.focus_aside(l, at)),
            None => {
                self.set_playing(false);
                self.rounds.waits = true;
            }
        }
    }

    fn focus_aside(&mut self, list: List, at: usize) {
        let part = self.part_aside();
        let (first, key) = (list.tracks[at].clone(), list.from.clone());
        let order = Arc::new((0..list.tracks.len() as u32).collect());
        let queue = std::mem::replace(&mut self.queue, Queue::new(self.clock ^ self.t as u64));
        self.queue.restore(Vec::new(), Some(Context { list: Arc::new(list), order, pos: at }), Some(first.clone()));
        let (shuffle, repeat) = self.rounds.modes.as_ref().filter(|m| m.0 == key).map_or((queue.shuffle, Repeat::List), |m| (m.1, m.2));
        self.queue.repeat = repeat;
        if shuffle {
            self.queue.toggle_shuffle();
        }
        let sleep = self.sleep.take_if(|s| *s == Sleep::AfterSong);
        let undo = self.queue_steps();
        self.rounds.aside.push(Aside { queue, at: self.at, next: self.pending.take(), sleep, undo, part, heard: (self.listened, self.counted), listen: self.scrobble.now.take(), key, stays: false, stopped: false });
        self.silence();
        self.launch(None, first, 0.0, true);
    }

    /// The queue of the work again. Songs that were added meanwhile come along. True when it plays.
    fn bring_back(&mut self, play: bool) -> bool {
        self.held(0, |a| a.bring_back_now(play))
    }

    /// Paused by hand in the break: it stays quiet. A song that didn't start is no reason for that.
    fn by_hand(&self) -> bool {
        self.rounds.aside.last().is_some_and(|a| a.stopped) || self.pending.as_ref().map_or(self.loaded && self.paused && !self.ended, |p| p.hold)
    }

    fn bring_back_now(&mut self, play: bool) -> bool {
        let (one, added) = if self.lent() && !self.picked() { (self.extra(), self.added_here()) } else { (None, self.queue.added.iter().map(|e| e.track.clone()).collect()) };
        let by_hand = self.by_hand();
        let Some(own) = self.rounds.aside.pop() else { return false };
        let play = play && !by_hand;
        self.pending = None;
        if !own.stays {
            self.rounds.last = self.now().map(|t| t.id.clone());
            self.rounds.modes = Some((own.key, self.queue.shuffle, self.queue.repeat));
        }
        self.queue = own.queue;
        self.scrobble.now = own.listen;
        self.steps_back(own.undo);
        for (t, first) in added.iter().map(|t| (t, false)).chain(one.iter().map(|t| (t, true))) {
            self.queue.add(t, first);
            self.queue_step();
        }
        self.sleep = self.sleep.take().or(own.sleep);
        self.silence();
        self.part_waits(own.part);
        (self.at, self.shown) = (own.at, own.at);
        let Some(now) = self.now().cloned() else { return false };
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
        self.means_to_play()
    }

    /// Nothing is heard or held by the player, as after a start of the program.
    pub(super) fn silence(&mut self) {
        self.fade_to(1.0);
        self.cmds.push(Cmd::Stop);
        (self.loaded, self.paused, self.ended, self.over, self.more) = (false, true, false, false, false);
        (self.at, self.shown, self.prep, self.whole) = (0.0, 0.0, None, None);
        (self.lyrics, self.lit_was, self.faded) = (None, None, None);
        self.talk.clear();
        self.all_talk.clear();
        self.practice.part = None;
    }

    // ---- closing and opening the program ----

    /// What the program goes on with next time: never the break's list, but what the user chose, and the queues that wait.
    pub(super) fn focus_session(&self) -> Session {
        let part = |q: &Queue, at: f64, l: Option<&crate::scrobble::Listen>| Session { added: q.added.clone(), context: q.context.clone(), now: q.playing().cloned(), at, shuffle: q.shuffle, repeat: q.repeat, looped: true, work: None, left: self.room_left(q), listen: self.scrobble_kept(l, q, at), left_heard: self.scrobble_left(q) };
        let (mut s, rest) = match self.rounds.aside.split_last() {
            Some((own, rest)) if self.lent() && !self.picked() => {
                let mut s = part(&own.queue, own.at, own.listen.as_ref());
                let uid = s.added.iter().map(|e| e.uid).max().unwrap_or(0);
                let mut here: Vec<_> = self.added_here().into_iter().chain(self.extra()).zip(uid + 1..).map(|(track, uid)| crate::queue::Entry { uid, track }).collect();
                if self.extra().is_some() {
                    s.added.splice(0..0, here.pop());
                }
                s.added.extend(here);
                (s, rest)
            }
            _ => {
                // In a room it is what the guest put aside, never the room's.
                let (q, at, l) = self.room_kept().unwrap_or((&self.queue, self.at, self.scrobble.now.as_ref()));
                (part(q, at, l), &self.rounds.aside[..])
            }
        };
        for a in rest {
            s.work = Some(Box::new(Session { work: s.work.take(), ..part(&a.queue, a.at, a.listen.as_ref()) }));
        }
        s
    }

    /// What was heard of the songs that wait.
    pub(super) fn focus_listens(&mut self) -> impl Iterator<Item = &mut crate::scrobble::Listen> {
        self.rounds.aside.iter_mut().filter_map(|a| a.listen.as_mut())
    }

    /// Let go of lists from there in the queues that wait, too.
    pub(super) fn focus_forget(&mut self, from: &str) {
        for a in &mut self.rounds.aside {
            a.queue.forget(from);
            if let Some(p) = a.next.as_mut().and_then(|n| n.pick.as_mut()) {
                a.queue.forget_pick(p, from);
            }
        }
    }

    /// The queues that waited when the program was closed.
    pub(super) fn focus_restore(&mut self, mut work: Option<Box<Session>>) {
        while let Some(s) = work.filter(|_| self.rounds.aside.len() < MOST) {
            let mut queue = Queue::new(self.queue.added.len() as u64 + 11);
            (queue.shuffle, queue.repeat) = (s.shuffle, s.repeat);
            queue.restore(s.added, s.context, s.now);
            self.room_restore(s.left);
            self.scrobble_restore(None, s.left_heard);
            self.rounds.aside.insert(0, Aside { queue, at: s.at.max(0.0), next: None, sleep: None, undo: Vec::new(), part: None, heard: (0.0, false), listen: s.listen, key: String::new(), stays: true, stopped: false });
            work = s.work;
        }
    }
}

#[cfg(test)]
#[path = "focus_tests.rs"]
mod tests;
