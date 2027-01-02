//! Follows the output Windows plays to, and holds a connection to the earphones for as long as they are that output.
//! One thread looks, and another one talks, because connecting can hang. Neither is ever waited for. The sound isn't touched.
use super::output::{Kind, Output};
use super::{Charge, Control, State, Talk, What};
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::time::Duration;

/// How often to look which output it is.
const LOOK: Duration = Duration::from_secs(2);
/// How often to read everything about it, for the battery Windows knows.
const FULL: Duration = Duration::from_secs(30);
/// How long to wait before connecting again: after the first failure, and after the others. An app on the phone may need the earphones.
const AGAIN: [Duration; 2] = [Duration::from_secs(30), Duration::from_secs(300)];
/// How often to ask for the battery and the switches.
const ASK: Duration = Duration::from_secs(60);
/// After a switch: when to read it back, and when it counts as not done.
const CHECK: Duration = Duration::from_millis(1500);
const UNHEEDED: Duration = Duration::from_secs(5);
/// Earphones that say nothing for so long after the connection are left alone.
const SILENT: Duration = Duration::from_secs(15);
/// Nothing here takes this long. If it did, the PC was asleep.
const ASLEEP: Duration = Duration::from_secs(15);
/// What is sent for one piece of what came, at most.
const MESSAGES: usize = 32;
const LONGEST: usize = 1024;
/// Connections that hang, at most.
const HANGING: usize = 2;

/// A part's battery, and when that was heard, in seconds since 1970.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Heard {
    pub charge: Charge,
    pub at: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum No {
    /// They or Windows refused, most likely because another app holds the connection.
    Refused,
    /// They don't have the service.
    Unknown,
    /// Connected, but they never answered.
    Silent,
    /// It was there, and ended.
    Lost,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Line {
    /// Nothing to talk to, or no language for it.
    #[default]
    None,
    /// The user doesn't want it.
    Off,
    Connecting,
    On,
    Waiting(No),
    /// Only listening: AirPods let no PC talk to them.
    Listening,
}

/// Everything the screen shows about the output.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct View {
    pub output: Option<Output>,
    pub line: Line,
    pub model: Option<String>,
    /// Left, right, case, or the only one.
    pub parts: [Option<Heard>; 4],
    /// Left and right: whether each is in the ear.
    pub worn: Option<[bool; 2]>,
    pub controls: Vec<Control>,
    /// What was asked for and isn't confirmed yet.
    pub wish: Option<(What, usize)>,
}

impl View {
    /// Headphones that told the battery of a side or of a case are earphones with a case.
    pub fn kind(&self) -> Option<Kind> {
        let k = self.output.as_ref()?.kind;
        Some(if k == Kind::Wireless && self.parts[..3].iter().any(Option::is_some) { Kind::Buds } else { k })
    }
}

/// An output, for what is remembered about it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Device {
    /// The same whenever this device is back. Of a Bluetooth device it holds the address, so it isn't for the log.
    pub key: String,
    pub kind: Kind,
    pub name: String,
}

fn device(o: &Output) -> Device {
    Device { key: o.address.map_or_else(|| o.id.clone(), |a| format!("bluetooth:{a:012x}")), kind: o.kind, name: o.name.clone() }
}

