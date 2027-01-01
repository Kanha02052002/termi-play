//! Listening together on the screen: opening and joining a room, telling the others what plays here, and following theirs.
use super::*;
use crate::together::{At, Code, Keeper, Moment, Move, NEXT, News, Order, Song, To, home, name};
use std::time::Instant;

/// What can be chosen on the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Near {
    Open,
    OpenBluetooth,
    Join,
    JoinAddress,
    /// A paired PC, by its place in the list.
    JoinBluetooth(usize),
    Name,
    NoName,
    /// Yes, also on a public network.
    Anyway,
    Leave,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Part {
    #[default]
    Alone,
    Opening,
    Host,
    Joining,
    Guest,
}

/// The guest's own music, while a room plays.
struct Kept {
    queue: Queue,
    at: f64,
    /// It was playing, or about to.
    playing: bool,
    ended: bool,
    undo: Vec<Step>,
}

/// Milliseconds between two songs that start, and until a song that didn't is tried once more.
const CALM: f64 = 700.0;
const AGAIN: f64 = 5000.0;
/// Milliseconds between two searches for songs that only their titles tell.
const LOOK: f64 = 1500.0;
/// As many songs as others may put into the queue here.
const ENOUGH: usize = 300;

#[derive(Default)]
pub struct Together {
    /// The number of the room; news of an earlier one doesn't count.
    n: u32,
    part: Part,
    code: String,
    at: Vec<String>,
    names: Vec<String>,
    you: usize,
    /// Why it didn't work, or why it is over.
    why: String,
    /// What to do again when a public network is all right.
    public: Option<Order>,
    again: Option<Order>,
    radio: Option<Vec<(u64, String)>>,
    to: Option<To>,

    // ---- a room that is open here ----
    told: Option<Moment>,
    turn: u64,
    /// The song of this turn, and when it began.
    song: Option<(Track, f64)>,
    next: (f64, Vec<Song>),

    // ---- a room that is visited ----
    moment: Option<Moment>,
    kept: Option<Box<Kept>>,
    /// How many of the room's next songs are in the queue. Numbers above it are the guest's own.
    queued: u64,
    /// What is done now is the room's will, not the user's.
    own: bool,
    /// The guest paused, and the room goes on without it.
    away: bool,
    /// The turn that began here, when, and how often it was tried.
    begun: Option<u64>,
    begun_at: f64,
    tries: u8,
    missed: bool,
    keeper: Keeper,

    // ---- songs that have to be looked for ----
    found: VecDeque<(Song, Option<Track>)>,
    looking: Option<(Song, f64)>,
    looked: f64,
    /// Added by these people.
    wishes: VecDeque<(String, Song)>,
}

fn who(name: &str) -> &str {
    if name.is_empty() { "Somebody" } else { name }
}

impl App {
    /// A room decides what plays here.
    pub(super) fn follows(&self) -> bool {
        self.together.kept.is_some()
    }

    /// Whether the user wants something that the room decides. Says so.
    pub(super) fn room_decides(&mut self) -> bool {
        let no = self.follows() && !self.together.own;
        if no {
            self.say("The one who opened the room chooses. Press a on a song to add it, or C to leave.");
        }
        no
    }

    /// Keys that would change the room's queue. True when there is nothing more to do.
    pub(super) fn room_key(&mut self, k: Key) -> bool {
        let list = matches!(k, Key::Char('s' | 'r' | 'c')) || (self.focus == 0 && matches!(k, Key::Char('x' | 'J' | 'K') | Key::Delete));
        self.follows() && list && self.room_decides()
    }

    /// Pause only here; afterwards the music goes on where the room is. True when a room is followed.
    pub(super) fn room_pause(&mut self, away: Option<bool>) -> bool {
        if self.follows() {
            self.together.away = away.unwrap_or(!self.together.away);
            self.together.keeper.again();
            self.say(if self.together.away { "Paused here only. Press space to go on with the room." } else { "Back with the room." });
        }
        self.follows()
    }

    /// Play a little faster or slower: 1.0 is normal. False when this player can't, and then it only jumps.
    /// The practice feature's stretching goes in here.
    fn nudge(&mut self, _times: f32) -> bool {
        false
    }

    fn order(&mut self, o: Order) {
        self.cmds.push(Cmd::Together(self.together.n, o));
    }

    // ---- the page ----

    pub(super) fn show_together(&mut self) {
        self.overlay(Mode::Together);
        if self.mode == Mode::Together && self.together.part == Part::Alone {
            self.order(Order::Radio);
        }
    }

