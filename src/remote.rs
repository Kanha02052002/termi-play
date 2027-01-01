//! Orders from any terminal to the TermiPlay that is running, over a named pipe only this Windows user can open.
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{GetTokenInformation, OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT, WriteFile};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject};

/// The longest line in either direction, with its end.
const MAX: usize = 8 << 10;
/// How many can be connected at once. A silent one takes only its own line.
const LINES: usize = 4;
/// How long a client may take to say something, and then to fetch its answer.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long an order may take altogether, for the one who gives it.
const LIMIT: Duration = Duration::from_secs(3);
/// The same as `MAX_VOLUME` in the player.
const LOUDEST: i32 = 200;

const NOT_RUNNING: &str = "TermiPlay isn't running. Start it with termi-play.";
const STRANGER: &str = "Another program uses TermiPlay's name on this PC, so nothing was sent.";
const TOO_SLOW: &str = "TermiPlay didn't answer in time.";
const CLOSED: &str = "TermiPlay closed before it answered.";

pub const HELP: &str = "  termi-play play [words or link]   play on, or play what the words or the link find
  termi-play pause                  pause
  termi-play resume                 play on
  termi-play toggle                 pause, or play on
  termi-play next                   next song
  termi-play previous               previous song
  termi-play volume 80|+5|-5        set the volume (0 to 200), or change it
  termi-play seek 1:30|+10|-10      go to a place in the song, or jump by seconds
  termi-play add <words or link>    put a song in the queue
  termi-play status                 show what is playing
  termi-play like                   like the song
  termi-play stop                   stop the music";

/// What a terminal can ask for. The flag of `Volume` and `Seek` (in seconds) says that it is a change from where it is now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order {
    Toggle,
    Play(String),
    Pause,
    Resume,
    Next,
    Previous,
    Volume(i32, bool),
    Seek(f64, bool),
    Add(String),
    Status,
    Like,
    Stop,
}

/// None when it isn't one of these commands; otherwise the order, or a sentence on how the command is used.
pub fn order(args: &[String]) -> Option<Result<Order, String>> {
    let (word, rest) = args.split_first()?;
    let text = rest.iter().flat_map(|a| a.split_whitespace()).collect::<Vec<_>>().join(" ");
    let bare = |o| (rest.is_empty().then_some(o), "");
    let (o, form) = match word.as_str() {
        "play" if text.is_empty() => (Some(Order::Resume), ""),
        "play" => (Some(Order::Play(text)), " and then words or a link"),
        "pause" => bare(Order::Pause),
        "resume" => bare(Order::Resume),
        "toggle" => bare(Order::Toggle),
        "next" => bare(Order::Next),
        "previous" => bare(Order::Previous),
        "volume" => (volume(&text), " 80 (0 to 200), +5 or -5"),
        "seek" => (seek(&text), " 1:30, +10 or -10"),
        "add" => (Some(Order::Add(text)), " and then words or a link"),
        "status" => bare(Order::Status),
        "like" => bare(Order::Like),
        "stop" => bare(Order::Stop),
        _ => return None,
    };
    Some(o.filter(sensible).ok_or_else(|| format!("Use it like this: termi-play {word}{form}.")))
}

/// The number without its sign, whether it is below zero, and whether it had a sign.
fn signed(s: &str) -> (&str, bool, bool) {
    match s.strip_prefix('-') {
        Some(r) => (r, true, true),
        None => s.strip_prefix('+').map_or((s, false, false), |r| (r, false, true)),
    }
}

/// Digits only: `parse` alone would let another sign through.
fn digits(s: &str) -> Option<i32> {
    s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse().ok())?
}

fn volume(s: &str) -> Option<Order> {
    let (n, minus, change) = signed(s);
    let n = digits(n)?;
    Some(Order::Volume(if minus { -n } else { n }, change))
}

fn seek(s: &str) -> Option<Order> {
    let (n, minus, change) = signed(s);
    let parts = n.split(':').map(digits).collect::<Option<Vec<_>>>()?;
    if parts.len() > 3 || parts[1..].iter().any(|p| *p > 59) {
        return None;
    }
    let secs = parts.iter().fold(0.0, |sum, p| sum * 60.0 + f64::from(*p));
    Some(Order::Seek(if minus { -secs } else { secs }, change))
}

