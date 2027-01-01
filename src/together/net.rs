//! The connection of a room. Both sides prove the code with a Noise handshake (NNpsk0, by the library `snow`), which also encrypts everything after it.
//! Whoever hasn't proven the code gets no answer at all. Nothing here writes to the log.
use super::home::{self, Bell, Home};
use super::{Clock, Code, Down, GUESTS, MAX_DOWN, MAX_UP, Moment, News, Now, Song, To, Up, read_down, read_up, write};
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
/// Callers that haven't proven the code yet: in all, and from one address.
const KNOCKING: usize = 4;
const KNOCKING_ONE: usize = 2;
/// Silence this long means that the connection is lost.
const SILENT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 12 });
/// The rest of a message that has begun, and sending one.
const SLOW: Duration = Duration::from_secs(4);
/// Messages a second, and songs a minute, from one guest.
const MANY: u32 = 40;
const SONGS: u32 = 30;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new().name(name.into()).stack_size(256 << 10).spawn(f).is_ok()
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
    stream: TcpStream,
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
    fn new(stream: TcpStream, h: HandshakeState) -> std::io::Result<Wire> {
        Ok(Wire { noise: Mutex::new(h.into_transport_mode().map_err(bad)?), stream, out: Mutex::new(()) })
    }

    /// The side that calls speaks first.
    fn call(stream: TcpStream, key: &[u8; 32]) -> std::io::Result<Wire> {
        let end = Instant::now() + PROVE;
        let _ = stream.set_nodelay(true);
        stream.set_write_timeout(Some(SLOW))?;
        let mut h = noise(key, true).map_err(bad)?;
        let (mut b, mut none) = ([0; HELLO], [0; HELLO]);
        h.write_message(&[], &mut b).map_err(bad)?;
        (&stream).write_all(&b)?;
        fill(&stream, &mut b, end)?;
        h.read_message(&b, &mut none).map_err(bad)?;
        Wire::new(stream, h)
    }

    /// The side that is called. It sends nothing until the first message has proven the code.
    fn answer(stream: TcpStream, key: &[u8; 32], end: Instant, seen: &Mutex<VecDeque<[u8; HELLO]>>) -> std::io::Result<Wire> {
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
        (&stream).write_all(&b)?;
        Wire::new(stream, h)
    }

    fn send(&self, text: &[u8]) -> std::io::Result<()> {
        let _one = lock(&self.out);
        let mut b = vec![0; 2 + text.len() + SEAL];
        let n = lock(&self.noise).write_message(text, &mut b[2..]).map_err(bad)?;
        b[..2].copy_from_slice(&(n as u16).to_be_bytes());
        (&self.stream).write_all(&b[..2 + n])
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

#[derive(Default)]
struct Slow {
    /// Wrong tries, and until when nobody listens to this one.
    all: HashMap<Who, (u32, Instant)>,
    /// Wrong tries of everybody in the last minute, and the last caller let through.
    wrong: VecDeque<Instant>,
    last: Option<Instant>,
}

impl Slow {
    fn may(&mut self, who: Who, now: Instant) -> bool {
        self.wrong.retain(|t| now.saturating_duration_since(*t) < Duration::from_secs(60));
        // Somebody tries from many addresses: one caller a second then.
        let many = self.wrong.len() >= 20 && self.last.is_some_and(|l| now.saturating_duration_since(l) < Duration::from_secs(1));
        if many || self.all.get(&who).is_some_and(|w| now < w.1) {
            return false;
        }
        self.last = Some(now);
        true
    }

    fn wrong(&mut self, who: Who, now: Instant) {
        self.wrong.push_back(now);
        if self.wrong.len() > 20 {
            self.wrong.pop_front();
        }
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

// ---- the room ----

struct Guest {
    id: u64,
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
    knocking: Mutex<Vec<Who>>,
    slow: Mutex<Slow>,
    seen: Mutex<VecDeque<[u8; HELLO]>>,
}

/// A caller that hasn't proven the code yet.
struct Knock(Arc<Host>, Who);

impl Knock {
    fn new(h: &Arc<Host>, who: Who) -> Option<Knock> {
        let mut all = lock(&h.knocking);
        if all.len() >= KNOCKING || all.iter().filter(|w| **w == who).count() >= KNOCKING_ONE || !lock(&h.slow).may(who, Instant::now()) {
            return None;
        }
        all.push(who);
        Some(Knock(h.clone(), who))
    }
}

impl Drop for Knock {
    fn drop(&mut self) {
        let mut all = lock(&self.0.knocking);
        if let Some(i) = all.iter().position(|w| *w == self.1) {
            all.swap_remove(i);
        }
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

    fn people(&self) {
        let all = lock(&self.guests);
        let names: Vec<String> = std::iter::once(self.name.clone()).chain(all.iter().map(|g| g.name.clone())).collect();
        for (i, g) in all.iter().enumerate() {
            if let Some(b) = write(&Down::People(names.clone(), i + 1), MAX_DOWN) {
                let _ = g.line.try_send(Arc::new(b));
            }
        }
        drop(all);
        (self.tell)(News::People(names, 0));
    }

    /// Somebody called. `None` for the connection's own thread when it isn't even listened to.
    fn greet(self: &Arc<Host>, stream: TcpStream, who: Who) {
        let Some(k) = Knock::new(self, who) else { return };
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
                    drop(k);
                    h.serve(Arc::new(w), name);
                }
                Err(_) => lock(&h.slow).wrong(who, Instant::now()),
            }
        });
    }

    /// Everything a guest says, until it leaves.
    fn serve(&self, wire: Arc<Wire>, name: String) {
        static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = ID.fetch_add(1, Relaxed);
        let (line, rx) = sync_channel::<Arc<Vec<u8>>>(16);
        {
            let mut all = lock(&self.guests);
            if all.len() >= GUESTS || self.stop.load(Relaxed) {
                drop(all);
                let _ = wire.send(&write(&Down::Full, MAX_DOWN).unwrap_or_default());
                wire.done();
                let end = Instant::now() + Duration::from_secs(1);
                while wire.read(MAX_UP, end).is_ok() && Instant::now() < end {}
                return;
            }
            all.push(Guest { id, name: name.clone(), line, wire: wire.clone() });
        }
        let w = wire.clone();
        if !spawn("room writer", move || writer(&w, &rx)) {
            wire.close();
        }
        self.people();
        (self.tell)(News::Joined(name.clone()));
        let (mut second, mut minute) = ((Instant::now(), 0), (Instant::now(), 0));
        let few = |x: &mut (Instant, u32), long: u64, most: u32| {
            if x.0.elapsed() >= Duration::from_secs(long) {
                *x = (Instant::now(), 0);
            }
            x.1 += 1;
            x.1 <= most
        };
        while let Ok(b) = wire.read(MAX_UP, Instant::now() + SILENT) {
            let got = self.clock();
            if !few(&mut second, 1, MANY) {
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
                    if few(&mut minute, 60, SONGS) {
                        (self.tell)(News::Added(name.clone(), s));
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

/// Let callers in until the room closes.
fn doors(h: &Arc<Host>, doors: Vec<Door>, mut bell: Option<(Bell, u16)>) {
    while !h.stop.load(Relaxed) {
        for d in &doors {
            for _ in 0..8 {
                let Some((s, who)) = d.caller() else { break };
                h.greet(s, who);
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
}

const WRONG: &str = "No room here takes this code. Look at it again, and wait a few seconds before the next try.";

impl Visit {
    fn clock(&self) -> f64 {
        self.from.elapsed().as_secs_f64()
    }

    fn connect(&self, to: Vec<SocketAddr>, key: &[u8; 32]) -> Result<Wire, String> {
        let mut why = "The room couldn't be reached. The other PC's firewall may keep callers out.";
        for a in to {
            if self.stop.load(Relaxed) {
                break;
            }
            let Ok(s) = TcpStream::connect_timeout(&a, PROVE) else { continue };
            match Wire::call(s, key) {
                Ok(w) => return Ok(w),
                Err(_) => why = WRONG,
            }
        }
        Err(why.into())
    }

    /// Follow the room until it is over. Returns why.
    fn stay(self: &Arc<Visit>, w: Wire, name: &str, rx: Receiver<Up>) -> String {
        const LOST: &str = "The connection to the room is lost. Your music goes on alone.";
        let w = Arc::new(w);
        *lock(&self.wire) = Some(w.clone());
        if self.stop.load(Relaxed) || write(&Up::Hello(name.into()), MAX_UP).is_none_or(|b| w.send(&b).is_err()) {
            w.close();
            return LOST.into();
        }
        let (v, out) = (self.clone(), w.clone());
        spawn("room writer", move || v.speak(&out, &rx));
        let mut inside = false;
        let why = loop {
            let Ok(b) = w.read(MAX_DOWN, Instant::now() + SILENT) else { break if inside { LOST } else { WRONG } };
            let got = self.clock();
            match read_down(&b) {
                Some(Down::Full) => break "The room is full.",
                Some(Down::Bye) => break "The room is closed. Your music goes on alone.",
                Some(Down::Pong(sent, theirs)) => lock(&self.clock).heard(sent, theirs, got),
                Some(Down::People(v, you)) => {
                    if !std::mem::replace(&mut inside, true) {
                        (self.tell)(News::In);
                    }
                    (self.tell)(News::People(v, you));
                }
                Some(Down::Now(n)) => (self.tell)(News::Now(self.here(n))),
                None => break "The room sent something TermiPlay doesn't understand. Your music goes on alone.",
            }
        };
        w.close();
        why.into()
    }

    /// The room's time as this PC's own. A clock that makes no sense counts as now.
    fn here(&self, n: Now) -> Moment {
        let now = self.clock();
        let age = lock(&self.clock).ahead().map_or(0.0, |a| now - (n.when - a));
        let age = if (0.0..10.0).contains(&age) { age } else { 0.0 };
        let when = Instant::now();
        Moment { turn: n.turn, song: n.song, at: n.at, when: when.checked_sub(Duration::from_secs_f64(age)).unwrap_or(when), playing: n.playing, next: n.next }
    }

    /// Asks for the room's clock, often at first, and sends what the guest wants.
    fn speak(&self, w: &Wire, rx: &Receiver<Up>) {
        let (mut n, mut due) = (0, Instant::now());
        loop {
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

impl Room {
    pub fn open(bluetooth: bool, name: String, public: bool, tell: Tell) -> Room {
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
                        return doors(&room, vec![Door::Radio(l)], None);
                    }
                    Err(e) => return tell(News::Over(e)),
                }
                #[cfg(not(windows))]
                return over("Bluetooth isn't available here.");
            }
            let Ok(homes) = home::choose(home::homes(), public) else { return tell(News::Public) };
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
            doors(&room, all, Some((bell, port)));
        });
        Room::Host(h)
    }

    fn host(key: [u8; 32], name: String, tell: Tell) -> Host {
        Host { key, name, tell, stop: AtomicBool::new(false), from: Instant::now(), guests: Mutex::default(), knocking: Mutex::default(), slow: Mutex::default(), seen: Mutex::default() }
    }

    pub fn join(code: Code, to: To, name: String, public: bool, tell: Tell) -> Room {
        let (tx, rx) = sync_channel(32);
        let v = Arc::new(Visit { tell: tell.clone(), stop: AtomicBool::new(false), from: Instant::now(), clock: Mutex::default(), wire: Mutex::default() });
        let room = v.clone();
        spawn("room", move || {
            let v = room;
            let key = code.key();
            let wire = if let To::Bluetooth(a) = to {
                #[cfg(windows)]
                let r = super::bluetooth::connect(a).and_then(|s| Wire::call(s, &key).map_err(|_| WRONG.into()));
                #[cfg(not(windows))]
                let r = Err(format!("Bluetooth isn't available here ({a})."));
                r
            } else {
                let Ok(homes) = home::choose(home::homes(), public) else { return tell(News::Public) };
                let all = match to {
                    // The room turns callers from other networks away, so they aren't even called.
                    To::Address(a) => {
                        let all: Vec<_> = homes.iter().filter(|h| h.lets_in(a.ip())).map(|h| Home { ip: a.ip(), ..*h }.socket(a.port())).collect();
                        if all.is_empty() {
                            return tell(News::Over("This address isn't on the same network as this PC.".into()));
                        }
                        all
                    }
                    _ => home::find(&homes, home::PORT, Duration::from_millis(1600), &|| v.stop.load(Relaxed)),
                };
                if all.is_empty() { Err("No open room was found on this network. Try again with the address that the room shows.".into()) } else { v.connect(all, &key) }
            };
            let why = match wire {
                Ok(w) => v.stay(w, &name, rx),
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
            h.all(&Down::Now(Now { turn: m.turn, song: m.song.clone(), at: m.at, when, playing: m.playing, next: m.next.clone() }));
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
        Home { ip: [127, 0, 0, 1].into(), bits, scope: 0, public: false }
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
        std::thread::spawn(move || doors(&a, all, None));
        Test { room: Some(Room::Host(b)), host, code, at: h.socket(port), news }
    }

    fn visit(t: &Test, name: &str) -> (Room, Receiver<News>) {
        let (tx, news) = channel();
        let tx = Mutex::new(tx);
        let tell: Tell = Arc::new(move |n| _ = lock(&tx).send(n));
        // The same as `join`, without looking at this PC's networks.
        let (line, rx) = sync_channel(32);
        let v = Arc::new(Visit { tell: tell.clone(), stop: AtomicBool::new(false), from: Instant::now() - Duration::from_secs(777), clock: Mutex::default(), wire: Mutex::default() });
        let (a, key, at, name) = (v.clone(), t.code.key(), t.at, name.to_string());
        std::thread::spawn(move || {
            let why = a.connect(vec![at], &key).map_or_else(|e| e, |w| a.stay(w, &name, rx));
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
            if let Some(x) = f(n) {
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
        let m = Moment { turn: 3, song: Some(song(1)), at: 42.0, when: Instant::now() - Duration::from_millis(500), playing: true, next: vec![song(2)] };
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
        let six = Home { ip: "fe80::1:2".parse().unwrap(), bits: 64, scope: 7, public: false };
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
        assert!(Wire::call(raw(&t), &t.code.key()).is_err());
        assert!(lock(&t.host.guests).is_empty());
        forgive(&t);
        assert!(Wire::call(raw(&t), &t.code.key()).is_ok());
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
        // From many addresses: one a second.
        let t = t + sec(1000);
        (0..40).for_each(|i| s.wrong(who(100 + i), t));
        assert!(s.may(who(3), t) && !s.may(who(4), t) && s.may(who(4), t + sec(1)));
        (0..2000u32).for_each(|i| s.wrong(Who::Ip(std::net::Ipv4Addr::from_bits(i).into()), t));
        assert!(s.all.len() <= 256 && s.wrong.len() <= 20);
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
        assert_eq!(said(&c), 0);
        assert!(from.elapsed() < Duration::from_secs(2), "the third is turned away at once");
        assert_eq!((said(&a), said(&b)), (0, 0));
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
        let w = Wire::call(raw(t), &t.code.key()).unwrap();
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
        (&w.stream).write_all(&b).unwrap();
        thrown_out(&t);
        // Sent twice: the first counts, the second doesn't.
        let w = guest(&t);
        let b = sealed(&w);
        (&w.stream).write_all(&b).unwrap();
        (&w.stream).write_all(&b).unwrap();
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
        (&w.stream).write_all(&sealed(&w)).unwrap();
        thrown_out(&t);
        // Longer than allowed, by its own length and by its text.
        let w = guest(&t);
        (&w.stream).write_all(&[255, 255]).unwrap();
        thrown_out(&t);
        let w = guest(&t);
        w.send(&[b' '; MAX_UP + 1]).unwrap();
        thrown_out(&t);
        // Well sealed nonsense, half a message, and silence.
        let w = guest(&t);
        w.send(b"{\"Add\":{\"at\":\"Elsewhere\",\"id\":\"C:\\\\x\"}}").unwrap();
        thrown_out(&t);
        let w = guest(&t);
        (&w.stream).write_all(&[0, 50, 1, 2, 3]).unwrap();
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
        assert_eq!(songs, SONGS);
    }

    #[test]
    fn a_hostile_room_cannot_harm_a_guest() {
        // A room that knows the code but sends nonsense.
        let code = Code::new().unwrap();
        for (bad, says) in [(&b"{\"Now\":{}}"[..], "understand"), (b"\"Full\"", "full")] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let t = Test { room: None, code: code.clone(), at: l.local_addr().unwrap(), news: channel().1, host: Arc::new(Room::host([0; 32], String::new(), Arc::new(|_| ()))) };
            let (_r, rx) = visit(&t, "x");
            let w = Wire::answer(l.accept().unwrap().0, &code.key(), Instant::now() + PROVE, &Mutex::default()).unwrap();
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
    fn strangers_and_a_ninth_are_turned_away() {
        // 127.0.0.1 is outside of this network of one address, as a public address would be outside of a home.
        let t = open_for(Home { ip: [127, 0, 0, 2].into(), bits: 32, ..me(32) });
        let s = TcpStream::connect(t.at).unwrap();
        assert_eq!(s.local_addr().unwrap().ip(), IpAddr::from([127, 0, 0, 1]), "a stranger");
        s.set_read_timeout(Some(Duration::from_secs(6))).unwrap();
        assert_eq!(said(&s), 0);
        assert!(lock(&t.host.knocking).is_empty() && lock(&t.host.slow).all.is_empty());
        let t = open();
        let all: Vec<_> = (0..GUESTS).map(|i| visit(&t, &format!("{i}"))).map(|v| {
            inside(&v.1);
            v
        }).collect();
        let (_r, rx) = visit(&t, "one too many");
        assert!(over(&rx).contains("full"));
        drop(all);
    }
}
