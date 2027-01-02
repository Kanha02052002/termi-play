//! The connection of a room. Both sides prove the code with a Noise handshake (NNpsk0, by the library `snow`), which also encrypts everything after it.
//! Whoever hasn't proven the code gets no answer at all. Nothing here writes to the log.
use super::home::{self, Bell, Card, Home, Net};
use super::{Clock, Code, Down, GUESTS, Latest, MAX_DOWN, MAX_UP, Moment, News, Now, Song, To, Up, another, read_down, read_up, write};
use snow::{Builder, HandshakeState, TransportState};
use std::collections::{HashMap, VecDeque};
use std::io::{Error, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// Both sides prove the code; new keys for every connection, so a code that gets known later opens nothing old.
const NOISE: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
/// The version of the messages. Another one fails the handshake.
const TALK: &[u8] = b"TermiPlay listen together 1";
/// Each of the two messages of the handshake: a key and a seal.
const HELLO: usize = 32 + SEAL;
const SEAL: usize = 16;
/// How long a caller may take to prove the code and say hello.
const PROVE: Duration = Duration::from_secs(3);
/// Looking for a room takes no longer than this in all, whoever answers.
const SEARCH: Duration = Duration::from_secs(15);
/// Callers that haven't proven the code yet: in all, and from one address. The one that waits longest makes room for a new one.
const KNOCKING: usize = 16;
const KNOCKING_ONE: usize = 2;
/// Callers that one look at a door lets in: fewer than there is room for, so that each has until the next look at least.
const AT_ONCE: usize = 8;
/// Places in the room for one address.
const PLACES: usize = 2;
/// Silence this long means that the connection is lost.
const SILENT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 12 });
/// The rest of a message that has begun, and sending one.
const SLOW: Duration = Duration::from_secs(4);
/// Messages a second from one side. They may come late and all at once, so two seconds are looked at.
const MANY: usize = 40;
/// Songs, and times to come in, in one minute: from one address, and from all.
const SONGS: usize = 30;
const SONGS_ALL: usize = 60;
const LOGINS: usize = 10;
/// So many times an address comes in without counting for all, so that one who comes and goes keeps nobody else out.
const LOGINS_FREE: usize = 2;
const LOGINS_ALL: usize = 40;
/// That songs are left out is said once in this time.
const ENOUGH: Duration = Duration::from_secs(5);
const MINUTE: Duration = Duration::from_secs(60);
/// Who is in the room is told at most this often.
const NAMES: Duration = Duration::from_millis(500);
/// How often it is looked whether the network is still the same.
const LOOK: Duration = Duration::from_millis(if cfg!(test) { 150 } else { 3000 });

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().name(name.into()).stack_size(256 << 10).spawn(f).is_ok()
}

/// Counts what happened in the last while.
#[derive(Default)]
struct Few(VecDeque<Instant>);

impl Few {
    fn may(&mut self, now: Instant, long: Duration, most: usize) -> bool {
        while self.0.front().is_some_and(|t| now.saturating_duration_since(*t) >= long) {
            self.0.pop_front();
        }
        let yes = self.0.len() < most;
        if yes {
            self.0.push_back(now);
        }
        yes
    }

    fn messages(&mut self) -> bool {
        self.may(Instant::now(), Duration::from_secs(2), MANY * 2)
    }
}

// ---- a proven, encrypted connection ----

/// Read all of `b` until `end`, however slowly it drips in.
fn fill(mut s: &TcpStream, b: &mut [u8], end: Instant) -> std::io::Result<()> {
    let mut n = 0;
    while n < b.len() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        s.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        match s.read(&mut b[n..]) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(k) => n += k,
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

struct Wire {
    stream: Arc<TcpStream>,
    noise: Mutex<TransportState>,
    /// Held while a message goes out, so that they leave in the order they were numbered.
    out: Mutex<()>,
}

fn bad(_: snow::Error) -> Error {
    ErrorKind::InvalidData.into()
}

fn noise(key: &[u8; 32], first: bool) -> Result<HandshakeState, snow::Error> {
    let b = Builder::new(NOISE.parse()?).prologue(TALK)?.psk(0, key)?;
    if first { b.build_initiator() } else { b.build_responder() }
}

impl Wire {
    fn new(stream: Arc<TcpStream>, h: HandshakeState) -> std::io::Result<Wire> {
        Ok(Wire { noise: Mutex::new(h.into_transport_mode().map_err(bad)?), stream, out: Mutex::new(()) })
    }

    /// The side that calls speaks first.
    fn call(stream: TcpStream, key: &[u8; 32], end: Instant) -> std::io::Result<Wire> {
        let stream = Arc::new(stream);
        let _ = stream.set_nodelay(true);
        stream.set_write_timeout(Some(SLOW))?;
        let mut h = noise(key, true).map_err(bad)?;
        let (mut b, mut none) = ([0; HELLO], [0; HELLO]);
        h.write_message(&[], &mut b).map_err(bad)?;
        (&*stream).write_all(&b)?;
        fill(&stream, &mut b, end)?;
        h.read_message(&b, &mut none).map_err(bad)?;
        Wire::new(stream, h)
    }

    /// The side that is called. It sends nothing until the first message has proven the code.
    fn answer(stream: Arc<TcpStream>, key: &[u8; 32], end: Instant, seen: &Mutex<VecDeque<[u8; HELLO]>>) -> std::io::Result<Wire> {
        let _ = stream.set_nodelay(true);
        stream.set_write_timeout(Some(SLOW))?;
        let mut h = noise(key, false).map_err(bad)?;
        let (mut b, mut none) = ([0; HELLO], [0; HELLO]);
        fill(&stream, &mut b, end)?;
        h.read_message(&b, &mut none).map_err(bad)?;
        {
            // Somebody may have recorded it and send it again.
            let mut seen = lock(seen);
            if seen.contains(&b) {
                return Err(ErrorKind::InvalidData.into());
            }
            if seen.len() >= 256 {
                seen.pop_front();
            }
            seen.push_back(b);
        }
        h.write_message(&[], &mut b).map_err(bad)?;
        (&*stream).write_all(&b)?;
        Wire::new(stream, h)
    }

    fn send(&self, text: &[u8]) -> std::io::Result<()> {
        let _one = lock(&self.out);
        let mut b = vec![0; 2 + text.len() + SEAL];
        let n = lock(&self.noise).write_message(text, &mut b[2..]).map_err(bad)?;
        b[..2].copy_from_slice(&(n as u16).to_be_bytes());
        (&*self.stream).write_all(&b[..2 + n])
    }

    /// The next message. After any error the connection is of no more use.
    fn read(&self, most: usize, end: Instant) -> std::io::Result<Vec<u8>> {
        let mut n = [0; 2];
        fill(&self.stream, &mut n[..1], end)?;
        let end = Instant::now() + SLOW;
        fill(&self.stream, &mut n[1..], end)?;
        let n = u16::from_be_bytes(n) as usize;
        if !(SEAL..=most + SEAL).contains(&n) {
            return Err(ErrorKind::InvalidData.into());
        }
        let (mut b, mut text) = (vec![0; n], vec![0; n]);
        fill(&self.stream, &mut b, end)?;
        // Changed, repeated or left out messages don't open: each has its own number.
        let n = lock(&self.noise).read_message(&b, &mut text).map_err(bad)?;
        text.truncate(n);
        Ok(text)
    }

    fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    /// Nothing more is sent. Closing both ways at once could take back the last message.
    fn done(&self) {
        let _ = self.stream.shutdown(Shutdown::Write);
    }
}

// ---- slowing down wrong tries ----

/// An address on the network, or a Bluetooth device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    Ip(IpAddr),
    #[allow(dead_code)]
    Radio(u64),
}