pub enum News {
    View(Box<View>),
    /// The sound goes to another device now. It was `None` at the start of the program, too. Told before its `View`.
    Moved { was: Option<Device>, now: Option<Device> },
    /// The earphones didn't do it.
    Unheeded(What),
    /// Why a switch of AirPods didn't work.
    Trouble(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    /// Whether to talk to earphones at all.
    Talk(bool),
    Set(What, usize),
    /// Read everything again; connect now if that is waiting.
    Again,
}

/// The bytes to and from the earphones. A connection that doesn't wait: no bytes is `WouldBlock`.
pub trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

/// Windows and the earphones, or what stands in for them in tests.
pub trait World: Send + Sync {
    fn id(&self) -> Option<String>;
    fn look(&self) -> Option<Output>;
    fn talk(&self, o: &Output) -> Option<Box<dyn Talk>>;
    fn open(&self, to: u64, service: u128) -> Result<Box<dyn Wire>, No>;
    /// Since 1970. It goes on while the PC sleeps.
    fn now(&self) -> Duration;
    /// Listen for what AirPods say to everybody, until `stop`.
    fn listen(&self, o: &Output, stop: &AtomicBool, say: &dyn Fn(State));
    /// The noise control of AirPods, when another program on this PC offers it.
    fn noise(&self) -> Option<Control>;
    fn set_noise(&self, choice: usize) -> Result<(), String>;
}

/// What a connection tells the thread that looks.
enum Said {
    State(Box<State>, [Option<Heard>; 4], Option<(What, usize)>),
    /// What AirPods said to everybody, and what the program for their noise control says.
    Air(Box<State>, [Option<Heard>; 4]),
    Noise(Option<Control>, Option<usize>),
    Trouble(String),
    Unheeded(What),
    Over(No),
}

enum In {
    Order(Order),
    /// From the connection with this number.
    Said(u64, Said),
}

/// The connection: orders go in, and dropping it ends it, at the latest when a hanging call comes back.
struct Call {
    number: u64,
    orders: Sender<Order>,
    stop: Arc<AtomicBool>,
}

impl Drop for Call {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// The screen's end. Nothing here waits, and nothing is waited for when the program closes.
pub struct Desk {
    tx: Sender<In>,
}

impl Desk {
    pub fn new(world: Arc<dyn World>, talk: bool, tell: impl Fn(News) + Send + 'static) -> Desk {
        let (tx, rx) = channel();
        let back = tx.clone();
        let _ = std::thread::Builder::new().name("earphones".into()).stack_size(512 << 10).spawn(move || {
            #[cfg(not(alone))]
            let _com = super::output::Com::new();
            let mut w = Watch::new(world, back, talk);
            let mut wait = Duration::ZERO;
            loop {
                let first = match rx.recv_timeout(wait) {
                    Ok(m) => Some(m),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                w.step(first, &tell);
                wait = LOOK;
            }
        });
        Desk { tx }
    }

    pub fn order(&self, o: Order) {
        let _ = self.tx.send(In::Order(o));
    }
}

struct Watch {
    world: Arc<dyn World>,
    /// Given to each connection.
    back: Sender<In>,
    talk: bool,
    view: View,
    told: Option<View>,
    call: Option<Call>,
    number: u64,
    hanging: Arc<AtomicUsize>,
    /// Times are as in `World::now`.
    looked: Duration,
    read: Duration,
    /// When to connect, and how often that failed since it last worked.
    due: Duration,
    failed: usize,
    fresh: bool,
}

impl Watch {
    fn new(world: Arc<dyn World>, back: Sender<In>, talk: bool) -> Watch {
        let now = world.now();
        Watch { world, back, talk, view: View::default(), told: None, call: None, number: 0, hanging: Arc::default(), looked: now, read: now, due: now, failed: 0, fresh: true }
    }

    fn step(&mut self, m: Option<In>, tell: &dyn Fn(News)) {
        let now = self.world.now();
        // The clock went on without us, or back.
        if now > self.looked + ASLEEP || now + LOOK < self.looked {
            self.drop_call();
            self.view.wish = None;
            (self.failed, self.due, self.fresh) = (0, now + LOOK, true);
        }
        match m {
            Some(In::Order(Order::Talk(on))) => {
                self.talk = on;
                self.drop_call();
                (self.failed, self.due) = (0, now);
            }
            Some(In::Order(Order::Again)) => {
                self.fresh = true;
                match &self.call {
                    Some(c) => _ = c.orders.send(Order::Again),
                    None => self.due = now,
                }
            }
            Some(In::Order(o @ Order::Set(what, _))) => {
                if !matches!(self.view.line, Line::On | Line::Listening) || self.call.as_ref().is_none_or(|c| c.orders.send(o).is_err()) {
                    tell(News::Unheeded(what));
                }
            }
            // What a connection says that was dropped since is about other earphones, or old.
            Some(In::Said(n, s)) if self.call.as_ref().is_some_and(|c| c.number == n) => self.said(s, now, tell),
            Some(In::Said(..)) | None => {}
        }
        if self.fresh || now >= self.looked + LOOK || now < self.looked {
            self.look(now, tell);
        }
        self.connect(now);
        if self.told.as_ref() != Some(&self.view) {
            tell(News::View(Box::new(self.view.clone())));
            self.told = Some(self.view.clone());
        }
    }

