//! Listening together on the screen: opening and joining a room, telling the others what plays here, and following theirs.
use super::*;
use crate::together::{At, Code, Keeper, Moment, Move, NEXT, News, Order, Song, To, home, name, net};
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
    /// Yes, also on this network, by its place in the list.
    Anyway(usize),
    /// The same room once more.
    Again,
    /// The sound here comes a little earlier, or later.
    Earlier,
    Later,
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
    /// How much of its song was heard, and whether that counted.
    heard: (f64, bool),
    /// The same for sending it.
    listen: Option<crate::scrobble::Listen>,
}

/// Milliseconds between two songs that start, and until a song that didn't is tried once more.
const CALM: f64 = 700.0;
const AGAIN: f64 = 5000.0;
/// Milliseconds between two searches for songs that only their titles tell.
const LOOK: f64 = 1500.0;
/// Milliseconds between two times that the room lets the music here go on. A pause always comes at once.
const AGAIN_ON: f64 = 3000.0;
/// Songs that a room can start here in a minute, and searches it can cause. After too many it waits until the room holds still for a while.
const STARTS: usize = 15;
const LOOKS: usize = 10;
const MINUTE: f64 = 60_000.0;
const STILL: f64 = 5000.0;
/// News that go out in a second: far fewer than a guest takes.
const TELLS: usize = 12;
/// Milliseconds one press moves the sound, and the most.
const SHIFT: i16 = 20;
const MOST: i16 = 1000;
const FIREWALL: &str = "If Windows asks about its firewall, allow the kind of network you are on: private at home, public in a café or hotel. To allow it later, or take it back: Windows Security, Firewall & network protection, Allow an app through firewall.";
const TRUST: &str = "Everybody with the code is trusted alike and can add songs or pass the code on. A new room gets a new code.";
/// As many songs as others may put into the queue here.
const ENOUGH: usize = 300;

/// Whether the sound moves on.
#[derive(Default)]
struct Flow {
    at: f64,
    /// When it was looked last, and when it last moved on.
    seen: f64,
    moved: f64,
    on: bool,
}