/// Each address only slows down itself: a limit for all of them would let one person keep everybody out.
/// Against somebody with many addresses the code is long enough.
#[derive(Default)]
struct Slow {
    /// Wrong tries, and until when nobody listens to this one.
    all: HashMap<Who, (u32, Instant)>,
}

impl Slow {
    fn may(&self, who: Who, now: Instant) -> bool {
        self.all.get(&who).is_none_or(|w| now >= w.1)
    }

    fn wrong(&mut self, who: Who, now: Instant) {
        self.all.retain(|_, w| now.saturating_duration_since(w.1) < Duration::from_secs(600));
        if self.all.len() >= 256 && !self.all.contains_key(&who) {
            if let Some(old) = self.all.iter().min_by_key(|w| w.1.1).map(|w| *w.0) {
                self.all.remove(&old);
            }
        }
        let w = self.all.entry(who).or_insert((0, now));
        w.0 += 1;
        w.1 = now + Duration::from_secs(1 << (w.0 - 1).min(6));
    }
}

/// What those who know the code did in the last minute. It is kept as long as the room is, so a new connection starts no new count.
#[derive(Default)]
struct Book {
    all: HashMap<Who, (Few, Few)>,
    logins: Few,
    songs: Few,
}

impl Book {
    fn of(&mut self, who: Who) -> &mut (Few, Few) {
        if self.all.len() >= 256 && !self.all.contains_key(&who) {
            if let Some(old) = self.all.iter().min_by_key(|b| b.1.0.0.back().copied()).map(|b| *b.0) {
                self.all.remove(&old);
            }
        }
        self.all.entry(who).or_default()
    }

    fn login(&mut self, who: Who, now: Instant) -> bool {
        let own = &mut self.of(who).0;
        own.may(now, MINUTE, LOGINS) && (own.0.len() <= LOGINS_FREE || self.logins.may(now, MINUTE, LOGINS_ALL))
    }

    fn song(&mut self, who: Who, now: Instant) -> bool {
        self.of(who).1.may(now, MINUTE, SONGS) && self.songs.may(now, MINUTE, SONGS_ALL)
    }
}

// ---- the room ----

struct Guest {
    id: u64,
    who: Who,
    /// The address of this PC it came to.
    door: Option<Home>,
    name: String,
    line: SyncSender<Arc<Vec<u8>>>,
    wire: Arc<Wire>,
}

struct Host {
    key: [u8; 32],
    name: String,
    tell: Tell,
    stop: AtomicBool,
    from: Instant,
    guests: Mutex<Vec<Guest>>,
    /// When everybody was told who is here, and whether that changed since.
    named: Mutex<(Option<Instant>, bool)>,
    knocking: Mutex<Vec<Knocking>>,
    slow: Mutex<Slow>,
    book: Mutex<Book>,
    /// Addresses that are no longer the home's.
    shut: Mutex<Vec<Home>>,
    seen: Mutex<VecDeque<[u8; HELLO]>>,
}

fn number() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, Relaxed)
}

/// A caller that hasn't proven the code yet, oldest first in the list.
struct Knocking {
    id: u64,
    who: Who,
    stream: Arc<TcpStream>,
}

/// A place in that list, given back when dropped.
struct Knock(Arc<Host>, u64);

impl Knock {
    fn new(h: &Arc<Host>, who: Who, stream: &Arc<TcpStream>) -> Option<Knock> {
        let mut all = lock(&h.knocking);
        if !lock(&h.slow).may(who, Instant::now()) {
            return None;
        }
        // The oldest has had the most time already.
        if all.iter().filter(|k| k.who == who).count() >= KNOCKING_ONE {
            lock(&h.slow).wrong(who, Instant::now());
            Knock::out(&mut all, |k| k.who == who);
        }
        if all.len() >= KNOCKING {
            Knock::out(&mut all, |_| true);
        }
        let id = number();
        all.push(Knocking { id, who, stream: stream.clone() });
        Some(Knock(h.clone(), id))
    }

    fn out(all: &mut Vec<Knocking>, f: impl Fn(&Knocking) -> bool) {
        if let Some(i) = all.iter().position(f) {
            let _ = all.remove(i).stream.shutdown(Shutdown::Both);
        }
    }

    /// False when it had to make room for another.
    fn stands(&self) -> bool {
        lock(&self.0.knocking).iter().any(|k| k.id == self.1)
    }
}

impl Drop for Knock {
    fn drop(&mut self) {
        lock(&self.0.knocking).retain(|k| k.id != self.1);
    }
}

impl Host {
    fn clock(&self) -> f64 {
        self.from.elapsed().as_secs_f64()
    }

    fn all(&self, d: &Down) {
        let Some(b) = write(d, MAX_DOWN).map(Arc::new) else { return };
        for g in lock(&self.guests).iter() {
            // One who doesn't keep up is let go.
            if g.line.try_send(b.clone()).is_err() {
                g.wire.close();
            }
        }
    }

    /// Somebody came or went.
    fn people(&self) {
        lock(&self.named).1 = true;
        self.names();
    }

    /// Tell everybody who is here, if that is new. What changes too soon after the last time waits for the next look at the doors.
    fn names(&self) {
        let all = lock(&self.guests);
        {
            let mut n = lock(&self.named);
            if !n.1 || n.0.is_some_and(|t| t.elapsed() < NAMES) {
                return;
            }
            *n = (Some(Instant::now()), false);
        }
        let names: Vec<String> = std::iter::once(self.name.clone()).chain(all.iter().map(|g| g.name.clone())).collect();
        for (i, g) in all.iter().enumerate() {
            if let Some(b) = write(&Down::People(names.clone(), i + 1), MAX_DOWN) {
                let _ = g.line.try_send(Arc::new(b));
            }
        }
        (self.tell)(News::People(names, 0));
    }

    /// This address isn't the home's any more: nobody who came by it stays.
    fn leave(&self, door: &Home) {
        let all = lock(&self.guests);
        lock(&self.shut).push(*door);
        all.iter().filter(|g| g.door == Some(*door)).for_each(|g| g.wire.close());
    }

    /// Somebody called.
    fn greet(self: &Arc<Host>, stream: TcpStream, who: Who, door: Option<Home>) {
        let stream = Arc::new(stream);
        let Some(k) = Knock::new(self, who, &stream) else { return };
        spawn("room guest", move || {
            let h = k.0.clone();
            let end = Instant::now() + PROVE;
            let proven = Wire::answer(stream, &h.key, end, &h.seen).and_then(|w| match read_up(&w.read(MAX_UP, end)?) {
                Some(Up::Hello(name)) => Ok((w, name)),
                _ => Err(ErrorKind::InvalidData.into()),
            });
            match proven {
                Ok((w, name)) => {
                    lock(&h.slow).all.remove(&who);
                    h.serve(Arc::new(w), name, who, door, k);
                }
                Err(_) => {
                    if k.stands() {
                        lock(&h.slow).wrong(who, Instant::now());
                    }
                }
            }
        });
    }

