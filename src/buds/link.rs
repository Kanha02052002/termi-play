//! Follows the output Windows plays to, and holds a connection to the earphones for as long as they are that output.
//! One thread looks, and another one talks, because connecting can hang. Neither is ever waited for. The sound isn't touched.
use super::output::{Kind, Output};
use super::{Charge, Control, Gatt, State, Talk, What};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often to look which output it is.
const LOOK: Duration = Duration::from_secs(2);
/// How often to read everything about it, for the battery Windows knows.
const FULL: Duration = Duration::from_secs(30);
/// How long to wait before connecting again: after the first failure, and after the others. An app on the phone may need the earphones.
const AGAIN: [Duration; 2] = [Duration::from_secs(30), Duration::from_secs(300)];
/// After so many rounds in which they didn't have the service, it isn't tried again until the output changes or the user wants it.
const ROUNDS: usize = 2;
/// The screen is drawn anew at most this often for values that change.
const CALM: Duration = Duration::from_millis(250);
/// How often to ask for the battery and the switches: while their page is open, and otherwise.
const ASK: [Duration; 2] = [Duration::from_secs(30), Duration::from_secs(120)];
/// Some don't hear the first message. Without any answer they are asked once more after this.
const NUDGE: Duration = Duration::from_secs(1);
/// After a switch: when to read it back, and when it counts as not done. Some confirm at once and still tell the old mode,
/// so nothing counts before it was read back.
const CHECK: Duration = Duration::from_millis(500);
const UNHEEDED: Duration = Duration::from_secs(3);
/// "Two devices" makes some begin their connection anew: how long that is expected, and how soon they are tried again then.
/// And how long they have for the switch itself.
const BREAKS: Duration = Duration::from_secs(30);
const BACK: Duration = Duration::from_secs(2);
const ANEW: Duration = Duration::from_secs(10);
/// Some, such as SoundPEATS, want this much quiet after the connection before the first message.
#[cfg(not(alone))]
const QUIET: Duration = Duration::from_millis(600);
/// When nothing was understood for so long after the connection, it is another language, or none.
const SILENT: Duration = Duration::from_secs(5);
/// Between two connections to the same earphones, so that the first is really over.
const BREATH: Duration = Duration::from_millis(300);
/// Nothing here takes this long. If it did, the PC was asleep.
const ASLEEP: Duration = Duration::from_secs(15);
/// What is sent for one piece of what came, at most.
const MESSAGES: usize = 32;
const LONGEST: usize = 1024;
/// Bytes of one piece that are read, at most.
const MOST: usize = 4096;
/// How long to wait for bytes before looking for orders.
const PAUSE: Duration = Duration::from_millis(200);
/// Added to the percent of a battery that was told earlier, so that it is seen whether a message tells it again.
const MARK: u8 = 128;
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
    /// Nothing was sent: they can't do it as things are now.
    Unsent(What),
    /// The other program has the wish for the AirPods. Whether they followed, nobody says.
    Handed,
    /// Why a switch of AirPods didn't work.
    Trouble(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    /// Whether to talk to earphones at all.
    Talk(bool),
    Set(What, usize),
    /// The page is open, or closed.
    Page(bool),
    /// Read everything again; connect now if that is waiting.
    Again,
}

/// The bytes to and from the earphones. Closed when dropped.
pub trait Wire: Send {
    fn send(&self, bytes: &[u8]) -> Result<(), String>;
    /// What came, or None when nothing did in this time. An error is the end of it.
    fn recv(&self, wait: Duration) -> Result<Option<Vec<u8>>, String>;
}

/// Where a language is spoken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At {
    /// The RFCOMM service with this number.
    Service(u128),
    Le(Gatt),
}

/// Windows and the earphones, or what stands in for them in tests.
pub trait World: Send + Sync {
    fn id(&self) -> Option<String>;
    fn look(&self) -> Option<Output>;
    /// The languages these earphones may speak, best first.
    fn talks(&self, o: &Output) -> Vec<Box<dyn Talk>>;
    fn open(&self, to: u64, at: At) -> Result<Box<dyn Wire>, No>;
    /// Since 1970. It goes on while the PC sleeps.
    fn now(&self) -> Duration;
    /// Listen for what AirPods say to everybody, until `stop`. Each state comes with how long ago it was heard.
    fn listen(&self, o: &Output, stop: &AtomicBool, say: &dyn Fn(State, Duration));
    /// The noise control of AirPods, when another program on this PC offers it.
    fn noise(&self) -> Option<Control>;
    fn set_noise(&self, choice: usize) -> Result<(), String>;
}