/// Forgets what is longer ago than `long`. True when there were fewer than `most` since.
fn few(v: &mut VecDeque<f64>, t: f64, long: f64, most: usize) -> bool {
    v.retain(|x| t - x < long);
    v.len() < most
}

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
    /// What to do once one of these networks is all right.
    public: Option<(Order, Vec<home::Net>)>,
    again: Option<Order>,
    /// The room that was lost or not found, and whether its code was wrong.
    last: Option<(Order, bool)>,
    /// The YouTube song that plays in place of a Spotify song, and its length.
    copy: Option<(String, u32)>,
    /// Songs that were left in the middle, by their number in the queue, and where.
    left: Vec<(u64, Track, f64)>,
    radio: Option<Vec<(u64, String)>>,
    to: Option<To>,

    // ---- a room that is open here ----
    told: Option<Moment>,
    turn: u64,
    /// The song of this turn, and when it began.
    song: Option<(Track, f64)>,
    next: (f64, Vec<Song>),
    flow: Flow,
    tells: VecDeque<f64>,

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
    /// The speed that the player was told, when it isn't normal.
    fine: Option<f64>,
    /// The place it was put to while it is paused.
    parked: Option<f64>,
    /// When the room last let the music go on here.
    on_at: Option<f64>,
    /// The room's turn, and since when.
    turned: (u64, f64),
    starts: VecDeque<f64>,
    /// The room changes its songs too fast.
    wild: bool,
    told_wild: bool,

    // ---- songs that have to be looked for ----
    found: VecDeque<(Song, Option<Track>)>,
    looking: Option<(Song, f64)>,
    looked: f64,
    looks: VecDeque<f64>,
    many: bool,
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

    /// The room's music plays here, or will with its next song.
    pub(super) fn room_plays(&self) -> bool {
        self.follows() && !self.together.away
    }

    /// Others hear what plays here, or the other way round.
    pub(super) fn in_room(&self) -> bool {
        matches!(self.together.part, Part::Host | Part::Guest)
    }

    #[cfg(test)]
    pub(super) fn in_a_room(&mut self) {
        self.together.part = Part::Host;
    }

    /// What a hearing test does to the room.
    pub(super) fn room_test(&self) -> Option<&'static str> {
        match self.together.part {
            Part::Host => Some("In this room the test pauses the music for everybody. It stays quiet until you press space."),
            Part::Guest => Some("The test pauses the room only here. It stays quiet here until you press space."),
            _ => None,
        }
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
            let to = away.unwrap_or(!self.together.away);
            if !self.together.away && self.together.moment.as_ref().is_some_and(|m| !m.playing && !m.loads) && away != Some(true) {
                self.say("The room is paused.");
                return true;
            }
            self.together.away = to;
            self.together.keeper.soon();
            self.together.on_at = None;
            if to {
                // At once: a hearing test begins right after this.
                self.nudge(1.0);
                if let Some(p) = &mut self.pending {
                    p.hold = true;
                }
                if self.sounding() {
                    self.paused = true;
                    self.cmds.push(Cmd::Pause(true));
                    self.together.keeper.pause();
                }
            }
            self.say(if self.together.away { "Paused here only. Press space to go on with the room." } else { "Back with the room." });
        }
        self.follows()
    }

    /// Play a little faster or slower, with the same pitch: 1 is normal.
    fn nudge(&mut self, times: f64) {
        let to = (times != 1.0).then_some(times);
        if std::mem::replace(&mut self.together.fine, to) != to {
            self.cmds.push(Cmd::Fine(times));
        }
    }

    fn order(&mut self, o: Order) {
        self.cmds.push(Cmd::Together(self.together.n, o));
    }

    /// The song that is heard in place of the one that was chosen, if there is one.
    pub fn room_copy(&mut self, c: Option<(String, u32)>) {
        // The playing song can go on from another service: the room hears of it as of a new one.
        if c != self.together.copy {
            self.together.song = None;
        }
        self.together.copy = c;
    }

    /// Always on the screen while a room is open, or visited.
    pub fn room_sign(&self) -> Option<&'static str> {
        match self.together.part {
            Part::Host => Some("Room open"),
            Part::Guest => Some("In a room"),
            _ => None,
        }
    }

    /// Milliseconds until something of the room has to be looked at.
    pub(super) fn room_due(&self) -> f64 {
        let g = &self.together;
        let soon = match g.part {
            Part::Host => self.sounding() && !g.flow.on,
            Part::Guest => g.moment.as_ref().is_some_and(|m| g.begun != Some(m.turn) || (m.playing && !g.away && self.loaded && self.paused)),
            _ => false,
        };
        if soon { 50.0 } else { 1000.0 }
    }

    /// Where a song starts: one that was left in the middle goes on there.
    pub(super) fn room_left_at(&self, pick: Option<&Pick>, at: f64) -> f64 {
        pick.filter(|_| at == 0.0).and_then(|p| self.left_song(p)).map_or(at, |i| self.together.left[i].2)
    }

    fn left_song(&self, p: &Pick) -> Option<usize> {
        self.together.left.iter().position(|l| Some(l.0) == p.uid() && l.1 == p.track)
    }

    /// It has started, so its place needn't be kept any longer.
    pub(super) fn room_song_is_back(&mut self, pick: Option<&Pick>) {
        if let Some(i) = pick.and_then(|p| self.left_song(p)) {
            self.together.left.remove(i);
            // It gets its own lyrics, though it doesn't start at its beginning.
            self.lyrics = None;
        }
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
            _ if g.public.is_some() => {
                let nets = g.public.iter().flat_map(|p| &p.1);
                let called = |n: &home::Net| if n.name.is_empty() { "a network without a name".to_string() } else { cut(&n.name, 40) };
                for n in nets.clone() {
                    o.push(Row::Warn(match n.kind {
                        home::Kind::Made => format!("{}: this isn't this PC's own cable or Wi-Fi. A program made it, such as a VPN, and the others on it can be anywhere.", called(n)),
                        home::Kind::Work => format!("{}: this network belongs to a company or a school. Many people may be on it.", called(n)),
                        _ => format!("{}: Windows calls this network public, as in a café or a hotel. Strangers may be on it.", called(n)),
                    }));
                }
                o.extend([
                    note("They can't come in without the code, and what you send is encrypted. But they can see that a room is open."),
                    note("If this is your home, set the network to private in Windows' settings first."),
                    note(FIREWALL),
                    Row::Blank,
                ]);
                o.extend(nets.enumerate().map(|(i, n)| row(Near::Anyway(i), &format!("Use {} this time", called(n)))));
                o.push(row(Near::Leave, "Don't"));
            }
            Part::Alone => {
                if let Some((_, wrong)) = &g.last {
                    o.extend([row(Near::Again, if *wrong { "Type the code again" } else { "Join again" }), Row::Blank]);
                }
                o.extend([head("OPEN A ROOM"), row(Near::Open, "Open a room on this network")]);
                o.push(note("The others hear the songs you play, at the same time. Only a PC with an address of this same network can reach the room, and only the code lets it in. Everything closes with the room."));
                o.push(note(FIREWALL));
                if g.radio.is_some() {
                    o.extend([row(Near::OpenBluetooth, "Open a room by Bluetooth"), note("Pair the PCs in Windows first. Refuse pairing requests you didn't start. Not tried between two PCs yet.")]);
                }
                o.extend([Row::Blank, head("JOIN A ROOM"), row(Near::Join, "Type the code of a room on this network"), row(Near::JoinAddress, "Type its address too, if it isn't found")]);
                o.extend(g.radio.iter().flatten().enumerate().map(|(i, d)| row(Near::JoinBluetooth(i), &format!("By Bluetooth: {}", d.1))));
                o.push(note("Your own queue waits, and comes back when you leave."));
                let n = &self.set.room_name;
                o.extend([Row::Blank, head("YOUR NAME"), row(Near::Name, &if n.is_empty() { "Choose a name for the others to see".into() } else { format!("Name: {n}") })]);
                if !n.is_empty() {
                    o.push(row(Near::NoName, "Use no name"));
                }
                o.extend([Row::Blank, note("What the others in a room can see: the name you chose, this song, its place, and the next 20 songs. Of a file without a title that is the file's name. Sound is never sent: everybody plays from their own accounts."), note(TRUST)]);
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
                o.extend([Row::Blank, row(Near::Leave, "Close the room"), Row::Blank]);
                o.extend(self.shift_rows());
                o.extend([Row::Blank, note("They see your name, this song and the next 20."), note(TRUST), note(FIREWALL)]);
            }
            Part::Guest => {
                o.push(Row::Head("IN THE ROOM".into(), format!("{} of 8", g.names.len())));
                o.extend(people());
                o.extend([Row::Blank, note("Press a on any song to add it for everybody. Space pauses only here."), Row::Blank, row(Near::Leave, "Leave the room"), Row::Blank]);
                o.extend(self.shift_rows());
            }
        }
        o
    }

    /// For speakers that are later than Windows knows.
    fn shift_rows(&self) -> Vec<Row<'static>> {
        let now = match self.set.room_late {
            0 => "as Windows says".into(),
            n => format!("{} ms {}", n.abs(), if n > 0 { "earlier" } else { "later" }),
        };
        let row = |n: Near, t: &str| Row::Do(Job::Together(n), t.into(), None);
        vec![Row::Head("NOT QUITE TOGETHER?".into(), String::new()), row(Near::Earlier, "Play a little earlier here"), row(Near::Later, "Play a little later here"), Row::Note(format!("Now: {now}. Some wireless speakers need this."))]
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
            Near::Open | Near::OpenBluetooth => self.enter(Part::Opening, Order::Open { bluetooth: n == Near::OpenBluetooth, name, yes: None }),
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
            Near::Anyway(i) => {
                let Some((o, nets)) = self.together.public.take() else { return };
                let yes = nets.into_iter().nth(i);
                match o {
                    Order::Open { bluetooth, name, .. } => self.enter(Part::Opening, Order::Open { bluetooth, name, yes }),
                    Order::Join { code, to, name, .. } => self.enter(Part::Joining, Order::Join { code, to, name, yes }),
                    _ => {}
                }
            }
            // A yes to a network was for that time only.
            Near::Again => match self.together.last.clone() {
                Some((Order::Join { to, .. }, true)) => self.ask_code(to),
                Some((Order::Join { code, to, .. }, false)) => self.enter(Part::Joining, Order::Join { code, to, name, yes: None }),
                _ => {}
            },
            Near::Earlier | Near::Later => {
                let d = if n == Near::Earlier { SHIFT } else { -SHIFT };
                self.set.room_late = self.set.room_late.saturating_add(d).clamp(-MOST, MOST);
                self.cmds.push(Cmd::Save);
                self.together.keeper.tune();
            }
            Near::Leave => {
                let m = match self.together.part {
                    Part::Host => "The room is closed.",
                    Part::Guest => "You left the room.",
                    _ => "",
                };
                self.leave_room();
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
                (Some(code), Some(to)) => self.enter(Part::Joining, Order::Join { code, to, name: self.set.room_name.clone(), yes: None }),
                _ => self.warn("A code has 16 letters and digits. Look at it again."),
            },
        }
        self.fix(1);
    }

    /// Begin with a new room.
    fn enter(&mut self, part: Part, o: Order) {
        self.leave_room();
        self.together.part = part;
        // Kept in case the network has to be asked about, or the room is lost.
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
                let more = self.practice_away();
                self.say(format!("The room is open. Tell the others its code.{more}"));
            }
            News::Where(at) => self.together.at = at,
            News::Newest(l) => l.take().into_iter().for_each(|e| self.together_news(n, e)),
            News::Ask(nets) => {
                let again = self.together.again.take();
                self.leave_room();
                self.together.public = again.map(|o| (o, nets));
            }
            News::In => {
                self.together.part = Part::Guest;
                let more = self.practice_away();
                self.say(format!("You are in the room.{more}"));
            }
            News::People(v, you) => (self.together.names, self.together.you) = (v, you),
            News::Joined(name) => {
                self.together.told = None;
                self.say(format!("{} is in the room now.", who(&name)));
            }
            News::Left(name) => self.say(format!("{} left the room.", who(&name))),
            News::Added(name, s) => self.wish(name, s),
            News::Enough => self.warn("The room takes no more songs just now, so some of yours were left out. Try again in a minute."),
            News::Now(m) => {
                if self.together.part == Part::Guest {
                    self.together.moment = Some(m);
                }
            }
            News::Over(mut why) => {
                let last = self.together.again.take().filter(|o| matches!(o, Order::Join { .. })).map(|o| (o, why == net::WRONG));
                let followed = self.follows();
                if self.leave_room() && followed {
                    why += " Your music goes on alone.";
                }
                (self.together.last, self.together.why) = (last, why.clone());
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
                    let uid = self.held(0, |a| a.queue.put(&t, false));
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
            if !few(&mut self.together.looks, t, MINUTE, LOOKS) {
                if !std::mem::replace(&mut self.together.many, true) {
                    self.say("The room has many songs to look for. The rest wait for a minute.");
                }
                return;
            }
            self.together.looks.push_back(t);
            (self.together.looking, self.together.looked, self.together.many) = (Some((s.clone(), t)), t, false);
            self.order(Order::Find(s));
        }
    }

    // ---- staying together ----

    /// Called in every turn of the main loop, and again when something was done in it.
    /// `place` is what comes out of the speakers now, also of the song before while the next one loads. None when it isn't known: then the song counts as heard.
    pub fn together_step(&mut self, now: Instant, place: Option<f64>) {
        let at = place.unwrap_or(self.at) - self.set.room_late as f64 / 1000.0;
        match self.together.part {
            Part::Host => {
                let flows = place.is_none_or(|p| self.flows(p));
                self.tell_room(now, at, flows);
            }
            Part::Guest => self.follow(now, at),
            _ => {}
        }
    }

    /// Whether sound comes out: the place moves on, and didn't just jump.
    fn flows(&mut self, at: f64) -> bool {
        let (t, f) = (self.t, &mut self.together.flow);
        let (by, long) = (at - f.at, (t - f.seen) / 1000.0);
        // Measured anew it may be a little earlier than before, which is no jump.
        if by > 0.0 || by <= -0.05 {
            f.on = by > 0.0 && by < long * 1.5 + 0.3;
            f.moved = t;
        } else if t - f.moved > 400.0 {
            f.on = false;
        }
        (f.at, f.seen) = (at, t);
        f.on
    }

    /// The song as it is heard here. A song of Spotify or Apple Music that comes from elsewhere is told as that one, so that all hear the same recording.
    fn told_song(&self) -> Option<Song> {
        let t = self.now()?;
        match &self.together.copy {
            Some((id, secs)) if matches!(t.service, Service::Spotify | Service::Apple) && (self.borrowed || id.starts_with("spotify:")) => Song::of(&Track { service: if self.borrowed { Service::YouTube } else { Service::Spotify }, id: id.as_str().into(), secs: if *secs > 0 { *secs } else { t.secs }, ..t.clone() }),
            _ => Song::of(t),
        }
    }

    fn tell_room(&mut self, now: Instant, at: f64, flows: bool) {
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
        let m = Moment { turn: self.together.turn, song: self.told_song(), at, when: now, playing: self.sounding() && flows, loads: self.sounding() && !flows, next: self.together.next.1.clone() };
        if self.together.told.as_ref().is_none_or(|l| m.is_news(l)) && few(&mut self.together.tells, self.t, 1000.0, TELLS) {
            self.together.tells.push_back(self.t);
            self.together.told = Some(m.clone());
            self.order(Order::Now(m));
        }
    }

    fn follow(&mut self, now: Instant, at: f64) {
        // Nothing may disturb a hearing test. Afterwards it is where the room is.
        if self.testing() {
            return;
        }
        let Some(m) = self.together.moment.clone() else { return };
        if !self.follows() {
            self.put_aside();
        }
        self.together.own = true;
        self.follow_queue(&m);
        self.follow_song(&m, now, at);
        self.together.own = false;
    }

    /// The guest's own queue waits until the room is left.
    fn put_aside(&mut self) {
        let (playing, heard) = self.focus_yields();
        let kept = Kept { at: self.at, playing, heard, listen: self.scrobble.now.take(), ended: self.ended, undo: self.queue_steps(), queue: std::mem::take(&mut self.queue) };
        self.together.kept = Some(Box::new(kept));
        if self.just_tested() {
            self.together.away = true;
            self.warn("Set the volume back after the hearing test. Then press space to hear the room.");
        }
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
                [] if mine.iter().all(|t| t.service == Service::Podcast) => "Episodes aren't shared in a room.".into(),
                [s] => format!("Sent to the room: {}.", cut(&s.title, 50)),
                v => format!("Sent to the room: {}.{}", count(v.len(), "song"), if mine.len() > v.len() { format!(" {} more were left out.", mine.len() - v.len()) } else { String::new() }),
            });
            songs.into_iter().for_each(|s| self.order(Order::Add(s)));
            // It is the room's now, and can't be taken back here.
            self.queue_steps();
            self.queue.forget_past();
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

    /// Whether the room may start another song here now.
    fn calm(&mut self) -> bool {
        let t = self.t;
        let g = &mut self.together;
        let wait = !few(&mut g.starts, t, MINUTE, STARTS);
        g.wild = wait || (g.wild && t - g.turned.1 < STILL);
        if wait && !std::mem::replace(&mut g.told_wild, true) {
            self.say("The room changes its songs very fast. Waiting until it settles.");
        }
        let g = &mut self.together;
        g.told_wild &= g.wild;
        !g.wild
    }

    fn follow_song(&mut self, m: &Moment, now: Instant, at: f64) {
        if self.together.turned.0 != m.turn || self.together.turned.1 == 0.0 {
            self.together.turned = (m.turn, self.t);
        }
        // The sleep timer ended the music here.
        if std::mem::take(&mut self.ended) {
            self.together.away = true;
        }
        // The song that was to be the last is over in the room, though its end may not have been heard here.
        if self.together.begun.is_some_and(|b| b != m.turn || m.song.is_none()) && self.sleep.take_if(|s| *s == Sleep::AfterSong).is_some() {
            self.together.away = true;
            self.hush_song();
            self.say("Stopped after this song, as you asked.");
            self.sleep_won();
        }
        if self.together.begun != Some(m.turn) || m.song.is_none() || self.pending.is_some() || !self.loaded || self.paused || !m.playing || self.together.away {
            self.nudge(1.0);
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
            if !self.calm() {
                return self.hush_song();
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
                    // Also the same song once more counts anew.
                    self.scrobble.now = None;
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
            if play && self.together.on_at.is_some_and(|o| self.t - o < AGAIN_ON) {
                return;
            }
            if play {
                self.together.on_at = Some(self.t);
            }
            self.paused = !play;
            self.cmds.push(Cmd::Pause(!play));
            self.together.keeper.pause();
        }
        let end = self.now().map_or(0, |t| t.secs) as f64;
        // This version is shorter, or nearly over.
        if (end > 0.0 && want >= end - 1.5) || self.together.away {
            return self.nudge(1.0);
        }
        if !play {
            // Once is enough: what the speakers say about a place they don't play yet may differ.
            if (want - self.together.parked.unwrap_or(at)).abs() > 0.3 && self.together.keeper.park(self.t) {
                self.together.parked = Some(want);
                self.seek(want);
            }
            return;
        }
        self.together.parked = None;
        let to = self.together.keeper.step(want, at, self.t);
        self.nudge(self.together.keeper.pace());
        match to {
            Move::Enough => self.say("Jumps take too long here to stay close to the room. It stays a little apart until the next song."),
            Move::Jump(to) => self.seek(to),
            Move::Stay => {}
        }
    }

    /// Play the room's song from where the room is.
    fn begin(&mut self, t: Track, at: f64, play: bool) {
        let end = t.secs as f64;
        let at = if end > 0.0 { at.min((end - 1.0).max(0.0)) } else { at };
        let at = at.max(0.0);
        (self.together.begun_at, self.together.parked, self.at) = (self.t, None, at);
        self.together.starts.push_back(self.t);
        self.together.keeper.again(self.t);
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
        } else if self.t - self.together.begun_at > AGAIN && self.calm() {
            self.together.tries += 1;
            self.begin(t, want, play);
        }
    }

    // ---- leaving ----

    /// The guest's own queue and its place, for the session on the disk.
    pub(super) fn room_kept(&self) -> Option<(&Queue, f64, Option<&crate::scrobble::Listen>)> {
        self.together.kept.as_ref().map(|k| (&k.queue, k.at, k.listen.as_ref()))
    }

    /// What was heard of the song that waits for the end of the room.
    pub(super) fn room_listen(&mut self) -> Option<&mut crate::scrobble::Listen> {
        self.together.kept.as_mut()?.listen.as_mut()
    }

    /// Let go of lists from there in the queue that waits for the end of the room, too.
    pub(super) fn room_forget(&mut self, from: &str) {
        if let Some(k) = &mut self.together.kept {
            k.queue.forget(from);
        }
    }

    /// The songs of this queue that were left in the middle.
    pub(super) fn room_left(&self, q: &Queue) -> Vec<(u64, Track, f64)> {
        self.together.left.iter().filter(|l| q.added.iter().any(|e| e.uid == l.0 && e.track == l.1)).cloned().collect()
    }

    pub(super) fn room_restore(&mut self, left: Vec<(u64, Track, f64)>) {
        self.together.left.extend(left.into_iter().filter(|l| l.2.is_finite() && l.2 > 0.0));
    }

    /// The song that plays on after a room is the one from before it, or another one.
    fn same_song_again(&mut self) {
        if let Some(t) = self.now().cloned().filter(|_| self.loaded && self.pending.is_none()) {
            self.part_again(&t);
        }
    }

    /// Out of any room. The guest's own queue is back, and the song that is heard plays on before it. True when there is music.
    fn leave_room(&mut self) -> bool {
        self.nudge(1.0);
        let g = std::mem::take(&mut self.together);
        if g.part != Part::Alone {
            self.cmds.push(Cmd::Together(g.n, Order::Leave));
        }
        self.together = Together { n: g.n + 1, radio: g.radio, copy: g.copy, left: g.left, ..Together::default() };
        self.practice_back();
        let Some(k) = g.kept else {
            if matches!(g.part, Part::Host | Part::Guest) {
                self.focus_after_room();
                self.same_song_again();
            }
            self.fix(1);
            return self.means_to_play();
        };
        // In a break the room's song doesn't go on, and the own music waits or the break's playlist plays.
        let rest = self.resting();
        // At its end, or while the next one is looked for, the room's song is nothing to go on with.
        let heard = self.now().cloned().filter(|_| !rest && self.sounding() && !self.over && self.pending.is_none());
        let goes = k.playing && !g.away && (self.pending.as_ref().is_some_and(|p| !p.hold) || g.moment.is_some_and(|m| m.playing || m.loads));
        if self.pending.take().is_some() {
            self.cmds.push(Cmd::Cancel);
        }
        let room = std::mem::replace(&mut self.queue, k.queue);
        drop(room);
        self.steps_back(k.undo);
        (self.over, self.prep) = (false, None);
        let own = self.queue.playing().cloned();
        if let Some(t) = heard {
            let (added, context) = (std::mem::take(&mut self.queue.added), self.queue.context.take());
            self.queue.restore(added, context, Some(t.clone()));
            // The room may play the very song that was interrupted.
            if own.as_ref() == Some(&t) {
                self.same_song_again();
            }
            // The song that was interrupted comes right after this one.
            if let Some(o) = own.filter(|o| !k.ended && *o != t) {
                let uid = self.queue.put(&o, true);
                // One that was all but over starts again.
                if k.at > 0.0 && (o.secs == 0 || k.at < o.secs as f64 - 5.0) {
                    self.together.left.push((uid, o, k.at));
                    self.scrobble.left.extend(k.listen.map(|l| (uid, l)));
                }
            }
        } else {
            if rest { self.silence() } else { self.cmds.push(Cmd::Pause(true)) }
            (self.loaded, self.paused, self.ended, self.at) = (false, true, k.ended, k.at);
            (self.lyrics, self.shown) = (None, k.at);
            (self.listened, self.counted) = k.heard;
            self.scrobble.now = k.listen;
            if let Some(o) = own {
                self.cmds.push(Cmd::Cover(o.clone()));
                if k.at > 0.0 {
                    self.focus_heard(o.id.clone(), k.heard);
                }
                if goes && !rest {
                    self.launch(None, o, k.at, false);
                }
            }
        }
        let here: Vec<u64> = self.queue.added.iter().map(|e| e.uid).collect();
        self.together.left.retain(|l| here.contains(&l.0));
        self.scrobble.left.retain(|l| here.contains(&l.0));
        if goes && rest {
            self.focus_rests();
        }
        self.fix(0);
        self.fix(1);
        self.means_to_play()
    }
}