    pub(super) fn together_rows(&self) -> Vec<Row<'_>> {
        let g = &self.together;
        let head = |t: &str| Row::Head(t.into(), String::new());
        let note = |t: &str| Row::Note(t.into());
        let row = |n: Near, t: &str| Row::Do(Job::Together(n), t.into(), None);
        let mut o = Vec::new();
        if !g.why.is_empty() {
            o.extend([Row::Warn(g.why.clone()), Row::Blank]);
        }
        let people = || g.names.iter().enumerate().map(|(i, n)| {
            let more = match (i == g.you, i == 0) { (true, true) => " (you, opened it)", (true, _) => " (you)", (_, true) => " (opened it)", _ => "" };
            Row::Note(format!("  {}{more}", who(n)))
        });
        match g.part {
            _ if g.public.is_some() => o.extend([
                Row::Warn("Windows calls this network public, as in a café or a hotel. Strangers may be on it.".into()),
                note("They can't come in without the code, and what you send is encrypted. But they can see that a room is open."),
                note("If this is your home, set the network to private in Windows' settings first. Otherwise the firewall may keep the others out."),
                Row::Blank,
                row(Near::Anyway, "Go on anyway"),
                row(Near::Leave, "Don't"),
            ]),
            Part::Alone => {
                o.extend([head("OPEN A ROOM"), row(Near::Open, "Open a room on this network")]);
                o.push(note("The others hear the songs you play, at the same time. Windows may ask about its firewall: allow private networks only. Nobody from the internet can come in, and everything closes with the room."));
                if g.radio.is_some() {
                    o.extend([row(Near::OpenBluetooth, "Open a room by Bluetooth"), note("For PCs that are paired with this one in Windows.")]);
                }
                o.extend([Row::Blank, head("JOIN A ROOM"), row(Near::Join, "Type the code of a room on this network"), row(Near::JoinAddress, "Type its address too, if it isn't found")]);
                o.extend(g.radio.iter().flatten().enumerate().map(|(i, d)| row(Near::JoinBluetooth(i), &format!("By Bluetooth: {}", d.1))));
                o.push(note("Your own queue waits, and comes back when you leave."));
                let n = &self.set.room_name;
                o.extend([Row::Blank, head("YOUR NAME"), row(Near::Name, &if n.is_empty() { "Choose a name for the others to see".into() } else { format!("Name: {n}") })]);
                if !n.is_empty() {
                    o.push(row(Near::NoName, "Use no name"));
                }
                o.extend([Row::Blank, note("Only the songs' names, the place in the song and your name are sent, never sound. Everybody plays from their own accounts.")]);
            }
            Part::Opening => o.extend([note("Opening the room..."), Row::Blank, row(Near::Leave, "Stop")]),
            Part::Joining => o.extend([note("Looking for the room..."), Row::Blank, row(Near::Leave, "Stop")]),
            Part::Host => {
                o.extend([Row::Head(format!("CODE  {}", g.code), String::new()), note("The others press C, choose to join, and type it. It is good for this room only.")]);
                if !g.at.is_empty() {
                    o.push(Row::Note(format!("If the room isn't found by itself: {}", g.at.join("  or  "))));
                }
                o.extend([Row::Blank, Row::Head("IN THE ROOM".into(), format!("{} of 8", g.names.len()))]);
                o.extend(people());
                o.extend([Row::Blank, row(Near::Leave, "Close the room")]);
            }
            Part::Guest => {
                o.push(Row::Head("IN THE ROOM".into(), format!("{} of 8", g.names.len())));
                o.extend(people());
                o.extend([Row::Blank, note("Press a on any song to add it for everybody. Space pauses only here."), Row::Blank, row(Near::Leave, "Leave the room")]);
            }
        }
        o
    }

    /// The queue on the left, while a room is followed.
    pub(super) fn room_rows(&self) -> Vec<Row<'_>> {
        let mut o = vec![Row::Head("NEXT IN THE ROOM".into(), String::new())];
        let mut mine = self.queue.added.iter();
        for s in self.together.moment.iter().flat_map(|m| &m.next) {
            match self.known(s) {
                Some(Some(_)) => o.extend(mine.next().map(|e| Row::Song(&e.track, From::Added(e.uid)))),
                _ => o.push(Row::Note(format!("  {}", s.title))),
            }
        }
        if o.len() == 1 {
            o.push(Row::Note("  Press a on a song to add it.".into()));
        }
        o.push(Row::Blank);
        o
    }

    pub(super) fn together_job(&mut self, n: Near) {
        let name = self.set.room_name.clone();
        match n {
            Near::Open | Near::OpenBluetooth => self.enter(Part::Opening, Order::Open { bluetooth: n == Near::OpenBluetooth, name, public: false }),
            Near::Join => self.ask_code(To::Network),
            Near::JoinAddress => self.ask(Ask::RoomAddress),
            Near::JoinBluetooth(i) => {
                if let Some(d) = self.together.radio.as_ref().and_then(|r| r.get(i)) {
                    self.ask_code(To::Bluetooth(d.0));
                }
            }
            Near::Name => self.ask(Ask::RoomName),
            Near::NoName => {
                self.set.room_name.clear();
                self.cmds.push(Cmd::Save);
            }
            Near::Anyway => match self.together.public.take() {
                Some(Order::Open { bluetooth, name, .. }) => self.enter(Part::Opening, Order::Open { bluetooth, name, public: true }),
                Some(Order::Join { code, to, name, .. }) => self.enter(Part::Joining, Order::Join { code, to, name, public: true }),
                _ => {}
            },
            Near::Leave => {
                let m = match self.together.part {
                    Part::Host => "The room is closed.",
                    Part::Guest => "You left the room.",
                    _ => "",
                };
                self.leave_room("");
                if !m.is_empty() {
                    self.say(m);
                }
            }
        }
        self.fix(1);
    }

    fn ask_code(&mut self, to: To) {
        self.together.to = Some(to);
        self.ask(Ask::RoomCode);
    }

    pub(super) fn together_answer(&mut self, a: Ask, text: String) {
        match a {
            Ask::RoomName => {
                self.set.room_name = name(&text);
                self.cmds.push(Cmd::Save);
            }
            Ask::RoomAddress => match home::read(&text) {
                Some(a) => self.ask_code(To::Address(a)),
                None => self.warn("That isn't an address on a home network. It looks like 192.168.1.20."),
            },
            _ => match (Code::read(&text), self.together.to.take()) {
                (Some(code), Some(to)) => self.enter(Part::Joining, Order::Join { code, to, name: self.set.room_name.clone(), public: false }),
                _ => self.warn("A code has 16 letters and digits. Look at it again."),
            },
        }
        self.fix(1);
    }

    /// Begin with a new room.
    fn enter(&mut self, part: Part, o: Order) {
        self.leave_room("");
        self.together.part = part;
        // Kept in case Windows calls the network public.
        self.order(o.clone());
        self.together.again = Some(o);
    }

    // ---- news ----

    pub(super) fn together_news(&mut self, n: u32, e: News) {
        if n != self.together.n {
            return;
        }
        match e {
            News::Open(code, at) => {
                (self.together.part, self.together.code, self.together.at) = (Part::Host, code, at);
                self.say("The room is open. Tell the others its code.");
            }
            News::Public => {
                let again = self.together.again.take();
                self.leave_room("");
                self.together.public = again;
            }
            News::In => {
                self.together.part = Part::Guest;
                self.say("You are in the room.");
            }
            News::People(v, you) => (self.together.names, self.together.you) = (v, you),
            News::Joined(name) => {
                self.together.told = None;
                self.say(format!("{} is in the room now.", who(&name)));
            }
            News::Left(name) => self.say(format!("{} left the room.", who(&name))),
            News::Added(name, s) => self.wish(name, s),
            News::Now(m) => {
                if self.together.part == Part::Guest {
                    self.together.moment = Some(m);
                }
            }
            News::Over(why) => {
                self.leave_room(&why);
                self.warn(why);
            }
            News::Found(s, t) => {
                if self.together.looking.as_ref().is_some_and(|l| l.0 == s) {
                    self.together.looking = None;
                }
                self.together.found.push_back((s, t));
                if self.together.found.len() > 60 {
                    self.together.found.pop_front();
                }
                self.grant();
            }
            News::Radio(r) => self.together.radio = r,
        }
        if self.mode == Mode::Together {
            self.fix(1);
        }
    }

    /// Somebody in the room opened here adds a song.
    fn wish(&mut self, name: String, s: Song) {
        if self.together.part == Part::Host && self.together.wishes.len() < 20 {
            self.together.wishes.push_back((name, s));
            self.grant();
        }
    }

    /// Put the songs that others want into the queue, in their order.
    fn grant(&mut self) {
        while let Some((name, s)) = self.together.wishes.front().cloned() {
            let Some(t) = self.known(&s) else { return };
            self.together.wishes.pop_front();
            let (by, title) = (who(&name).to_string(), cut(&s.title, 40));
            match t {
                _ if self.queue.added.len() >= ENOUGH => self.say("The queue is full, so a song from the room was left out."),
                Some(t) => {
                    let uid = self.held(0, |a| a.queue.add(&t, false));
                    self.undo.push(super::Step::Queue);
                    self.flash = Some((uid, self.t));
                    self.say(format!("{by} added {title}."));
                }
                None => self.say(format!("{by} wants {title}, but it isn't on YouTube.")),
            }
        }
    }

    /// The song as it can play here. None while it has to be looked for, Some(None) when it wasn't found.
    fn known(&self, s: &Song) -> Option<Option<Track>> {
        if s.at != At::Elsewhere {
            return Some(s.track());
        }
        self.together.found.iter().rev().find(|f| f.0 == *s).map(|f| f.1.clone())
    }

    /// Look for the first of these that isn't known, one at a time.
    fn look_for(&mut self, songs: Vec<Song>) {
        let t = self.t;
        // An answer that never comes doesn't hold up the others for ever.
        if self.together.looking.as_ref().is_some_and(|l| t - l.1 < 60_000.0) || t - self.together.looked < LOOK && self.together.looked > 0.0 {
            return;
        }
        if let Some(s) = songs.into_iter().find(|s| self.known(s).is_none()) {
            (self.together.looking, self.together.looked) = (Some((s.clone(), t)), t);
            self.order(Order::Find(s));
        }
    }

    // ---- staying together ----

    /// Called in every turn of the main loop, right after the place in the song was read.
    pub fn together_step(&mut self, now: Instant) {
        match self.together.part {
            Part::Host => self.tell_room(now),
            Part::Guest => self.follow(now),
            _ => {}
        }
    }

    fn tell_room(&mut self, now: Instant) {
        let wishes = self.together.wishes.iter().map(|w| w.1.clone()).collect();
        self.look_for(wishes);
        let t = self.now().cloned();
        let new = match (&t, &self.together.song) {
            (Some(t), Some(s)) => *t != s.0 || self.changed != s.1,
            (a, b) => a.is_some() != b.is_some(),
        };
        if new {
            self.together.turn += 1;
            self.together.song = t.clone().map(|t| (t, self.changed));
        }
        if new || self.t - self.together.next.0 > 300.0 || self.together.told.is_none() {
            let q = &self.queue;
            let next = q.returning().chain(q.added.iter().map(|e| &e.track)).chain(q.upcoming().map(|u| u.1)).filter_map(Song::of).take(NEXT).collect();
            self.together.next = (self.t, next);
        }
        let m = Moment { turn: self.together.turn, song: t.as_ref().and_then(Song::of), at: self.at, when: now, playing: self.sounding(), next: self.together.next.1.clone() };
        if self.together.told.as_ref().is_none_or(|l| m.is_news(l)) {
            self.together.told = Some(m.clone());
            self.order(Order::Now(m));
        }
    }

    fn follow(&mut self, now: Instant) {
        let Some(m) = self.together.moment.clone() else { return };
        if !self.follows() {
            self.put_aside();
        }
        self.together.own = true;
        self.follow_queue(&m);
        self.follow_song(&m, now);
        self.together.own = false;
    }

    /// The guest's own queue waits until the room is left.
    fn put_aside(&mut self) {
        let kept = Kept { at: self.at, playing: self.means_to_play(), ended: self.ended, undo: std::mem::take(&mut self.undo), queue: std::mem::take(&mut self.queue) };
        self.together.kept = Some(Box::new(kept));
        if self.pending.take().is_some() {
            self.cmds.push(Cmd::Cancel);
        }
        (self.ended, self.over, self.more, self.asking) = (false, false, false, false);
        (self.start_all, self.whole) = (None, None);
        self.fix(0);
    }

    /// Show the room's next songs as the queue. What the guest put into it goes to the room instead.
    fn follow_queue(&mut self, m: &Moment) {
        let had = self.together.queued;
        let mine: Vec<Track> = self.queue.added.iter().filter(|e| e.uid > had).map(|e| e.track.clone()).collect();
        if !mine.is_empty() {
            let songs: Vec<Song> = mine.iter().filter_map(Song::of).take(NEXT).collect();
            self.say(match &songs[..] {
                [s] => format!("Sent to the room: {}.", cut(&s.title, 50)),
                v => format!("Sent to the room: {}.", count(v.len(), "song")),
            });
            songs.into_iter().for_each(|s| self.order(Order::Add(s)));
        }
        let want: Vec<Track> = m.next.iter().filter_map(|s| self.known(s)?).collect();
        if want.len() != self.queue.added.len() || want.iter().zip(&self.queue.added).any(|(w, e)| *w != e.track) {
            let added: Vec<_> = want.into_iter().enumerate().map(|(i, track)| crate::queue::Entry { uid: i as u64 + 1, track }).collect();
            self.together.queued = added.len() as u64;
            let on = self.now().cloned();
            self.held(0, |a| a.queue.restore(added, None, on));
        }
        // Only what is needed soon is looked for.
        self.look_for(m.song.iter().chain(m.next.first()).cloned().collect());
    }

    /// The room's next song, if it can play here.
    pub(super) fn room_next(&self) -> Option<Pick> {
        let s = self.together.moment.as_ref()?.next.first()?;
        self.known(s)??;
        self.queue.added.first().filter(|e| !self.is_failed(&e.track)).and_then(|e| self.queue.pick_added(e.uid))
    }

    fn hush_song(&mut self) {
        if self.pending.take().is_some() {
            self.cmds.push(Cmd::Cancel);
        }
        if !self.paused {
            self.paused = true;
            self.cmds.push(Cmd::Pause(true));
        }
    }

    fn follow_song(&mut self, m: &Moment, now: Instant) {
        // The sleep timer ended the music here.
        if std::mem::take(&mut self.ended) {
            self.together.away = true;
        }
        let Some(song) = &m.song else {
            self.together.begun = None;
            return self.hush_song();
        };
        let (want, play) = (m.place(now), m.playing && !self.together.away);
        if self.together.begun != Some(m.turn) {
            if self.t - self.together.begun_at < CALM {
                return;
            }
            match self.known(song) {
                // The song before is over in the room, so it is over here.
                None => self.hush_song(),
                Some(None) => {
                    (self.together.begun, self.together.tries) = (Some(m.turn), u8::MAX);
                    self.hush_song();
                    self.loaded = false;
                    self.warn(format!("{} wasn't found for you. Waiting for the room's next song.", cut(&song.title, 40)));
                }
                Some(Some(t)) => {
                    (self.together.begun, self.together.tries, self.together.missed) = (Some(m.turn), 0, false);
                    self.begin(t, want, play);
                }
            }
            return;
        }
        if let Some(p) = &mut self.pending {
            p.hold = !play;
            return;
        }
        if !self.loaded {
            return self.try_again(want, play);
        }
        if self.paused == play {
            self.paused = !play;
            self.cmds.push(Cmd::Pause(!play));
            self.together.keeper.again();
        }
        let end = self.now().map_or(0, |t| t.secs) as f64;
        // This version is shorter, or nearly over.
        if (end > 0.0 && want >= end - 1.5) || self.together.away {
            return;
        }
        if !play {
            if (want - self.at).abs() > 0.3 {
                self.seek(want);
            }
            return;
        }
        match self.together.keeper.step(want, self.at, self.t) {
            Move::Jump(to) => self.seek(to),
            Move::Pace(p) => _ = self.nudge(p),
            Move::Stay => {}
        }
    }

    /// Play the room's song from where the room is.
    fn begin(&mut self, t: Track, at: f64, play: bool) {
        let end = t.secs as f64;
        let at = if end > 0.0 { at.min((end - 1.0).max(0.0)) } else { at };
        (self.together.begun_at, self.at) = (self.t, at);
        self.together.keeper.again();
        self.lyrics = None;
        let added = std::mem::take(&mut self.queue.added);
        self.queue.restore(added, None, Some(t.clone()));
        self.launch(None, t, at, false);
        if let Some(p) = &mut self.pending {
            p.hold = !play;
        }
        // Until it has started, nothing of the room is heard here.
        self.loaded = false;
    }

    /// The room's song didn't start, or broke off.
    fn try_again(&mut self, want: f64, play: bool) {
        let Some(t) = self.now().cloned() else { return };
        self.hush_song();
        if self.together.tries >= 2 || self.is_failed(&t) {
            if !std::mem::replace(&mut self.together.missed, true) {
                self.warn(format!("{} can't play here. Waiting for the room's next song.", cut(&t.title, 40)));
            }
        } else if self.t - self.together.begun_at > AGAIN {
            self.together.tries += 1;
            self.begin(t, want, play);
        }
    }

    // ---- leaving ----

    /// The session to keep on the disk: the guest's own, never the room's.
    pub(super) fn own_session(&self) -> Option<Session> {
        let k = self.together.kept.as_ref()?;
        Some(Session { added: k.queue.added.clone(), context: k.queue.context.clone(), now: k.queue.playing().cloned(), at: k.at, shuffle: k.queue.shuffle, repeat: k.queue.repeat, looped: true })
    }

    /// Out of any room. The guest's own queue is back, and the song that is heard plays on before it.
    fn leave_room(&mut self, why: &str) {
        let g = std::mem::take(&mut self.together);
        if g.part != Part::Alone {
            self.cmds.push(Cmd::Together(g.n, Order::Leave));
        }
        self.together = Together { n: g.n + 1, radio: g.radio, why: why.into(), ..Together::default() };
        self.nudge(1.0);
        let Some(k) = g.kept else { return self.fix(1) };
        let heard = self.now().cloned().filter(|_| self.sounding() && self.pending.is_none());
        let waits = self.pending.as_ref().is_some_and(|p| !p.hold);
        if self.pending.take().is_some() {
            self.cmds.push(Cmd::Cancel);
        }
        let room = std::mem::replace(&mut self.queue, k.queue);
        drop(room);
        self.undo = k.undo.into_iter().chain(std::mem::take(&mut self.undo).into_iter().filter(|s| !matches!(s, super::Step::Queue))).collect();
        (self.over, self.prep) = (false, None);
        let own = self.queue.playing().cloned();
        if let Some(t) = heard {
            let (added, context) = (std::mem::take(&mut self.queue.added), self.queue.context.take());
            self.queue.restore(added, context, Some(t.clone()));
            // The song that was interrupted comes right after this one.
            if let Some(o) = own.filter(|o| !k.ended && *o != t) {
                self.queue.add(&o, true);
            }
        } else {
            (self.loaded, self.paused, self.ended, self.at) = (false, true, k.ended, k.at);
            (self.lyrics, self.shown) = (None, k.at);
            self.cmds.push(Cmd::Pause(true));
            if let Some(o) = own {
                self.cmds.push(Cmd::Cover(o.clone()));
                if k.playing && waits {
                    self.launch(None, o, k.at, false);
                }
            }
        }
        self.fix(0);
        self.fix(1);
    }
}