    /// Everything a guest says, until it leaves.
    fn serve(&self, wire: Arc<Wire>, name: String, who: Who, door: Option<Home>, k: Knock) {
        let id = number();
        let (line, rx) = sync_channel::<Arc<Vec<u8>>>(16);
        let name = {
            let mut all = lock(&self.guests);
            if door.is_some_and(|d| lock(&self.shut).contains(&d)) {
                return wire.close();
            }
            let places = all.iter().filter(|g| g.who == who).count();
            if all.len() >= GUESTS || places >= PLACES || self.stop.load(Relaxed) || !lock(&self.book).login(who, Instant::now()) {
                drop(all);
                // It still has its place among those who knock, so there are never many of these.
                let _ = wire.send(&write(&Down::Full, MAX_DOWN).unwrap_or_default());
                wire.done();
                let end = Instant::now() + Duration::from_secs(1);
                while wire.read(MAX_UP, end).is_ok() && Instant::now() < end {}
                return;
            }
            let names: Vec<String> = std::iter::once(&self.name).chain(all.iter().map(|g| &g.name)).cloned().collect();
            let name = another(&name, &names);
            // The new one learns at once that it is in.
            let names = names.into_iter().chain([name.clone()]).collect();
            if let Some(b) = write(&Down::People(names, all.len() + 1), MAX_DOWN) {
                let _ = line.try_send(Arc::new(b));
            }
            all.push(Guest { id, who, door, name: name.clone(), line, wire: wire.clone() });
            name
        };
        drop(k);
        let w = wire.clone();
        if !spawn("room writer", move || writer(&w, &rx)) {
            wire.close();
        }
        self.people();
        (self.tell)(News::Joined(name.clone()));
        let (mut few, mut enough) = (Few::default(), Few::default());
        while let Ok(b) = wire.read(MAX_UP, Instant::now() + SILENT) {
            let got = self.clock();
            if !few.messages() {
                break;
            }
            match read_up(&b) {
                Some(Up::Ping(t)) => {
                    let Some(b) = write(&Down::Pong(t, got), MAX_DOWN) else { break };
                    if wire.send(&b).is_err() {
                        break;
                    }
                }
                Some(Up::Add(s)) => {
                    if lock(&self.book).song(who, Instant::now()) {
                        (self.tell)(News::Added(name.clone(), s));
                    } else if enough.may(Instant::now(), ENOUGH, 1) && write(&Down::Enough, MAX_DOWN).is_some_and(|b| wire.send(&b).is_err()) {
                        break;
                    }
                }
                _ => break,
            }
        }
        wire.close();
        lock(&self.guests).retain(|g| g.id != id);
        if !self.stop.load(Relaxed) {
            self.people();
            (self.tell)(News::Left(name));
        }
    }
}

/// Sends what comes along the line until that ends.
fn writer(w: &Wire, rx: &Receiver<Arc<Vec<u8>>>) {
    for b in rx {
        if w.send(&b).is_err() {
            return w.close();
        }
    }
    w.done();
}

/// Where callers come in.
enum Door {
    Net(TcpListener, Home),
    #[cfg(windows)]
    Radio(super::bluetooth::Listener),
}

impl Door {
    fn home(&self) -> Option<Home> {
        match self {
            Door::Net(_, h) => Some(*h),
            #[cfg(windows)]
            Door::Radio(_) => None,
        }
    }

    fn caller(&self) -> Option<(TcpStream, Who)> {
        match self {
            Door::Net(l, h) => {
                let (s, who) = l.accept().ok()?;
                s.set_nonblocking(false).ok()?;
                // A stranger's connection ends here, without a word.
                h.lets_in(who.ip()).then_some((s, Who::Ip(who.ip().to_canonical())))
            }
            #[cfg(windows)]
            Door::Radio(l) => l.accept().map(|(s, who)| (s, Who::Radio(who))),
        }
    }
}

/// Listen on these addresses only, all with the same port.
fn listen(homes: &[Home], port: u16) -> Option<(Vec<Door>, u16)> {
    for want in [port, 0, 0, 0] {
        let (mut doors, mut port) = (Vec::new(), want);
        for h in homes {
            if let Ok(l) = TcpListener::bind(h.socket(port)) {
                if let (Ok(()), Ok(a)) = (l.set_nonblocking(true), l.local_addr()) {
                    port = a.port();
                    doors.push(Door::Net(l, *h));
                }
            }
        }
        if !doors.is_empty() {
            return Some((doors, port));
        }
    }
    None
}

/// What to type when a room isn't found: short addresses if there are any, and the port only when it isn't the usual one.
fn shown(homes: &[Home], port: u16) -> Vec<String> {
    let old = homes.iter().any(|h| h.ip.is_ipv4());
    // Which card an IPv6 address belongs to has another number on every PC.
    homes.iter().filter(|h| h.ip.is_ipv4() == old).map(|h| if port == home::PORT { h.ip.to_string() } else { Home { scope: 0, ..*h }.socket(port).to_string() }).take(3).collect()
}

const MOVED: &str = "This PC's network changed, so the room was closed. Open a new one if this network is all right.";