/// What a connection tells the thread that looks.
enum Said {
    /// The language with this place in the list is understood.
    Speaks(usize),
    /// Everything as it is now.
    State(Box<State>, [Option<Heard>; 4], Option<(What, usize)>),
    /// What AirPods said to everybody, and what the program for their noise control says.
    Air(Box<State>, [Option<Heard>; 4]),
    /// Listening to them ended by itself.
    Deaf,
    Noise(Option<Control>, Option<usize>),
    Handed,
    Trouble(String),
    Unheeded(What),
    Unsent(What),
    /// The connection may end now because of a switch, and that is no failure.
    Breaks,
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
                wait = w.wait();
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
    shown: Instant,
    call: Option<Call>,
    number: u64,
    hanging: Arc<AtomicUsize>,
    /// Times are as in `World::now`.
    looked: Duration,
    read: Duration,
    /// When to connect, and how often that failed since it last worked.
    due: Duration,
    failed: usize,
    /// Rounds in a row in which they didn't have the service.
    unknown: usize,
    /// When to listen to AirPods again, after that ended by itself, and how often it did.
    deaf: Option<Duration>,
    deafs: usize,
    fresh: bool,
    /// Which language worked with the device at this address.
    speaks: HashMap<u64, usize>,
    page: Arc<AtomicBool>,
    /// Until when the device at this address may end its connection without that being a failure.
    breaks: Option<(u64, Duration)>,
}

impl Watch {
    fn new(world: Arc<dyn World>, back: Sender<In>, talk: bool) -> Watch {
        let now = world.now();
        Watch { world, back, talk, view: View::default(), told: None, shown: Instant::now(), call: None, number: 0, hanging: Arc::default(), looked: now, read: now, due: now, failed: 0, unknown: 0, deaf: None, deafs: 0, fresh: true, speaks: HashMap::new(), page: Arc::default(), breaks: None }
    }