/// Whether the player can use it. Asked on both sides, as the pipe may bring anything.
fn sensible(o: &Order) -> bool {
    match o {
        Order::Play(s) | Order::Add(s) => !s.trim().is_empty() && !s.contains(char::is_control),
        Order::Volume(v, change) => (if *change { -LOUDEST } else { 0 }..=LOUDEST).contains(v),
        Order::Seek(s, change) => s.is_finite() && (*change || *s >= 0.0),
        _ => true,
    }
}

/// None when it would be longer than a line may be.
fn line(x: &impl Serialize) -> Option<Vec<u8>> {
    let mut v = serde_json::to_vec(x).ok()?;
    v.push(b'\n');
    (v.len() <= MAX).then_some(v)
}

// ---- who this is ----

struct Handle(HANDLE);

// SAFETY: a handle belongs to the process, not to the thread that made it.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    /// An event that stays set until it is reset.
    fn event() -> Option<Handle> {
        let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        (!h.is_null()).then_some(Handle(h))
    }
    fn is_set(&self, wait: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, wait) == WAIT_OBJECT_0 }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// A text that Windows made, which is then given back.
///
/// SAFETY: `p` ends with a zero and comes from `LocalAlloc`.
unsafe fn taken(p: *mut u16) -> String {
    unsafe {
        let n = (0..).take_while(|i| *p.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        LocalFree(p.cast());
        s
    }
}

/// SAFETY: `sid` is a valid one.
unsafe fn sid_text(sid: PSID) -> Option<String> {
    let mut p = std::ptr::null_mut();
    unsafe { (ConvertSidToStringSidW(sid, &mut p) != 0).then(|| taken(p)) }
}

/// The number Windows knows this user by.
fn me() -> Option<String> {
    let mut h = std::ptr::null_mut();
    // The user and its number, which takes at most 68 bytes. In u64 so that the pointer inside lies right.
    let mut b = [0u64; 16];
    let mut n = 0;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut h) == 0 {
            return None;
        }
        let h = Handle(h);
        if GetTokenInformation(h.0, TokenUser, b.as_mut_ptr().cast(), size_of_val(&b) as u32, &mut n) == 0 {
            return None;
        }
        sid_text((*b.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn pipe(user: &str) -> String {
    format!(r"\\.\pipe\termi-play-{user}")
}

/// Who made the pipe that this is connected to. Only an administrator could put down somebody else here.
fn owner(h: &Handle) -> Option<String> {
    let (mut sid, mut all) = (std::ptr::null_mut(), std::ptr::null_mut());
    let null = std::ptr::null_mut();
    unsafe {
        if GetSecurityInfo(h.0, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &mut sid, null, null.cast(), null.cast(), &mut all) != 0 {
            return None;
        }
        let s = (!sid.is_null()).then(|| sid_text(sid)).flatten();
        LocalFree(all);
        s
    }
}

// ---- one end of the pipe ----

/// Windows reads and writes in the background, so that every wait can end. Boxed, as Windows holds on to where `over` and `text` are.
struct End {
    pipe: Handle,
    done: Handle,
    over: OVERLAPPED,
    /// Windows is still at work on `over` and `text`.
    busy: bool,
    text: [u8; MAX],
    len: usize,
}

// SAFETY: the pointers in `over` are only for Windows, and go wherever the box goes.
unsafe impl Send for End {}

impl End {
    fn new(pipe: Handle) -> Option<Box<End>> {
        Some(Box::new(End { pipe, done: Handle::event()?, over: unsafe { std::mem::zeroed() }, busy: false, text: [0; MAX], len: 0 }))
    }

    /// Begin something. Windows' error number when it can't.
    fn start(&mut self, f: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> Result<(), u32> {
        self.cancel();
        unsafe {
            ResetEvent(self.done.0);
            self.over = OVERLAPPED { hEvent: self.done.0, ..std::mem::zeroed() };
            if f(self.pipe.0, &mut self.over) == 0 && GetLastError() != ERROR_IO_PENDING {
                return Err(GetLastError());
            }
        }
        self.busy = true;
        Ok(())
    }

    /// Read on behind what is there.
    fn read(&mut self) -> bool {
        let (to, room) = (unsafe { self.text.as_mut_ptr().add(self.len) }, (MAX - self.len) as u32);
        self.start(|h, o| unsafe { ReadFile(h, to, room, std::ptr::null_mut(), o) }).is_ok()
    }

    /// `line` is at most `MAX` long.
    fn write(&mut self, line: &[u8]) -> bool {
        self.text[..line.len()].copy_from_slice(line);
        let from = self.text.as_ptr();
        self.start(|h, o| unsafe { WriteFile(h, from, line.len() as u32, std::ptr::null_mut(), o) }).is_ok()
    }

    /// None while it isn't finished; then how many bytes went across, or an error when the other side is gone.
    fn result(&mut self) -> Option<Result<usize, ()>> {
        if !self.busy {
            return None;
        }
        let mut n = 0;
        let ok = unsafe { GetOverlappedResult(self.pipe.0, &self.over, &mut n, 0) } != 0;
        if !ok && unsafe { GetLastError() } == ERROR_IO_INCOMPLETE {
            return None;
        }
        self.busy = false;
        Some(if ok { Ok(n as usize) } else { Err(()) })
    }

    /// Returns only when Windows has let go of the memory.
    fn cancel(&mut self) {
        if std::mem::take(&mut self.busy) {
            unsafe {
                CancelIoEx(self.pipe.0, &self.over);
                GetOverlappedResult(self.pipe.0, &self.over, &mut 0, 1);
            }
        }
    }

    /// The line that was read, once its end is there.
    fn line(&self) -> Option<&[u8]> {
        let all = &self.text[..self.len];
        all.iter().position(|b| *b == b'\n').map(|n| &all[..n])
    }
}

impl Drop for End {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Milliseconds until then, rounded up so that a wait isn't over just before it.
fn left(end: Instant) -> u32 {
    end.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as u32
}

// ---- giving an order ----

/// Ask the TermiPlay that is running. Its answer is for the caller to print. Takes at most 3 seconds.
pub fn send(o: &Order) -> Result<String, String> {
    let user = me().ok_or("Windows didn't say who you are.")?;
    send_to(&pipe(&user), &user, o, LIMIT)
}

fn send_to(name: &str, user: &str, o: &Order, limit: Duration) -> Result<String, String> {
    let end = Instant::now() + limit;
    let order = line(o).ok_or("That is too long.")?;
    let h = connect(name, end)?;
    // Before a word is sent: while TermiPlay isn't running, anybody could have made a pipe of this name.
    if owner(&h).as_deref() != Some(user) {
        return Err(STRANGER.into());
    }
    let mut p = End::new(h).ok_or(CLOSED)?;
    let wait = |p: &mut End, begun: bool| {
        if !begun {
            return Err(CLOSED);
        }
        p.done.is_set(left(end));
        p.result().ok_or(TOO_SLOW)?.map_err(|_| CLOSED)
    };
    let begun = p.write(&order);
    wait(&mut p, begun)?;
    while p.line().is_none() {
        if p.len == MAX {
            return Err(CLOSED.into());
        }
        let begun = p.read();
        p.len += wait(&mut p, begun)?;
    }
    let answer: Result<String, String> = serde_json::from_slice(p.line().unwrap_or_default()).map_err(|_| CLOSED)?;
    // Titles come from the internet, and a terminal obeys control characters.
    let plain = |s: String| s.chars().filter(|c| *c == '\n' || !c.is_control()).collect::<String>();
    answer.map(plain).map_err(plain)
}

fn connect(name: &str, end: Instant) -> Result<Handle, String> {
    let name = wide(name);
    loop {
        // Anonymous: whoever listens can't act as this user.
        let how = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS;
        let h = unsafe { CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, std::ptr::null(), OPEN_EXISTING, how, std::ptr::null_mut()) };
        if h != INVALID_HANDLE_VALUE {
            return Ok(Handle(h));
        }
        match unsafe { GetLastError() } {
            ERROR_FILE_NOT_FOUND => return Err(NOT_RUNNING.into()),
            ERROR_PIPE_BUSY => {}
            _ => return Err(STRANGER.into()),
        }
        let ms = left(end);
        if ms == 0 {
            return Err(TOO_SLOW.into());
        }
        if unsafe { WaitNamedPipeW(name.as_ptr(), ms) } == 0 {
            // It can also fail at once; don't ask again without a pause.
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

// ---- taking orders ----

/// Takes orders until it is dropped.
pub struct Listener {
    stop: Arc<Handle>,
    ended: Receiver<()>,
}

/// None when another TermiPlay of this user listens already, or Windows doesn't offer it; the player works without.
///
/// `f` is called on the listener's thread, one order at a time. It should answer within 2 seconds, or the one who asked has given up. Its answer is shown in the terminal: for `Status` the song, artist, place, length, paused or playing, and volume, and never anything of logins, playlists or settings.
pub fn listen(f: impl Fn(Order) -> String + Send + 'static) -> Option<Listener> {
    listen_on(&pipe(&me()?), f)
}

fn listen_on(name: &str, f: impl Fn(Order) -> String + Send + 'static) -> Option<Listener> {
    // All of them now and none later, so that no other program can add one of its own.
    let ends = open(name)?;
    let stop = Arc::new(Handle::event()?);
    let (end, ended) = channel();
    let s = stop.clone();
    std::thread::Builder::new()
        .name("remote".into())
        .stack_size(256 << 10)
        .spawn(move || {
            serve(ends.into_iter().map(Line::new).collect(), &s, f);
            let _ = end.send(());
        })
        .ok()?;
    Some(Listener { stop, ended })
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe { SetEvent(self.stop.0) };
        // Not for ever: `f` may be waiting for the very thread that is here.
        let _ = self.ended.recv_timeout(Duration::from_millis(900));
    }
}

/// Every line of a pipe that is only for this user. None when the name is taken.
fn open(name: &str) -> Option<Vec<Box<End>>> {
    let user = me()?;
    // Owned by the user even when run as administrator, as `send` looks at that. The last part keeps out programs that run with low rights, such as a web page's.
    let rules = wide(&format!("O:{user}D:P(A;;GA;;;{user})S:(ML;;NWNR;;;ME)"));
    let mut d = std::ptr::null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(rules.as_ptr(), SDDL_REVISION_1, &mut d, std::ptr::null_mut()) } == 0 {
        return None;
    }
    let who = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d, bInheritHandle: 0 };
    let name = wide(name);
    let ends = (0..LINES)
        .map(|i| {
            let first = if i == 0 { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
            let kind = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            let h = unsafe { CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first, kind, LINES as u32, MAX as u32, MAX as u32, 0, &who) };
            if h == INVALID_HANDLE_VALUE { None } else { End::new(Handle(h)) }
        })
        .collect();
    unsafe { LocalFree(d) };
    ends
}

#[derive(Clone, Copy)]
enum At {
    /// Nobody is connected.
    Free,
    Hearing,
    Answering,
    /// The answer is out. Hanging up now would take it away unread, so the client goes first.
    Leaving,
}

/// One of the lines, and how far its client is.
struct Line {
    end: Box<End>,
    at: At,
    /// When to hang up.
    until: Option<Instant>,
}

impl Line {
    fn new(end: Box<End>) -> Line {
        let mut l = Line { end, at: At::Free, until: None };
        l.free();
        l
    }

    /// Wait for a client.
    fn free(&mut self) {
        (self.at, self.until) = (At::Free, None);
        match self.end.start(|h, o| unsafe { ConnectNamedPipe(h, o) }) {
            Ok(()) => {}
            // It was faster.
            Err(ERROR_PIPE_CONNECTED) => self.hear(),
            // Came and went, or Windows is short of something: try again in a moment.
            Err(_) => self.until = Some(Instant::now() + Duration::from_millis(100)),
        }
    }

    fn hear(&mut self) {
        self.end.len = 0;
        self.go(At::Hearing, End::read);
    }

    fn hang_up(&mut self) {
        self.end.cancel();
        unsafe { DisconnectNamedPipe(self.end.pipe.0) };
        self.free();
    }

    /// The next part of the talk, with new time for it.
    fn go(&mut self, at: At, begin: impl FnOnce(&mut End) -> bool) {
        (self.at, self.until) = (at, Some(Instant::now() + PATIENCE));
        if !begin(&mut self.end) {
            self.hang_up();
        }
    }

    /// Take the line as far as it goes without waiting.
    fn step(&mut self, f: &impl Fn(Order) -> String) {
        let late = self.until.is_some_and(|u| Instant::now() >= u);
        match (self.end.result(), self.at) {
            (None, _) if !late => {}
            (Some(Ok(_)), At::Free) => self.hear(),
            (Some(Ok(n)), At::Hearing) => {
                self.end.len += n;
                if let Some(l) = self.end.line() {
                    let a = answer(l, f);
                    self.go(At::Answering, |e| e.write(&a));
                } else if late || self.end.len == MAX || !self.end.read() {
                    self.hang_up();
                }
            }
            (Some(Ok(_)), At::Answering) => {
                self.end.len = 0;
                self.go(At::Leaving, End::read);
            }
            _ => self.hang_up(),
        }
    }
}

fn answer(order: &[u8], f: &impl Fn(Order) -> String) -> Vec<u8> {
    let mut a = match serde_json::from_slice(order) {
        Ok(o) if sensible(&o) => Ok(f(o)),
        _ => Err("The TermiPlay that is running doesn't know this command. If you just updated it, start it again.".to_string()),
    };
    loop {
        if let Some(l) = line(&a) {
            return l;
        }
        let (Ok(s) | Err(s)) = &mut a;
        s.truncate(s.floor_char_boundary(s.len().min(MAX) * 3 / 4));
    }
}

/// Look after every line until `stop` is set.
fn serve(mut lines: Vec<Line>, stop: &Handle, f: impl Fn(Order) -> String) {
    loop {
        let wait = lines.iter().filter_map(|l| l.until).min().map_or(INFINITE, left);
        let all: Vec<HANDLE> = std::iter::once(stop.0).chain(lines.iter().map(|l| l.end.done.0)).collect();
        unsafe { WaitForMultipleObjects(all.len() as u32, all.as_ptr(), 0, wait) };
        for l in &mut lines {
            if stop.is_set(0) {
                return;
            }
            l.step(&f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::sync::Mutex;
    use std::thread::sleep;

    /// Never the real name, so a TermiPlay that is running isn't touched.
    fn name(tag: &str) -> String {
        format!(r"\\.\pipe\termi-play-test-{}-{tag}", std::process::id())
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn ask(name: &str, o: &Order) -> Result<String, String> {
        send_to(name, &me().unwrap(), o, LIMIT)
    }

    /// A listener that remembers what it was asked.
    fn recorder(name: &str) -> (Listener, Arc<Mutex<Vec<Order>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let l = listen_on(name, move |o| {
            h.lock().unwrap().push(o);
            "yes".into()
        });
        (l.unwrap(), heard)
    }

    /// A client that keeps to no rules.
    fn raw(name: &str) -> File {
        for _ in 0..100 {
            match OpenOptions::new().read(true).write(true).open(name) {
                Ok(f) => return f,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => sleep(ms(20)),
                Err(e) => panic!("{e}"),
            }
        }
        panic!("always busy");
    }

    fn told(s: &str) -> Option<Result<Order, String>> {
        order(&s.split(' ').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn every_command_is_understood() {
        for (s, o) in [
            ("play", Order::Resume),
            ("play never gonna", Order::Play("never gonna".into())),
            ("play https://youtu.be/dQw4w9WgXcQ?t=1", Order::Play("https://youtu.be/dQw4w9WgXcQ?t=1".into())),
            ("pause", Order::Pause),
            ("resume", Order::Resume),
            ("toggle", Order::Toggle),
            ("next", Order::Next),
            ("previous", Order::Previous),
            ("volume 80", Order::Volume(80, false)),
            ("volume 0", Order::Volume(0, false)),
            ("volume 200", Order::Volume(200, false)),
            ("volume +5", Order::Volume(5, true)),
            ("volume -5", Order::Volume(-5, true)),
            ("seek 1:30", Order::Seek(90.0, false)),
            ("seek 90", Order::Seek(90.0, false)),
            ("seek 0", Order::Seek(0.0, false)),
            ("seek 1:02:03", Order::Seek(3723.0, false)),
            ("seek +10", Order::Seek(10.0, true)),
            ("seek -10", Order::Seek(-10.0, true)),
            ("seek -1:30", Order::Seek(-90.0, true)),
            ("add löve  song", Order::Add("löve song".into())),
            ("status", Order::Status),
            ("like", Order::Like),
            ("stop", Order::Stop),
        ] {
            assert_eq!(told(s), Some(Ok(o)), "{s}");
            assert!(HELP.contains(s.split(' ').next().unwrap()), "{s}");
        }
    }

    #[test]
    fn wrong_forms_get_a_sentence() {
        for s in [
            "pause now", "resume 1", "toggle x", "next 2", "previous 2", "status all", "like it", "stop it", "add", "add  ", "add \u{1b}[2J", "play \u{7}", "volume", "volume loud", "volume 201", "volume -201", "volume +-5", "volume --5",
            "volume 5 5", "volume +", "volume 99999999999", "volume 5.5", "seek", "seek x", "seek 1:", "seek :30", "seek 1:75", "seek 1:60:00", "seek 1:2:3:4", "seek +-10", "seek 1:+3", "seek ++3", "seek 1 2", "seek nan", "seek 99999999999",
        ] {
            let e = told(s).unwrap_or_else(|| panic!("{s}")).expect_err(s);
            assert!(e.ends_with('.') && e.contains("termi-play "), "{e}");
        }
    }

    #[test]
    fn other_words_are_left_alone() {
        assert_eq!(order(&[]), None);
        for s in ["update", "setup", "uninstall", "--version", "-V", "--help", "-h", "help", "", "Play", "volumes", "--status"] {
            assert_eq!(told(s), None, "{s}");
        }
    }

    #[test]
    fn orders_and_answers_cross() {
        let n = name("trip");
        let _l = listen_on(&n, |o| format!("{o:?} ünd\nmore")).unwrap();
        for o in [
            Order::Toggle, Order::Play("a \"b\" \\ 日本".into()), Order::Pause, Order::Resume, Order::Next, Order::Previous, Order::Volume(-5, true), Order::Seek(90.5, false), Order::Add("x".into()), Order::Status, Order::Like, Order::Stop,
        ] {
            assert_eq!(ask(&n, &o), Ok(format!("{o:?} ünd\nmore")));
        }
    }

    #[test]
    fn many_ask_at_once() {
        let n = name("many");
        let _l = listen_on(&n, |o| {
            sleep(ms(50));
            format!("{o:?}")
        })
        .unwrap();
        // Two, and more than there are lines.
        for count in [2, LINES * 3] {
            std::thread::scope(|s| {
                for i in 0..count {
                    let n = &n;
                    s.spawn(move || {
                        let o = Order::Add(format!("song {i}"));
                        assert_eq!(ask(n, &o), Ok(format!("{o:?}")));
                    });
                }
            });
        }
    }

    #[test]
    fn a_silent_client_is_dropped_and_blocks_nobody() {
        let n = name("silent");
        let (_l, heard) = recorder(&n);
        let t = Instant::now();
        let mut quiet = raw(&n);
        assert_eq!(ask(&n, &Order::Next), Ok("yes".into()));
        assert!(t.elapsed() < ms(1000), "{:?}", t.elapsed());
        assert!(matches!(quiet.read(&mut [0; 8]), Err(_) | Ok(0)));
        assert!((ms(1900)..ms(2900)).contains(&t.elapsed()), "{:?}", t.elapsed());
        // Even on every line at once, they only last their two seconds.
        let _all: Vec<File> = (0..LINES).map(|_| raw(&n)).collect();
        assert_eq!(ask(&n, &Order::Next), Ok("yes".into()));
        assert_eq!(heard.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_slow_writer_gets_no_extra_time() {
        let n = name("drip");
        let (_l, heard) = recorder(&n);
        let (mut f, t) = (raw(&n), Instant::now());
        while f.write_all(b" ").is_ok() {
            assert!(t.elapsed() < ms(3500));
            sleep(ms(50));
        }
        assert!(t.elapsed() > ms(1800));
        assert!(heard.lock().unwrap().is_empty());
    }

    #[test]
    fn an_endless_line_is_cut_off() {
        let n = name("big");
        let (_l, heard) = recorder(&n);
        let (mut f, t) = (raw(&n), Instant::now());
        let mut sent = 0;
        while f.write_all(&[b'['; 1000]).is_ok() {
            sent += 1000;
            assert!(sent < 100_000);
        }
        assert!(t.elapsed() < ms(1500), "{:?}", t.elapsed());
        assert_eq!(ask(&n, &Order::Like), Ok("yes".into()));
        assert_eq!(*heard.lock().unwrap(), [Order::Like]);
    }

    #[test]
    fn nonsense_is_refused() {
        let n = name("junk");
        let (_l, heard) = recorder(&n);
        let deep = "[".repeat(5000);
        for junk in [
            &b"hello"[..], b"", b"\0\xff\xfe", b"{}", b"\"Fly\"", b"{\"Play\":5}", b"{\"Play\":\"\"}", b"{\"Play\":\"a\\u001b[2J\"}", b"{\"Volume\":[999,false]}", b"{\"Volume\":[-5,false]}", b"{\"Volume\":[-2147483648,true]}",
            b"{\"Seek\":[1e999,false]}", b"{\"Seek\":[-1,false]}", b"\"Next\"\"Next\"", deep.as_bytes(),
        ] {
            let mut f = raw(&n);
            f.write_all(&[junk, b"\n"].concat()).unwrap();
            let mut b = [0; 1000];
            let got = f.read(&mut b).unwrap();
            assert!(b[..got].starts_with(b"{\"Err\":"), "{junk:?}");
        }
        assert!(heard.lock().unwrap().is_empty());
        assert_eq!(ask(&n, &Order::Like), Ok("yes".into()));
    }

    #[test]
    fn clients_that_leave_early_do_no_harm() {
        let n = name("early");
        let (_l, heard) = recorder(&n);
        for i in 0..LINES * 5 {
            let mut f = raw(&n);
            if i % 2 == 0 {
                f.write_all(b"\"Next\"\n").unwrap();
            }
        }
        // This one never fetches its answer.
        let mut rude = raw(&n);
        rude.write_all(b"\"Next\"\n").unwrap();
        assert_eq!(ask(&n, &Order::Like), Ok("yes".into()));
        assert!(heard.lock().unwrap().contains(&Order::Like));
    }

    #[test]
    fn nobody_there() {
        let t = Instant::now();
        assert_eq!(ask(&name("none"), &Order::Next), Err(NOT_RUNNING.into()));
        assert!(t.elapsed() < ms(500));
    }

    #[test]
    fn only_one_listens() {
        let n = name("one");
        let (_l, heard) = recorder(&n);
        assert!(listen_on(&n, |_| "no".into()).is_none());
        assert_eq!(ask(&n, &Order::Next), Ok("yes".into()));
        assert_eq!(heard.lock().unwrap().len(), 1);
    }

    #[test]
    fn it_ends_at_once_and_starts_again() {
        let n = name("again");
        for i in 0..20 {
            let (l, _) = recorder(&n);
            let _quiet = (i % 2 == 0).then(|| raw(&n));
            assert_eq!(ask(&n, &Order::Next), Ok("yes".into()));
            let t = Instant::now();
            drop(l);
            assert!(t.elapsed() < ms(300), "{:?}", t.elapsed());
            assert_eq!(ask(&n, &Order::Next), Err(NOT_RUNNING.into()));
        }
    }

    #[test]
    fn a_player_that_hangs_holds_up_nobody() {
        let n = name("hang");
        let l = listen_on(&n, |_| {
            sleep(ms(2500));
            String::new()
        })
        .unwrap();
        let t = Instant::now();
        let e = send_to(&n, &me().unwrap(), &Order::Next, ms(300)).unwrap_err();
        assert!(e.contains("in time") && t.elapsed() < ms(800), "{e}");
        let t = Instant::now();
        drop(l);
        assert!(t.elapsed() < ms(1500), "{:?}", t.elapsed());
    }

    #[test]
    fn nothing_is_sent_to_somebody_elses_pipe() {
        let n = name("other");
        let (_l, heard) = recorder(&n);
        // The same check the other way round: this user isn't the expected one.
        assert_eq!(send_to(&n, "S-1-5-18", &Order::Next, LIMIT), Err(STRANGER.into()));
        sleep(ms(100));
        assert!(heard.lock().unwrap().is_empty());
    }

    #[test]
    fn only_this_user_is_on_the_list() {
        use windows_sys::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
        use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION};
        use std::os::windows::io::AsRawHandle;
        let n = name("list");
        let _l = recorder(&n);
        let f = raw(&n);
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        let null = std::ptr::null_mut;
        let (mut d, mut s) = (std::ptr::null_mut(), std::ptr::null_mut());
        // Windows shortens well-known accounts, such as the built-in administrator to LA. Written by the same rules, both sides look alike.
        let me = me().unwrap();
        let short = unsafe {
            let (mut d, mut s) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_ne!(ConvertStringSecurityDescriptorToSecurityDescriptorW(wide(&format!("O:{me}")).as_ptr(), SDDL_REVISION_1, &mut d, std::ptr::null_mut()), 0);
            assert_ne!(ConvertSecurityDescriptorToStringSecurityDescriptorW(d, SDDL_REVISION_1, OWNER_SECURITY_INFORMATION, &mut s, std::ptr::null_mut()), 0);
            LocalFree(d);
            taken(s)
        };
        let me = short.strip_prefix("O:").unwrap();
        let text = unsafe {
            assert_eq!(GetSecurityInfo(f.as_raw_handle(), SE_KERNEL_OBJECT, what, null(), null(), std::ptr::null_mut(), std::ptr::null_mut(), &mut d), 0);
            assert_ne!(ConvertSecurityDescriptorToStringSecurityDescriptorW(d, SDDL_REVISION_1, what, &mut s, std::ptr::null_mut()), 0);
            LocalFree(d);
            taken(s)
        };
        assert!(text.starts_with(&format!("O:{me}")), "{text}");
        assert!(text.contains(&format!("D:P(A;;FA;;;{me})S:")) && text.contains("(ML;;NWNR;;;ME)"), "{text}");
        assert_eq!(text.matches("(A;").count(), 1, "{text}");
    }

    #[test]
    fn other_computers_are_refused() {
        let n = name("far");
        let (_l, heard) = recorder(&n);
        let far = n.replacen(r"\\.\", r"\\localhost\", 1);
        if let Ok(mut f) = OpenOptions::new().read(true).write(true).open(far) {
            let _ = f.write_all(b"\"Next\"\n");
            assert!(matches!(f.read(&mut [0; 8]), Err(_) | Ok(0)));
        }
        assert!(heard.lock().unwrap().is_empty());
    }

    #[test]
    fn lines_stay_short_and_answers_harmless() {
        let n = name("long");
        let _l = listen_on(&n, |_| format!("\u{1b}[2J{}", "é\"".repeat(MAX))).unwrap();
        let a = ask(&n, &Order::Status).unwrap();
        assert!(a.starts_with("[2Jé\"") && a.len() > MAX / 4 && a.len() < MAX, "{}", a.len());
        assert!(ask(&n, &Order::Play("x".repeat(MAX))).unwrap_err().contains("too long"));
    }

    #[test]
    fn the_real_name_is_the_users_own() {
        let user = me().unwrap();
        assert!(user.starts_with("S-1-") && pipe(&user) == format!(r"\\.\pipe\termi-play-{user}"));
    }
}