/// Let callers in until the room closes. Of the network it is asked every few seconds whether it is still the one the user knows of.
fn doors(h: &Arc<Host>, mut doors: Vec<Door>, mut bell: Option<(Bell, u16)>, cards: Vec<Card>, look: &dyn Fn() -> Vec<Card>) {
    let (mut cards, mut looked) = (cards, Instant::now());
    while !h.stop.load(Relaxed) {
        if !cards.is_empty() && looked.elapsed() >= LOOK {
            let new = look();
            let (stay, gone): (Vec<_>, Vec<_>) = cards.into_iter().partition(|c| new.iter().any(|n| c.same(n)) || c.stays(look));
            (cards, looked) = (stay, Instant::now());
            for c in &gone {
                doors.retain(|d| d.home() != Some(c.home));
                bell.iter_mut().for_each(|b| b.0.leave(&c.home));
                h.leave(&c.home);
            }
            if doors.is_empty() {
                if !h.stop.swap(true, Relaxed) {
                    (h.tell)(News::Over(MOVED.into()));
                }
                return;
            }
            if let (false, Some((_, port))) = (gone.is_empty(), &bell) {
                (h.tell)(News::Where(shown(&cards.iter().map(|c| c.home).collect::<Vec<_>>(), *port)));
            }
        }
        h.names();
        for d in &doors {
            for _ in 0..AT_ONCE {
                let Some((s, who)) = d.caller() else { break };
                h.greet(s, who, d.home());
            }
        }
        if let Some((b, room)) = &mut bell {
            b.answer(*room);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

// ---- a guest ----

struct Visit {
    tell: Tell,
    stop: AtomicBool,
    from: Instant,
    clock: Mutex<Clock>,
    wire: Mutex<Option<Arc<Wire>>>,
    latest: Arc<Latest>,
    /// Why this side hung up.
    why: Mutex<Option<&'static str>>,
}

pub const WRONG: &str = "No room here takes this code. Look at it again, and wait a few seconds before the next try.";

impl Visit {
    fn clock(&self) -> f64 {
        self.from.elapsed().as_secs_f64()
    }

    fn new(tell: Tell) -> Visit {
        Visit { tell, stop: AtomicBool::new(false), from: Instant::now(), clock: Mutex::default(), wire: Mutex::default(), latest: Arc::default(), why: Mutex::default() }
    }

    /// Until `end` at the latest. Each address gets a fair part of that, so false answers don't use up the time of the room.
    fn connect(&self, to: Vec<(SocketAddr, Card)>, key: &[u8; 32], end: Instant) -> Result<(Wire, Card), String> {
        let mut why = "The room couldn't be reached. Windows' firewall on the PC with the room may keep you out; that PC's page says where to allow it.";
        let n = to.len();
        for (i, (a, card)) in to.into_iter().enumerate() {
            let now = Instant::now();
            let part = end.saturating_duration_since(now) / (n - i) as u32;
            if self.stop.load(Relaxed) || part.is_zero() {
                break;
            }
            let Ok(s) = TcpStream::connect_timeout(&a, part.min(PROVE)) else { continue };
            // Windows chooses the way, and it has to be this network.
            if s.local_addr().is_ok_and(|l| l.ip().to_canonical() != card.home.ip) {
                continue;
            }
            match Wire::call(s, key, (now + part).min(Instant::now() + PROVE)) {
                Ok(w) => return Ok((w, card)),
                Err(_) => why = WRONG,
            }
        }
        Err(why.into())
    }

    /// Follow the room until it is over. Returns why.
    fn stay(self: &Arc<Visit>, w: Wire, card: Option<Card>, look: fn() -> Vec<Card>, name: &str, rx: Receiver<Up>) -> String {
        const LOST: &str = "The connection to the room is lost.";
        let w = Arc::new(w);
        *lock(&self.wire) = Some(w.clone());
        if self.stop.load(Relaxed) || write(&Up::Hello(name.into()), MAX_UP).is_none_or(|b| w.send(&b).is_err()) {
            w.close();
            return LOST.into();
        }
        let (v, out) = (self.clone(), w.clone());
        spawn("room writer", move || v.speak(&out, &rx, card, look));
        let (mut inside, mut few, mut enough) = (false, Few::default(), Few::default());
        let why = loop {
            let Ok(b) = w.read(MAX_DOWN, Instant::now() + SILENT) else { break if inside { LOST } else { WRONG } };
            let got = self.clock();
            if !few.messages() {
                break "The room sent far too much, so TermiPlay left it.";
            }
            match read_down(&b) {
                Some(Down::Full) => break "The room is full, or you came in too often. Wait a minute, then try again.",
                Some(Down::Bye) => break "The room is closed.",
                Some(Down::Enough) => {
                    if enough.may(Instant::now(), ENOUGH, 1) {
                        (self.tell)(News::Enough);
                    }
                }
                Some(Down::Pong(sent, theirs)) => lock(&self.clock).heard(sent, theirs, got),
                Some(Down::People(v, you)) => {
                    if !std::mem::replace(&mut inside, true) {
                        (self.tell)(News::In);
                    }
                    self.newest(None, Some((v, you)));
                }
                Some(Down::Now(n)) => self.newest(Some(self.here(n)), None),
                None => break "The room sent something TermiPlay doesn't understand.",
            }
        };
        w.close();
        lock(&self.why).unwrap_or(why).into()
    }

    fn newest(&self, m: Option<Moment>, p: Option<(Vec<String>, usize)>) {
        if self.latest.put(m, p) {
            (self.tell)(News::Newest(self.latest.clone()));
        }
    }

    /// The room's time as this PC's own. A clock that makes no sense counts as now.
    fn here(&self, n: Now) -> Moment {
        let now = self.clock();
        let age = lock(&self.clock).ahead().map_or(0.0, |a| now - (n.when - a));
        let age = if (0.0..10.0).contains(&age) { age } else { 0.0 };
        let when = Instant::now();
        Moment { turn: n.turn, song: n.song, at: n.at, when: when.checked_sub(Duration::from_secs_f64(age)).unwrap_or(when), playing: n.playing, loads: n.loads, next: n.next }
    }

    /// Asks for the room's clock, often at first, and sends what the guest wants. Leaves when the network isn't the same any more.
    fn speak(&self, w: &Wire, rx: &Receiver<Up>, card: Option<Card>, look: fn() -> Vec<Card>) {
        let (mut n, mut due, mut looked) = (0, Instant::now(), Instant::now());
        loop {
            if looked.elapsed() >= LOOK {
                if card.as_ref().is_some_and(|c| !c.stays(&look)) {
                    *lock(&self.why) = Some("This PC's network changed, so TermiPlay left the room.");
                    break;
                }
                looked = Instant::now();
            }
            let m = match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    n += 1;
                    due = Instant::now() + Duration::from_millis(if n < 8 { 120 } else if cfg!(test) { 500 } else { 2000 });
                    Up::Ping(self.clock())
                }
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let bye = m == Up::Bye;
            if write(&m, MAX_UP).is_some_and(|b| w.send(&b).is_err()) || bye {
                break;
            }
        }
        w.close();
    }
}

// ---- what the rest of the program sees ----

/// A room that is open here, or one that is visited. Dropping it closes the connection and every port.
pub enum Room {
    #[allow(private_interfaces)]
    Host(Arc<Host>),
    #[allow(private_interfaces)]
    Guest(Arc<Visit>, SyncSender<Up>),
}

const NONE: &str = "No open room was found. Windows' firewall on the PC with the room may keep you out; its page says where to allow it. Or type the address it shows.";

impl Room {
    pub fn open(bluetooth: bool, name: String, yes: Option<Net>, tell: Tell) -> Room {
        let code = Code::new();
        let h = Arc::new(Room::host(code.as_ref().map_or([0; 32], Code::key), name, tell.clone()));
        let room = h.clone();
        spawn("room", move || {
            let code = match code {
                Ok(c) => c,
                Err(e) => return tell(News::Over(e)),
            };
            let over = |m: &str| tell(News::Over(m.into()));
            if bluetooth {
                #[cfg(windows)]
                match super::bluetooth::Listener::new() {
                    Ok(l) => {
                        tell(News::Open(code.show(), Vec::new()));
                        room.people();
                        return doors(&room, vec![Door::Radio(l)], None, Vec::new(), &Vec::new);
                    }
                    Err(e) => return tell(News::Over(e)),
                }
                #[cfg(not(windows))]
                return over("Bluetooth isn't available here.");
            }
            let cards = match home::choose(home::cards(), yes.as_ref()) {
                Ok(c) => c,
                Err(nets) => return tell(News::Ask(nets)),
            };
            let homes: Vec<Home> = cards.iter().map(|c| c.home).collect();
            if homes.is_empty() {
                return over("This PC isn't on a home network. Connect it by cable or Wi-Fi first.");
            }
            if room.stop.load(Relaxed) {
                return;
            }
            let Some((all, port)) = listen(&homes, home::PORT) else { return over("Windows didn't let TermiPlay listen on this network.") };
            let bell = Bell::new(&homes, home::PORT);
            tell(News::Open(code.show(), shown(&homes, port)));
            room.people();
            let open: Vec<_> = all.iter().filter_map(Door::home).collect();
            let cards = cards.into_iter().filter(|c| open.contains(&c.home)).collect();
            doors(&room, all, Some((bell, port)), cards, &home::cards);
        });
        Room::Host(h)
    }

    fn host(key: [u8; 32], name: String, tell: Tell) -> Host {
        Host { key, name, tell, stop: AtomicBool::new(false), from: Instant::now(), guests: Mutex::default(), named: Mutex::default(), knocking: Mutex::default(), slow: Mutex::default(), book: Mutex::default(), shut: Mutex::default(), seen: Mutex::default() }
    }

    pub fn join(code: Code, to: To, name: String, yes: Option<Net>, tell: Tell) -> Room {
        let (tx, rx) = sync_channel(32);
        let v = Arc::new(Visit::new(tell.clone()));
        let room = v.clone();
        spawn("room", move || {
            let v = room;
            let (key, end) = (code.key(), Instant::now() + SEARCH);
            let wire = if let To::Bluetooth(a) = to {
                #[cfg(windows)]
                let r = super::bluetooth::connect(a).and_then(|s| Wire::call(s, &key, Instant::now() + PROVE).map(|w| (w, None)).map_err(|_| WRONG.into()));
                #[cfg(not(windows))]
                let r = Err(format!("Bluetooth isn't available here ({a})."));
                r
            } else {
                let mut cards = home::cards();
                if let To::Address(a) = to {
                    // The room turns callers from other networks away, so they aren't even called.
                    cards.retain(|c| c.home.lets_in(a.ip()));
                    if cards.is_empty() {
                        return tell(News::Over("This address isn't on the same network as this PC.".into()));
                    }
                }
                let cards = match home::choose(cards, yes.as_ref()) {
                    Ok(c) => c,
                    Err(nets) => return tell(News::Ask(nets)),
                };
                if cards.is_empty() {
                    return tell(News::Over("This PC isn't on a home network. Connect it by cable or Wi-Fi first.".into()));
                }
                let all: Vec<_> = match to {
                    To::Address(a) => cards.into_iter().map(|c| (Home { ip: a.ip(), ..c.home }.socket(a.port()), c)).collect(),
                    _ => {
                        let homes: Vec<Home> = cards.iter().map(|c| c.home).collect();
                        let found = home::find(&homes, home::PORT, Duration::from_millis(1600), &|| v.stop.load(Relaxed));
                        found.into_iter().filter_map(|(a, h)| Some((a, cards.iter().find(|c| c.home == h)?.clone()))).collect()
                    }
                };
                if all.is_empty() { Err(NONE.into()) } else { v.connect(all, &key, end).map(|(w, c)| (w, Some(c))) }
            };
            let why = match wire {
                Ok((w, card)) => v.stay(w, card, home::cards, &name, rx),
                Err(e) => e,
            };
            if !v.stop.load(Relaxed) {
                tell(News::Over(why));
            }
        });
        Room::Guest(v, tx)
    }

    pub fn now(&self, m: &Moment) {
        if let Room::Host(h) = self {
            let when = h.clock() - m.when.elapsed().as_secs_f64();
            h.all(&Down::Now(Now { turn: m.turn, song: m.song.clone(), at: m.at, when, playing: m.playing, loads: m.loads, next: m.next.clone() }));
        }
    }

    pub fn add(&self, s: Song) {
        if let Room::Guest(_, tx) = self {
            let _ = tx.try_send(Up::Add(s));
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        match self {
            Room::Host(h) => {
                h.stop.store(true, Relaxed);
                h.all(&Down::Bye);
                // The writers send what is left in their lines, and the guests hang up then.
                let all = std::mem::take(&mut *lock(&h.guests));
                let wires: Vec<_> = all.iter().map(|g| g.wire.clone()).collect();
                drop(all);
                let end = Instant::now() + Duration::from_millis(200);
                while wires.iter().any(|w| Arc::strong_count(w) > 1) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(5));
                }
                wires.iter().for_each(|w| w.close());
            }
            Room::Guest(v, tx) => {
                v.stop.store(true, Relaxed);
                if let Some(w) = lock(&v.wire).clone() {
                    // Without a place in the line it just closes.
                    if tx.try_send(Up::Bye).is_err() {
                        w.close();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn me(bits: u8) -> Home {
        Home { ip: [127, 0, 0, 1].into(), bits, scope: 0 }
    }

    struct Test {
        room: Option<Room>,
        host: Arc<Host>,
        code: Code,
        at: SocketAddr,
        news: Receiver<News>,
    }

    /// A room on 127.0.0.1 only.
    fn open() -> Test {
        open_for(me(8))
    }

    fn open_for(h: Home) -> Test {
        let (tx, news) = channel();
        let tx = Mutex::new(tx);
        let code = Code::new().unwrap();
        let host = Arc::new(Room::host(code.key(), "Ana".into(), Arc::new(move |n| _ = lock(&tx).send(n))));
        let (all, port) = listen(&[h], 0).unwrap();
        let (a, b) = (host.clone(), host.clone());
        std::thread::spawn(move || doors(&a, all, None, vec![], &Vec::new));
        Test { room: Some(Room::Host(b)), host, code, at: h.socket(port), news }
    }

    fn card() -> Card {
        Card::of(me(8), home::Kind::Own)
    }

    fn visit(t: &Test, name: &str) -> (Room, Receiver<News>) {
        visit_on(t, name, || vec![card()])
    }

    /// The same, as if it came from another address of the network.
    fn visit_from(t: &Test, name: &str, who: u8) -> (Room, Receiver<News>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, h) = (l.local_addr().unwrap(), t.host.clone());
        std::thread::spawn(move || h.greet(l.accept().unwrap().0, Who::Ip([10, 0, 0, who].into()), None));
        visit_at(t, name, at, || vec![card()])
    }

    fn visit_on(t: &Test, name: &str, look: fn() -> Vec<Card>) -> (Room, Receiver<News>) {
        visit_at(t, name, t.at, look)
    }

    fn visit_at(t: &Test, name: &str, at: SocketAddr, look: fn() -> Vec<Card>) -> (Room, Receiver<News>) {
        let (tx, news) = channel();
        let tx = Mutex::new(tx);
        let tell: Tell = Arc::new(move |n| _ = lock(&tx).send(n));
        // The same as `join`, without looking at this PC's networks.
        let (line, rx) = sync_channel(32);
        let v = Arc::new(Visit { from: Instant::now() - Duration::from_secs(777), ..Visit::new(tell.clone()) });
        let (a, key, name) = (v.clone(), t.code.key(), name.to_string());
        std::thread::spawn(move || {
            let why = a.connect(vec![(at, card())], &key, Instant::now() + SEARCH).map_or_else(|e| e, |(w, c)| a.stay(w, Some(c), look, &name, rx));
            if !a.stop.load(Relaxed) {
                tell(News::Over(why));
            }
        });
        (Room::Guest(v, line), news)
    }

    /// The first news that `f` takes.
    fn wait<T>(rx: &Receiver<News>, f: impl Fn(News) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let n = rx.recv_timeout(end.saturating_duration_since(Instant::now())).expect("no news in time");
            let all = if let News::Newest(l) = n { l.take() } else { vec![n] };
            if let Some(x) = all.into_iter().find_map(&f) {
                return x;
            }
        }
    }

    fn inside(rx: &Receiver<News>) {
        wait(rx, |n| matches!(n, News::In).then_some(()))
    }

    fn over(rx: &Receiver<News>) -> String {
        wait(rx, |n| if let News::Over(e) = n { Some(e) } else { None })
    }

    fn raw(t: &Test) -> TcpStream {
        let s = TcpStream::connect(t.at).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
        s
    }

    /// What the room says before it hangs up: nothing, if all is well.
    fn said(mut s: &TcpStream) -> usize {
        let (mut b, mut n) = ([0; 64], 0);
        while let Ok(k @ 1..) = s.read(&mut b) {
            n += k;
        }
        n
    }

    /// Forget wrong tries, so that a test can go on.
    fn forgive(t: &Test) {
        std::thread::sleep(Duration::from_millis(100));
        *lock(&t.host.slow) = Slow::default();
    }

    fn song(i: usize) -> Song {
        super::super::tests::song(i)
    }

    #[test]
    fn two_rooms_hear_the_same_moment() {
        let t = open();
        let (a, an) = visit(&t, "  Bo\u{202e}\n ");
        inside(&an);
        wait(&t.news, |n| if let News::Joined(x) = n { Some(assert_eq!(x, "Bo")) } else { None });
        let (_b, bn) = visit(&t, "");
        inside(&bn);
        wait(&an, |n| if let News::People(v, 1) = n { (v == ["Ana", "Bo", ""]).then_some(()) } else { None });
        // The clocks of the two differ by 777 s, and are compared first.
        std::thread::sleep(Duration::from_millis(700));
        let m = Moment { turn: 3, song: Some(song(1)), at: 42.0, when: Instant::now() - Duration::from_millis(500), playing: true, loads: false, next: vec![song(2)] };
        t.room.as_ref().unwrap().now(&m);
        for rx in [&an, &bn] {
            let got = wait(rx, |n| if let News::Now(m) = n { Some(m) } else { None });
            let now = Instant::now();
            assert_eq!((got.turn, &got.song, &got.next), (3, &m.song, &m.next));
            assert!((got.place(now) - m.place(now)).abs() < 0.05, "{} {}", got.place(now), m.place(now));
        }
        a.add(song(9));
        wait(&t.news, |n| if let News::Added(who, s) = n { Some(assert_eq!((who.as_str(), s), ("Bo", song(9)))) } else { None });
    }

    #[test]
    fn the_address_to_type_is_short() {
        let six = Home { ip: "fe80::1:2".parse().unwrap(), bits: 64, scope: 7 };
        assert_eq!(shown(&[me(8), six], home::PORT), ["127.0.0.1"]);
        assert_eq!(shown(&[me(8)], 99), ["127.0.0.1:99"]);
        for port in [home::PORT, 99] {
            let s = shown(&[six], port);
            assert_eq!(home::read(&s[0]), Some(Home { scope: 0, ..six }.socket(port)), "{s:?}");
        }
    }

    #[test]
    fn leaving_and_closing_are_noticed() {
        let mut t = open();
        let (a, an) = visit(&t, "A");
        let (_b, bn) = visit(&t, "B");
        inside(&an);
        inside(&bn);
        drop(a);
        wait(&t.news, |n| if let News::Left(x) = n { Some(assert_eq!(x, "A")) } else { None });
        let port = t.at;
        t.room = None;
        assert!(over(&bn).contains("closed"));
        std::thread::sleep(Duration::from_millis(200));
        assert!(TcpStream::connect_timeout(&port, Duration::from_millis(300)).is_err(), "the port is closed with the room");
    }

    #[test]
    fn a_wrong_code_gets_no_answer_and_has_to_wait() {
        let t = open();
        let s = raw(&t);
        let mut h = noise(&Code::new().unwrap().key(), true).unwrap();
        let mut b = [0; HELLO];
        h.write_message(&[], &mut b).unwrap();
        (&s).write_all(&b).unwrap();
        assert_eq!(said(&s), 0);
        std::thread::sleep(Duration::from_millis(100));
        // Now even the right code isn't listened to for a second.
        assert!(Wire::call(raw(&t), &t.code.key(), Instant::now() + PROVE).is_err());
        assert!(lock(&t.host.guests).is_empty());
        forgive(&t);
        assert!(Wire::call(raw(&t), &t.code.key(), Instant::now() + PROVE).is_ok());
    }

    #[test]
    fn wrong_tries_wait_longer_each_time() {
        let (mut s, t) = (Slow::default(), Instant::now());
        let who = |i: u8| Who::Ip([10, 0, 0, i].into());
        let sec = Duration::from_secs;
        assert!(s.may(who(1), t));
        for (n, wait) in [1, 2, 4, 8, 16, 32, 64, 64].into_iter().enumerate() {
            s.wrong(who(1), t);
            assert!(!s.may(who(1), t + sec(wait) - Duration::from_millis(1)) && s.may(who(1), t + sec(wait)), "{n}");
        }
        assert!(s.may(who(2), t + sec(100)), "others don't wait");
        // Somebody who tries from many addresses keeps nobody else out.
        let t = t + sec(1000);
        (0..40).for_each(|i| s.wrong(who(100 + i), t));
        assert!(s.may(who(3), t) && s.may(who(4), t));
        (0..2000u32).for_each(|i| s.wrong(Who::Ip(std::net::Ipv4Addr::from_bits(i).into()), t));
        assert!(s.all.len() <= 256);
    }

    #[test]
    fn nonsense_and_silence_get_nothing() {
        let t = open();
        for bad in [&b"GET / HTTP/1.1\r\nHost: x\r\n\r\n                                "[..], &[0; 48], &[255; 4000]] {
            let s = raw(&t);
            let _ = (&s).write_all(bad);
            assert_eq!(said(&s), 0);
            forgive(&t);
        }
        // Silent callers: two from one address at once, and not for longer than 3 seconds.
        let (from, a, b, c) = (Instant::now(), raw(&t), raw(&t), raw(&t));
        assert_eq!(said(&a), 0);
        assert!(from.elapsed() < Duration::from_secs(2), "the first makes room for the third at once");
        assert_eq!((said(&b), said(&c)), (0, 0));
        assert!(from.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(100));
        assert!(lock(&t.host.knocking).is_empty());
    }

    #[test]
    fn a_recorded_greeting_is_no_use() {
        let t = open();
        let s = raw(&t);
        let mut h = noise(&t.code.key(), true).unwrap();
        let (mut b, mut a) = ([0; HELLO], [0; HELLO]);
        h.write_message(&[], &mut b).unwrap();
        (&s).write_all(&b).unwrap();
        (&s).read_exact(&mut a).unwrap();
        let again = raw(&t);
        (&again).write_all(&b).unwrap();
        assert_eq!(said(&again), 0);
    }

    /// A guest by hand.
    fn guest(t: &Test) -> Wire {
        let w = Wire::call(raw(t), &t.code.key(), Instant::now() + PROVE).unwrap();
        w.send(&write(&Up::Hello("M".into()), MAX_UP).unwrap()).unwrap();
        wait(&t.news, |n| matches!(n, News::Joined(_)).then_some(()));
        w
    }

    fn thrown_out(t: &Test) {
        wait(&t.news, |n| matches!(n, News::Left(_)).then_some(()));
        assert!(lock(&t.host.guests).is_empty());
    }

    #[test]
    fn changed_repeated_and_huge_messages_end_the_connection() {
        let t = open();
        let sealed = |w: &Wire| {
            let mut b = vec![0; 200];
            let n = lock(&w.noise).write_message(&write(&Up::Add(song(1)), MAX_UP).unwrap(), &mut b[2..]).unwrap();
            b[..2].copy_from_slice(&(n as u16).to_be_bytes());
            b.truncate(2 + n);
            b
        };
        // Changed.
        let w = guest(&t);
        let mut b = sealed(&w);
        b[20] ^= 1;
        (&*w.stream).write_all(&b).unwrap();
        thrown_out(&t);
        // Sent twice: the first counts, the second doesn't.
        let w = guest(&t);
        let b = sealed(&w);
        (&*w.stream).write_all(&b).unwrap();
        (&*w.stream).write_all(&b).unwrap();
        let mut songs = 0;
        while let Ok(n) = t.news.recv_timeout(Duration::from_secs(5)) {
            songs += matches!(n, News::Added(..)) as usize;
            if matches!(n, News::Left(_)) {
                break;
            }
        }
        assert_eq!(songs, 1);
        // One that is left out.
        let w = guest(&t);
        sealed(&w);
        (&*w.stream).write_all(&sealed(&w)).unwrap();
        thrown_out(&t);
        // Longer than allowed, by its own length and by its text.
        let w = guest(&t);
        (&*w.stream).write_all(&[255, 255]).unwrap();
        thrown_out(&t);
        let w = guest(&t);
        w.send(&[b' '; MAX_UP + 1]).unwrap();
        thrown_out(&t);
        // Well sealed nonsense, half a message, and silence.
        let w = guest(&t);
        w.send(b"{\"Add\":{\"at\":\"Elsewhere\",\"id\":\"C:\\\\x\"}}").unwrap();
        thrown_out(&t);
        let w = guest(&t);
        (&*w.stream).write_all(&[0, 50, 1, 2, 3]).unwrap();
        w.stream.shutdown(Shutdown::Write).unwrap();
        thrown_out(&t);
        let from = Instant::now();
        let _w = guest(&t);
        thrown_out(&t);
        assert!(from.elapsed() < SILENT + Duration::from_secs(2));
    }

    #[test]
    fn a_guest_that_talks_too_much_is_let_go() {
        let t = open();
        let w = guest(&t);
        for _ in 0..MANY * 3 {
            if w.send(&write(&Up::Add(song(1)), MAX_UP).unwrap()).is_err() {
                break;
            }
        }
        let mut songs = 0;
        while let Ok(n) = t.news.recv_timeout(Duration::from_secs(5)) {
            songs += matches!(n, News::Added(..)) as u32;
            if matches!(n, News::Left(_)) {
                break;
            }
        }
        assert_eq!(songs, SONGS as u32);
    }

    #[test]
    fn a_hostile_room_cannot_harm_a_guest() {
        // A room that knows the code but sends nonsense.
        let code = Code::new().unwrap();
        for (bad, says) in [(&b"{\"Now\":{}}"[..], "understand"), (b"\"Full\"", "full")] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let t = Test { room: None, code: code.clone(), at: l.local_addr().unwrap(), news: channel().1, host: Arc::new(Room::host([0; 32], String::new(), Arc::new(|_| ()))) };
            let (_r, rx) = visit(&t, "x");
            let w = Wire::answer(l.accept().unwrap().0.into(), &code.key(), Instant::now() + PROVE, &Mutex::default()).unwrap();
            w.send(bad).unwrap();
            assert!(over(&rx).contains(says));
        }
        // One that doesn't know the code learns nothing and isn't believed.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let t = Test { room: None, code, at: l.local_addr().unwrap(), news: channel().1, host: Arc::new(Room::host([0; 32], String::new(), Arc::new(|_| ()))) };
        let (_r, rx) = visit(&t, "x");
        let (s, _) = l.accept().unwrap();
        (&s).write_all(&[7; HELLO]).unwrap();
        assert!(over(&rx).contains("code"));
    }

    #[test]
    fn false_answers_dont_use_up_the_time_for_the_room() {
        let t = open();
        // They take the connection and say nothing.
        let false_ones: Vec<TcpListener> = (0..11).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
        let mut all: Vec<_> = false_ones.iter().map(|l| (l.local_addr().unwrap(), card())).collect();
        let v = Visit::new(Arc::new(|_| ()));
        let (from, long) = (Instant::now(), Duration::from_secs(3));
        assert!(v.connect(all.clone(), &t.code.key(), from + long).is_err());
        assert!(from.elapsed() < long + Duration::from_secs(1), "{:?}", from.elapsed());
        all.push((t.at, card()));
        // As long as the program looks for a room. Three seconds for each of the false ones would use that up twice.
        assert!(v.connect(all, &t.code.key(), Instant::now() + SEARCH).is_ok(), "the room is the last one");
    }

    #[test]
    fn strangers_and_a_ninth_are_turned_away() {
        // 127.0.0.1 is outside of this network of one address, as a public address would be outside of a home.
        let t = open_for(Home { ip: [127, 0, 0, 2].into(), bits: 32, ..me(32) });
        let s = TcpStream::connect(t.at).unwrap();
        assert_eq!(s.local_addr().unwrap().ip(), IpAddr::from([127, 0, 0, 1]), "a stranger");
        s.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
        assert_eq!(said(&s), 0);
        assert!(lock(&t.host.knocking).is_empty() && lock(&t.host.slow).all.is_empty());
        let t = open();
        let all: Vec<_> = (0..GUESTS).map(|i| visit_from(&t, &format!("{i}"), i as u8)).map(|v| {
            inside(&v.1);
            v
        }).collect();
        let (_r, rx) = visit_from(&t, "one too many", 99);
        assert!(over(&rx).contains("full"));
        drop(all);
    }

    #[test]
    fn one_address_has_two_places_and_its_counts_stay() {
        let t = open();
        let (a, b) = (visit(&t, "Bo"), visit(&t, "Bo"));
        inside(&a.1);
        inside(&b.1);
        let (_c, rx) = visit(&t, "Bo");
        assert!(over(&rx).contains("full"));
        let (d, rx) = visit_from(&t, "ana", 7);
        inside(&rx);
        let mut names: Vec<String> = lock(&t.host.guests).iter().map(|g| g.name.clone()).collect();
        names.sort();
        assert_eq!(names, ["Bo", "Bo (2)", "ana (2)"], "equal names are marked");
        drop((a, b, d));
        // Songs and logins are counted on after coming back.
        let (mut b, now) = (Book::default(), Instant::now());
        let who = |i: u8| Who::Ip([10, 0, 0, i].into());
        assert_eq!((0..100).filter(|_| b.song(who(1), now)).count(), SONGS);
        assert_eq!((2..100).map(|i| (0..9).filter(|_| b.song(who(i), now)).count()).sum::<usize>(), SONGS_ALL - SONGS);
        assert_eq!((0..100).filter(|_| b.login(who(1), now)).count(), LOGINS);
        assert_eq!((2..100).map(|i| (0..9).filter(|_| b.login(who(i), now)).count()).sum::<usize>(), LOGINS_ALL - (LOGINS - LOGINS_FREE) + 98 * LOGINS_FREE, "everybody can come in twice");
        assert!(b.song(who(1), now + MINUTE) && b.login(who(1), now + MINUTE));
        (0..3000u32).for_each(|i| _ = b.login(Who::Ip(std::net::Ipv4Addr::from_bits(i).into()), now + MINUTE));
        assert!(b.all.len() <= 256);
    }

    #[test]
    fn one_who_comes_and_goes_drives_nobody_out() {
        let t = open();
        let (_a, rx) = visit_from(&t, "Bo", 50);
        inside(&rx);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        for i in 0..40 {
            let s = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            t.host.greet(l.accept().unwrap().0, Who::Ip([10, 0, 0, i % 4].into()), None);
            let w = Wire::call(s, &t.code.key(), Instant::now() + PROVE).unwrap();
            w.send(&write(&Up::Hello("M".into()), MAX_UP).unwrap()).unwrap();
            wait(&t.news, |n| matches!(n, News::Joined(_)).then_some(()));
            w.close();
            wait(&t.news, |n| matches!(n, News::Left(_)).then_some(()));
        }
        std::thread::sleep(NAMES * 3);
        let (mut told, mut last) = (0, Vec::new());
        for n in rx.try_iter() {
            match n {
                News::Over(e) => panic!("{e}"),
                News::Newest(l) => l.take().into_iter().for_each(|n| if let News::People(v, _) = n { (told, last) = (told + 1, v) }),
                _ => {}
            }
        }
        assert_eq!((told, last), (1, vec!["Ana".to_string(), "Bo".into()]), "the newest is told in the end");
        let (_b, rx) = visit_from(&t, "Cy", 60);
        inside(&rx);
    }

    #[test]
    fn one_who_sends_too_many_songs_is_told() {
        let t = open();
        let (a, rx) = visit(&t, "Bo");
        inside(&rx);
        for i in 0..SONGS + 5 {
            a.add(song(i));
            std::thread::sleep(Duration::from_millis(5));
        }
        wait(&rx, |n| matches!(n, News::Enough).then_some(()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!rx.try_iter().any(|n| matches!(n, News::Enough)), "once");
    }

    #[test]
    fn songs_are_counted_on_over_a_new_connection() {
        let t = open();
        let mut songs = 0;
        for _ in 0..3 {
            let w = guest(&t);
            for _ in 0..SONGS - 5 {
                w.send(&write(&Up::Add(song(1)), MAX_UP).unwrap()).unwrap();
            }
            w.done();
            while let Ok(n) = t.news.recv_timeout(Duration::from_secs(5)) {
                songs += matches!(n, News::Added(..)) as usize;
                if matches!(n, News::Left(_)) {
                    break;
                }
            }
        }
        assert_eq!(songs, SONGS);
    }

    #[test]
    fn those_who_only_knock_keep_nobody_out() {
        let t = open();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        // Many addresses call and say nothing.
        let silent: Vec<_> = (0..3 * KNOCKING as u8).map(|i| {
            let s = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            t.host.greet(l.accept().unwrap().0, Who::Ip([10, 0, 1, i].into()), None);
            s
        }).collect();
        assert!(lock(&t.host.knocking).len() <= KNOCKING);
        let from = Instant::now();
        let (_a, rx) = visit(&t, "Bo");
        inside(&rx);
        assert!(from.elapsed() < Duration::from_secs(2), "{:?}", from.elapsed());
        assert!(!lock(&t.host.slow).all.contains_key(&Who::Ip([10, 0, 1, 0].into())), "making room isn't a wrong try");
        drop(silent);
    }

    #[test]
    fn a_changed_network_closes_the_room_and_the_visit() {
        static CHANGED: AtomicBool = AtomicBool::new(false);
        fn look() -> Vec<Card> {
            vec![if CHANGED.load(Relaxed) { Card::of(me(8), home::Kind::Public) } else { card() }]
        }
        let t = open();
        let (_a, rx) = visit_on(&t, "Bo", look);
        inside(&rx);
        // The same for a room, with a guest in it.
        let (tx, news) = channel();
        let tx = Mutex::new(tx);
        let code = Code::new().unwrap();
        let host = Arc::new(Room::host(code.key(), "Ana".into(), Arc::new(move |n| _ = lock(&tx).send(n))));
        let (all, port) = listen(&[me(8)], 0).unwrap();
        let h = host.clone();
        let open = std::thread::spawn(move || doors(&h, all, None, vec![card()], &look));
        let u = Test { room: None, host: host.clone(), code, at: me(8).socket(port), news };
        let (_b, bx) = visit(&u, "Cy");
        inside(&bx);
        std::thread::sleep(LOOK * 4);
        assert!(!open.is_finished() && rx.try_iter().all(|n| !matches!(n, News::Over(_))), "nothing changed yet");
        CHANGED.store(true, Relaxed);
        assert!(over(&rx).contains("network changed"));
        assert!(over(&u.news).contains("network changed"));
        over(&bx);
        open.join().unwrap();
        assert!(TcpStream::connect_timeout(&u.at, Duration::from_millis(300)).is_err(), "the port is closed");
        // One who was still proving the code when that happened doesn't get in either.
        let k = TcpListener::bind("127.0.0.1:0").unwrap();
        host.stop.store(false, Relaxed);
        let at = k.local_addr().unwrap();
        std::thread::spawn(move || host.greet(k.accept().unwrap().0, Who::Ip([10, 0, 0, 1].into()), Some(me(8))));
        let (_c, cx) = visit_at(&u, "Di", at, || vec![card()]);
        over(&cx);
    }

    #[test]
    fn a_room_that_floods_its_guests_is_left() {
        let code = Code::new().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let t = Test { room: None, code: code.clone(), at: l.local_addr().unwrap(), news: channel().1, host: Arc::new(Room::host([0; 32], String::new(), Arc::new(|_| ()))) };
        let (_r, rx) = visit(&t, "x");
        let w = Wire::answer(l.accept().unwrap().0.into(), &code.key(), Instant::now() + PROVE, &Mutex::default()).unwrap();
        let people = write(&Down::People(vec!["Ana".into(), "x".into()], 1), MAX_DOWN).unwrap();
        w.send(&people).unwrap();
        for i in 0..2000 {
            let n = Now { turn: i, song: Some(song(i as usize)), at: 0.0, when: 0.0, playing: true, loads: false, next: vec![] };
            if w.send(&write(&Down::Now(n), MAX_DOWN).unwrap()).is_err() {
                break;
            }
        }
        // Nobody looked meanwhile: of everything only the newest is kept.
        std::thread::sleep(Duration::from_millis(500));
        let (mut kept, mut why) = (0, String::new());
        for n in rx.try_iter() {
            match n {
                News::Newest(l) => kept += l.take().len(),
                News::Over(e) => why = e,
                _ => {}
            }
        }
        assert!(why.contains("too much"), "{why}");
        assert!((1..=2).contains(&kept), "{kept}");
    }
}