    fn step(&mut self, m: Option<In>, tell: &dyn Fn(News)) {
        let now = self.world.now();
        // The clock went on without us, or back.
        if now > self.looked + ASLEEP || now + LOOK < self.looked {
            self.drop_call();
            self.view.wish = None;
            (self.failed, self.unknown, self.due, self.fresh) = (0, 0, now + LOOK, true);
        }
        match m {
            Some(In::Order(Order::Talk(on))) => {
                self.talk = on;
                self.drop_call();
                (self.failed, self.unknown, self.due) = (0, 0, now);
            }
            Some(In::Order(Order::Page(open))) => self.page.store(open, Relaxed),
            Some(In::Order(Order::Again)) => {
                (self.fresh, self.unknown) = (true, 0);
                self.deaf = self.deaf.map(|_| now);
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
        if self.deaf.is_some_and(|d| now >= d) {
            self.deaf = None;
            self.hark();
        }
        if self.told.as_ref() != Some(&self.view) && self.held().is_none() {
            tell(News::View(Box::new(self.view.clone())));
            (self.told, self.shown) = (Some(self.view.clone()), Instant::now());
        }
    }

    /// How long the news has to wait because only values changed, and others were shown just now.
    fn held(&self) -> Option<Duration> {
        let values = self.told.as_ref().is_some_and(|t| (&t.output, t.line, t.wish) == (&self.view.output, self.view.line, self.view.wish));
        CALM.checked_sub(self.shown.elapsed()).filter(|left| values && !left.is_zero())
    }

    /// Until the next step, when nothing comes.
    fn wait(&self) -> Duration {
        if self.told.as_ref() == Some(&self.view) { LOOK } else { self.held().unwrap_or(Duration::ZERO) }
    }

    /// Listens to AirPods on a thread of its own, until the call is dropped or Windows ends it.
    fn hark(&mut self) {
        let (Some(c), Some(o)) = (&self.call, self.view.output.clone()) else { return };
        let (w, stop, b, n) = (self.world.clone(), c.stop.clone(), self.back.clone(), c.number);
        let started = std::thread::Builder::new().name("earphones' air".into()).stack_size(512 << 10).spawn(move || {
            w.listen(&o, &stop, &|mut state, ago| {
                let parts = parts_of(&mut state, w.now().saturating_sub(ago));
                _ = b.send(In::Said(n, Said::Air(Box::new(state), parts)));
            });
            _ = b.send(In::Said(n, Said::Deaf));
        });
        if started.is_err() {
            self.deaf = Some(self.world.now() + AGAIN[1]);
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
            (self.failed, self.unknown, self.due) = (0, 0, now);
        }
        self.view.output = o;
    }

    fn drop_call(&mut self) {
        self.call = None;
        (self.deaf, self.deafs) = (None, 0);
        // Nobody tells what changes from now on, so nothing of it stays as if it were so.
        self.view = View { output: self.view.output.take(), ..View::default() };
    }

    fn connect(&mut self, now: Duration) {
        if self.call.is_some() {
            return;
        }
        let Some((o, to)) = self.view.output.as_ref().and_then(|o| Some((o.clone(), o.address?))) else { return };
        let airpods = o.airpods();
        let mut talks: Vec<(usize, Box<dyn Talk>)> = if airpods { Vec::new() } else { self.world.talks(&o).into_iter().enumerate().filter(|t| t.1.gatt().is_some() || !t.1.services().is_empty()).collect() };
        if talks.is_empty() && !airpods {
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
        // The one that worked before is asked first.
        talks.sort_by_key(|t| self.speaks.get(&to) != Some(&t.0));
        self.number += 1;
        let (orders, rx) = channel();
        let c = Call { number: self.number, orders, stop: Arc::default() };
        let (world, stop, back, n, hanging) = (self.world.clone(), c.stop.clone(), self.back.clone(), self.number, self.hanging.clone());
        let page = self.page.clone();
        hanging.fetch_add(1, Relaxed);
        let started = std::thread::Builder::new().name("earphones' line".into()).stack_size(512 << 10).spawn(move || {
            let say = |s: Said| _ = back.send(In::Said(n, s));
            if !airpods {
                say(Said::Over(languages(&*world, to, talks, &Ends { orders: &rx, stop: &stop, page: &page }, &say)));
            } else {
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
        if airpods {
            self.hark();
        }
    }

    /// What was heard goes on the screen. What isn't there any more goes from it.
    fn hear(&mut self, s: State, parts: [Option<Heard>; 4], now: Duration) {
        for (mine, new) in self.view.parts.iter_mut().zip(parts) {
            // An equal number heard again a moment later is no reason to draw.
            let old = |h: &Heard| new.is_some_and(|n| n.charge == h.charge && n.at < h.at + 20) && h.at <= now.as_secs();
            if !mine.as_ref().is_some_and(old) {
                *mine = new;
            }
        }
        self.view.model = s.model.or(self.view.model.take());
        self.view.worn = s.worn;
        self.view.controls = s.controls;
    }

    fn said(&mut self, s: Said, now: Duration, tell: &dyn Fn(News)) {
        match s {
            Said::Speaks(i) => {
                if let Some(to) = self.view.output.as_ref().and_then(|o| o.address) {
                    self.speaks.insert(to, i);
                }
            }
            Said::State(s, parts, wish) => {
                (self.view.line, self.failed, self.unknown) = (Line::On, 0, 0);
                self.hear(*s, parts, now);
                self.view.wish = wish;
            }
            Said::Air(s, mut parts) => {
                self.deafs = 0;
                // The case only tells its battery while it is open.
                parts[2] = parts[2].or(self.view.parts[2]);
                let controls = std::mem::take(&mut self.view.controls);
                self.hear(*s, parts, now);
                self.view.controls = controls;
            }
            Said::Deaf => {
                self.deaf = Some(now + AGAIN[self.deafs.min(1)]);
                self.deafs += 1;
            }
            Said::Noise(c, wish) => {
                self.view.controls = c.into_iter().filter(|c| !c.choices.is_empty()).collect();
                self.view.wish = wish.map(|w| (What::Noise, w));
            }
            Said::Handed => tell(News::Handed),
            Said::Trouble(e) => {
                self.view.wish = None;
                tell(News::Trouble(e));
            }
            Said::Unheeded(what) => {
                self.view.wish = None;
                tell(News::Unheeded(what));
            }
            Said::Unsent(what) => {
                self.view.wish = None;
                tell(News::Unsent(what));
            }
            Said::Breaks => self.breaks = self.view.output.as_ref().and_then(|o| o.address).map(|to| (to, now + BREAKS)),
            Said::Over(_) if self.breaks.is_some_and(|(to, until)| now < until && self.view.output.as_ref().is_some_and(|o| o.address == Some(to))) => {
                self.drop_call();
                (self.view.line, self.due) = (Line::Connecting, now + BACK);
            }
            Said::Over(no) => {
                self.drop_call();
                self.view.line = Line::Waiting(no);
                self.unknown = if no == No::Unknown { self.unknown + 1 } else { 0 };
                self.due = if self.unknown >= ROUNDS { Duration::MAX } else { now + AGAIN[self.failed.min(1)] };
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
                say(world.set_noise(choice).map_or_else(Said::Trouble, |_| Said::Handed));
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

/// What a connection hears from this side.
struct Ends<'a> {
    orders: &'a Receiver<Order>,
    stop: &'a AtomicBool,
    page: &'a AtomicBool,
}

/// One language after the other, until one is understood. Then that is spoken until the line ends. Says why it did.
fn languages(world: &dyn World, to: u64, talks: Vec<(usize, Box<dyn Talk>)>, ends: &Ends, say: &dyn Fn(Said)) -> No {
    let mut why = No::Unknown;
    for (n, (i, mut talk)) in talks.into_iter().enumerate() {
        if n > 0 {
            std::thread::sleep(BREATH);
        }
        let no = match open(world, to, &*talk, ends.stop) {
            Ok(wire) => match converse(&*wire, &mut *talk, ends, world, PAUSE, &|s| {
                if matches!(s, Said::State(..)) {
                    say(Said::Speaks(i));
                }
                say(s);
            }) {
                (no, true) => return no,
                (no, false) => no,
            },
            Err(no) => no,
        };
        if ends.stop.load(Relaxed) {
            return No::Lost;
        }
        // What the user can do something about is told first.
        let weight = |n: No| [No::Unknown, No::Lost, No::Silent, No::Refused].iter().position(|x| *x == n);
        if weight(no) > weight(why) {
            why = no;
        }
    }
    why
}

/// The first place of this language that they take.
fn open(world: &dyn World, to: u64, talk: &dyn Talk, stop: &AtomicBool) -> Result<Box<dyn Wire>, No> {
    let places: Vec<At> = match talk.gatt() {
        Some(g) => vec![At::Le(g)],
        None => talk.services().into_iter().take(6).map(At::Service).collect(),
    };
    let mut why = No::Unknown;
    for at in places {
        if stop.load(Relaxed) {
            return Err(No::Lost);
        }
        match world.open(to, at) {
            Ok(w) => return Ok(w),
            Err(No::Unknown) => {}
            Err(no) => why = no,
        }
    }
    Err(why)
}

fn four(s: &mut State) -> [&mut Option<Charge>; 4] {
    [&mut s.left, &mut s.right, &mut s.case, &mut s.whole]
}

/// Lets the language read, with the batteries it told last in the state. What it leaves empty is gone, and only what it told again
/// gets a new time. Returns the answers, and whether anything about the batteries was told. They aren't in the state afterwards.
fn read(talk: &mut dyn Talk, bytes: &[u8], state: &mut State, parts: &mut [Option<Heard>; 4], at: u64) -> (Vec<Vec<u8>>, bool) {
    for (s, p) in four(state).into_iter().zip(parts.iter()) {
        *s = p.map(|p| Charge { percent: p.charge.percent | MARK, ..p.charge });
    }
    let answers = talk.read(bytes, state);
    let mut told = false;
    for (s, p) in four(state).into_iter().zip(parts) {
        let new = match (s.take(), *p) {
            // Only whether it is charging was told, or nothing.
            (Some(c), Some(was)) if c.percent == was.charge.percent | MARK => {
                told |= c.charging != was.charge.charging;
                Some(Heard { charge: Charge { charging: c.charging, ..was.charge }, ..was })
            }
            (Some(c), _) if c.percent <= 100 => {
                told = true;
                Some(Heard { charge: c, at })
            }
            (Some(_), was) => was,
            (None, was) => {
                told |= was.is_some();
                None
            }
        };
        *p = new;
    }
    (answers, told)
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

fn send(wire: &dyn Wire, all: Vec<Vec<u8>>) -> Result<(), String> {
    all.iter().take(MESSAGES).filter(|m| m.len() <= LONGEST).try_for_each(|m| wire.send(m))
}

/// Talk until the line ends. Returns why it did, and whether anything was understood. Only what `talk` gives is sent.
fn converse(wire: &dyn Wire, talk: &mut dyn Talk, &Ends { orders, stop, page }: &Ends, world: &dyn World, pause: Duration, say: &dyn Fn(Said)) -> (No, bool) {
    let (mut state, mut parts) = (State::default(), [None; 4]);
    let (from, mut last, mut asked) = (world.now(), world.now(), world.now());
    // Whether anything came, and whether it was understood.
    let (mut came_once, mut heard) = (false, false);
    // When to ask whatever the clock says.
    let mut soon = Some(from + NUDGE);
    // What is wished, until when, when to read it back next, and whether it was read back.
    let mut wish: Option<(What, usize, Duration, Duration, bool)> = None;
    if stop.load(Relaxed) || send(wire, talk.hello()).is_err() {
        return (No::Lost, heard);
    }
    loop {
        let Ok(came) = wire.recv(pause) else { return (No::Lost, heard) };
        let order = match orders.try_recv() {
            Ok(o) => Some(o),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => return (No::Lost, heard),
        };
        let now = world.now();
        // Whatever was under way when the PC fell asleep is over. Nothing old may be switched now.
        if stop.load(Relaxed) || now > last + ASLEEP || now + LOOK < last {
            return (No::Lost, heard);
        }
        last = now;
        match order {
            Some(Order::Set(what, choice)) => {
                let can = state.controls.iter().any(|c| c.what == what && choice < c.choices.len());
                let all = if can { talk.set(what, choice, &state) } else { Vec::new() };
                if what == What::TwoDevices && !all.is_empty() {
                    say(Said::Breaks);
                }
                if all.is_empty() {
                    say(if can { Said::Unsent(what) } else { Said::Unheeded(what) });
                } else if send(wire, all).is_err() {
                    return (No::Lost, heard);
                } else {
                    wish = Some((what, choice, now + if what == What::TwoDevices { ANEW } else { UNHEEDED }, now + CHECK, false));
                    say(Said::State(Box::new(state.clone()), parts, Some((what, choice))));
                }
            }
            Some(Order::Again) => soon = Some(now),
            _ => {}
        }
        if let Some(bytes) = came {
            if !std::mem::replace(&mut came_once, true) {
                soon = None;
            }
            let was = state.clone();
            let (answers, told) = read(talk, &bytes[..bytes.len().min(MOST)], &mut state, &mut parts, now.as_secs());
            tidy(&mut state);
            if send(wire, answers).is_err() {
                return (No::Lost, heard);
            }
            let done = wish.is_some_and(|w| w.4 && state.controls.iter().any(|c| c.what == w.0 && c.now == Some(w.1)));
            if done {
                wish = None;
            }
            // Bytes without any meaning aren't an answer.
            if done || was != state || told {
                heard = true;
                say(Said::State(Box::new(state.clone()), parts, wish.map(|w| (w.0, w.1))));
            }
            // A flood of bytes mustn't keep the processor busy.
            std::thread::sleep(Duration::from_millis(5));
        }
        if !heard && now > from + SILENT {
            return (No::Silent, false);
        }
        match &mut wish {
            Some((what, choice, until, ..)) if now >= *until => {
                // The answer may have been the same as before, and then no news came of it.
                let (what, choice) = (*what, *choice);
                wish = None;
                say(if state.controls.iter().any(|c| c.what == what && c.now == Some(choice)) { Said::State(Box::new(state.clone()), parts, None) } else { Said::Unheeded(what) });
            }
            // More than once: some get the order itself only after they answered a question.
            Some((_, _, _, next, read)) if now >= *next => {
                (*next, *read) = (now + 2 * CHECK, true);
                soon = Some(now);
            }
            _ => {}
        }
        if soon.is_some_and(|s| now >= s) || now >= asked + ASK[!page.load(Relaxed) as usize] {
            (asked, soon) = (now, None);
            if send(wire, talk.ask()).is_err() {
                return (No::Lost, heard);
            }
        }
    }
}

/// An RFCOMM connection, or any other socket.
pub struct Socket(std::net::TcpStream);

impl Socket {
    pub fn new(s: std::net::TcpStream) -> std::io::Result<Socket> {
        s.set_nonblocking(true)?;
        Ok(Socket(s))
    }

    /// Sleeps until something came, or the line ended, or this time is over.
    fn ready(&self, wait: Duration) {
        use std::os::windows::io::AsRawSocket;
        #[repr(C)]
        struct Poll {
            socket: usize,
            wanted: i16,
            is: i16,
        }
        #[link(name = "ws2_32")]
        unsafe extern "system" {
            fn WSAPoll(all: *mut Poll, count: u32, ms: i32) -> i32;
        }
        /// There are bytes to read.
        const BYTES: i16 = 0x100;
        let mut p = Poll { socket: self.0.as_raw_socket() as usize, wanted: BYTES, is: 0 };
        // At least a moment, so that no answer of Windows makes this run in a circle.
        let n = unsafe { WSAPoll(&mut p, 1, wait.as_millis().clamp(1, 1000) as i32) };
        if n < 0 || n > 0 && p.is & BYTES == 0 {
            std::thread::sleep(wait.min(Duration::from_millis(50)));
        }
    }
}

impl Wire for Socket {
    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        use std::io::{ErrorKind, Write};
        let (mut left, mut tries) = (bytes, 0);
        while !left.is_empty() {
            match (&self.0).write(left) {
                Ok(0) => return Err("closed".into()),
                Ok(n) => left = &left[n.min(left.len())..],
                // There is no room now. Half a message can't be taken back, so this waits a little.
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) && tries < 100 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }

    fn recv(&self, wait: Duration) -> Result<Option<Vec<u8>>, String> {
        use std::io::{ErrorKind, Read};
        let (from, mut b) = (std::time::Instant::now(), [0u8; 2048]);
        loop {
            match (&self.0).read(&mut b) {
                Ok(0) => return Err("closed".into()),
                Ok(n) => return Ok(Some(b[..n].to_vec())),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                    let Some(left) = wait.checked_sub(from.elapsed()).filter(|l| !l.is_zero()) else { return Ok(None) };
                    self.ready(left);
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

#[cfg(not(alone))]
impl Wire for super::le::Le {
    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        super::le::Le::send(self, bytes)
    }
    fn recv(&self, wait: Duration) -> Result<Option<Vec<u8>>, String> {
        super::le::Le::recv(self, wait)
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
    fn talks(&self, o: &Output) -> Vec<Box<dyn Talk>> {
        super::talks(&o.name, &o.services)
    }
    fn open(&self, to: u64, at: At) -> Result<Box<dyn Wire>, No> {
        use crate::together::bluetooth as blue;
        let service = match at {
            At::Service(s) => s,
            // Only opens what is paired, by itself.
            At::Le(g) => return super::le::connect(to, g).map(|l| Box::new(l) as _).map_err(|e| if e.starts_with("Another program") { No::Refused } else if e.contains("offer the service") || e.starts_with("Windows has no") { No::Unknown } else { No::Silent }),
        };
        // Never to something that isn't paired, or is elsewhere: that would call out for it.
        if !blue::here(to) {
            return Err(No::Lost);
        }
        let s = blue::open(to, service).map_err(|e| if blue::no_service(e) { No::Unknown } else { No::Refused })?;
        std::thread::sleep(QUIET);
        Ok(Box::new(Socket::new(s).map_err(|_| No::Lost)?))
    }
    fn listen(&self, o: &Output, stop: &AtomicBool, say: &dyn Fn(State, Duration)) {
        let Some(ears) = super::air::listen(o.product.map(|p| p.2)) else { return };
        let mut last = None;
        while !stop.load(Relaxed) {
            if let Some((s, at)) = ears.now().filter(|n| Some(n.1) != last) {
                last = Some(at);
                say(s, at.elapsed());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    fn noise(&self) -> Option<Control> {
        super::podpc::there().map(|p| p.control())
    }
    fn set_noise(&self, choice: usize) -> Result<(), String> {
        super::podpc::there().ok_or("PodPC isn't on this PC any more.")?.set(choice)
    }
    fn now(&self) -> Duration {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