    fn look(&mut self, now: Duration, tell: &dyn Fn(News)) {
        self.looked = now;
        let id = self.world.id();
        let same = id.as_ref() == self.view.output.as_ref().map(|o| &o.id);
        if same && !self.fresh && now < self.read + FULL && now >= self.read {
            return;
        }
        (self.read, self.fresh) = (now, false);
        let o = id.and_then(|_| self.world.look());
        let (was, new) = (self.view.output.as_ref().map(device), o.as_ref().map(device));
        // For calls Windows has a second output on the same earphones.
        if was.as_ref().map(|d| &d.key) != new.as_ref().map(|d| &d.key) {
            tell(News::Moved { was, now: new });
            self.drop_call();
            self.view = View::default();
            (self.failed, self.due) = (0, now);
        }
        self.view.output = o;
    }

    fn drop_call(&mut self) {
        self.call = None;
        self.view.line = Line::None;
        self.view.wish = None;
        // The switches may be changed by hand or by another app now.
        self.view.controls.clear();
        self.view.worn = None;
    }

    fn connect(&mut self, now: Duration) {
        if self.call.is_some() {
            return;
        }
        let Some((o, to)) = self.view.output.as_ref().and_then(|o| Some((o.clone(), o.address?))) else { return };
        let airpods = o.airpods();
        let talk = if airpods { None } else { self.world.talk(&o).filter(|t| !t.services().is_empty()) };
        if talk.is_none() && !airpods {
            self.view.line = Line::None;
            return;
        }
        if !self.talk {
            self.view.line = Line::Off;
            return;
        }
        if now < self.due || self.hanging.load(Relaxed) >= HANGING {
            return;
        }
        self.number += 1;
        let (orders, rx) = channel();
        let c = Call { number: self.number, orders, stop: Arc::default() };
        let (world, stop, back, n, hanging) = (self.world.clone(), c.stop.clone(), self.back.clone(), self.number, self.hanging.clone());
        hanging.fetch_add(1, Relaxed);
        let started = std::thread::Builder::new().name("earphones' line".into()).stack_size(512 << 10).spawn(move || {
            let say = |s: Said| _ = back.send(In::Said(n, s));
            if let Some(mut talk) = talk {
                let no = match open(&*world, to, &talk.services(), &stop) {
                    Ok(mut wire) => converse(&mut *wire, &mut *talk, &rx, &stop, &*world, Duration::from_millis(150), &say),
                    Err(no) => no,
                };
                say(Said::Over(no));
            } else {
                let (w, s, b) = (world.clone(), stop.clone(), back.clone());
                let _ = std::thread::Builder::new().name("earphones' air".into()).stack_size(512 << 10).spawn(move || {
                    w.listen(&o, &s, &|mut state| {
                        let parts = parts_of(&mut state, w.now());
                        _ = b.send(In::Said(n, Said::Air(Box::new(state), parts)));
                    });
                });
                noise(&*world, &rx, &stop, &say);
            }
            hanging.fetch_sub(1, Relaxed);
        });
        if started.is_err() {
            self.hanging.fetch_sub(1, Relaxed);
            self.due = now + AGAIN[1];
            return;
        }
        // While it waits for a second try, the reason stays on the page.
        if !matches!(self.view.line, Line::Waiting(_)) {
            self.view.line = if airpods { Line::Listening } else { Line::Connecting };
        }
        self.call = Some(c);
    }

    /// What was heard goes on the screen. What wasn't said this time keeps its number and its time.
    fn hear(&mut self, s: State, parts: [Option<Heard>; 4], now: Duration) {
        for (mine, new) in self.view.parts.iter_mut().zip(parts) {
            // An equal number heard again a moment later is no reason to draw.
            let old = |h: &Heard| new.is_some_and(|n| n.charge == h.charge && n.at < h.at + 20) && h.at <= now.as_secs();
            if new.is_some() && !mine.as_ref().is_some_and(old) {
                *mine = new;
            }
        }
        self.view.model = s.model.or(self.view.model.take());
        self.view.worn = s.worn;
        self.view.controls = s.controls;
    }