/// What a room would say, for the tests of the screen.
#[cfg(test)]
pub fn made_up(a: &mut App, n: u32, o: Order) {
    let song = |i: usize| Song { at: if i % 3 == 0 { At::Elsewhere } else { At::YouTube }, id: if i % 3 == 0 { String::new() } else { format!("{i:011}") }, title: format!("Room {i} 夜"), artist: "A".into(), secs: 200 };
    let turn = a.t as u64 / 3000;
    match o {
        Order::Open { public: false, .. } if turn % 2 == 0 => a.hear(Event::Together(n, News::Public)),
        Order::Open { .. } => {
            a.hear(Event::Together(n, News::Open("ACDE-FGHJ-KMNP-QRTW".into(), vec!["192.168.1.20:47853".into()])));
            a.hear(Event::Together(n, News::People(vec!["".into(), "Bo".into()], 0)));
            a.hear(Event::Together(n, News::Added("Bo".into(), song(turn as usize))));
        }
        Order::Join { .. } => {
            a.hear(Event::Together(n, News::People(vec!["Ana".into(), "".into()], 1)));
            a.hear(Event::Together(n, News::In));
            a.hear(Event::Together(n, News::Now(Moment { turn, song: Some(song(turn as usize)), at: 5.0, when: Instant::now(), playing: turn % 4 > 0, next: (0..9).map(song).collect() })));
        }
        Order::Find(s) => {
            let t = Song { at: At::YouTube, id: format!("{:011}", s.title.len()), ..s.clone() }.track().filter(|_| turn % 3 > 0);
            a.hear(Event::Together(n, News::Found(s, t)));
        }
        Order::Radio => a.hear(Event::Together(n, News::Radio(Some(vec![(1, "Desk".into())])))),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn t(i: usize) -> Track {
        Track { service: Service::YouTube, id: format!("{i:011}").into(), title: format!("Song {i}").into(), artist: "A".into(), secs: 200, cover: None }
    }

    fn list(ids: std::ops::Range<usize>) -> Arc<List> {
        Arc::new(List { from: "own:1".into(), name: "L".into(), tracks: ids.map(t).collect() })
    }

    /// An app that plays song 2 of 1 to 9, with song 50 added.
    fn app() -> App {
        let mut a = App::new(Settings::default(), Library::default(), 7);
        let l = list(1..10);
        let p = a.queue.pick_in_list(&l, 1).unwrap();
        a.play(p);
        a.hear(Event::Started(t(2)));
        a.queue.add(&t(50), false);
        a.at = 33.0;
        a.cmds.clear();
        a
    }

    fn orders(a: &mut App) -> Vec<Order> {
        std::mem::take(&mut a.cmds).into_iter().filter_map(|c| if let Cmd::Together(_, o) = c { Some(o) } else { None }).collect()
    }

    fn news(a: &mut App, e: News) {
        let n = a.together.n;
        a.hear(Event::Together(n, e));
    }

    fn join(a: &mut App) {
        a.together_answer_for_test();
        news(a, News::In);
    }

    impl App {
        fn together_answer_for_test(&mut self) {
            self.key(Key::Char('C'));
            self.together_job(Near::Join);
            assert_eq!(self.typing, Typing::Line(Ask::RoomCode));
            self.paste("acde fghj kmnp qrtw");
            self.key(Key::Enter);
            assert!(matches!(orders(self).last(), Some(Order::Join { to: To::Network, public: false, .. })));
        }
    }

    fn moment(turn: u64, i: usize, at: f64, next: &[usize]) -> Moment {
        Moment { turn, song: Song::of(&t(i)), at, when: Instant::now(), playing: true, next: next.iter().filter_map(|i| Song::of(&t(*i))).collect() }
    }

    fn step(a: &mut App, ms: f64) {
        a.advance(ms, &[0.0; BANDS]);
        a.together_step(Instant::now());
    }

    fn starts(a: &App) -> Vec<(usize, i64)> {
        a.cmds.iter().filter_map(|c| if let Cmd::Start(t, at) = c { Some((t.id.parse().ok()?, at.round() as i64)) } else { None }).collect()
    }

    /// In a room that plays song 70 at 60 seconds.
    fn guest() -> App {
        let mut a = app();
        join(&mut a);
        news(&mut a, News::Now(moment(1, 70, 60.0, &[71, 72])));
        step(&mut a, 800.0);
        assert_eq!(starts(&a), [(70, 60)]);
        a.hear(Event::Started(t(70)));
        a.cmds.clear();
        a
    }

    fn added(a: &App) -> Vec<usize> {
        a.queue.added.iter().map(|e| e.track.id.parse().unwrap()).collect()
    }

    #[test]
    fn the_own_queue_comes_back_after_a_room() {
        let mut a = guest();
        assert_eq!((added(&a), a.now() == Some(&t(70))), (vec![71, 72], true));
        // Should it end now, the own music is what is kept.
        let s = a.session();
        assert_eq!((s.now, s.at, s.added.len(), s.context.unwrap().pos), (Some(t(2)), 33.0, 1, 1));
        a.together_job(Near::Leave);
        assert_eq!(orders(&mut a), [Order::Leave]);
        assert!(a.sounding() && a.now() == Some(&t(70)), "the music goes on alone");
        assert_eq!(added(&a), [2, 50]);
        assert_eq!(a.queue.upcoming().map(|u| u.1.id.parse::<usize>().unwrap()).collect::<Vec<_>>(), (3..10).collect::<Vec<_>>());
        a.key(Key::Char('n'));
        assert_eq!(starts(&a), [(2, 0)]);
    }

    #[test]
    fn a_lost_connection_and_a_silent_room_give_the_queue_back_too() {
        let mut a = guest();
        news(&mut a, News::Over("The connection to the room is lost.".into()));
        assert!(a.sounding() && added(&a) == [2, 50] && a.bad);
        // The room was paused: the own song waits where it was.
        let mut a = guest();
        news(&mut a, News::Now(Moment { playing: false, ..moment(1, 70, 61.0, &[]) }));
        step(&mut a, 30.0);
        assert!(a.paused);
        a.together_job(Near::Leave);
        assert_eq!((a.now(), a.at, added(&a)), (Some(&t(2)), 33.0, vec![50]));
        a.cmds.clear();
        a.key(Key::Char(' '));
        assert_eq!(starts(&a), [(2, 33)]);
        // Left while the room's song still loads: the own one goes on.
        let mut a = app();
        join(&mut a);
        news(&mut a, News::Now(moment(1, 70, 60.0, &[])));
        step(&mut a, 800.0);
        a.cmds.clear();
        a.together_job(Near::Leave);
        assert_eq!(starts(&a), [(2, 33)]);
        // News that were still on their way change nothing.
        a.hear(Event::Together(0, News::Now(moment(9, 80, 1.0, &[]))));
        step(&mut a, 2000.0);
        assert!(!a.follows());
    }

    #[test]
    fn the_room_decides_and_the_guest_adds() {
        let mut a = guest();
        for k in ['n', 'p', ',', '.', 's', 'r', 'c'] {
            a.key(Key::Char(k));
            assert!(a.msg.contains("chooses"), "{k}: {}", a.msg);
        }
        a.media_key('n');
        a.jump(5.0);
        let p = a.queue.pick_single(&t(5));
        a.play(p);
        step(&mut a, 30.0);
        assert!(starts(&a).is_empty() && !a.cmds.iter().any(|c| matches!(c, Cmd::Seek(_))));
        assert_eq!((added(&a), a.queue.repeat), (vec![71, 72], Repeat::Off));
        // However a song gets into the queue, it goes to the room.
        a.add(&t(99), true);
        step(&mut a, 30.0);
        assert_eq!(orders(&mut a), [Order::Add(Song::of(&t(99)).unwrap())]);
        assert_eq!(added(&a), [71, 72]);
        // The song is over here a little earlier: the room says when the next one comes.
        a.hear(Event::Ended);
        step(&mut a, 30.0);
        assert!(starts(&a).is_empty());
        news(&mut a, News::Now(moment(2, 71, 0.2, &[72])));
        step(&mut a, 800.0);
        assert_eq!((starts(&a), added(&a)), (vec![(71, 0)], vec![72]));
    }

    #[test]
    fn a_pause_here_is_only_here() {
        let mut a = guest();
        a.key(Key::Char(' '));
        step(&mut a, 30.0);
        assert!(a.paused && a.cmds.contains(&Cmd::Pause(true)));
        a.at = 60.0;
        let mut m = moment(1, 70, 60.0, &[71, 72]);
        m.when -= Duration::from_secs(20);
        news(&mut a, News::Now(m));
        step(&mut a, 30.0);
        assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Seek(_))));
        a.key(Key::Char(' '));
        step(&mut a, 30.0);
        assert!(!a.paused);
        assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Seek(s) if (s - 80.0).abs() < 0.5)), "{:?}", a.cmds);
        // A media key means the same.
        a.set_playing(false);
        step(&mut a, 30.0);
        assert!(a.paused && a.together.away);
    }

    #[test]
    fn it_jumps_only_when_far_apart() {
        let mut a = guest();
        for (off, jumps) in [(0.2, 0), (-0.25, 0), (2.0, 1)] {
            a.cmds.clear();
            a.together.keeper.again();
            news(&mut a, News::Now(moment(1, 70, 60.0, &[71, 72])));
            a.at = 60.0 - off;
            (0..20).for_each(|_| {
                a.at = a.together.moment.as_ref().unwrap().place(Instant::now()) - off;
                step(&mut a, 30.0)
            });
            assert_eq!(a.cmds.iter().filter(|c| matches!(c, Cmd::Seek(_))).count(), jumps, "{off}");
        }
    }

    #[test]
    fn a_song_that_cannot_play_is_waited_out() {
        let mut a = guest();
        // A file of the other PC is looked for, and the music before it is over.
        let file = Song { at: At::Elsewhere, id: String::new(), ..Song::of(&t(80)).unwrap() };
        news(&mut a, News::Now(Moment { song: Some(file.clone()), ..moment(2, 80, 0.0, &[81]) }));
        (0..4).for_each(|_| step(&mut a, 800.0));
        assert_eq!(orders(&mut a), [Order::Find(file.clone())], "asked once");
        assert!(a.paused);
        news(&mut a, News::Found(file.clone(), None));
        step(&mut a, 800.0);
        assert!(a.msg.contains("Waiting") && starts(&a).is_empty());
        // The next one fails for good.
        news(&mut a, News::Now(moment(3, 81, 0.0, &[82])));
        step(&mut a, 800.0);
        assert_eq!(starts(&a), [(81, 0)]);
        a.hear(Event::Failed(t(81), "It is private.".into(), true));
        a.cmds.clear();
        (0..20).for_each(|_| step(&mut a, 1000.0));
        assert!(a.msg.contains("Waiting") || a.msg.is_empty(), "{}", a.msg);
        assert!(starts(&a).is_empty() && a.paused);
        // And then it goes on with the room.
        news(&mut a, News::Now(moment(4, 82, 0.0, &[])));
        step(&mut a, 800.0);
        assert_eq!(starts(&a), [(82, 0)]);
        // A slip of the connection is tried again, twice at most.
        for _ in 0..40 {
            if a.pending.is_some() {
                a.hear(Event::Failed(t(82), "No connection.".into(), false));
            }
            step(&mut a, 1000.0);
        }
        assert_eq!(starts(&a).len(), 3);
    }

    #[test]
    fn a_room_that_changes_wildly_starts_few_songs() {
        let mut a = guest();
        for i in 0..100 {
            news(&mut a, News::Now(moment(10 + i, 100 + i as usize, 0.0, &[])));
            step(&mut a, 30.0);
        }
        assert!(starts(&a).len() <= 5, "{}", starts(&a).len());
    }

    #[test]
    fn the_host_tells_changes_and_takes_wishes() {
        let mut a = app();
        a.key(Key::Char('C'));
        a.together_job(Near::Open);
        assert!(matches!(&orders(&mut a)[..], [Order::Radio, Order::Open { bluetooth: false, public: false, name }] if name.is_empty()), "no name of its own accord");
        news(&mut a, News::Open("X".into(), vec![]));
        step(&mut a, 30.0);
        let o = orders(&mut a);
        let [Order::Now(m)] = &o[..] else { panic!("{o:?}") };
        assert_eq!((m.song.as_ref().unwrap().title.as_str(), m.playing, m.next.len()), ("Song 2", true, 8));
        assert_eq!(m.next[0].title, "Song 50");
        step(&mut a, 30.0);
        assert!(orders(&mut a).is_empty(), "nothing new");
        a.seek(100.0);
        step(&mut a, 30.0);
        assert!(matches!(&orders(&mut a)[..], [Order::Now(m)] if m.at >= 99.0 && m.turn == 1));
        // The same song again is another turn.
        a.hear(Event::Ended);
        a.launch(None, t(2), 0.0, true);
        step(&mut a, 30.0);
        a.hear(Event::Started(t(2)));
        step(&mut a, 30.0);
        assert!(orders(&mut a).iter().any(|o| matches!(o, Order::Now(m) if m.turn == 2)));
        // Wishes keep their order, also when one has to be looked for.
        let file = Song { at: At::Elsewhere, id: String::new(), ..Song::of(&t(60)).unwrap() };
        news(&mut a, News::Added("Bo".into(), file.clone()));
        news(&mut a, News::Added("".into(), Song::of(&t(61)).unwrap()));
        step(&mut a, 2000.0);
        assert!(orders(&mut a).contains(&Order::Find(file.clone())));
        assert_eq!(added(&a).len(), 1);
        news(&mut a, News::Found(file, Some(t(62))));
        assert_eq!(added(&a)[1..], [62, 61]);
        assert!(a.msg.starts_with("Somebody added"));
        a.together_job(Near::Leave);
        assert!(a.sounding() && orders(&mut a).contains(&Order::Leave));
    }

    #[test]
    fn a_public_network_is_asked_about() {
        let mut a = app();
        a.together_job(Near::Open);
        news(&mut a, News::Public);
        assert!(a.together_rows().iter().any(|r| matches!(r, Row::Do(Job::Together(Near::Anyway), ..))));
        a.cmds.clear();
        a.together_job(Near::Anyway);
        assert!(matches!(&orders(&mut a)[..], [Order::Open { public: true, .. }]));
        a.together_job(Near::Leave);
        assert!(a.together.public.is_none() && a.together.part == Part::Alone);
        a.together_answer(Ask::RoomAddress, "8.8.8.8".into());
        assert!(a.bad && a.typing == Typing::No);
        a.together_answer(Ask::RoomName, " Ana\u{202e}\x1b ".into());
        assert_eq!(a.set.room_name, "Ana");
    }

    /// The pages as they look: cargo test together::tests::show -- --ignored --nocapture
    #[test]
    #[ignore]
    fn show() {
        let print = |a: &App| {
            let s = crate::ui::draw::draw(a, false);
            (0..a.h).for_each(|y| println!("{}", s.row(y)));
        };
        for (w, h) in [(120, 30), (80, 24)] {
            let mut a = app();
            a.resize(w, h);
            a.key(Key::Char('C'));
            news(&mut a, News::Radio(Some(vec![(1, "Desk".into())])));
            print(&a);
            a.together_job(Near::Open);
            news(&mut a, News::Open("ACDE-FGHJ-KMNP-QRTW".into(), vec!["192.168.1.20".into()]));
            news(&mut a, News::People(vec!["Ana".into(), "".into()], 0));
            print(&a);
            let mut a = guest();
            a.resize(w, h);
            news(&mut a, News::People(vec!["Ana".into(), "Bo".into()], 1));
            print(&a);
        }
    }
}