/// What a room would say, for the tests of the screen.
#[cfg(test)]
fn net(kind: home::Kind) -> home::Net {
    home::Card::of(home::Home { ip: [127, 0, 0, 1].into(), bits: 8, scope: 0 }, kind).net
}

#[cfg(test)]
pub fn made_up(a: &mut App, n: u32, o: Order) {
    let song = |i: usize| Song { at: if i % 3 == 0 { At::Elsewhere } else { At::YouTube }, id: if i % 3 == 0 { String::new() } else { format!("{i:011}") }, title: format!("Room {i} 夜"), artist: "A".into(), secs: 200 };
    let turn = a.t as u64 / 3000;
    match o {
        Order::Open { yes: None, .. } if turn % 2 == 0 => a.hear(Event::Together(n, News::Ask(vec![net(home::Kind::Public), net(home::Kind::Made)]))),
        Order::Open { .. } => {
            a.hear(Event::Together(n, News::Open("ACDE-FGHJ-KMNP-QRTW".into(), vec!["192.168.1.20:47853".into()])));
            a.hear(Event::Together(n, News::People(vec!["".into(), "Bo".into()], 0)));
            a.hear(Event::Together(n, News::Added("Bo".into(), song(turn as usize))));
        }
        Order::Join { .. } => {
            a.hear(Event::Together(n, News::People(vec!["Ana".into(), "".into()], 1)));
            a.hear(Event::Together(n, News::In));
            a.hear(Event::Together(n, News::Now(Moment { turn, song: Some(song(turn as usize)), at: 5.0, when: Instant::now(), playing: turn % 4 > 0, loads: turn % 8 == 0, next: (0..9).map(song).collect() })));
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
            assert!(matches!(orders(self).last(), Some(Order::Join { to: To::Network, yes: None, .. })));
        }
    }

    fn moment(turn: u64, i: usize, at: f64, next: &[usize]) -> Moment {
        Moment { turn, song: Song::of(&t(i)), at, when: Instant::now(), playing: true, loads: false, next: next.iter().filter_map(|i| Song::of(&t(*i))).collect() }
    }

    fn step(a: &mut App, ms: f64) {
        a.advance(ms, &[0.0; BANDS]);
        a.together_step(Instant::now(), None);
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
        // The own song was left at 33 seconds, and goes on there.
        a.key(Key::Char('n'));
        assert_eq!(starts(&a), [(2, 33)]);
        // Not if it never started.
        a.cancel();
        a.cmds.clear();
        a.key(Key::Char('n'));
        assert_eq!(starts(&a), [(2, 33)]);
        // Only this once, and only this one.
        a.hear(Event::Started(t(2)));
        a.cmds.clear();
        a.key(Key::Char('n'));
        assert_eq!(starts(&a), [(50, 0)]);
    }

    #[test]
    fn a_long_mix_goes_on_where_it_was_left() {
        let mut a = app();
        a.at = 4200.0;
        a.queue.now.as_mut().unwrap().track.secs = 9000;
        join(&mut a);
        news(&mut a, News::Now(moment(1, 70, 60.0, &[])));
        step(&mut a, 800.0);
        a.hear(Event::Started(t(70)));
        // A second room in between changes nothing about it.
        a.together_job(Near::Leave);
        join(&mut a);
        news(&mut a, News::Now(moment(1, 80, 0.0, &[])));
        step(&mut a, 2000.0);
        a.hear(Event::Started(t(80)));
        a.together_job(Near::Leave);
        a.cmds.clear();
        // The song of the second room ends here, then what played when it was joined, then the mix.
        a.hear(Event::Ended);
        a.hear(Event::Started(t(70)));
        a.hear(Event::Ended);
        assert_eq!(starts(&a).last(), Some(&(2, 4200)), "{:?}", starts(&a));
    }

    #[test]
    fn there_is_no_silence_after_a_room() {
        // The connection is lost when the room's song is over here, or while the next one loads over there.
        for loads in [false, true] {
            let mut a = guest();
            a.hear(Event::Ended);
            if loads {
                news(&mut a, News::Now(Moment { playing: false, loads: true, ..moment(1, 70, 199.0, &[]) }));
            }
            step(&mut a, 30.0);
            news(&mut a, News::Over("The connection to the room is lost.".into()));
            assert_eq!(starts(&a), [(2, 33)], "loads {loads}");
            assert!(a.msg.ends_with("goes on alone."));
        }
        // Nothing goes on when nothing played before, or after a pause here.
        let mut a = guest();
        a.key(Key::Char(' '));
        step(&mut a, 30.0);
        news(&mut a, News::Over("The connection to the room is lost.".into()));
        assert!(starts(&a).is_empty() && !a.msg.contains("alone"), "{}", a.msg);
    }

    #[test]
    fn a_lost_room_can_be_joined_again() {
        let has = |a: &App, s: &str| a.together_rows().iter().any(|r| matches!(r, Row::Do(Job::Together(Near::Again), t, _) if t.contains(s)));
        let mut a = guest();
        news(&mut a, News::Over("The connection to the room is lost.".into()));
        assert!(has(&a, "Join again"));
        a.cmds.clear();
        a.together_job(Near::Again);
        assert!(matches!(&orders(&mut a)[..], [Order::Join { to: To::Network, yes: None, .. }]));
        news(&mut a, News::Over(net::WRONG.into()));
        assert!(has(&a, "code again"));
        a.together_job(Near::Again);
        assert_eq!(a.typing, Typing::Line(Ask::RoomCode));
    }

    #[test]
    fn what_was_sent_to_the_room_cannot_be_undone_here() {
        let mut a = guest();
        a.add(&t(99), true);
        step(&mut a, 30.0);
        news(&mut a, News::Now(moment(1, 70, 61.0, &[71, 72, 99])));
        step(&mut a, 30.0);
        a.key(Key::Char('u'));
        assert_eq!((a.msg.as_str(), added(&a)), ("There is nothing to undo.", vec![71, 72, 99]));
        // The own steps are back with the own queue.
        a.together_job(Near::Leave);
        assert_eq!(added(&a), [2, 50]);
    }

    #[test]
    fn a_paused_room_stays_paused() {
        let mut a = guest();
        news(&mut a, News::Now(Moment { playing: false, ..moment(1, 70, 61.0, &[]) }));
        step(&mut a, 30.0);
        a.cmds.clear();
        a.key(Key::Char(' '));
        assert!(a.msg == "The room is paused." && !a.together.away, "{}", a.msg);
        // And it goes on with the room.
        news(&mut a, News::Now(moment(1, 70, 61.0, &[])));
        step(&mut a, 30.0);
        assert!(!a.paused);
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
            a.together.keeper = Keeper::default();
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
        // Slower, but for minutes: at most 15 a minute, and it is said.
        let mut a = guest();
        let (mut when, mut said) = (Vec::new(), 0);
        for i in 0..240 {
            news(&mut a, News::Now(moment(10 + i, 100 + i as usize, 0.0, &[])));
            a.cmds.clear();
            step(&mut a, 1000.0);
            when.extend(starts(&a).iter().map(|_| a.t));
            said += (a.msg.contains("settles") && a.msg_at == a.t) as usize;
            assert!(i != 40 || a.paused);
        }
        assert!((1..=4).contains(&said), "said once each time, not {said} times");
        for w in &when {
            assert!(when.iter().filter(|x| (*w..*w + 60_000.0).contains(*x)).count() <= STARTS, "{when:?}");
        }
        // Once the room holds still it is followed again.
        a.cmds.clear();
        (0..70).for_each(|_| step(&mut a, 1000.0));
        assert_eq!(starts(&a)[0].0, 339);
    }

    #[test]
    fn a_room_causes_few_searches() {
        let mut a = guest();
        let (mut n, mut said) = (0, false);
        for i in 0..60 {
            let file = |i: usize| Song { at: At::Elsewhere, id: String::new(), ..Song::of(&t(i)).unwrap() };
            news(&mut a, News::Now(Moment { song: Some(file(500 + i)), next: vec![file(600 + i)], ..moment(10 + i as u64, 1, 0.0, &[]) }));
            step(&mut a, 980.0);
            for o in orders(&mut a) {
                if let Order::Find(s) = o {
                    n += 1;
                    news(&mut a, News::Found(s, None));
                }
            }
            said |= a.msg.contains("wait for a minute");
        }
        assert!(n == LOOKS && said, "{n} searches, said {said}");
    }

    /// The room here, open, and what was told is taken.
    fn host() -> App {
        let mut a = app();
        a.together_job(Near::Open);
        news(&mut a, News::Open("X".into(), vec![]));
        a.advance(600.0, &[0.0; BANDS]);
        a.cmds.clear();
        a
    }

    fn told(a: &mut App, ms: f64, place: f64) -> Option<Moment> {
        a.advance(ms, &[0.0; BANDS]);
        a.together_step(Instant::now(), Some(place));
        orders(a).into_iter().filter_map(|o| if let Order::Now(m) = o { Some(m) } else { None }).last()
    }

    #[test]
    fn a_room_that_opens_takes_back_a_song_that_comes_in_on_the_beat() {
        let about = || {
            let mut a = app();
            a.set.fade = 5;
            a.at = 190.0;
            let next = a.next_up().unwrap().track;
            a.hear(Event::Mixing(next.clone(), Some(193.0)));
            a.mix_check();
            assert!(a.cmds.is_empty());
            (a, next)
        };
        let open = |a: &mut App| {
            a.together_job(Near::Open);
            news(a, News::Open("X".into(), vec![]));
        };
        let (mut a, _) = about();
        open(&mut a);
        a.mix_check();
        assert!(a.cmds.contains(&Cmd::Unmix));
        // It came in at that very moment: everyone hears of it, and it runs at its own tempo.
        let (mut a, next) = about();
        open(&mut a);
        a.hear(Event::Mixed(next.clone()));
        a.mix_check();
        assert!(a.cmds.contains(&Cmd::Steady) && a.now() == Some(&next));
        a.cmds.clear();
        let m = told(&mut a, 30.0, 0.2).unwrap();
        assert!(m.song == Song::of(&next) && m.at == 0.2);
        // Joining one: the room's song comes, and the own queue waits as it was.
        for late in [false, true] {
            let (mut a, next) = about();
            join(&mut a);
            if late {
                a.hear(Event::Mixed(next.clone()));
            }
            a.mix_check();
            assert!(a.cmds.contains(if late { &Cmd::Steady } else { &Cmd::Unmix }), "{late}");
            news(&mut a, News::Now(moment(1, 70, 60.0, &[71])));
            a.cmds.clear();
            step(&mut a, 800.0);
            assert_eq!(starts(&a), [(70, 60)], "{late}");
            a.hear(Event::Started(t(70)));
            assert_eq!(a.together.kept.as_ref().unwrap().queue.playing().cloned(), Some(if late { next } else { t(2) }), "{late}");
        }
    }

    #[test]
    fn the_room_hears_where_the_song_really_is() {
        let mut a = host();
        told(&mut a, 30.0, 33.0);
        let m = told(&mut a, 30.0, 33.03).unwrap();
        assert!(m.playing && !m.loads && m.at == 33.03);
        // The next song is chosen and loads for five seconds: the one before goes on.
        a.key(Key::Char('n'));
        assert!(a.pending.is_some());
        let mut last = m;
        for i in 1..50 {
            if let Some(m) = told(&mut a, 100.0, 33.03 + i as f64 * 0.1) {
                assert!(m.playing && m.turn == last.turn, "{m:?}");
                last = m;
            }
        }
        assert!(last.at > 36.5, "{}", last.at);
        // At its end there is silence, which isn't a pause.
        let all: Vec<_> = (0..8).filter_map(|_| told(&mut a, 100.0, 37.93)).collect();
        assert!(all.last().is_some_and(|m| !m.playing && m.loads), "{all:?}");
        // A jump is told at once, as loading until it is heard.
        a.hear(Event::Started(t(50)));
        told(&mut a, 100.0, 0.0);
        assert!(told(&mut a, 30.0, 0.03).unwrap().playing);
        a.seek(100.0);
        assert!(told(&mut a, 0.0, 100.0).is_some_and(|m| m.loads && m.at == 100.0));
        assert!(told(&mut a, 30.0, 100.03).is_some_and(|m| m.playing));
        // So is a pause, in the same moment.
        a.key(Key::Char(' '));
        assert!(told(&mut a, 0.0, 100.03).is_some_and(|m| !m.playing && !m.loads));
        // The speakers are late: what is told is what is heard.
        a.set.room_late = 200;
        a.key(Key::Char(' '));
        told(&mut a, 30.0, 100.06);
        assert!((told(&mut a, 1100.0, 101.16).unwrap().at - 100.96).abs() < 1e-9);
        // However fast it changes, a guest isn't flooded.
        let n = (0..100).filter(|i| told(&mut a, 10.0, *i as f64 * 1.7).is_some()).count();
        assert!(n <= TELLS, "{n}");
    }

    #[test]
    fn a_room_that_pauses_and_jumps_wildly_moves_little_here() {
        for (i, flips) in [false, true].into_iter().enumerate() {
            let mut a = guest();
            let (mut seeks, mut ons, mut last) = (0, 0, 0.0);
            for n in 0..600 {
                last = 10.0 + (n * 37 % 170) as f64;
                news(&mut a, News::Now(Moment { playing: flips && n % 2 == 1, ..moment(1, 70, last, &[]) }));
                a.cmds.clear();
                step(&mut a, 100.0);
                seeks += a.cmds.iter().filter(|c| matches!(c, Cmd::Seek(_))).count();
                ons += a.cmds.iter().filter(|c| matches!(c, Cmd::Pause(false))).count();
            }
            assert!((10..=21).contains(&seeks) && ons <= 21 && (i == 0 || ons > 10), "{seeks} jumps, {ons} times on in a minute");
            // What counts in the end is the newest place.
            news(&mut a, News::Now(Moment { playing: false, ..moment(1, 70, last, &[]) }));
            (0..4).for_each(|_| step(&mut a, 1000.0));
            assert!((a.at - last).abs() < 0.31, "{} {last}", a.at);
        }
        // A pause comes at once, also right after the music went on.
        let mut a = guest();
        for playing in [false, true, false] {
            news(&mut a, News::Now(Moment { playing, ..moment(1, 70, 60.0, &[]) }));
            step(&mut a, 30.0);
            assert_eq!(a.paused, !playing);
        }
    }

    #[test]
    fn a_song_that_is_looked_for_after_a_refusal_counts_as_loading() {
        let mut a = host();
        for i in 1..20 {
            told(&mut a, 30.0, 33.0 + i as f64 * 0.03);
        }
        a.at = 33.57;
        assert!(a.together.told.as_ref().is_some_and(|m| m.playing && !m.loads));
        // Spotify refused it. Nothing plays until it is found elsewhere, and the screen still means to play.
        for _ in 0..30 {
            a.advance(30.0, &[0.0; BANDS]);
            a.at = 33.57;
            a.together_step(Instant::now(), Some(a.at));
        }
        assert!(a.sounding() && a.together.told.as_ref().is_some_and(|m| !m.playing && m.loads), "{:?}", a.together.told);
        // It is heard again.
        for i in 0..20 {
            told(&mut a, 30.0, 33.57 + i as f64 * 0.03);
        }
        assert!(a.together.told.as_ref().is_some_and(|m| m.playing && !m.loads));
    }

    #[test]
    fn a_tiny_step_back_is_no_loading() {
        let mut a = host();
        told(&mut a, 30.0, 33.0);
        told(&mut a, 30.0, 33.03);
        for p in [33.029, 33.06, 33.02, 33.05, 33.09] {
            assert!(told(&mut a, 30.0, p).is_none_or(|m| m.playing && !m.loads), "{p}");
        }
        assert!(told(&mut a, 30.0, 32.9).is_some_and(|m| m.loads), "a real jump");
    }

    #[test]
    fn signing_out_reaches_the_queue_that_waits_for_the_end_of_the_room() {
        for mine in [true, false] {
            let mut a = app();
            let from = if mine { crate::ui::app::tube::MINE } else { "own:1" };
            Arc::make_mut(&mut a.queue.context.as_mut().unwrap().list).from = from.into();
            join(&mut a);
            news(&mut a, News::Now(moment(1, 70, 60.0, &[71, 72])));
            step(&mut a, 800.0);
            a.hear(Event::Started(t(70)));
            assert!(a.follows() && a.session().context.is_some());
            a.job(Job::YouTubeOut);
            assert!(a.follows() && a.now() == Some(&t(70)), "the room goes on");
            assert_eq!(a.session().context.is_none(), mine);
            news(&mut a, News::Over("The room is closed.".into()));
            assert_eq!(a.session().context.is_none(), mine);
            assert!(a.queue.added.iter().any(|e| e.track == t(50)), "songs added one by one stay");
        }
    }

    #[test]
    fn news_are_followed_in_the_same_moment() {
        let mut a = guest();
        a.cmds.clear();
        news(&mut a, News::Now(Moment { playing: false, ..moment(1, 70, 61.0, &[71, 72]) }));
        a.together_step(Instant::now(), None);
        assert!(a.cmds.contains(&Cmd::Pause(true)));
    }

    #[test]
    fn the_copy_that_plays_is_told() {
        let mut a = host();
        let s = Track { service: Service::Spotify, id: "spotify:track:3nqQXoyQOWXiESFLlDF1hG".into(), ..t(9) };
        a.launch(None, s.clone(), 0.0, false);
        a.queue.now.as_mut().unwrap().track = s.clone();
        a.hear(Event::Started(s));
        assert_eq!(told(&mut a, 30.0, 1.0).unwrap().song.unwrap().at, At::Spotify);
        a.borrow(true);
        a.room_copy(Some(("abcdefghi_-".into(), 207)));
        let s = told(&mut a, 30.0, 1.03).unwrap().song.unwrap();
        assert_eq!((s.at, s.id.as_str(), s.secs, s.title.as_str()), (At::YouTube, "abcdefghi_-", 207, "Song 9"));
    }

    fn apple(i: usize) -> Track {
        Track { service: Service::Apple, id: format!("apple:{i}").into(), ..t(i) }
    }

    #[test]
    fn a_host_tells_what_an_apple_song_plays_from() {
        let mut a = host();
        a.launch(None, apple(9), 0.0, false);
        a.queue.now.as_mut().unwrap().track = apple(9);
        a.hear(Event::Started(apple(9)));
        // Not known yet, or a saved copy: the guests look for it by its name.
        let m = told(&mut a, 30.0, 1.0).unwrap();
        let s = m.song.unwrap();
        assert_eq!((s.at, s.id.as_str(), s.title.as_str()), (At::Elsewhere, "", "Song 9"));
        // From Spotify.
        a.room_copy(Some(("spotify:track:3nqQXoyQOWXiESFLlDF1hG".into(), 0)));
        let n = told(&mut a, 30.0, 1.03).unwrap();
        let s = n.song.unwrap();
        assert_eq!((s.at, s.id.as_str(), s.secs), (At::Spotify, "spotify:track:3nqQXoyQOWXiESFLlDF1hG", 200));
        assert!(n.turn > m.turn);
        // Spotify refused it, and it goes on from YouTube.
        a.borrow(true);
        a.room_copy(Some(("abcdefghi_-".into(), 207)));
        let o = told(&mut a, 30.0, 1.06).unwrap();
        let s = o.song.unwrap();
        assert_eq!((s.at, s.id.as_str(), s.secs, s.title.as_str()), (At::YouTube, "abcdefghi_-", 207, "Song 9"));
        assert!(o.turn > n.turn);
    }

    #[test]
    fn a_guest_hears_an_apple_song_as_one_that_plays_here() {
        let mut a = guest();
        let s = Song::of(&apple(80)).unwrap();
        news(&mut a, News::Now(Moment { song: Some(s.clone()), ..moment(2, 80, 0.0, &[]) }));
        step(&mut a, 800.0);
        assert!(orders(&mut a).contains(&Order::Find(s.clone())));
        news(&mut a, News::Found(s, Some(t(81))));
        step(&mut a, 800.0);
        assert_eq!(starts(&a).first().map(|s| s.0), Some(81));
        assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Start(t, _) if t.service == Service::Apple)));
        // The guest's own Apple song goes to the room by its name only.
        a.cmds.clear();
        a.add(&apple(5), false);
        step(&mut a, 30.0);
        assert!(orders(&mut a).contains(&Order::Add(Song { at: At::Elsewhere, id: String::new(), ..Song::of(&t(5)).unwrap() })));
    }

    #[test]
    fn what_others_add_leaves_the_own_undo_alone() {
        let mut a = host();
        a.add(&t(51), false);
        for i in 0..200 {
            news(&mut a, News::Added("Bo".into(), Song::of(&t(100 + i)).unwrap()));
        }
        assert_eq!(added(&a).len(), 202);
        a.key(Key::Char('u'));
        assert!(a.msg.contains("Took Song 51"), "{}", a.msg);
        assert_eq!(added(&a).len(), 201);
    }

    #[test]
    fn the_sound_can_be_set_by_ear() {
        let mut a = guest();
        let far = |a: &mut App, ms: f64| {
            let p = a.together.moment.as_ref().unwrap().place(Instant::now());
            a.advance(ms, &[0.0; BANDS]);
            a.together_step(Instant::now(), Some(p));
        };
        news(&mut a, News::Now(moment(1, 70, 60.0, &[71, 72])));
        (0..3).for_each(|_| { std::thread::sleep(Duration::from_millis(40)); far(&mut a, 40.0) });
        assert!(!a.cmds.iter().any(|c| matches!(c, Cmd::Seek(_))));
        a.together_job(Near::Earlier);
        far(&mut a, 2000.0);
        assert_eq!(a.set.room_late, 20);
        assert!(a.cmds.contains(&Cmd::Save) && a.cmds.iter().any(|c| matches!(c, Cmd::Fine(f) if *f > 1.0)) && !a.cmds.iter().any(|c| matches!(c, Cmd::Seek(_))), "it begins at once");
        (0..200).for_each(|_| a.together_job(Near::Later));
        assert_eq!(a.set.room_late, -MOST);
    }

    #[test]
    fn an_open_room_is_always_to_be_seen() {
        for (w, h) in [(120, 30), (80, 24)] {
            let mut a = host();
            a.resize(w, h);
            let sees = |a: &App| crate::ui::draw::draw(a, false).row(0).contains("Room open");
            assert!(sees(&a));
            a.key(Key::Char('/'));
            a.paste(&"a long search ".repeat(20));
            assert!(sees(&a), "{w}");
            a.key(Key::Esc);
            a.together_job(Near::Leave);
            assert!(!sees(&a));
        }
    }

    #[test]
    fn the_host_tells_changes_and_takes_wishes() {
        let mut a = app();
        a.key(Key::Char('C'));
        a.together_job(Near::Open);
        assert!(matches!(&orders(&mut a)[..], [Order::Radio, Order::Open { bluetooth: false, yes: None, name }] if name.is_empty()), "no name of its own accord");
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
        let nets = [net(home::Kind::Public), net(home::Kind::Made)];
        news(&mut a, News::Ask(nets.to_vec()));
        assert_eq!(a.together_rows().iter().filter(|r| matches!(r, Row::Do(Job::Together(Near::Anyway(_)), ..))).count(), 2);
        assert!(a.together_rows().iter().any(|r| matches!(r, Row::Warn(t) if t.starts_with("Net: ") && t.contains("VPN"))));
        a.cmds.clear();
        a.together_job(Near::Anyway(1));
        assert!(matches!(&orders(&mut a)[..], [Order::Open { yes: Some(n), .. }] if *n == nets[1]), "the yes is for this one");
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

    // ---- rounds of work and breaks ----

    /// Time goes by in the whole program, and every song that is asked for starts. Returns them, and the volumes.
    fn live(a: &mut App, secs: f64) -> (Vec<(usize, i64)>, Vec<u16>) {
        let (mut all, mut loud) = (Vec::new(), Vec::new());
        for _ in 0..(secs * 20.0) as usize {
            a.advance(50.0, &[0.0; BANDS]);
            a.together_step(Instant::now(), None);
            for c in std::mem::take(&mut a.cmds) {
                match c {
                    Cmd::Start(t, at) => {
                        all.push((t.id.parse().unwrap(), at.round() as i64));
                        a.hear(Event::Started(t));
                    }
                    Cmd::Volume(v) => loud.push(v),
                    _ => {}
                }
            }
        }
        (all, loud)
    }

    /// Song 2 plays at 33 seconds, and a round of 25 minutes of work has begun. Breaks have songs 91 to 93, or silence.
    fn working(list: bool) -> App {
        let mut a = app();
        a.clock = 1_800_000_000;
        if list {
            let id = a.own.create("Calm");
            (91..94).for_each(|i| assert!(a.own.add(id, &t(i))));
            a.set.focus.list = Some(id);
        }
        a.focus_job(focus::FocusJob::Turn);
        live(&mut a, 1.0);
        a.at = 33.0;
        a
    }

    fn minutes(a: &mut App, n: u64) -> Vec<(usize, i64)> {
        a.clock += n * 60;
        live(a, 6.0).0
    }

    fn enter_room(a: &mut App) -> Vec<(usize, i64)> {
        join(a);
        news(a, News::Now(moment(1, 70, 60.0, &[71, 72])));
        live(a, 3.0).0
    }

    #[test]
    fn joining_and_leaving_in_a_break_with_a_playlist() {
        let mut a = working(true);
        assert_eq!(minutes(&mut a, 25), [(91, 0)]);
        assert_eq!(enter_room(&mut a), [(70, 60)], "nothing of the work is started on the way");
        // The work queue is what waits, not the one of the break.
        let s = a.session();
        assert_eq!((s.now, s.at, s.added.len(), s.work.is_none()), (Some(t(2)), 33.0, 1, true));
        a.together_job(Near::Leave);
        assert_eq!(live(&mut a, 3.0).0, [(92, 0)], "the break's playlist goes on");
        assert_eq!(a.session().now, Some(t(2)));
        assert_eq!(minutes(&mut a, 5), [(2, 33)]);
        assert_eq!(added(&a), [50]);
    }

    #[test]
    fn joining_in_a_break_and_leaving_at_work() {
        for list in [true, false] {
            let mut a = working(list);
            minutes(&mut a, 25);
            assert_eq!((a.sounding(), enter_room(&mut a)), (list, vec![(70, 60)]));
            assert_eq!(minutes(&mut a, 5), [], "the end of the break changes nothing in the room");
            assert!(a.msg.contains("The music is the room's.") && !a.resting() && a.sounding(), "{}", a.msg);
            a.together_job(Near::Leave);
            assert_eq!(live(&mut a, 3.0).0, []);
            assert!(a.sounding() && a.now() == Some(&t(70)));
            assert_eq!(added(&a), [2, 50]);
            a.key(Key::Char('n'));
            assert_eq!(live(&mut a, 1.0).0, [(2, 33)]);
        }
    }

    #[test]
    fn leaving_in_a_silent_break_stays_quiet_until_work() {
        // The break began before the room, or in it.
        for before in [true, false] {
            let mut a = working(false);
            if before {
                minutes(&mut a, 25);
            }
            enter_room(&mut a);
            if !before {
                assert_eq!(minutes(&mut a, 25), []);
                assert!(a.sounding() && a.now() == Some(&t(70)) && a.msg.contains("The music is the room's."), "{}", a.msg);
            }
            a.together_job(Near::Leave);
            assert_eq!(live(&mut a, 3.0).0, []);
            assert!(!a.sounding() && a.now() == Some(&t(2)) && a.at == 33.0);
            assert_eq!(minutes(&mut a, 5), [(2, 33)]);
            assert!(a.sounding());
        }
    }

    #[test]
    fn a_fade_ends_when_a_room_is_joined() {
        let mut a = working(true);
        a.clock += 25 * 60;
        assert!(live(&mut a, 2.0).1.last().is_some_and(|v| *v < 80));
        join(&mut a);
        news(&mut a, News::Now(moment(1, 70, 60.0, &[71])));
        let (songs, loud) = live(&mut a, 6.0);
        assert_eq!((songs, loud.last()), (vec![(70, 60)], Some(&100)));
    }

    #[test]
    fn the_hosts_break_leaves_the_room_its_music() {
        let mut a = working(true);
        a.together_job(Near::Open);
        news(&mut a, News::Open("X".into(), vec![]));
        assert_eq!(minutes(&mut a, 25), []);
        assert!(a.resting() && a.sounding() && a.now() == Some(&t(2)) && a.msg.contains("The music is the room's."), "{}", a.msg);
        // Closed in the break: now it begins for the music too.
        a.together_job(Near::Leave);
        assert_eq!(live(&mut a, 6.0).0, [(91, 0)]);
        // Opened in the break: its playlist plays on for the room, also when work begins, and then until the room is closed.
        a.together_job(Near::Open);
        news(&mut a, News::Open("X".into(), vec![]));
        assert_eq!(minutes(&mut a, 5), []);
        assert!(!a.resting() && a.sounding() && a.now() == Some(&t(91)));
        a.focus_job(focus::FocusJob::Turn);
        assert!(a.msg.contains("The music is the room's."), "{}", a.msg);
        assert_eq!((live(&mut a, 6.0).0, a.focus_now()), (vec![], None));
        a.together_job(Near::Leave);
        assert_eq!(live(&mut a, 6.0).0.iter().map(|s| s.0).collect::<Vec<_>>(), [2]);
        assert_eq!(added(&a), [50]);
    }

    #[test]
    fn queues_that_wait_survive_a_crash_in_a_room() {
        let mut a = working(true);
        minutes(&mut a, 25);
        // Something else is chosen in the break, and stays when work begins.
        let l = Arc::new(List { from: "own:77".into(), name: "Mine".into(), tracks: (30..35).map(t).collect() });
        let p = a.queue.pick_in_list(&l, 1).unwrap();
        a.play(p);
        live(&mut a, 1.0);
        minutes(&mut a, 5);
        a.at = 12.0;
        enter_room(&mut a);
        // It can't be asked for now.
        a.focus_job(focus::FocusJob::Back);
        assert!(a.msg.contains("the room's"), "{}", a.msg);
        assert!(live(&mut a, 6.0).0.is_empty() && a.now() == Some(&t(70)));
        let kept = serde_json::to_string(&a.session()).unwrap();
        let mut b = App::new(Settings::default(), Library::default(), 7);
        b.restore(serde_json::from_str(&kept).unwrap());
        assert_eq!((b.now(), b.at), (Some(&t(31)), 12.0));
        let w = b.session().work.expect("the work queue");
        assert_eq!((w.now, w.at, w.added.len()), (Some(t(2)), 33.0, 1));
    }

    #[test]
    fn the_place_of_an_interrupted_song_survives_closing() {
        let mut a = guest();
        a.together_job(Near::Leave);
        let kept = serde_json::to_string(&a.session()).unwrap();
        let mut b = App::new(Settings::default(), Library::default(), 7);
        b.restore(serde_json::from_str(&kept).unwrap());
        b.cmds.clear();
        b.key(Key::Char('n'));
        assert_eq!(starts(&b), [(2, 33)]);
        // A session from before has no such places.
        assert!(serde_json::from_str::<Session>("{}").unwrap().left.is_empty());
    }

    #[test]
    fn a_hearing_test_pauses_the_room_and_it_stays_quiet() {
        for guest in [true, false] {
            let mut a = app();
            if guest {
                enter_room(&mut a);
            } else {
                a.together_job(Near::Open);
                news(&mut a, News::Open("X".into(), vec![]));
                live(&mut a, 1.0);
            }
            a.hear_job(HearJob::Open);
            let says = if guest { "only here" } else { "for everybody" };
            let page: Vec<String> = a.rows(1).iter().filter_map(|r| if let Row::Note(t) = r { Some(t.trim().to_string()) } else { None }).collect();
            assert!(page.join(" ").contains(says), "{page:?}");
            a.hear_job(HearJob::Start);
            assert!(a.cmds.iter().any(|c| matches!(c, Cmd::Pause(true))));
            live(&mut a, 0.5);
            assert!(a.testing() && !a.sounding());
            if guest {
                news(&mut a, News::Now(moment(2, 71, 0.0, &[72])));
                assert!(live(&mut a, 0.5).0.is_empty() && a.testing(), "the room's next song disturbs nothing");
            }
            // A key that the room would take for itself ends the test first.
            a.key(Key::Char('s'));
            assert!(!a.testing());
            live(&mut a, 5.0);
            assert!(!a.sounding(), "quiet until space");
            a.key(Key::Char(' '));
            live(&mut a, 2.0);
            assert!(a.sounding());
        }
    }

    /// The answer to a description is songs 200 and on, and its page is open.
    fn described(a: &mut App, n: usize) {
        a.key(Key::Char('W'));
        assert!(a.mode == Mode::Describe);
        a.key(Key::Esc);
        a.key(Key::Char('W'));
        a.paste("calm");
        a.key(Key::Enter);
        a.hear(Event::Described(Box::new(crate::mood::words::Answer { line: "calm".into(), notes: vec![], tracks: (200..200 + n).map(t).collect() })));
        assert_eq!(a.described.list.tracks.len(), n);
        a.cmds.clear();
    }

    fn choose(a: &mut App, w: Wanted) {
        a.sel[1] = a.rows(1).iter().position(|r| matches!(r, Row::Do(Job::Described(x), ..) if *x == w)).unwrap();
        a.key(Key::Enter);
    }

    #[test]
    fn a_guest_sends_what_was_described_and_never_plays_it() {
        let mut a = guest();
        described(&mut a, 25);
        choose(&mut a, Wanted::Play);
        assert!(a.msg.contains("chooses"), "{}", a.msg);
        // One song of the answer is no different.
        let i = a.rows(1).iter().position(|r| matches!(r, Row::Song(_, From::Described(3)))).unwrap();
        a.sel[1] = i;
        a.key(Key::Enter);
        step(&mut a, 30.0);
        assert!(starts(&a).is_empty() && a.now() == Some(&t(70)) && added(&a) == [71, 72] && a.queue.context.is_none());
        // All go to the room, as many as it takes at once.
        choose(&mut a, Wanted::Add);
        step(&mut a, 30.0);
        assert_eq!(a.msg, "Sent to the room: 20 songs. 5 more were left out.");
        assert_eq!(orders(&mut a), (200..220).map(|i| Order::Add(Song::of(&t(i)).unwrap())).collect::<Vec<_>>());
        assert_eq!(added(&a), [71, 72]);
        a.key(Key::Char('u'));
        assert_eq!((a.msg.as_str(), added(&a)), ("There is nothing to undo.", vec![71, 72]));
    }

    #[test]
    fn a_host_plays_and_adds_what_was_described() {
        let mut a = host();
        described(&mut a, 5);
        choose(&mut a, Wanted::Add);
        assert_eq!(added(&a), [50, 200, 201, 202, 203, 204]);
        a.key(Key::Char('u'));
        assert_eq!(added(&a), [50]);
        choose(&mut a, Wanted::Play);
        assert_eq!(starts(&a), [(200, 0)]);
        a.hear(Event::Started(t(200)));
        let m = told(&mut a, 400.0, 0.1).unwrap();
        assert_eq!((m.song, m.next.len()), (Song::of(&t(200)), 5), "the room hears it");
        // What a guest added since then stays when the host goes back.
        news(&mut a, News::Added("Eva".into(), Song::of(&t(99)).unwrap()));
        a.cmds.clear();
        a.key(Key::Char('u'));
        assert_eq!((starts(&a), added(&a)), (vec![(2, 0)], vec![50, 99]));
    }

    #[test]
    fn undo_keeps_the_room_and_the_own_queue_apart() {
        // What was described played before the room.
        let mut a = app();
        described(&mut a, 5);
        choose(&mut a, Wanted::Play);
        a.hear(Event::Started(t(200)));
        join(&mut a);
        news(&mut a, News::Now(moment(1, 70, 60.0, &[71, 72])));
        step(&mut a, 800.0);
        a.hear(Event::Started(t(70)));
        a.cmds.clear();
        a.key(Key::Char('u'));
        step(&mut a, 30.0);
        assert!(a.msg == "There is nothing to undo." && starts(&a).is_empty() && added(&a) == [71, 72] && a.now() == Some(&t(70)), "{}", a.msg);
        // Added for the room, and then left: that is no step of the own queue.
        choose_or_open(&mut a);
        choose(&mut a, Wanted::Add);
        a.together_job(Near::Leave);
        assert_eq!(a.queue.upcoming().count(), 4, "the own list is back");
        a.cmds.clear();
        a.key(Key::Char('u'));
        // The step from before the room brings back what played before the description, and nothing of the room.
        assert_eq!(starts(&a), [(2, 0)]);
        assert!(!added(&a).iter().any(|i| [71, 72].contains(i) || (201..205).contains(i)), "{:?}", added(&a));
        assert_eq!(a.queue.upcoming().next().map(|u| u.1.clone()), Some(t(3)));
    }

    fn choose_or_open(a: &mut App) {
        if a.mode != Mode::Describe {
            described(a, 5);
        }
    }

    #[test]
    fn a_description_waits_for_the_end_of_a_hearing_test() {
        for guest in [true, false] {
            let mut a = app();
            if guest {
                enter_room(&mut a);
            }
            a.key(Key::Char('W'));
            a.paste("calm");
            a.key(Key::Enter);
            a.key(Key::Esc);
            a.hear_job(HearJob::Open);
            a.hear_job(HearJob::Start);
            live(&mut a, 0.5);
            assert!(a.testing());
            a.cmds.clear();
            // The answer comes in the middle of it: nothing is heard, and the test goes on.
            a.hear(Event::Described(Box::new(crate::mood::words::Answer { line: "calm".into(), notes: vec![], tracks: vec![t(200), t(201)] })));
            assert!(live(&mut a, 0.5).0.is_empty() && a.testing() && !a.sounding() && a.mode == Mode::Hearing);
            // The key of the page ends the test and does nothing else.
            a.key(Key::Char('W'));
            assert!(!a.testing() && a.mode == Mode::Hearing);
            assert!(live(&mut a, 2.0).0.is_empty() && !a.sounding());
            // Afterwards it is there, and plays when it is asked to.
            a.key(Key::Char('W'));
            a.key(Key::Esc);
            assert_eq!(a.described.list.tracks.len(), 2);
            a.cmds.clear();
            a.described_job(Wanted::Play);
            assert_eq!(starts(&a), if guest { vec![] } else { vec![(200, 0)] });
        }
    }

    #[test]
    fn a_room_joined_after_a_hearing_test_waits_for_space() {
        let mut a = app();
        a.hear_job(HearJob::Open);
        a.hear_job(HearJob::Start);
        live(&mut a, 0.5);
        a.key(Key::Esc);
        assert!(!a.testing());
        enter_room(&mut a);
        assert!(!a.sounding() && a.msg.contains("press space"), "{}", a.msg);
        a.key(Key::Char(' '));
        live(&mut a, 2.0);
        assert!(a.sounding());
    }

    // ---- the same speed, and practising ----

    /// The room and the guest go on for so many seconds, and the guest is so far ahead. Gives that at the end, the last speed and the jumps.
    fn beside(a: &mut App, secs: f64, mut off: f64) -> (f64, f64, usize) {
        let m = a.together.moment.clone().unwrap();
        let (from, mut pace, mut jumps) = (Instant::now(), a.together.fine.unwrap_or(1.0), 0);
        for i in 0..(secs / 0.03) as u64 {
            let now = from + Duration::from_millis(i * 30);
            a.advance(30.0, &[0.0; BANDS]);
            a.together_step(now, Some(m.place(now) + off));
            for c in std::mem::take(&mut a.cmds) {
                match c {
                    Cmd::Fine(f) => pace = f,
                    Cmd::Seek(_) => jumps += 1,
                    _ => {}
                }
            }
            off += (pace - 1.0) * 0.03;
        }
        (off, pace, jumps)
    }

    #[test]
    fn a_small_gap_closes_without_a_jump() {
        for gap in [0.2, -0.2] {
            let mut a = guest();
            let (off, pace, jumps) = beside(&mut a, 9.0, gap);
            assert!(off.abs() < 0.05 && pace != 1.0 && jumps == 0, "{off} {pace} {jumps}");
            let (off, pace, jumps) = beside(&mut a, 20.0, off);
            assert!(off.abs() < 0.015 && pace == 1.0 && jumps == 0, "{off} {pace} {jumps}");
            // By ear: two steps earlier, and it gets there without a jump, too.
            a.together_job(Near::Earlier);
            a.together_job(Near::Earlier);
            let (now, pace, jumps) = beside(&mut a, 20.0, off);
            assert!((now - off - 0.04).abs() < 0.02 && pace == 1.0 && jumps == 0, "{off} {now} {pace} {jumps}");
        }
    }

    #[test]
    fn the_speed_is_normal_after_a_pause_a_jump_a_new_song_and_the_room() {
        let what: [fn(&mut App); 5] = [
            |a| a.key(Key::Char(' ')),
            |a| news(a, News::Now(Moment { playing: false, ..moment(1, 70, 60.0, &[71]) })),
            |a| news(a, News::Now(moment(1, 70, 150.0, &[71]))),
            |a| news(a, News::Now(moment(2, 71, 0.0, &[]))),
            |a| a.together_job(Near::Leave),
        ];
        for (i, f) in what.into_iter().enumerate() {
            let mut a = guest();
            assert!(beside(&mut a, 2.0, 0.2).1 < 1.0);
            f(&mut a);
            a.advance(900.0, &[0.0; BANDS]);
            a.together_step(Instant::now(), Some(62.0));
            let last = a.cmds.iter().filter_map(|c| if let Cmd::Fine(f) = c { Some(*f) } else { None }).last();
            assert_eq!(last, Some(1.0), "{i}");
            let at = |f: fn(&Cmd) -> bool| a.cmds.iter().position(f);
            if let Some(n) = at(|c| matches!(c, Cmd::Seek(_) | Cmd::Start(..))) {
                assert!(at(|c| matches!(c, Cmd::Fine(_))).unwrap() < n, "{i}: before the jump");
            }
        }
    }

    fn practising() -> App {
        let mut a = app();
        (a.practice.speed, a.practice.pitch, a.practice.part) = (80, 2, Some((30.0, Some(40.0))));
        a
    }

    fn as_recorded(a: &App) -> bool {
        (a.practice.speed, a.practice.pitch, a.practice.part) == (100, 0, None)
    }

    fn parts(a: &App) -> usize {
        a.cmds.iter().filter(|c| matches!(c, Cmd::Part(a, Some(b)) if (*a, *b) == (30.0, 40.0))).count()
    }

    #[test]
    fn a_guests_practice_waits_for_the_end_of_the_room() {
        let mut a = practising();
        join(&mut a);
        assert!(as_recorded(&a) && a.msg.contains("comes back"), "{}", a.msg);
        assert!(a.cmds.contains(&Cmd::Pace(100, 0)) && a.cmds.contains(&Cmd::Mark(crate::practice::Mark::Off)));
        news(&mut a, News::Now(moment(1, 70, 60.0, &[71, 72])));
        assert_eq!(live(&mut a, 2.0).0, [(70, 60)]);
        for k in ['X', 'Y'] {
            a.hush();
            a.key(Key::Char(k));
            assert!(a.msg == "In a room everybody hears the song as it is." && a.mode != Mode::Practice && as_recorded(&a) && a.cmds.is_empty(), "{k}: {}", a.msg);
        }
        a.practice_change(SetRow::Speed, 1);
        a.practice_reset(SetRow::Loop);
        assert!(as_recorded(&a) && a.cmds.is_empty(), "nor on a page that was open already");
        let s = a.session();
        assert_eq!((s.now, s.at, s.added.len()), (Some(t(2)), 33.0, 1));
        a.together_job(Near::Leave);
        assert_eq!((a.practice.speed, a.practice.pitch, a.practice.part), (80, 2, None), "the room's song has no part");
        assert!(a.cmds.contains(&Cmd::Pace(80, 2)) && parts(&a) == 0);
        // The own song goes on at its place, and repeats its part.
        a.cmds.clear();
        a.key(Key::Char('n'));
        assert_eq!(starts(&a), [(2, 33)]);
        a.hear(Event::Started(t(2)));
        assert_eq!((a.practice.part, parts(&a), added(&a)), (Some((30.0, Some(40.0))), 1, vec![50]));
        // Only this once.
        a.cmds.clear();
        a.hear(Event::Started(t(2)));
        assert_eq!(parts(&a), 0);
    }

    #[test]
    fn a_hosts_practice_waits_for_the_end_of_the_room() {
        for same in [true, false] {
            let mut a = practising();
            a.together_job(Near::Open);
            news(&mut a, News::Open("X".into(), vec![]));
            assert!(as_recorded(&a) && a.msg.contains("comes back"), "{}", a.msg);
            a.key(Key::Char('X'));
            assert!(as_recorded(&a) && a.msg.contains("as it is"), "{}", a.msg);
            if !same {
                a.key(Key::Char('n'));
                live(&mut a, 1.0);
            }
            a.cmds.clear();
            a.together_job(Near::Leave);
            assert_eq!((a.practice.speed, a.practice.pitch, a.practice.part.is_some(), parts(&a)), (80, 2, same, usize::from(same)));
        }
        // Without any of it nothing is said about it.
        let a = host();
        assert!(!a.msg.contains("comes back"), "{}", a.msg);
    }

    // ---- the sleep timer, undo and parts through breaks and rooms ----

    #[test]
    fn stop_after_this_song_counts_when_the_room_goes_on_first() {
        for work in [false, true] {
            let mut a = if work { working(false) } else { app() };
            enter_room(&mut a);
            a.key(Key::Char('T'));
            // The room's next song comes before this one has ended here.
            news(&mut a, News::Now(moment(2, 71, 0.0, &[72])));
            live(&mut a, 0.1);
            assert!(!a.sounding() && a.sleep.is_none() && a.msg.contains(if work { "focus timer is off" } else { "as you asked" }), "{}", a.msg);
            live(&mut a, 3.0);
            news(&mut a, News::Now(moment(3, 72, 0.0, &[])));
            live(&mut a, 3.0);
            assert!(!a.sounding() && a.follows() && a.focus_now().is_none(), "it stays quiet");
            a.key(Key::Char(' '));
            live(&mut a, 2.0);
            assert!(a.sounding() && a.now() == Some(&t(72)));
        }
        // While the song that it is meant for still loads, it isn't over.
        let mut a = guest();
        news(&mut a, News::Now(moment(2, 71, 0.0, &[72])));
        step(&mut a, 800.0);
        a.key(Key::Char('T'));
        live(&mut a, 2.0);
        assert!(a.sounding() && a.sleep.is_some());
    }

    #[test]
    fn the_timer_counts_while_the_room_plays_what_is_missing_here() {
        for missing in [true, false] {
            let mut a = guest();
            if missing {
                let file = Song { at: At::Elsewhere, id: String::new(), ..Song::of(&t(80)).unwrap() };
                news(&mut a, News::Now(Moment { song: Some(file), ..moment(2, 80, 0.0, &[81]) }));
                live(&mut a, 2.0);
                assert!(!a.sounding());
            }
            a.key(Key::Char('T'));
            a.key(Key::Char('T'));
            step(&mut a, 15.5 * 60_000.0);
            assert!(a.sleep.is_none() && a.msg.contains("sleep timer stopped"), "{}", a.msg);
            news(&mut a, News::Now(moment(3, 81, 0.0, &[])));
            live(&mut a, 3.0);
            assert!(!a.sounding(), "{missing}");
        }
    }

    #[test]
    fn undo_of_playlists_goes_on_in_a_break_and_a_room() {
        for room in [false, true] {
            let mut a = working(true);
            let id = a.own.create("Mine");
            let songs = |a: &App| a.own.get(id).unwrap().tracks.len();
            a.put_into(id, vec![t(5)]);
            a.add(&t(60), false);
            a.put_into(id, vec![t(6)]);
            if room { _ = enter_room(&mut a) } else { _ = minutes(&mut a, 25) }
            assert_eq!(a.now(), Some(&t(if room { 70 } else { 91 })));
            a.key(Key::Char('u'));
            assert_eq!((songs(&a), a.msg.as_str()), (1, "Took 1 song out again."));
            a.put_into(id, vec![t(7)]);
            if room { a.together_job(Near::Leave) } else { _ = minutes(&mut a, 5) }
            assert!(added(&a).contains(&60));
            // First what was done to playlists, in its order, and then the queue.
            a.key(Key::Char('u'));
            assert_eq!(a.own.get(id).unwrap().tracks, [t(5)]);
            a.key(Key::Char('u'));
            assert_eq!((songs(&a), added(&a).contains(&60)), (0, true));
            a.key(Key::Char('u'));
            assert!(!added(&a).contains(&60), "{}", a.msg);
        }
    }

    #[test]
    fn a_repeated_part_comes_back_after_a_break() {
        let part = Some((30.0, Some(40.0)));
        let begin = || {
            let mut a = working(true);
            a.practice.part = part;
            a
        };
        let mut a = begin();
        minutes(&mut a, 25);
        assert_eq!((a.now(), a.practice.part), (Some(&t(91)), None));
        assert_eq!((minutes(&mut a, 5), a.practice.part), (vec![(2, 33)], part));
        // A room inside a break, left in it.
        let mut a = begin();
        minutes(&mut a, 25);
        enter_room(&mut a);
        a.together_job(Near::Leave);
        live(&mut a, 3.0);
        assert_eq!((a.now(), a.practice.part), (Some(&t(92)), None));
        assert_eq!((minutes(&mut a, 5), a.practice.part), (vec![(2, 33)], part));
        // A break that begins inside a room, and the room is left in it.
        let mut a = begin();
        enter_room(&mut a);
        minutes(&mut a, 25);
        a.together_job(Near::Leave);
        live(&mut a, 3.0);
        assert_eq!((a.now(), a.practice.part), (Some(&t(91)), None));
        assert_eq!((minutes(&mut a, 5), a.practice.part), (vec![(2, 33)], part));
        // The same for the one who opened it.
        let mut a = begin();
        a.together_job(Near::Open);
        news(&mut a, News::Open("X".into(), vec![]));
        minutes(&mut a, 25);
        assert_eq!((a.now(), a.practice.part), (Some(&t(2)), None));
        a.together_job(Near::Leave);
        live(&mut a, 6.0);
        assert_eq!(a.now(), Some(&t(91)));
        minutes(&mut a, 5);
        assert_eq!((a.now(), a.practice.part), (Some(&t(2)), part));
    }

    #[test]
    fn the_steps_of_undo_keep_their_order() {
        let mut a = app();
        let id = a.own.create("Mine");
        a.put_into(id, vec![t(5)]);
        (100..160).for_each(|i| a.add(&t(i), false));
        // The queue keeps 50 steps. After them comes what was done before.
        for i in 0..50 {
            a.key(Key::Char('u'));
            assert!(a.msg.contains("out of the queue"), "{i}: {}", a.msg);
        }
        a.key(Key::Char('u'));
        assert_eq!((a.msg.as_str(), a.own.get(id).unwrap().tracks.len()), ("Took 1 song out again.", 0));
        a.key(Key::Char('u'));
        assert_eq!((a.msg.as_str(), added(&a).len()), ("There is nothing to undo.", 11));
        // A song that has played since.
        let mut a = app();
        a.queue.clear();
        a.add(&t(51), false);
        a.add(&t(52), true);
        a.key(Key::Char('n'));
        live(&mut a, 0.1);
        assert_eq!((a.now(), added(&a)), (Some(&t(52)), vec![51]));
        a.key(Key::Char('u'));
        assert!(a.msg.contains("in the queue any more") && added(&a) == [51], "{}", a.msg);
        a.key(Key::Char('u'));
        assert!(added(&a).is_empty(), "{}", a.msg);
    }

    #[test]
    fn a_list_that_is_opened_again_and_again_is_kept_once() {
        let mut a = App::new(Settings::default(), Library { saved: (1..40).map(t).collect(), ..Default::default() }, 7);
        a.resize(120, 30);
        for i in 0..30 {
            a.open_list(0);
            let p = a.queue.pick_in_list(&a.list, i).unwrap();
            a.play(p);
            live(&mut a, 0.1);
        }
        assert_eq!(a.queue.lists().len(), 1);
        // A changed one isn't taken for it, whatever changed.
        a.library.saved[38].title = "Another title".into();
        a.open_list(0);
        assert!(&*a.list.tracks[38].title == "Another title" && !Arc::ptr_eq(&a.list, a.queue.lists()[0]));
        a.keep(&t(38));
        assert_eq!(a.list.tracks.len(), 38);
    }

    #[test]
    fn a_session_is_written_only_when_something_changed() {
        let mut a = app();
        a.key(Key::Char(' '));
        let was = a.session();
        live(&mut a, 20.0);
        assert!(a.session().same(&was), "paused");
        a.queue.repeat = Repeat::List;
        let changes: [(&str, fn(&mut App)); 7] = [
            ("the place", |a| a.at += 1.0),
            ("a song more", |a| a.add(&t(61), false)),
            ("moved", |a| assert!(a.queue.swap(a.queue.added[1].uid, -1))),
            ("shuffled", |a| _ = a.queue.toggle_shuffle()),
            ("repeat", |a| _ = a.queue.cycle_repeat()),
            ("the next song", |a| { a.key(Key::Char('n')); live(a, 0.1); }),
            ("a list", |a| { let p = a.queue.pick_in_list(&list(20..25), 0).unwrap(); a.play(p); live(a, 0.1); }),
        ];
        for (what, f) in changes {
            let was = a.session();
            f(&mut a);
            assert!(!a.session().same(&was), "{what}");
            assert!(a.session().same(&a.session()), "{what}");
        }
        // Also below the one that plays, in a break and in a room.
        let mut a = working(true);
        minutes(&mut a, 25);
        let was = a.session();
        live(&mut a, 20.0);
        assert!(a.session().same(&was));
        a.add(&t(61), false);
        assert!(!a.session().same(&was));
    }
}