    fn said(&mut self, s: Said, now: Duration, tell: &dyn Fn(News)) {
        match s {
            Said::State(s, parts, wish) => {
                (self.view.line, self.failed) = (Line::On, 0);
                self.hear(*s, parts, now);
                self.view.wish = wish;
            }
            Said::Air(s, parts) => {
                let controls = std::mem::take(&mut self.view.controls);
                self.hear(*s, parts, now);
                self.view.controls = controls;
            }
            Said::Noise(c, wish) => {
                self.view.controls = c.into_iter().filter(|c| !c.choices.is_empty()).collect();
                self.view.wish = wish.map(|w| (What::Noise, w));
            }
            Said::Trouble(e) => {
                self.view.wish = None;
                tell(News::Trouble(e));
            }
            Said::Unheeded(what) => {
                self.view.wish = None;
                tell(News::Unheeded(what));
            }
            Said::Over(no) => {
                self.drop_call();
                self.view.line = Line::Waiting(no);
                self.due = now + AGAIN[self.failed.min(1)];
                self.failed += 1;
            }
        }
    }
}

/// The switches of AirPods, which another program works. Its calls can take a while, so they have this thread.
fn noise(world: &dyn World, orders: &Receiver<Order>, stop: &AtomicBool, say: &dyn Fn(Said)) {
    let mut told = None;
    let mut due = Duration::ZERO;
    let mut wait = Duration::ZERO;
    loop {
        let order = match orders.recv_timeout(wait) {
            Ok(o) => Some(o),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if stop.load(Relaxed) {
            return;
        }
        wait = LOOK;
        match order {
            Some(Order::Set(What::Noise, choice)) if told.as_ref().is_some_and(|c: &Control| choice < c.choices.len()) => {
                say(Said::Noise(told.take(), Some(choice)));
                if let Err(e) = world.set_noise(choice) {
                    say(Said::Trouble(e));
                }
            }
            Some(Order::Set(what, _)) => say(Said::Unheeded(what)),
            _ => {}
        }
        if order.is_some() || world.now() >= due {
            due = world.now() + FULL;
            let c = world.noise();
            if c != told || order.is_some() {
                say(Said::Noise(c.clone(), None));
                told = c;
            }
        }
    }
}

/// The first of the services that they take.
fn open(world: &dyn World, to: u64, services: &[u128], stop: &AtomicBool) -> Result<Box<dyn Wire>, No> {
    let mut why = No::Unknown;
    for s in services.iter().take(6) {
        if stop.load(Relaxed) {
            return Err(No::Lost);
        }
        match world.open(to, *s) {
            Ok(w) => return Ok(w),
            Err(No::Unknown) => {}
            Err(no) => why = no,
        }
    }
    Err(why)
}

/// Takes the batteries out of a state, with the time.
fn parts_of(s: &mut State, now: Duration) -> [Option<Heard>; 4] {
    let at = now.as_secs();
    [s.left.take(), s.right.take(), s.case.take(), s.whole.take()].map(|c| c.filter(|c| c.percent <= 100).map(|charge| Heard { charge, at }))
}

/// Only what can be shown: the bytes came from outside.
fn tidy(s: &mut State) {
    s.controls.retain(|c| !c.choices.is_empty());
    for c in &mut s.controls {
        c.now = c.now.filter(|n| *n < c.choices.len());
    }
    s.controls.sort_by_key(|c| c.what);
}

fn send(wire: &mut dyn Wire, all: Vec<Vec<u8>>, stop: &AtomicBool) -> Result<(), ()> {
    for m in all.iter().take(MESSAGES).filter(|m| m.len() <= LONGEST) {
        let (mut left, mut tries) = (&m[..], 0);
        while !left.is_empty() {
            match wire.write(left) {
                Ok(0) => return Err(()),
                Ok(n) => left = &left[n.min(left.len())..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                // There is no room now. Half a message can't be taken back, so this waits a little.
                Err(e) if e.kind() == ErrorKind::WouldBlock && tries < 100 && !stop.load(Relaxed) => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return Err(()),
            }
        }
    }
    Ok(())
}

/// Talk until the line ends, and say why it did. Only what `talk` gives is sent.
fn converse(wire: &mut dyn Wire, talk: &mut dyn Talk, orders: &Receiver<Order>, stop: &AtomicBool, world: &dyn World, pause: Duration, say: &dyn Fn(Said)) -> No {
    let mut state = State::default();
    let (from, mut last, mut asked) = (world.now(), world.now(), world.now());
    let mut heard = false;
    // What is wished, since when, and whether it was read back.
    let mut wish: Option<(What, usize, Duration, bool)> = None;
    if stop.load(Relaxed) || send(wire, talk.hello(), stop).is_err() {
        return No::Lost;
    }
    let mut buf = [0u8; 2048];
    loop {
        let order = match orders.recv_timeout(pause) {
            Ok(o) => Some(o),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return No::Lost,
        };
        let now = world.now();
        // Whatever was under way when the PC fell asleep is over. Nothing old may be switched now.
        if stop.load(Relaxed) || now > last + ASLEEP || now + LOOK < last {
            return No::Lost;
        }
        last = now;
        match order {
            Some(Order::Set(what, choice)) => {
                let can = state.controls.iter().any(|c| c.what == what && choice < c.choices.len());
                let all = if can { talk.set(what, choice, &state) } else { Vec::new() };
                if all.is_empty() {
                    say(Said::Unheeded(what));
                } else if send(wire, all, stop).is_err() {
                    return No::Lost;
                } else {
                    wish = Some((what, choice, now, false));
                    say(Said::State(Box::new(state.clone()), [None; 4], Some((what, choice))));
                }
            }
            Some(Order::Again) => asked = now.saturating_sub(ASK),
            _ => {}
        }
        match wire.read(&mut buf) {
            Ok(0) => return No::Lost,
            Ok(n) => {
                // Each message only says what it is about, so the batteries start empty: an old number isn't heard anew.
                let was = state.clone();
                let answers = talk.read(&buf[..n.min(buf.len())], &mut state);
                let parts = parts_of(&mut state, now);
                tidy(&mut state);
                if send(wire, answers, stop).is_err() {
                    return No::Lost;
                }
                let done = wish.is_some_and(|w| state.controls.iter().any(|c| c.what == w.0 && c.now == Some(w.1)));
                if done {
                    wish = None;
                }
                if !heard || done || was != state || parts.iter().any(Option::is_some) {
                    // Bytes without any meaning aren't an answer yet.
                    heard |= was != state || parts.iter().any(Option::is_some);
                    if heard {
                        say(Said::State(Box::new(state.clone()), parts, wish.map(|w| (w.0, w.1))));
                    }
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::TimedOut) => {}
            Err(_) => return No::Lost,
        }
        if !heard && now > from + SILENT {
            return No::Silent;
        }
        match &mut wish {
            Some((what, _, since, _)) if now >= *since + UNHEEDED => {
                say(Said::Unheeded(*what));
                wish = None;
            }
            Some((_, _, since, read)) if !*read && now >= *since + CHECK => {
                *read = true;
                asked = now.saturating_sub(ASK);
            }
            _ => {}
        }
        if now >= asked + ASK {
            asked = now;
            if send(wire, talk.ask(), stop).is_err() {
                return No::Lost;
            }
        }
    }
}

/// The real one.
#[cfg(not(alone))]
pub struct Windows;

#[cfg(not(alone))]
impl World for Windows {
    fn id(&self) -> Option<String> {
        super::output::id()
    }
    fn look(&self) -> Option<Output> {
        super::output::look()
    }
    fn talk(&self, o: &Output) -> Option<Box<dyn Talk>> {
        super::talk(&o.name, &o.services)
    }
    fn open(&self, to: u64, service: u128) -> Result<Box<dyn Wire>, No> {
        use crate::together::bluetooth as blue;
        // Never to something that isn't paired, or is elsewhere: that would call out for it.
        if !blue::here(to) {
            return Err(No::Lost);
        }
        let s = blue::open(to, service).map_err(|e| if blue::no_service(e) { No::Unknown } else { No::Refused })?;
        s.set_nonblocking(true).map_err(|_| No::Lost)?;
        Ok(Box::new(s))
    }
    // Here `air` and `podpc` come in.
    fn listen(&self, _o: &Output, _stop: &AtomicBool, _say: &dyn Fn(State)) {}
    fn noise(&self) -> Option<Control> {
        None
    }
    fn set_noise(&self, _choice: usize) -> Result<(), String> {
        Err("PodPC isn't on this PC any more.".into())
    }
    fn now(&self) -> Duration {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
