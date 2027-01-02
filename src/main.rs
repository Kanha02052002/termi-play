//! TermiPlay: Spotify and YouTube in one small terminal player.
mod apple;
mod audio;
mod bring;
mod browser;
mod buds;
mod dsp;
mod energy;
mod engine;
mod even;
mod explore;
mod focus;
mod history;
mod hearing;
mod karaoke;
mod keep;
mod limiter;
mod link;
mod local;
mod lyrics;
mod media;
mod mix;
mod model;
mod mood;
mod net;
mod playlist;
mod podcast;
mod practice;
mod queue;
mod recycle;
mod remote;
mod repair;
mod save;
mod scrobble;
mod skip;
mod smart;
mod spatial;
mod spotify;
mod store;
mod stream;
mod tab;
mod together;
mod tube;
mod ui;
mod update;
mod win;
mod follow;
mod youtube;

use crossterm::event::{self, Event as Input, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use engine::{Engine, News, Opened};
use model::{List, Service, Track};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::{Library, Session, Settings};
use ui::app::{Account, Act, App, Cmd, Event, Key, ListId};
use ui::paint::Painter;
use ui::pic::Pictures;
use youtube::Login;

/// Everything that can wake the main loop.
pub enum Msg {
    Input(Input),
    App(Event),
    /// News from the work with this number; from work that was stopped it is no news.
    Work(u64, Event),
    Opened(u64, Opened),
    Broke(u64, String, bool),
    /// Spotify is connected, with the number of the sign-in it belongs to.
    Spotify(u64, librespot_core::Session, String),
    /// A media key, or a button on Windows' own panel.
    Press(media::Press),
    /// What a sign-in found out. Signing out stops it, and then nothing of it counts any more.
    Signing(Arc<AtomicBool>, Box<Msg>),
    /// Where the YouTube login comes from, now that there is one.
    YouTube(Login),
    Cookies(Arc<youtube::Cookies>),
    Cover(Track, ui::pic::Small),
    /// What another terminal asks for, and where the answer goes.
    Order(remote::Order, Sender<String>),
}

const HELP: &str = "TermiPlay: Spotify and YouTube in one small terminal player

  termi-play              open the player
  termi-play update       get the newest termi-play and yt-dlp
  termi-play uninstall    remove it from this PC
  termi-play --version    show the version
  termi-play --help       show this help

Inside, press ? for every key.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(o) = remote::order(&args) {
        match o.and_then(|o| remote::send(&o)) {
            Ok(answer) => return println!("{answer}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }
    let code = match args.first().map(String::as_str) {
        None => run(),
        Some("--version" | "-V") => {
            println!("TermiPlay {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") => {
            println!("{HELP}\n\nWhile TermiPlay is open, from any other terminal:\n\n{}", remote::HELP);
            Ok(())
        }
        Some("update") => update::update(),
        Some("setup") => update::setup(),
        Some("uninstall") => uninstall(),
        Some(a) => Err(format!("Unknown option: {a}\n\n{HELP}")),
    };
    if let Err(e) = code {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// The installer knows what it put where, so it also takes it away.
fn uninstall() -> Result<(), String> {
    let script = store::tools_dir().join("install.ps1");
    if !script.is_file() {
        return Err("TermiPlay wasn't installed with its installer. Delete this program's file to remove it.".into());
    }
    spotify::forget();
    let mut c = std::process::Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script).arg("-Uninstall").arg("-Wait").arg(std::process::id().to_string());
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The terminal as it was, put back when this is dropped or the program crashes.
struct Terminal;

const ON: &str = "\x1b[?1049h\x1b[?25l\x1b[2J";
const OFF: &str = "\x1b[0m\x1b[?25h\x1b[?1049l";

fn restore_terminal() {
    let _ = crossterm::execute!(std::io::stdout(), event::DisableMouseCapture);
    print!("{OFF}{}", tab::RESET);
    let _ = std::io::stdout().flush();
    let _ = crossterm::terminal::disable_raw_mode();
}

impl Drop for Terminal {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// Ask the terminal whether it shows pictures, and how large a cell is in dots.
fn pictures() -> Option<(usize, usize)> {
    print!("\x1b[16t\x1b[c");
    std::io::stdout().flush().ok()?;
    let (mut said, end) = (String::new(), Instant::now() + Duration::from_millis(600));
    while Instant::now() < end && !said.ends_with('c') {
        if event::poll(Duration::from_millis(50)).ok()? {
            if let Input::Key(k) = event::read().ok()? {
                if let (KeyCode::Char(c), true) = (k.code, k.kind != KeyEventKind::Release) {
                    said.push(c);
                }
            }
        }
    }
    let after = |sign: &str| said.split_once(sign).map(|s| s.1.to_string());
    let kinds = after("?")?;
    if !kinds.trim_end_matches('c').split(';').any(|k| k == "4") {
        return None;
    }
    let size = after("6;").filter(|s| s.contains('t')).and_then(|s| {
        let mut n = s.split('t').next()?.split(';').map(|n| n.parse::<usize>().ok());
        let (h, w) = (n.next()??, n.next()??);
        ((4..=64).contains(&w) && (8..=128).contains(&h)).then_some((w, h))
    });
    Some(size.unwrap_or((10, 20)))
}

/// How large the window really shows a cell of `w` by `h` of them. The window belongs to the terminal, so this leaves room for its edges, its scroll bar and its tabs.
#[cfg(windows)]
fn real_cell(w: usize, h: usize) -> Option<(f32, f32)> {
    use windows_sys::Win32::System::Console::GetConsoleWindow;
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor, GetClientRect};
    // SAFETY: only asks about a window; a window that is gone gives zero.
    let (wide, high, scale) = unsafe {
        let was = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let window = GetAncestor(GetConsoleWindow(), GA_ROOTOWNER);
        let mut r = std::mem::zeroed();
        let ok = !window.is_null() && GetClientRect(window, &mut r) != 0;
        let scale = GetDpiForWindow(window) as f32 / 96.0;
        SetThreadDpiAwarenessContext(was);
        if !ok || scale == 0.0 {
            return None;
        }
        (r.right as f32, r.bottom as f32, scale)
    };
    let size = ((wide - 32.0 * scale) / w as f32, (high - 56.0 * scale) / h as f32);
    (size.0 > 3.0 && size.1 > 6.0).then(|| (size.0.round(), size.1.round()))
}

#[cfg(not(windows))]
fn real_cell(_: usize, _: usize) -> Option<(f32, f32)> {
    None
}

fn run() -> Result<(), String> {
    use std::io::IsTerminal;
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err("Run TermiPlay in a terminal window.".into());
    }
    update::sweep();
    let mut set: Settings = store::load("config.json");
    // 200 used to be far quieter; nobody should be surprised by it.
    if !std::mem::replace(&mut set.cubed, true) {
        set.volume = set.volume.min(100);
    }
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
    let mut app = App::new(set, store::load::<Library>("library.json"), seed);
    app.own = store::load("playlists.json");
    app.smart_load();
    app.show_own();
    app.clock = seconds();
    app.history = store::load("history.json");
    app.show_history();
    app.downloads = store::load("downloads.json");
    app.artists = ui::app::follow::Artists::new(store::load(follow::FILE));
    app.artists.zone = win::zone();
    app.music = Arc::new(store::load("music.json"));
    app.linked = [Service::Spotify, Service::YouTube].map(link::linked);
    app.offline_start(keep::load());
    (app.apple.can, app.apple.kept) = (apple::ready(), apple::has_login());
    app.pods.book = podcast::load();
    app.restore(store::load::<Session>("session.json"));
    let mut rounds = focus::Keeper::new(store::data_dir());
    if let Some(r) = rounds.last(seconds()) {
        app.focus_go_on(r);
    }
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        app.theme = ui::theme::find("Terminal");
        app.ambient.never = true;
    }

    // Windows Terminal always understands these codes; the older console window has to be told.
    if !crossterm::ansi_support::supports_ansi() {
        return Err("This window can't show TermiPlay. Open it in Windows Terminal.".into());
    }
    crossterm::terminal::enable_raw_mode().map_err(|e| e.to_string())?;
    let _back = Terminal;
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        // First of all: writing to a window that is gone can fail.
        mood::mark::all().fell();
        restore_terminal();
        // Only the place: the message could hold something that was typed.
        store::log(&format!("crash at {}", p.location().map_or(String::new(), |l| l.to_string())));
        before(p);
    }));
    let cell = pictures();
    print!("{ON}");
    crossterm::execute!(std::io::stdout(), event::EnableMouseCapture).map_err(|e| e.to_string())?;

    let (tx, rx) = channel();
    let keys = tx.clone();
    std::thread::spawn(move || {
        while let Ok(e) = event::read() {
            if keys.send(Msg::Input(e)).is_err() {
                return;
            }
        }
    });
    let mut main = Main::new(app, tx, cell, rounds);
    mood::all().load();
    main.app.tastes = mood::all().clone();
    mood::mark::all().open(&store::data_dir());
    main.engine.out.energy().heed(mood::mark::all());
    main.engine.out.energy().load();
    main.engine.out.even().load();
    main.engine.out.energy().level(&main.engine.out.even());
    if !youtube::has_tool() {
        main.app.warn(youtube::MISSING);
    }
    if let Some(f) = store::held() {
        main.app.warn(format!("{f} couldn't be read, so changes to it aren't kept. Start TermiPlay again."));
    }
    if store::DAMAGED.load(std::sync::atomic::Ordering::Relaxed) {
        main.app.warn(format!("A file was damaged. It was kept as \"damaged\" in {}.", store::data_dir().display()));
    }
    if let Some(f) = store::strange() {
        main.app.warn(format!("{f} has songs of a service that this TermiPlay doesn't know. They are left out, and a copy is kept before the file changes."));
    }
    std::thread::spawn(browser::sweep);
    main.app.dots = main.pictures.cell.0;
    main.app.hear.desk = main.engine.out.desk();
    main.command(Cmd::Hearing);
    main.command(Cmd::Even);
    main.command(Cmd::Habits);
    let keys = Mutex::new(main.tx.clone());
    main.panel = media::Panel::new(move |p| {
        let _ = keys.lock().unwrap().send(Msg::Press(p));
    });
    let orders = Mutex::new(main.tx.clone());
    let _remote = remote::listen(move |o| {
        let (tx, rx) = channel();
        let _ = orders.lock().unwrap().send(Msg::Order(o, tx));
        rx.recv_timeout(Duration::from_millis(900)).unwrap_or_else(|_| "TermiPlay is busy. Try again.".into())
    });
    main.hello();
    main.forever(rx);
    mood::mark::all().close();
    main.save_session(true);
    follow::keep(main.app.follow_close());
    if let Some(b) = main.app.pod_last() {
        let _ = podcast::keep(b);
    }
    main.engine.out.energy().save();
    main.engine.out.even().save();
    if let Some(o) = main.app.offline_last() {
        keep::work(o, std::path::Path::new(""));
    }
    mood::all().save();
    main.app.smart_keep(true);
    Ok(())
}

/// Notes in the log which step of the loop held up the screen. No names or titles, only the step and how long.
struct Pace {
    from: Instant,
    limit: Duration,
    left: u32,
}

impl Pace {
    fn new() -> Pace {
        let limit = std::env::var("TERMI_PLAY_PACE").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
        Pace { from: Instant::now(), limit: Duration::from_millis(limit), left: 400 }
    }
    fn step(&mut self, name: &str) {
        let took = self.from.elapsed();
        if took >= self.limit && self.left > 0 {
            self.left -= 1;
            store::log(&format!("slow: {name} {} ms", took.as_millis()));
        }
        self.from = Instant::now();
    }
}

/// When to draw again, after a frame was drawn now.
///
/// A key or the mouse draws before the next frame is due. That mustn't move the next frame: each movement would push it further away, and the animation would stand still until then.
fn next_frame(due: Instant, now: Instant, step: Duration) -> Instant {
    if due > now {
        due.min(now + step)
    } else if due + step > now {
        due + step
    } else {
        now + step
    }
}

/// A mouse can report a thousand movements a second; the terminal needn't show more than this many pictures of them.
const CLOSEST: Duration = Duration::from_millis(12);

/// So much text at once is a long paste, which the terminal types in letter by letter.
const FLOOD: usize = 1000;
/// Text of a paste that is kept. What comes after it is still taken in, or it would act as keys or become a search.
const MAX_PASTE: usize = 500_000;

/// The text that one key types, as a paste has it.
fn typed_text(m: &Msg) -> Option<char> {
    let Msg::Input(Input::Key(k)) = m else { return None };
    match key_of(*k)? {
        Key::Char(c) => Some(c),
        Key::Enter | Key::Tab => Some(' '),
        _ => None,
    }
}

/// Everything that is waiting, and the whole of a paste. Pasted text arrives as very fast typing, and in pieces its letters would act as keys.
/// Hundreds of dropped files or thousands of links are one text too; cut in two, its rest would look like a search. A long one becomes one `Paste`, since single keys would take a hundred times the memory.
fn gather(first: Option<Msg>, rx: &Receiver<Msg>) -> Vec<Msg> {
    let (mut batch, mut text, mut letters, mut latest) = (Vec::new(), None::<(String, usize)>, 0, Instant::now());
    let mut next = first;
    loop {
        // Letting a key go says nothing, and a long paste has as many of those as letters.
        if let Some(m) = next.take().or_else(|| rx.try_recv().ok()) {
            if matches!(&m, Msg::Input(Input::Key(k)) if k.kind == KeyEventKind::Release) {
                continue;
            }
            let c = typed_text(&m);
            if c.is_some_and(|c| c != ' ') || matches!(&m, Msg::Input(Input::Key(k)) if k.code == KeyCode::Char(' ')) {
                (letters, latest) = (letters + 1, Instant::now());
            }
            match (c, &mut text) {
                (Some(c), Some((t, n))) => {
                    if *n < MAX_PASTE {
                        t.push(c);
                        *n += 1;
                    }
                }
                _ => batch.push(m),
            }
            if letters >= FLOOD && text.is_none() {
                let t: String = batch.iter().filter_map(typed_text).collect();
                batch.retain(|m| typed_text(m).is_none());
                let n = t.chars().count();
                text = Some((t, n));
            }
            continue;
        }
        // A busy PC may pause in a long text; in a short one that would hold up typing.
        let pause = Duration::from_millis(if text.is_some() { 300 } else if letters > 1 { 15 } else { 4 });
        if letters == 0 || latest.elapsed() >= pause.max(Duration::from_millis(16)) {
            break;
        }
        match rx.recv_timeout(pause) {
            Ok(m) => next = Some(m),
            Err(_) => break,
        }
    }
    batch.extend(text.map(|(t, _)| Msg::Input(Input::Paste(t))));
    batch
}

/// The rest of a long paste may still come after a longer pause. For a moment after it, text that comes in one go is neither keys nor a search.
/// Somebody who types sends a letter or two at a time. That counts, and it doesn't make the moment longer.
fn after_flood(flood: Option<Instant>, now: Instant, typed: &mut Vec<Key>) -> Option<Instant> {
    let since = flood.filter(|f| now.saturating_duration_since(*f) < Duration::from_secs(1))?;
    if typed.iter().filter(|k| matches!(k, Key::Char(_))).count() <= 3 {
        return Some(since);
    }
    typed.retain(|k| !matches!(k, Key::Char(_) | Key::Enter | Key::Tab));
    Some(now)
}

struct Main {
    /// When the last long paste ended.
    flood: Option<Instant>,
    app: App,
    engine: Engine,
    tx: Sender<Msg>,
    pictures: Pictures,
    pics: bool,
    /// The YouTube login in use, kept in memory only.
    login: Arc<Mutex<Option<Arc<youtube::Cookies>>>>,
    /// Number of the newest Spotify sign-in, and a flag that gives it up.
    spotify_try: (u64, Arc<AtomicBool>),
    /// Gives up the YouTube sign-in under way.
    youtube_try: Arc<AtomicBool>,
    /// The same for Apple Music.
    apple_try: Arc<AtomicBool>,
    /// Stops the work on a playlist.
    work: Arc<AtomicBool>,
    work_number: u64,
    link_try: Arc<AtomicBool>,
    panel: Option<media::Panel>,
    /// What a mouse drag started on.
    drag: Option<(Act, usize, usize)>,
    hits: Option<ui::paint::Screen>,
    saved: Instant,
    /// When the loudness of songs was last saved.
    measured: Instant,
    /// Saves songs; there is none until the first one is wanted.
    saver: Option<Arc<save::Saver>>,
    /// Songs whose lyrics are looked up before they are saved.
    words: Option<Sender<(u64, Track, String, save::Saving)>>,
    stopped: Arc<Mutex<std::collections::HashSet<u64>>>,
    /// Ends the look through the music folders.
    scan: Arc<AtomicBool>,
    /// Settings, library and playlists as they are on the disk.
    kept: (store::Settings, store::Library, playlist::Playlists),
    /// The list of saved songs as it is on the disk.
    got: Vec<(Track, std::path::PathBuf)>,
    /// The session is being written.
    writer: Option<std::thread::JoinHandle<bool>>,
    /// What was written last.
    written: Option<Session>,
    /// The settings couldn't be saved, and that was said.
    unkept: bool,
    /// The room in which others listen along.
    desk: together::Desk,
    /// Keeps the round of work that runs in this window.
    rounds: focus::Keeper,
    /// Sends what was played.
    scrobble: scrobble::Desk,
    /// Looks after the headphones.
    buds: Option<buds::link::Desk>,
}

fn seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn key_of(k: event::KeyEvent) -> Option<Key> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    Some(match k.code {
        // Ctrl and alt together are AltGr, which types characters.
        KeyCode::Char(c) if ctrl && !alt => Key::Ctrl(c.to_ascii_lowercase()),
        KeyCode::Char(_) if alt && !ctrl => return None,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Delete => Key::Delete,
        KeyCode::Backspace => Key::Backspace,
        _ => return None,
    })
}

impl Main {
    fn new(app: App, tx: Sender<Msg>, cell: Option<(usize, usize)>, rounds: focus::Keeper) -> Main {
        let kept = (app.set.clone(), app.library.clone(), app.own.clone());
        Main {
            kept,
            got: app.downloads.clone(),
            writer: None,
            unkept: false,
            desk: Default::default(),
            engine: Engine::new(tx.clone(), app.set.equalizer.clone(), app.set.surround.clone(), app.set.volume),
            app,
            tx,
            pictures: Pictures::new(cell.unwrap_or((10, 20))),
            pics: cell.is_some(),
            login: Arc::default(),
            spotify_try: (0, Arc::default()),
            youtube_try: Arc::default(),
            apple_try: Arc::default(),
            drag: None,
            work: Arc::default(),
            work_number: 0,
            link_try: Arc::default(),
            panel: None,
            hits: None,
            saved: Instant::now(),
            measured: Instant::now(),
            saver: None,
            words: None,
            stopped: Arc::default(),
            scan: Arc::default(),
            rounds,
            flood: None,
            written: None,
            scrobble: Default::default(),
            buds: None,
        }
    }

    /// Do something slow on its own thread and tell the app the answer.
    fn aside(&self, f: impl FnOnce(&Sender<Msg>) + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || f(&tx));
    }

    fn hello(&mut self) {
        if let Some(l) = self.app.set.youtube.clone() {
            self.app.hear(Event::Account(Service::YouTube, Account::Busy));
            self.youtube_in(Some(l));
        } else {
            self.aside(|_| browser::tidy());
        }
        if spotify::remembered() {
            self.app.hear(Event::Account(Service::Spotify, Account::Busy));
            self.spotify_in();
        }
        if apple::remembered() {
            self.app.hear(Event::Account(Service::Apple, Account::Busy));
            self.apple_in();
        }
        self.command(Cmd::Scrobble(scrobble::Order::Look));
        let tx = self.tx.clone();
        self.buds = Some(buds::link::Desk::new(Arc::new(buds::link::Windows), self.app.set.earphones, move |n| _ = tx.send(Msg::App(Event::Buds(n)))));
        self.files();
        self.learn();
        self.app.show_page(ui::app::Page::Home);
        if !self.app.set.folders.is_empty() {
            self.scan();
        }
        self.commands();
    }

    fn forever(&mut self, rx: Receiver<Msg>) {
        let mut painter = Painter::default();
        let mut tab = tab::Tab::default();
        let mut levels = dsp::Levels::new(audio::RATE);
        let mut sound = Box::new([0f32; dsp::FFT]);
        let mut want = [0f32; ui::vis::BANDS];
        let mut beats = dsp::Beats::new();
        let (mut last, mut due) = (Instant::now(), Instant::now());
        let (mut w, mut h) = crossterm::terminal::size().map_or((120, 30), |s| (s.0 as usize, s.1 as usize));
        let mut memory = Instant::now() - Duration::from_secs(60);
        let mut tidy: (Option<Arc<str>>, Option<Instant>) = (None, None);
        let mut pace = Pace::new();
        self.pictures.real(real_cell(w, h));
        let mut drawn = Instant::now() - CLOSEST;
        loop {
            // Sleep until something happens or the next frame is due.
            let wait = due.saturating_duration_since(Instant::now());
            // A long part has to jump back at its end.
            let wait = self.engine.out.until_again().map_or(wait, |s| wait.min(Duration::from_secs_f64(s.max(0.004))));
            let first = match rx.recv_timeout(wait) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            pace.from = due.max(pace.from).min(Instant::now());
            let mut batch = gather(first, &rx);
            let urgent = !batch.is_empty();

            let now = Instant::now();
            let ms = (now - last).as_secs_f64() * 1000.0;
            last = now;
            pace.step("late");
            self.arrive(&mut batch);
            self.engine.watch();
            // Before anything else is done: a pause, and the volume of this output, come before its first sound.
            if let Some(m) = self.engine.moved.take() {
                self.news();
                self.app.output_moved(m.halt, m.key);
                self.commands();
                self.engine.follow();
            }
            pace.step("sound device");
            if self.engine.spotify.as_ref().is_some_and(|s| s.dead()) {
                self.engine.spotify_gone();
                self.app.hear(Event::Account(Service::Spotify, Account::Busy));
                self.spotify_in();
            }
            if self.engine.playing() && self.app.pending.is_none() {
                self.app.at = self.engine.place().unwrap_or(self.app.at);
                self.app.practice.part = self.engine.out.part();
            } else if !self.engine.playing() {
                self.app.practice.part = None;
            }
            self.together();
            if (self.app.stage_seen() || self.app.glowing()) && self.app.sounding() && self.app.set.effects != "off" {
                self.engine.heard(&mut sound);
                levels.bands(&sound[..], &mut want);
                dsp::wave(&sound, &mut self.app.wave);
            } else {
                want = [0.0; ui::vis::BANDS];
            }
            if let Some(t) = self.app.now() {
                beats.song(&t.id, self.app.pending.is_some() || self.engine.out.fading());
            }
            let (parts, hit) = beats.step(&want, ms as f32);
            beats.stretch(&mut want);
            self.app.beat(parts, hit, ms);
            self.app.room_clock = self.engine.out.surround_clock();
            self.app.karaoke_found(self.engine.out.karaoke_found());
            self.app.clock = seconds();
            self.app.second = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.subsec_millis() as f64);
            self.app.advance(ms, &want);
            self.rounds.keep(self.app.focus_now());
            if self.app.mode == ui::app::Mode::Accounts && memory.elapsed() > Duration::from_secs(1) {
                memory = Instant::now();
                self.app.memory = win::memory_mb();
            }

            pace.step("music");
            for m in &batch {
                if let Msg::Input(Input::Resize(a, b)) = m {
                    (w, h) = (*a as usize, *b as usize);
                    print!("\x1b[0m\x1b[2J");
                    painter.reset();
                    self.pictures.real(real_cell(w, h));
                }
            }
            self.answers(batch);
            pace.step("answers");
            self.commands();
            self.news();
            self.app.mix_check();
            self.app.smart_keep(false);
            // A pause, a jump or a song that is ready is told, and followed, at once and not with the next picture.
            self.together();
            self.commands();
            pace.step("commands");
            if self.app.quit {
                return;
            }
            if self.saved.elapsed() > Duration::from_secs(15) {
                self.save_session(false);
                // Closing the window ends the program at once, so what was learned mustn't wait for the next song.
                if self.measured.elapsed() > Duration::from_secs(60) {
                    self.save_energy();
                }
            }
            pace.step("saving");

            // Starting a song and its cover loads much that isn't needed afterwards, so it goes back to Windows once.
            if let Some(t) = self.app.now().filter(|t| tidy.0.as_ref() != Some(&t.id) && self.engine.playing()) {
                tidy = (Some(t.id.clone()), Some(Instant::now()));
            }
            if tidy.1.is_some_and(|t| t.elapsed() > Duration::from_secs(12)) {
                tidy.1 = None;
                win::trim();
            }
            pace.step("memory");

            if let Some(p) = &self.panel {
                let a = &self.app;
                p.show(a.now().filter(|_| self.engine.playing()).map(|t| media::Now { title: &t.title, artist: &t.artist, cover: t.cover.as_deref(), secs: t.secs as f64, at: a.at, playing: a.means_to_play(), rate: a.pace() }).as_ref());
            }
            let fps = self.app.rate();
            pace.step("media keys");
            let now = Instant::now();
            if now < due && now < drawn + CLOSEST {
                if urgent {
                    due = due.min(drawn + CLOSEST);
                }
            } else if urgent || now >= due {
                drawn = now;
                if w >= 4 && h >= 4 {
                    self.app.resize(w, h);
                    self.app.energy = self.engine.out.energy().steps(self.app.now());
                    let s = ui::draw::draw(&self.app, self.pics);
                    pace.step("drawing");
                    let mut bytes = painter.paint(&s, &mut self.pictures).to_string();
                    pace.step("painting");
                    tab.part = self.app.focus_word();
                    bytes += &tab.update(self.app.now().filter(|_| !self.app.ended), !self.app.sounding(), self.app.colours().get(ui::theme::Role::Bg));
                    if !bytes.is_empty() {
                        let mut o = std::io::stdout().lock();
                        // Show the whole change at once.
                        let _ = write!(o, "\x1b[?2026h{bytes}\x1b[?2026l").and_then(|_| o.flush());
                    }
                    pace.step("terminal");
                    self.hits = Some(s);
                }
                win::fine(fps > 15);
                due = if fps > 0 {
                    let next = next_frame(due, now, Duration::from_micros(1_000_000 / fps as u64));
                    // Few pictures a second would show a new second too late.
                    if fps < 12 { next.min(now + Duration::from_secs_f64(self.app.focus_due() / 1000.0)) } else { next }
                } else {
                    // Wake when the clock on screen changes.
                    let tick = if self.app.sounding() { (1000.0 - self.app.at.fract() * 1000.0) / self.app.pace() } else { 1000.0 };
                    now + Duration::from_secs_f64(self.app.due().min(tick + 5.0) / 1000.0)
                };
            }
        }
    }

    /// The next song may have come in by itself. That is told before anything else looks at the player, but a click was meant for the picture before.
    fn arrive(&mut self, batch: &mut Vec<Msg>) {
        if !self.engine.settling() {
            return;
        }
        let (clicks, rest) = std::mem::take(batch).into_iter().partition(|m| matches!(m, Msg::Input(Input::Mouse(_))));
        *batch = rest;
        self.clicks(clicks);
        // The engine knows that a jump was meant for the song before.
        self.commands();
        self.engine.arrive();
        self.news();
    }

    fn clicks(&mut self, clicks: Vec<Msg>) {
        for m in clicks {
            if let Msg::Input(Input::Mouse(m)) = m {
                self.mouse(m);
            }
        }
    }

    /// What came since the last picture. A click means the row that was seen, so it comes before everything.
    /// News of the player come before the keys that came with them, so that those mean the song that plays now.
    fn answers(&mut self, batch: Vec<Msg>) {
        let (clicks, batch): (Vec<Msg>, Vec<Msg>) = batch.into_iter().partition(|m| matches!(m, Msg::Input(Input::Mouse(_))));
        self.clicks(clicks);
        self.news();
        let mut typed = Vec::new();
        for m in batch {
            match m {
                Msg::Input(Input::Key(k)) if k.kind != KeyEventKind::Release => typed.extend(key_of(k)),
                Msg::Input(Input::Paste(s)) => {
                    // What comes this soon after a long paste is the rest of it.
                    let rest = self.flood.is_some_and(|f| f.elapsed() < Duration::from_secs(1));
                    self.flood = (rest || s.len() >= FLOOD).then(Instant::now);
                    if !rest {
                        self.app.paste(&s);
                    }
                }
                Msg::Input(_) => {}
                Msg::App(e) => self.app.hear(e),
                Msg::Work(n, e) if n == self.work_number => self.app.hear(e),
                Msg::Work(..) => {}
                Msg::Opened(n, r) => {
                    self.engine.opened(n, r);
                    self.news();
                }
                Msg::Broke(turn, e, gone) => {
                    self.engine.broke(turn, e, gone);
                    self.news();
                }
                Msg::Spotify(n, s, name) => {
                    self.commands();
                    self.spotify_ready(n, s, name);
                }
                Msg::Signing(stop, m) => {
                    // A click on signing out may still wait here.
                    self.commands();
                    if !stop.load(Relaxed) {
                        self.answers(vec![*m]);
                    }
                }
                Msg::Press(p) => self.press(p),
                Msg::Order(o, answer) => {
                    let said = self.order(o);
                    let _ = answer.send(said);
                }
                Msg::YouTube(l) => self.app.set.youtube = Some(l),
                Msg::Cookies(c) => *self.login.lock().unwrap() = Some(c),
                Msg::Cover(t, b) => {
                    self.app.hear(ui::ambient::news(&t, &b));
                    let id = self.pictures.add(b);
                    self.app.hear(Event::Cover(t, id));
                }
            }
        }
        self.keys(typed);
    }

    /// Also while the next song loads, the one before is still heard somewhere.
    /// Without a player, as while a song that Spotify refused is looked for, the place on the screen stands still: then a room is told that it loads.
    fn together(&mut self) {
        let place = self.engine.heard_place().filter(|_| self.engine.playing()).unwrap_or(self.app.at);
        self.app.together_step(Instant::now(), Some(place));
    }

    /// Many different letters at once are a paste, not typing.
    fn keys(&mut self, mut typed: Vec<Key>) {
        if !typed.is_empty() && self.flood.is_some() {
            self.flood = after_flood(self.flood, Instant::now(), &mut typed);
        }
        let letters: String = typed.iter().filter_map(|k| match k {
            Key::Char(c) => Some(*c),
            Key::Enter | Key::Tab => Some(' '),
            _ => None,
        }).collect();
        let first = letters.chars().next();
        if letters.chars().count() > 3 && letters.chars().count() == typed.len() && letters.chars().any(|c| Some(c) != first) {
            return self.app.paste(&letters);
        }
        for k in typed {
            if k == Key::Ctrl('v') { self.paste() } else { self.app.key(k) }
        }
    }

    fn paste(&mut self) {
        match win::clipboard() {
            Some(s) => self.app.paste(&s),
            None => self.app.say("There is no text to paste."),
        }
    }

    fn mouse(&mut self, m: event::MouseEvent) {
        let (x, y) = (m.column as usize, m.row as usize);
        if matches!(m.kind, MouseEventKind::Down(_) | MouseEventKind::ScrollUp | MouseEventKind::ScrollDown) {
            let on = self.hits.as_ref().filter(|_| m.kind == MouseEventKind::Down(MouseButton::Left)).and_then(|s| s.act_at(x, y)).map(|h| h.0);
            if self.app.hear_mouse(on) {
                return;
            }
        }
        match m.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => self.app.wheel(x, y, m.kind == MouseEventKind::ScrollDown),
            MouseEventKind::Down(MouseButton::Left) => {
                let Some((act, dx, w)) = self.hits.as_ref().and_then(|s| s.act_at(x, y)) else { return };
                if let Act::Pick(p, i) | Act::Start(p, i) | Act::Button(p, i) = act {
                    self.app.grab(p, i, x, y);
                }
                self.drag = matches!(act, Act::Volume | Act::Slide(_) | Act::Map(..)).then_some((act, x - dx, w));
                self.app.click(act, dx as f32 / (w.max(2) - 1) as f32);
            }
            MouseEventKind::Drag(MouseButton::Left) if matches!(self.drag, Some((Act::Map(..), ..))) => {
                if let Some((act @ Act::Map(..), dx, w)) = self.hits.as_ref().and_then(|s| s.act_at(x, y)) {
                    self.app.click(act, dx as f32 / (w.max(2) - 1) as f32);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.app.carry.is_some() => {
                let on = self.hits.as_ref().and_then(|s| s.act_at(x, y)).and_then(|h| match h.0 {
                    Act::Pick(p, i) | Act::Start(p, i) | Act::Button(p, i) => Some((p, i)),
                    _ => None,
                });
                self.app.carry_to(x, y, on);
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some((act, from, w)) = self.drag {
                    self.app.click(act, (x.saturating_sub(from) as f32 / (w.max(2) - 1) as f32).min(1.0));
                }
            }
            MouseEventKind::Down(MouseButton::Right) => self.paste(),
            MouseEventKind::Up(_) => {
                self.drag = None;
                self.app.dragging = false;
                self.app.let_go();
            }
            _ => {}
        }
    }

    fn news(&mut self) {
        for n in std::mem::take(&mut self.engine.news) {
            self.app.hear(match n {
                n @ (News::Started(_) | News::Mixed(_)) => {
                    self.app.hear(match n {
                        News::Mixed(t) => Event::Mixed(t),
                        News::Started(t) => Event::Started(t),
                        _ => continue,
                    });
                    self.app.apple.from = self.app.now().filter(|t| t.service == Service::Apple).and_then(|t| Some((t.id.clone(), self.engine.source(t)?)));
                    self.app.borrow(self.engine.borrowed());
                    self.app.room_copy(self.engine.copy.clone());
                    self.save_energy();
                    continue;
                }
                News::Failed(t, e, gone) => Event::Failed(t, e, gone),
                News::Prepared(t) => Event::Prepared(t),
                News::Ended => Event::Ended,
                News::Mixing(t, at) => Event::Mixing(t, Some(at)),
                News::Unmixed(t) => Event::Mixing(t, None),
            });
        }
    }

    fn commands(&mut self) {
        while !self.app.cmds.is_empty() {
            for c in std::mem::take(&mut self.app.cmds) {
                self.command(c);
            }
            self.news();
        }
    }

    fn command(&mut self, c: Cmd) {
        self.app.smart_heed(&c);
        match c {
            Cmd::Start(t, at) => {
                self.engine.out.even().album(self.app.album(&t));
                self.engine.start(t, at)
            }
            Cmd::Cancel => {
                self.engine.fade = 0.0;
                self.engine.cancel();
            }
            Cmd::Fade(s) => self.engine.fade = s,
            Cmd::Prepare(t) => self.engine.prepare(t),
            Cmd::Mix(t, fade) => {
                self.engine.out.even().album(self.app.album(&t));
                self.engine.mix(t, fade)
            }
            Cmd::Unmix => _ = self.engine.uncue(),
            Cmd::Steady => self.engine.out.steady(),
            Cmd::Seek(at) => self.engine.seek(at),
            Cmd::Pause(p) => {
                self.engine.out.set_paused(p);
                if p {
                    win::trim();
                } else if self.engine.silent() {
                    self.app.no_answer();
                }
            }
            Cmd::Volume(v) => self.engine.set_volume(v),
            Cmd::Mark(m) => self.engine.mark(m),
            Cmd::Pace(speed, pitch) => self.engine.out.set_pace(speed as f64 / 100.0, pitch as f64),
            Cmd::Part(from, to) => self.engine.set_part(from, to),
            Cmd::Fine(f) => self.engine.out.set_fine(f),
            Cmd::Equalizer => self.engine.set_equalizer(&self.app.set.equalizer.clone()),
            Cmd::Warm => self.aside(|_| youtube::warm()),
            Cmd::Hint(seq, text) => self.aside(move |tx| {
                if let Ok(v) = youtube::instant(&text) {
                    let _ = tx.send(Msg::App(Event::Hint(seq, v)));
                }
            }),
            Cmd::Surround => self.engine.set_surround(&self.app.set.surround.clone()),
            Cmd::Karaoke => self.engine.out.set_karaoke(self.app.set.karaoke),
            Cmd::Hearing => self.engine.out.set_hearing(self.app.set.hearing.curves(audio::RATE)),
            Cmd::Even => self.engine.set_even(self.app.set.even),
            Cmd::HearingTest => {
                if let Err(e) = self.engine.test() {
                    self.app.test_lost(e);
                }
            }
            Cmd::SaveLists => self.save_lists(),
            Cmd::Export(p, f) => match export(&p, f) {
                Ok(to) => self.app.say(format!("Saved as {}", to.display())),
                Err(e) => self.app.warn(e),
            },
            Cmd::Import(path) => self.import(vec![path]),
            Cmd::Links(songs, left) => self.work(move |w| w.bring(bring::from_links(songs, left), true)),
            Cmd::Carry(p, s) => self.work(move |w| {
                let (tracks, missing) = w.find(wanted(&p), Some(s), "Finding")?;
                Ok(Some((format!("{} ({})", p.name, s.name()), tracks, missing)))
            }),
            Cmd::Upload(p, s) => self.work(move |w| {
                let (tracks, missing) = w.find(wanted(&p), Some(s), "Finding")?;
                let ids: Vec<String> = tracks.iter().map(|t| t.id.to_string()).collect();
                let n = ids.len();
                let r = link::save(s, &p.name, &ids, &w.stop, &mut |k| w.tell(format!("Saving to {}: {k} of {n}", s.name()))).inspect_err(|_| {
                    // Links end by themselves after a while, and the accounts page should know.
                    if !link::linked(s) {
                        let _ = w.tx.send(Msg::App(Event::LinkEnded(s)));
                    }
                })?;
                let mut m = if w.stop.load(Relaxed) { format!("Stopped: {} of {n} songs are in your {} account.", r.added, s.name()) } else { format!("{} of {n} songs are in your {} account now.", r.added, s.name()) };
                if r.failed > 0 {
                    m += &format!(" {} were not accepted.", r.failed);
                }
                if missing > 0 {
                    m += &format!(" {missing} could not be found there.");
                }
                let _ = w.tx.send(Msg::App(Event::Say(m, r.added == 0)));
                Ok(None)
            }),
            Cmd::Stop => self.engine.stop(),
            Cmd::StopWork => {
                self.work.store(true, Relaxed);
                self.work_number += 1;
            }
            Cmd::Link(s, app) => {
                self.link_try.store(true, Relaxed);
                self.link_try = Arc::default();
                let stop = self.link_try.clone();
                self.aside(move |tx| {
                    let r = link::connect(s, &app, &stop);
                    if !stop.load(Relaxed) {
                        let _ = tx.send(Msg::App(Event::Linked(s, r)));
                    }
                });
            }
            Cmd::Unlink(s) => link::forget(s),
            Cmd::Page(s) => win::open_page(link::page(s)),
            Cmd::Search(seq, text) => self.search(seq, text),
            Cmd::Load(id) => self.load(id),
            Cmd::Cover(t) => {
                if t.service == Service::Local && (self.pics || self.app.wants_tones()) {
                    self.aside(move |tx| {
                        // A picture in the file that can't be shown may have a better one beside it.
                        let p = std::path::Path::new(&*t.id);
                        if let Some(b) = local::cover(p).and_then(|b| ui::pic::read(&b)).or_else(|| ui::pic::read(&local::beside(p)?)) {
                            let _ = tx.send(Msg::Cover(t, b));
                        }
                    });
                } else if t.service == Service::Podcast && (self.pics || self.app.wants_tones()) {
                    self.aside(move |tx| {
                        if let Some(b) = podcast::cover(&t, ui::pic::read) {
                            let _ = tx.send(Msg::Cover(t, b));
                        }
                    });
                } else if let Some(url) = t.cover.clone().or_else(|| self.engine.cover_of(&t)).filter(|_| self.pics || self.app.wants_tones()) {
                    self.aside(move |tx| {
                        if let Some(b) = net::bytes(&url, 600_000).ok().and_then(|b| ui::pic::read(&b)) {
                            let _ = tx.send(Msg::Cover(t, b));
                        }
                    });
                }
            }
            Cmd::SignIn(Service::YouTube, l) => self.youtube_in(l),
            Cmd::SignIn(Service::Spotify, _) => self.spotify_in(),
            Cmd::SignIn(Service::Local | Service::Podcast, _) | Cmd::SignOut(Service::Local | Service::Podcast) => {}
            Cmd::SignIn(Service::Apple, _) => self.apple_in(),
            Cmd::SignOut(Service::Apple) => {
                self.apple_try.store(true, Relaxed);
                self.aside(|tx| _ = tx.send(Msg::App(Event::AppleForgot(apple::forget()))));
            }
            Cmd::SignOut(Service::YouTube) => {
                self.youtube_try.store(true, Relaxed);
                *self.login.lock().unwrap() = None;
                if !browser::forget() {
                    self.app.warn("The YouTube login couldn't be deleted from this PC, because another program uses the file. It isn't used any more, and is deleted at the next start.");
                }
            }
            Cmd::SignOut(Service::Spotify) => {
                self.spotify_try.1.store(true, Relaxed);
                self.spotify_try.0 += 1;
                spotify::forget();
                if let Some(s) = &self.engine.spotify {
                    s.session.shutdown();
                }
                self.engine.spotify_gone();
            }
            Cmd::Save => {
                self.files();
                self.save_settings();
                self.save_library();
            }
            Cmd::Front(Service::Spotify, songs) => {
                let Some(s) = self.engine.spotify.as_ref().map(|s| s.session.clone()) else {
                    return self.app.hear(Event::Front(Service::Spotify, Err("Spotify isn't connected.".into())));
                };
                let stop = self.spotify_try.1.clone();
                self.aside(move |tx| _ = tx.send(Msg::Signing(stop, Box::new(Msg::App(Event::Front(Service::Spotify, spotify::home(&s, &songs)))))));
            }
            Cmd::Front(s, _) => {
                let login = self.login.lock().unwrap().clone();
                let stop = self.youtube_try.clone();
                self.aside(move |tx| {
                    let m = Msg::App(Event::Front(s, explore::home(login.as_deref())));
                    // The page for everyone belongs to no account.
                    let _ = tx.send(if login.is_some() { Msg::Signing(stop, Box::new(m)) } else { m });
                });
            }
            Cmd::Tube(n, what, more) => {
                let login = self.login.lock().unwrap().clone();
                self.aside(move |tx| _ = tx.send(Msg::App(Event::Tube(n, tube::get(&what, more.as_deref(), login.as_deref())))));
            }
            Cmd::Explore(None) => self.aside(|tx| {
                let _ = tx.send(Msg::App(Event::Explore(None, explore::front())));
                if let Ok(v) = explore::moods() {
                    let _ = tx.send(Msg::App(Event::Moods(v)));
                }
            }),
            Cmd::Explore(Some(key)) => self.aside(move |tx| {
                let r = explore::mood(&key);
                let _ = tx.send(Msg::App(Event::Explore(Some(key), r)));
            }),
            Cmd::Lyrics(t) => {
                let file = if t.service == Service::Local { Some(t.id.to_string().into()) } else { self.engine.files.get(&*t.id).cloned() };
                self.aside(move |tx| {
                    let r = file.and_then(beside).map_or_else(|| lyrics::find(&t.title, &t.artist, t.secs), Ok);
                    let _ = tx.send(Msg::App(Event::Lyrics(t, r)));
                });
            }
            Cmd::Parts(t) => {
                let even = self.engine.out.even();
                self.aside(move |tx| {
                    if let Ok(v) = skip::parts(&t.id, t.secs) {
                        even.parts(&t, &v);
                        let _ = tx.send(Msg::App(Event::Parts(t, v)));
                    }
                })
            }
            Cmd::Similar(t) => self.aside(move |tx| {
                // Songs from elsewhere are looked up on YouTube first.
                let r = if t.service == Service::YouTube { explore::similar(&t) } else {
                    let w = playlist::Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None };
                    youtube::search(&playlist::words(&w)).and_then(|v| {
                        let i = playlist::best(&w, &v).ok_or("Nothing like this song was found.")?;
                        explore::similar(&v[i])
                    })
                };
                let _ = tx.send(Msg::App(Event::Similar(t, r)));
            }),
            Cmd::Download(n, t, list) => self.download(n, t, list, self.app.set.saving.clone()),
            // A file with the same name may be another song, so it is never taken for this one or replaced.
            Cmd::Offline(keep::Order::Save(n, t, list)) => self.download(n, t, list, save::Saving { exists: save::Exists::Both, behind: true, ..self.app.set.saving.clone() }),
            Cmd::Offline(keep::Order::Here(id, file)) => {
                if self.app.set.saving.play_saved {
                    self.engine.files.insert(id.to_string(), file.to_path_buf());
                }
            }
            Cmd::Offline(keep::Order::Slow(on)) => save::SLOW.store(on, Relaxed),
            Cmd::Offline(o) => {
                let folder = save::folder(&self.app.set.saving);
                self.aside(move |tx| {
                    if let Some(n) = keep::work(o, &folder) {
                        let _ = tx.send(Msg::App(Event::Offline(Box::new(n))));
                    }
                });
            }
            Cmd::StopDownload(n) => {
                self.stopped.lock().unwrap().insert(n);
                if let Some(s) = &self.saver {
                    s.stop(n);
                }
            }
            Cmd::Versions(tracks, list) => self.work(move |w| {
                let wanted = tracks.iter().map(|t| playlist::Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None }).collect();
                let (found, missing) = w.find(wanted, Some(Service::YouTube), "Finding")?;
                let _ = w.tx.send(Msg::App(Event::Versions(found, list, missing)));
                Ok(None)
            }),
            Cmd::Repair(n, p, before) => {
                let here = self.engine.files.keys().cloned().collect();
                self.work(move |w| {
                    let search = |words: &str, s: Service| match (s, &w.session) {
                        (Service::Spotify, Some(s)) => spotify::search(s, words),
                        (Service::Spotify, None) => Ok(Vec::new()),
                        _ => youtube::search(words),
                    };
                    let found = repair::repair(&p, &here, before, &repair::Web { check: &repair::check, search: &search, stop: &w.stop, tell: &|s| w.tell(s), rest: repair::REST });
                    // Also after a stop: what was found is kept. The number tells whether it still counts.
                    let _ = w.tx.send(Msg::App(Event::Repaired(n, found)));
                    Ok(None)
                })
            }
            Cmd::Best(t) => {
                let session = self.engine.spotify.as_ref().map(|s| s.session.clone());
                let heard = self.engine.source(&t);
                self.aside(move |tx| {
                    let r = repair::copies(&t, heard, &|words| session.as_ref().map(|s| spotify::search(s, words).unwrap_or_default()));
                    let _ = tx.send(Msg::App(Event::Best(t, r)));
                });
            }
            Cmd::Scan => self.scan(),
            Cmd::Dropped(paths) => self.dropped(paths),
            Cmd::SaveHistory => {
                let saved = store::current("history.json").and_then(|h| {
                    if let Some(h) = h {
                        self.app.history.join(h);
                    }
                    store::save("history.json", &self.app.history)
                });
                match saved {
                    Ok(()) => self.app.history.written(),
                    Err(e) => self.app.warn(e),
                }
                self.app.show_history();
            }
            Cmd::SaveDownloads => {
                let saved = store::current("downloads.json").and_then(|v| {
                    if let Some(v) = v {
                        store::merge(&mut self.app.downloads, &self.got, v, |a, b| a.0 == b.0, |a, b| a.1 == b.1);
                        self.app.show_downloads();
                    }
                    store::save("downloads.json", &self.app.downloads)
                });
                self.files();
                self.learn();
                match saved {
                    Ok(()) => self.got = self.app.downloads.clone(),
                    Err(e) => self.app.warn(e),
                }
            }
            Cmd::Together(n, o) => {
                let tx = Mutex::new(self.tx.clone());
                self.desk.order(o, move |e| _ = tx.lock().unwrap().send(Msg::App(Event::Together(n, e))));
            }
            Cmd::Describe(line, songs) => {
                let seed = self.app.clock;
                let saved: std::collections::HashMap<(Service, Arc<str>), std::path::PathBuf> = self.app.downloads.iter().map(|(t, p)| ((t.service, t.id.clone()), p.clone())).collect();
                self.aside(move |tx| {
                    let here = |t: &Track| match t.service {
                        Service::Local => std::path::Path::new(&*t.id).is_file(),
                        Service::Podcast => false,
                        s => saved.get(&(s, t.id.clone())).is_some_and(|p| p.is_file()),
                    };
                    let a = mood::words::answer(&line, &songs, mood::of, here, win::online(), seed);
                    let _ = tx.send(Msg::App(Event::Described(Box::new(a))));
                });
            }
            Cmd::Learn => self.learn(),
            Cmd::Follow(o) => {
                let now = self.app.clock;
                self.app.artists.zone = win::zone();
                self.aside(move |tx| follow::order(o, now, &|n| _ = tx.send(Msg::App(Event::Follow(n)))));
            }
            Cmd::Scrobble(o) => {
                let tx = Mutex::new(self.tx.clone());
                self.scrobble.order(o, move |n| _ = tx.lock().unwrap().send(Msg::App(Event::Scrobble(n))));
            }
            Cmd::Buds(o) => {
                if let Some(b) = &self.buds {
                    b.order(o);
                }
            }
            Cmd::Near(o) => {
                let tx = self.tx.clone();
                buds::near::work(o, move |n| _ = tx.send(Msg::App(Event::Near(n))));
            }
            Cmd::Habits => self.engine.set_habits(self.app.set.habits.gone, self.app.set.habits.apart),
            Cmd::Pod(o) => self.aside(move |tx| podcast::work(o, |n| _ = tx.send(Msg::App(Event::Pod(n))))),
        }
    }

    /// Listen to the songs on this PC while there is nothing better to do, when that is wanted.
    fn learn(&mut self) {
        let songs = self.app.downloads.iter().cloned().chain(self.app.music.iter().map(|s| (ui::app::track_of(s), s.path.clone())));
        let names: Vec<String> = mood::mark::all().news(songs).iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
        match &names[..] {
            [] => {}
            [one] => self.app.warn(format!("This file can't be read and is left out: {one}.")),
            all => self.app.warn(format!("These files can't be read and are left out: {}.", all.join(", "))),
        }
        let m = &self.app.tastes;
        m.read_next(self.app.set.listen, self.app.set.mixes());
        let songs = self.app.downloads.iter().cloned().chain(self.app.music.iter().map(|s| (ui::app::track_of(s), s.path.clone())));
        let mut list = if self.app.set.listen == Some(true) { m.todo(songs) } else { m.nothing() };
        list.turn = Some(store::data_dir().join("moods-reading.lock"));
        self.engine.out.energy().idle(list);
    }

    /// Tell the player which songs it finds on this PC.
    fn files(&mut self) {
        let on = self.app.set.saving.play_saved;
        self.engine.files = self.app.downloads.iter().filter(|d| on && d.1.is_file()).map(|(t, p)| (t.id.to_string(), p.clone())).collect();
    }

    fn download(&mut self, n: u64, t: Track, list: String, how: save::Saving) {
        let tx = Mutex::new(self.tx.clone());
        let saver = self.saver.get_or_insert_with(|| {
            Arc::new(save::Saver::new(move |n, s| {
                let tx = tx.lock().unwrap();
                if let save::State::Done(p) = &s {
                    // What the file is like is noted before anything else can change it.
                    let _ = tx.send(Msg::App(Event::Offline(Box::new(keep::News::Saved(n, keep::Saved::of(p))))));
                }
                let _ = tx.send(Msg::App(Event::Download(n, s)));
            }))
        }).clone();
        if !how.lyrics {
            return saver.add(n, t, list, how, None);
        }
        // One after the other, so that a long playlist doesn't ask for all its lyrics at once.
        let stopped = self.stopped.clone();
        let line = self.words.get_or_insert_with(|| {
            let (tx, rx) = channel::<(u64, Track, String, save::Saving)>();
            std::thread::spawn(move || {
                for (n, t, list, how) in rx {
                    saver.add_with(n, t, list, how, || stopped.lock().unwrap().contains(&n), |t| lyrics::find(&t.title, &t.artist, t.secs).ok().and_then(|l| lyrics::lrc(&l)));
                }
            });
            tx
        });
        let _ = line.send((n, t, list, how));
    }

    /// Look through the music folders. Files that didn't change are taken from what is known.
    fn scan(&mut self) {
        self.scan.store(true, Relaxed);
        self.scan = Arc::default();
        let (stop, folders, known) = (self.scan.clone(), self.app.set.folders.clone(), self.app.music.clone());
        self.aside(move |tx| {
            let mut all: Vec<local::Song> = Vec::new();
            for f in &folders {
                let before = all.len();
                let mut told = Instant::now();
                all.extend(local::scan(f, &known, &stop, &mut |n| {
                    if told.elapsed() > Duration::from_millis(300) {
                        told = Instant::now();
                        let _ = tx.send(Msg::App(Event::Scanned(before + n)));
                    }
                }));
            }
            // A folder may lie inside another one.
            let mut seen = std::collections::HashSet::new();
            all.retain(|s| seen.insert(s.path.clone()));
            if !stop.load(Relaxed) {
                let _ = store::save("music.json", &all);
                let _ = tx.send(Msg::App(Event::Music(all)));
            }
        });
    }

    /// Files and folders that were dropped on the window.
    fn dropped(&mut self, paths: Vec<std::path::PathBuf>) {
        let list = |p: &std::path::PathBuf| p.extension().is_some_and(|e| ["zip", "json", "m3u8", "m3u", "csv", "txt", "xml"].iter().any(|k| e.eq_ignore_ascii_case(k)));
        let lists: Vec<_> = paths.iter().filter(|p| list(p)).cloned().collect();
        if !lists.is_empty() {
            if self.app.work.is_some() {
                return self.app.say("Another playlist is still being worked on. Press O to stop it.");
            }
            self.app.work = Some("Reading the file...".into());
            return self.import(lists);
        }
        let (stop, play) = (Arc::<AtomicBool>::default(), !self.app.means_to_play());
        self.aside(move |tx| {
            let mut songs = Vec::new();
            for p in &paths {
                if p.is_dir() {
                    songs.extend(local::scan(p, &[], &stop, &mut |_| ()));
                } else if local::is_music(p) {
                    songs.extend(local::read(p));
                }
            }
            let name = paths[0].file_stem().map_or("Dropped music".into(), |n| n.to_string_lossy().into_owned());
            let _ = tx.send(Msg::App(Event::Bring(name, songs.iter().map(ui::app::track_of).collect(), play)));
        });
    }

    /// Do what another terminal asks, and say what happened.
    fn order(&mut self, o: remote::Order) -> String {
        use remote::Order::*;
        match o {
            Toggle => self.app.set_playing(!self.app.means_to_play()),
            Pause | Stop => self.app.set_playing(false),
            Resume => self.app.set_playing(true),
            Next => self.app.media_key('n'),
            Previous => self.app.media_key('p'),
            Volume(v, change) => self.app.louder(v, change),
            Seek(s, change) => self.app.jump(if change { self.app.at + s } else { s }.clamp(0.0, 360_000.0)),
            Like => return self.app.like(),
            Play(words) => {
                self.fetch(words, true);
                return "Looking for it. It plays when it is found.".into();
            }
            Add(words) => {
                self.fetch(words, false);
                return "Looking for it. It goes to the end of the queue.".into();
            }
            Status => {}
        }
        self.commands();
        self.app.status()
    }

    /// Find what the words or the link of an order mean.
    fn fetch(&self, text: String, play: bool) {
        let login = self.login.lock().unwrap().clone();
        self.aside(move |tx| {
            let first = |v: Vec<Track>| (String::new(), v.into_iter().take(1).collect::<Vec<_>>());
            let r = if let Some(id) = youtube::song_id(&text) {
                youtube::one(&id).map(first)
            } else if let Some(id) = youtube::list_id(&text) {
                youtube::playlist(&id, login.as_deref()).map(|l| (l.name, l.tracks))
            } else if let Some(uri) = spotify::address(&text) {
                if uri.contains(":track:") { spotify::title(&uri).and_then(|t| youtube::search(&t)).map(first) } else { Err("Open Spotify's playlists in TermiPlay itself.".into()) }
            } else if let Some(l) = apple::asked(&text) {
                l.map_err(String::from).and_then(|l| match (l.song, l.list) {
                    (Some(s), _) => apple::one(&s).map(|t| first(vec![t])),
                    (_, l) => apple::load(&l.unwrap_or_default()).map(|(l, _)| (l.name, l.tracks)),
                })
            } else {
                youtube::search(&text).map(first)
            };
            let _ = tx.send(Msg::App(match r {
                Ok((name, tracks)) => Event::Bring(name, tracks, play),
                Err(e) => Event::Say(e, true),
            }));
        });
    }

    /// A media key was pressed.
    fn press(&mut self, p: media::Press) {
        use media::Press::*;
        // Many earphones send a key of their own when one is taken out, and Windows turns it into the opposite of what is now.
        if matches!(p, PlayPause | Play | Pause) && self.app.ears_echo() {
            return;
        }
        match p {
            PlayPause => self.app.set_playing(!self.app.means_to_play()),
            Play => self.app.set_playing(true),
            Pause | Stop => self.app.set_playing(false),
            Next => self.app.media_key('n'),
            Previous => self.app.media_key('p'),
            Seek(at) => self.app.jump(at),
        }
    }

    /// Do something long with a playlist, one at a time.
    fn work(&mut self, f: impl FnOnce(&Work) -> Result<Option<(String, Vec<Track>, usize)>, String> + Send + 'static) {
        self.work.store(true, Relaxed);
        self.work = Arc::default();
        self.work_number += 1;
        let number = self.work_number;
        let (stop, session) = (self.work.clone(), self.engine.spotify.as_ref().map(|s| s.session.clone()));
        self.aside(move |tx| {
            let w = Work { tx: tx.clone(), number, stop, session };
            let r = f(&w);
            // After a stop, newer work may be showing its own progress already.
            let stopped = w.stop.load(Relaxed);
            if !stopped {
                let _ = tx.send(Msg::Work(number, Event::Work(None)));
            }
            let _ = match r {
                // What a stop left behind in an account is still worth knowing.
                Err(e) if stopped && e == "Stopped." => Ok(()),
                Ok(Some((name, tracks, missing))) => tx.send(Msg::App(Event::NewList(name, tracks, missing))),
                Ok(None) => Ok(()),
                Err(e) => tx.send(Msg::App(Event::Say(e, true))),
            };
        });
    }

    /// Read playlists from files. Spotify's own files and Exportify's zip hold many.
    fn import(&mut self, paths: Vec<std::path::PathBuf>) {
        self.work(move |w| {
            let mut all = bring::read_all(&paths, &w.stop, &read_list)?;
            // Without Spotify, bare links in a file are looked up as pasted ones are.
            let bare = |l: &bring::List| w.session.is_none() && l.songs.iter().any(|s| s.title.is_empty() && s.track.as_ref().is_some_and(|t| t.service == Service::Spotify));
            if paths.len() == 1 && all.ordinary && !all.lists.iter().any(bare) {
                let l = all.lists.remove(0);
                let (tracks, missing) = w.find(l.songs, None, "Importing")?;
                return Ok(Some((l.name, tracks, missing + all.skipped)));
            }
            apple::complete(&mut all, &w.stop, &|s| w.tell(s));
            w.bring(all, false)
        });
    }

    /// Connect to Spotify: with the kept login, or through the browser.
    fn spotify_in(&mut self) {
        self.spotify_try.1.store(true, Relaxed);
        self.spotify_try = (self.spotify_try.0 + 1, Arc::default());
        let (n, stop) = self.spotify_try.clone();
        self.aside(move |tx| {
            let m = match spotify::connect(&stop) {
                Ok((s, name)) => Msg::Spotify(n, s, name),
                Err(e) => Msg::Signing(stop, Box::new(Msg::App(Event::Account(Service::Spotify, Account::Failed(e))))),
            };
            let _ = tx.send(m);
        });
    }

    /// The user's library at Apple Music: with the kept login, or through the browser. Untested.
    fn apple_in(&mut self) {
        self.apple_try.store(true, Relaxed);
        self.apple_try = Arc::default();
        let stop = self.apple_try.clone();
        self.aside(move |tx| {
            let r = apple::sign_in(&stop).and_then(|_| apple::shelves());
            let tell = |e| _ = tx.send(Msg::Signing(stop.clone(), Box::new(Msg::App(e))));
            match r {
                Ok(l) => {
                    tell(Event::Shelves(Service::Apple, Ok(l)));
                    tell(Event::Account(Service::Apple, Account::In(String::new())));
                }
                Err(e) => tell(Event::Account(Service::Apple, Account::Failed(e))),
            }
            tell(Event::AppleKept(apple::has_login()));
        });
    }

    fn spotify_ready(&mut self, n: u64, s: librespot_core::Session, name: String) {
        if n != self.spotify_try.0 {
            return s.shutdown();
        }
        self.engine.drop_spotify();
        self.engine.spotify = Some(spotify::Spotify::new(s.clone(), self.engine.out.feed(), self.tx.clone(), self.app.set.even));
        self.app.hear(Event::Account(Service::Spotify, Account::In(name)));
        let stop = self.spotify_try.1.clone();
        self.aside(move |tx| {
            let _ = tx.send(Msg::Signing(stop, Box::new(Msg::App(Event::Shelves(Service::Spotify, spotify::shelves(&s))))));
        });
    }

    fn search(&self, seq: u64, text: String) {
        let (video, uri) = (youtube::song_id(&text), spotify::address(&text));
        if let Some(l) = apple::asked(&text) {
            // Its list, if it is one, opens with a row of its own.
            if let Ok(apple::Link { song: Some(s), .. }) = l {
                self.aside(move |tx| _ = tx.send(Msg::App(Event::Found(seq, Service::YouTube, apple::one(&s).map(|t| vec![t])))));
            }
            return;
        }
        if let (Some(s), None) = (&self.engine.spotify, &video) {
            let (s, text, uri) = (s.session.clone(), text.clone(), uri.clone());
            self.aside(move |tx| {
                let r = match uri {
                    Some(u) => spotify::one(&s, &u),
                    None => spotify::search(&s, &text),
                };
                let _ = tx.send(Msg::App(Event::Found(seq, Service::Spotify, r)));
            });
        }
        if let Some(uri) = uri {
            // Without Spotify only the song's title can be known; YouTube's versions of it are shown.
            if self.engine.spotify.is_none() && uri.contains(":track:") {
                self.aside(move |tx| {
                    let r = spotify::title(&uri).and_then(|t| youtube::search(&t));
                    let _ = tx.send(Msg::App(Event::Found(seq, Service::YouTube, r)));
                });
            }
            return;
        }
        self.aside(move |tx| {
            let r = video.map_or_else(|| youtube::search(&text), |id| youtube::one(&id));
            let _ = tx.send(Msg::App(Event::Found(seq, Service::YouTube, r)));
        });
    }

    fn load(&self, id: ListId) {
        let login = self.login.lock().unwrap().clone();
        let session = self.engine.spotify.as_ref().map(|s| s.session.clone());
        let shorts = if let ListId::YouTube(l) = &id { self.app.tube_shorts(l) } else { None };
        self.aside(move |tx| {
            let mut note = None;
            let mut cut = None;
            let r: Result<List, String> = match &id {
                ListId::YouTube(l) if shorts.is_some() => tube::playlist(l, shorts == Some(true), login.as_deref()).map(|(l, more)| {
                    cut = more.then_some(l.tracks.len());
                    l
                }),
                ListId::YouTube(l) => youtube::playlist(l, login.as_deref()),
                ListId::Spotify(l) if session.is_some() => spotify::list(session.as_ref().unwrap(), l),
                ListId::Apple(l) => apple::load(l).map(|(l, n)| {
                    note = n;
                    l
                }),
                _ => Err("Spotify only opens this with Premium. Without it: in the Spotify app, press ctrl+A and ctrl+C in the playlist, then ctrl+V here.".into()),
            };
            // Apple ended the login: the accounts page should know.
            if let (ListId::Apple(l), Err(e), true) = (&id, &r, apple::ready() && !apple::remembered()) {
                if l.starts_with("apple:me/") {
                    let _ = tx.send(Msg::App(Event::Account(Service::Apple, Account::Failed(e.clone()))));
                    let _ = tx.send(Msg::App(Event::AppleKept(apple::has_login())));
                }
            }
            let _ = tx.send(Msg::App(Event::Loaded(id, r)));
            if let Some(n) = note {
                let _ = tx.send(Msg::App(Event::Say(n, true)));
            }
            if let Some(n) = cut {
                let _ = tx.send(Msg::App(Event::Say(format!("This playlist is longer. These are its first {n} songs."), false)));
            }
        });
    }

    /// Use this YouTube login, or get one through the browser.
    fn youtube_in(&mut self, l: Option<Login>) {
        self.youtube_try.store(true, Relaxed);
        self.youtube_try = Arc::default();
        let stop = self.youtube_try.clone();
        self.aside(move |tx| {
            let tell = |m| _ = tx.send(Msg::Signing(stop.clone(), Box::new(m)));
            let l = match l.map_or_else(|| youtube::sign_in(&stop), Ok) {
                _ if stop.load(Relaxed) => return,
                Ok(l) => l,
                Err(e) => return tell(Msg::App(Event::Account(Service::YouTube, Account::Failed(e)))),
            };
            tell(Msg::YouTube(l.clone()));
            let r = {
                let _one = engine::HELPER.lock().unwrap_or_else(|e| e.into_inner());
                youtube::cookies(&l)
            };
            if stop.load(Relaxed) {
                return;
            }
            let r = r.and_then(|c| {
                let lists = youtube::library(&c)?;
                tell(Msg::Cookies(Arc::new(c)));
                Ok(lists)
            });
            tell(Msg::App(match r {
                Ok(lists) => {
                    tell(Msg::App(Event::Account(Service::YouTube, Account::In(String::new()))));
                    Event::Shelves(Service::YouTube, Ok(lists.into_iter().map(|(id, name)| (ListId::YouTube(id), name)).collect()))
                }
                Err(e) => Event::Account(Service::YouTube, Account::Failed(e)),
            }));
        });
    }

    /// With a long list playing this is megabytes, so it is written beside the drawing. The last time nothing may be left undone.
    fn save_session(&mut self, last: bool) {
        self.saved = Instant::now();
        if last || self.writer.as_ref().is_none_or(|w| w.is_finished()) {
            if self.writer.take().is_some_and(|w| !w.join().unwrap_or(false)) {
                self.written = None;
            }
            let s = self.app.session();
            if last || self.written.as_ref().is_none_or(|w| !w.same(&s)) {
                self.written = Some(s.clone());
                let write = move || store::save("session.json", &s).is_ok();
                if last { _ = write() } else { self.writer = Some(std::thread::spawn(write)) }
            }
        }
        self.save_settings();
    }

    fn save_energy(&mut self) {
        // No test may touch the files of whoever runs it.
        if cfg!(test) {
            return;
        }
        self.measured = Instant::now();
        let (e, even) = (self.engine.out.energy(), self.engine.out.even());
        self.aside(move |_| {
            e.save();
            even.save();
            mood::all().save();
        });
    }

    fn save_settings(&mut self) {
        if self.app.set != self.kept.0 {
            // Another window may have signed in or out since; only a change made here counts.
            if let Some(s) = store::news("config.json", &self.kept.0) {
                let (was, even) = ((self.app.set.listen, self.app.set.mixes()), self.app.set.even);
                let habits = self.app.set.habits.clone();
                if self.app.set.theirs(&self.kept.0, s) {
                    self.app.cmds.push(Cmd::Hearing);
                }
                if self.app.set.habits != habits {
                    self.app.cmds.push(Cmd::Habits);
                }
                if self.app.set.even != even {
                    self.app.cmds.push(Cmd::Even);
                }
                if (self.app.set.listen, self.app.set.mixes()) != was {
                    self.app.cmds.push(Cmd::Learn);
                }
            }
            match store::save("config.json", &self.app.set) {
                Ok(()) => (self.kept.0, self.unkept) = (self.app.set.clone(), false),
                // It is tried again every few seconds, but told only once.
                Err(e) if !std::mem::replace(&mut self.unkept, true) => self.app.warn(e),
                Err(_) => {}
            }
        }
    }

    fn save_library(&mut self) {
        let (mine, base) = (&mut self.app.library, &self.kept.1);
        if let Some(l) = store::news("library.json", base) {
            store::merge(&mut mine.saved, &base.saved, l.saved, |a, b| a == b, |_, _| true);
            store::merge(&mut mine.playlists, &base.playlists, l.playlists, |a, b| a.0 == b.0, |a, b| a.1 == b.1);
            store::merge(&mut mine.channels, &base.channels, l.channels, |a, b| a.0 == b.0, |a, b| a.1 == b.1);
        }
        match store::save("library.json", mine) {
            Ok(()) => self.kept.1 = mine.clone(),
            Err(e) => self.app.warn(e),
        }
    }

    fn save_lists(&mut self) {
        let (mine, base) = (&mut self.app.own, &self.kept.2);
        if let Some(l) = store::news("playlists.json", base) {
            // A playlist changed in both windows keeps the songs of both.
            for m in &mut mine.all {
                if let (Some(b), Some(t)) = (base.get(m.id), l.get(m.id)) {
                    if t.tracks != b.tracks {
                        store::merge(&mut m.tracks, &b.tracks, t.tracks.clone(), |a, b| a == b, |_, _| true);
                    }
                    if let (Some(m), Some(t)) = (&mut m.from, &t.from) {
                        let new: Vec<_> = t.gone.iter().filter(|g| !m.gone.contains(g)).cloned().collect();
                        m.gone.extend(new);
                    }
                }
            }
            store::merge(&mut mine.all, &base.all, l.all, |a, b| a.id == b.id, |a, b| a.name == b.name && a.tracks == b.tracks);
            self.app.show_own();
        }
        match store::save("playlists.json", &self.app.own) {
            Ok(()) => self.kept.2 = self.app.own.clone(),
            Err(e) => self.app.warn(e),
        }
    }
}

// ---- playlists: files, and finding songs on the other service ----

/// Where exported playlists go.
fn export(p: &playlist::Playlist, f: playlist::Format) -> Result<std::path::PathBuf, String> {
    let home = std::env::var_os("TERMI_PLAY_EXPORT").or_else(|| std::env::var_os("USERPROFILE")).ok_or("Your user folder wasn't found.")?;
    let dir = std::path::PathBuf::from(home).join("Music").join("TermiPlay");
    std::fs::create_dir_all(&dir).map_err(|e| format!("The file couldn't be saved: {e}"))?;
    let name = playlist::file_name(p, f);
    let (stem, kind) = name.rsplit_once('.').unwrap_or((&name, "txt"));
    // A file that is there already is never replaced.
    for n in 1..1000 {
        let to = dir.join(if n == 1 { name.clone() } else { format!("{stem} {n}.{kind}") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(mut o) => {
                let r = o.write_all(playlist::export(p, f).as_bytes());
                drop(o);
                return match r {
                    Ok(()) => Ok(to),
                    Err(e) => {
                        let _ = std::fs::remove_file(&to);
                        Err(format!("The file couldn't be saved: {e}"))
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("The file couldn't be saved: {e}")),
        }
    }
    Err("There are too many files with this name already.".into())
}

/// The lyrics in a file beside the song.
fn beside(song: std::path::PathBuf) -> Option<lyrics::Lyrics> {
    use std::io::Read;
    let mut t = String::new();
    std::fs::File::open(song.with_extension("lrc")).ok()?.take(1 << 20).read_to_string(&mut t).ok()?;
    Some(lyrics::parse(&t)).filter(|l| *l != lyrics::Lyrics::None)
}

fn read_list(path: &std::path::Path) -> Result<playlist::Import, String> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|_| "This file can't be opened. Check its path.")?;
    let mut b = Vec::new();
    f.take(playlist::MAX_FILE + 1).read_to_end(&mut b).map_err(|_| "This file can't be read.")?;
    playlist::import(&b, &path.file_name().unwrap_or_default().to_string_lossy())
}

fn wanted(p: &playlist::Playlist) -> Vec<playlist::Wanted> {
    p.tracks.iter().map(|t| playlist::Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: Some(t.clone()) }).collect()
}

struct Work {
    tx: Sender<Msg>,
    number: u64,
    stop: Arc<AtomicBool>,
    session: Option<librespot_core::Session>,
}

impl Work {
    fn tell(&self, s: String) {
        if !self.stop.load(Relaxed) {
            let _ = self.tx.send(Msg::Work(self.number, Event::Work(Some(s))));
        }
    }

    /// Look up what is still unknown about these playlists, and hand them over.
    fn bring(&self, found: bring::Found, pasted: bool) -> Result<Option<(String, Vec<Track>, usize)>, String> {
        let one = |v: Vec<Track>| v.into_iter().next().ok_or_else(|| "The service doesn't have this song.".to_string());
        let title = |t: &Track| match (&self.session, t.service) {
            (_, Service::YouTube) => youtube::one(&t.id).and_then(one),
            (Some(s), _) => spotify::one(s, &t.id).and_then(one),
            _ => bring::title(t),
        };
        let b = bring::find(found, pasted, &bring::Ask { stop: &self.stop, tell: &|s| self.tell(s), title: &title, search: &youtube::search, rest: Duration::from_millis(150) })?;
        let _ = self.tx.send(Msg::App(Event::Brought(b)));
        Ok(None)
    }

    /// Turn what is wanted into songs, on `only` this service if given. Also says how many weren't found.
    fn find(&self, songs: Vec<playlist::Wanted>, only: Option<Service>, doing: &str) -> Result<(Vec<Track>, usize), String> {
        let (n, mut o, mut missing, mut broken) = (songs.len(), Vec::new(), 0, 0);
        for (i, w) in songs.into_iter().enumerate() {
            if self.stop.load(Relaxed) {
                return Err("Stopped.".into());
            }
            if let Some(t) = w.track.as_ref().filter(|t| only.is_none_or(|s| s == t.service)) {
                if !t.title.is_empty() {
                    o.push(t.clone());
                    continue;
                }
                // Only its address is known, so the title is asked for.
                self.tell(format!("{doing} songs: {} of {n}", i + 1));
                match (t.service, &self.session) {
                    (Service::YouTube, _) => youtube::one(&t.id),
                    (Service::Local | Service::Podcast, _) => Err(String::new()),
                    (_, Some(s)) => spotify::one(s, &t.id),
                    _ => return Err("Sign in to Spotify first. Press i.".into()),
                }
                .map_or_else(|_| missing += 1, |t| o.extend(t));
                continue;
            }
            self.tell(format!("{doing} songs: {} of {n}", i + 1));
            let words = playlist::words(&w);
            let r = match (only, &self.session) {
                (Some(Service::Spotify), Some(s)) => spotify::search(s, &words),
                (Some(Service::Spotify), None) => return Err("Sign in to Spotify first. Press i.".into()),
                _ => youtube::search(&words),
            };
            match r {
                Ok(found) => {
                    broken = 0;
                    match playlist::best(&w, &found) {
                        Some(k) => o.push(found[k].clone()),
                        None => missing += 1,
                    }
                }
                // One failure can happen; several in a row mean the connection is gone.
                Err(e) => {
                    (broken, missing) = (broken + 1, missing + 1);
                    if broken >= 4 {
                        return Err(e);
                    }
                }
            }
            // Gentle with the service.
            std::thread::sleep(Duration::from_millis(120));
        }
        if o.is_empty() { Err("None of these songs could be found.".into()) } else { Ok((o, missing)) }
    }
}

#[cfg(test)]
mod pastes {
    use super::*;

    fn press(c: char, kind: KeyEventKind) -> Msg {
        let code = if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) };
        Msg::Input(Input::Key(event::KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind)))
    }

    /// Windows Terminal types a paste in, with a press and a release for every letter.
    #[test]
    fn a_long_paste_stays_in_one_piece() {
        let link = |i: usize| format!("https://open.spotify.com/track/{i:022}\n");
        let all: String = (0..6000).map(link).collect();
        let (tx, rx) = channel();
        let typing = std::thread::spawn(move || {
            for (i, c) in all.chars().enumerate() {
                // A pause in the middle, as on a busy PC.
                if i == 150_000 {
                    std::thread::sleep(Duration::from_millis(60));
                }
                let _ = (tx.send(press(c, KeyEventKind::Press)), tx.send(press(c, KeyEventKind::Release)));
            }
            tx
        });
        let batch = gather(None.or_else(|| rx.recv().ok()), &rx);
        let _tx = typing.join().unwrap();
        let [Msg::Input(Input::Paste(s))] = &batch[..] else { panic!("{} pieces", batch.len()) };
        let (songs, left) = bring::links(s).unwrap();
        assert_eq!((songs.len(), left), (5000, 1000));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn what_is_beyond_the_limit_is_taken_in_too() {
        let (tx, rx) = channel();
        (0..MAX_PASTE + 5000).for_each(|i| tx.send(press(if i % 7 == 0 { 'q' } else { 'a' }, KeyEventKind::Press)).unwrap());
        let batch = gather(None, &rx);
        assert!(matches!(&batch[..], [Msg::Input(Input::Paste(s))] if s.len() == MAX_PASTE) && rx.try_recv().is_err());
    }

    #[test]
    fn typing_stays_typing() {
        let (tx, rx) = channel();
        "ab".chars().for_each(|c| tx.send(press(c, KeyEventKind::Press)).unwrap());
        assert_eq!(gather(None, &rx).len(), 2);
        assert!(gather(None, &rx).is_empty());
    }

    #[test]
    fn a_late_rest_is_neither_keys_nor_a_search() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(900);
        let rest = || "3Sk0".chars().map(Key::Char).chain([Key::Enter, Key::Esc]).collect::<Vec<_>>();
        let mut v = rest();
        assert_eq!((after_flood(Some(now), soon, &mut v), v), (Some(soon), vec![Key::Esc]), "the Enter in it is dropped too");
        let mut v = rest();
        assert!(after_flood(Some(now), now + Duration::from_secs(2), &mut v).is_none() && v == rest());
    }

    #[test]
    fn somebody_who_types_on_after_a_paste_is_heard() {
        let now = Instant::now();
        for typed in [vec![Key::Char('q')], vec![Key::Enter], vec![Key::Tab], vec![Key::Char('a'), Key::Char('b'), Key::Enter]] {
            let mut v = typed.clone();
            // It is over when it would have been without these keys.
            assert_eq!((after_flood(Some(now), now + Duration::from_millis(900), &mut v), v), (Some(now), typed));
        }
    }
}

#[cfg(test)]
mod frames {
    use super::*;

    #[test]
    fn moving_the_mouse_never_holds_up_the_animation() {
        let step = Duration::from_micros(33_333);
        let start = Instant::now();
        // Three seconds of a mouse that reports 125 times a second, and every report draws at once.
        let mut due = start;
        for i in 0..375 {
            due = next_frame(due, start + Duration::from_millis(i * 8), step);
        }
        let end = start + Duration::from_millis(374 * 8);
        assert!(due <= end + step, "the next frame comes {} ms after the mouse stopped", (due - end).as_millis());
    }

    #[test]
    fn frames_keep_an_even_beat() {
        let step = Duration::from_micros(33_333);
        let start = Instant::now();
        let ms = Duration::from_millis;
        // A little late: the next one is still on the beat. Very late: no rush to catch up.
        assert_eq!(next_frame(start, start + ms(4), step), start + step);
        assert_eq!(next_frame(start, start + ms(500), step), start + ms(500) + step);
        // After a quiet second the animation starts right away.
        assert_eq!(next_frame(start + ms(900), start, step), start + step);
    }
}

#[cfg(test)]
mod passes {
    use super::*;

    fn desk() -> (Main, Receiver<Msg>) {
        let (tx, rx) = channel();
        let mut m = Main::new(App::new(Settings::default(), Library::default(), 7), tx, None, focus::Keeper::new(std::env::temp_dir().join("tp-tests")));
        m.app.resize(120, 30);
        (m, rx)
    }

    /// Everything that a sign-in tells at the end.
    fn found(s: Service, stop: &Arc<AtomicBool>) -> Vec<Msg> {
        let mut all = vec![Msg::App(Event::Account(s, Account::In("me".into()))), Msg::App(Event::Shelves(s, Ok(vec![(ListId::YouTube("x".into()), "Mine".into())])))];
        match s {
            Service::YouTube => all.extend([Msg::YouTube(Login::Firefox), Msg::Cookies(Arc::new(youtube::Cookies::made()))]),
            Service::Apple => all.push(Msg::App(Event::AppleKept(true))),
            _ => {}
        }
        all.into_iter().map(|m| Msg::Signing(stop.clone(), Box::new(m))).collect()
    }

    /// Nothing of the account may come back, however far the sign-in had come.
    #[test]
    fn nothing_of_a_sign_in_counts_after_signing_out() {
        let _one = store::KEPT.lock().unwrap_or_else(|e| e.into_inner());
        for s in [Service::YouTube, Service::Spotify, Service::Apple] {
            for before in [true, false] {
                let (mut m, _rx) = desk();
                let stop = match s { Service::YouTube => &m.youtube_try, Service::Spotify => &m.spotify_try.1, _ => &m.apple_try }.clone();
                let (shelves, accounts) = (m.app.shelves.len(), m.app.accounts.clone());
                if before {
                    m.answers(found(s, &stop));
                    assert!(m.app.shelves.len() > shelves, "it is signed in");
                    assert_eq!((m.app.set.youtube.is_some(), m.login.lock().unwrap().is_some()), (s == Service::YouTube, s == Service::YouTube));
                    (m.app.set.youtube, m.app.accounts) = (None, accounts.clone());
                    *m.login.lock().unwrap() = None;
                    let is = |f: &ui::app::Shelf| f.name == "Mine";
                    m.app.shelves.retain(|f| !is(f));
                }
                // The command still waits when the answers come.
                m.app.cmds.push(Cmd::SignOut(s));
                m.answers(found(s, &stop));
                assert!(m.app.shelves.len() == shelves && format!("{:?}", m.app.accounts) == format!("{accounts:?}") && m.app.set.youtube.is_none() && m.login.lock().unwrap().is_none(), "{s:?}");
                assert!(!m.app.msg.contains("Signed in"), "{}", m.app.msg);
            }
        }
    }

    #[test]
    fn a_sign_in_that_runs_ends_without_a_word() {
        let _one = store::KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut m, rx) = desk();
        for out in [false, true] {
            m.app.msg.clear();
            m.youtube_in(Some(Login::File("Z:/there/is/no/such/file.txt".into())));
            let all: Vec<Msg> = (0..2).map_while(|_| rx.recv_timeout(Duration::from_secs(20)).ok()).collect();
            assert_eq!(all.len(), 2);
            if out {
                m.app.set.youtube = None;
                m.app.cmds.push(Cmd::SignOut(Service::YouTube));
            }
            m.answers(all);
            assert_eq!((m.app.set.youtube.is_some(), m.app.msg.contains("can't be read")), (!out, !out), "{}", m.app.msg);
        }
    }

    #[test]
    fn a_switch_changed_in_another_window_counts_here_too() {
        let _one = store::KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut m, _rx) = desk();
        for (listen, learns) in [(Some(true), true), (Some(true), false), (Some(false), true)] {
            store::save("config.json", &Settings { listen, ..m.kept.0.clone() }).unwrap();
            m.app.set.volume = if m.app.set.volume == 50 { 51 } else { 50 };
            m.app.cmds.clear();
            m.save_settings();
            assert_eq!((m.app.set.listen, m.app.cmds.iter().any(|c| matches!(c, Cmd::Learn))), (listen, learns));
        }
        // The two for mixing as well. What was changed here stays.
        for (beat, fade, learns) in [(true, 5, true), (true, 7, false), (false, 7, true), (true, 7, true), (true, 0, true)] {
            store::save("config.json", &Settings { beat, fade, ..m.kept.0.clone() }).unwrap();
            m.app.set.volume = if m.app.set.volume == 50 { 51 } else { 50 };
            m.app.cmds.clear();
            m.save_settings();
            assert_eq!((m.app.set.beat, m.app.set.fade, m.app.cmds.iter().any(|c| matches!(c, Cmd::Learn))), (beat, fade, learns));
        }
        store::save("config.json", &Settings { fade: 9, ..m.kept.0.clone() }).unwrap();
        m.app.set.fade = 3;
        m.save_settings();
        assert_eq!(m.app.set.fade, 3);
        let _ = std::fs::remove_file(store::data_dir().join("config.json"));
    }

    #[test]
    fn the_session_is_written_when_it_changed_and_at_the_end() {
        let (mut m, _rx) = desk();
        let file = store::data_dir().join("session.json");
        let written = |m: &mut Main, last: bool| {
            let _ = std::fs::remove_file(&file);
            m.save_session(last);
            while m.writer.as_ref().is_some_and(|w| !w.is_finished()) {
                std::thread::sleep(Duration::from_millis(5));
            }
            file.exists()
        };
        assert!(written(&mut m, false));
        assert!(!written(&mut m, false), "nothing has changed");
        m.app.at += 15.0;
        assert!(written(&mut m, false) && !written(&mut m, false));
        // What couldn't be written is written again.
        m.writer = Some(std::thread::spawn(|| false));
        while !m.writer.as_ref().unwrap().is_finished() {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(written(&mut m, false));
        assert!(written(&mut m, true), "closing always saves");
    }

    #[test]
    fn the_youtube_login_is_not_kept_after_signing_out() {
        let _one = store::KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let stop = AtomicBool::new(false);
        browser::keep("a", &stop).unwrap();
        assert!(browser::read().is_some());
        // The browser hands it over in the moment in which it is signed out.
        stop.store(true, Relaxed);
        assert!(browser::forget() && browser::forget(), "nothing to delete is fine");
        assert!(browser::keep("a", &stop).is_err() && browser::read().is_none());
        // Something that can't be deleted stands in its place.
        let held = store::data_dir().join("youtube.login");
        std::fs::create_dir_all(&held).unwrap();
        assert!(!browser::forget());
        std::fs::remove_dir(held).unwrap();
    }

    /// A list of files that aren't there, so nothing is fetched. The second one came in on the beat, and nobody was told yet.
    fn arriving() -> (Main, Receiver<Msg>, impl Fn(&str) -> Track) {
        let t = |id: &str| Track { service: Service::Local, id: format!("Z:/no/{id}.mp3").into(), title: format!("Song {id}").into(), artist: "a".into(), secs: 200, cover: None };
        let (mut m, rx) = desk();
        m.app.library.saved = vec![t("a"), t("b"), t("c"), t("d")];
        m.app.open_list(0);
        let list = m.app.list.clone();
        let p = m.app.queue.pick_in_list(&list, 0).unwrap();
        m.app.queue.commit(p);
        m.app.key(Key::Char(' '));
        m.app.hear(Event::Started(t("a")));
        m.app.at = 191.0;
        m.app.hear(Event::Mixing(t("b"), Some(191.0)));
        m.app.cmds.clear();
        m.engine.just_in(t("a"), t("b"));
        (m, rx, t)
    }

    fn click(m: &mut Main, is: impl Fn(Act, &App) -> bool) -> Msg {
        m.app.resize(120, 30);
        let s = ui::draw::draw(&m.app, false);
        let (x, y) = (0..30).flat_map(|y| (0..120).map(move |x| (x, y))).filter(|(x, y)| s.act_at(*x, *y).is_some_and(|h| is(h.0, &m.app))).last().expect("it is on the screen");
        m.hits = Some(s);
        Msg::Input(Input::Mouse(event::MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x as u16, row: y as u16, modifiers: KeyModifiers::NONE }))
    }

    #[test]
    fn a_click_means_the_song_before_and_a_key_the_one_that_came_in() {
        // A jump near the end of the song before does nothing to the new one.
        let (mut m, _rx, t) = arriving();
        assert!(m.engine.place().is_none() && m.engine.heard_place().is_none());
        m.together();
        let mut batch = vec![click(&mut m, |a, _| a == Act::Seek), Msg::Input(Input::Key(event::KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE)))];
        m.arrive(&mut batch);
        assert!(batch.len() == 1 && m.app.now() == Some(&t("b")) && m.app.at == 0.0 && !m.app.paused);
        assert!(m.engine.place().is_some_and(|p| p < 0.01), "{:?}", m.engine.place());
        m.answers(batch);
        assert!(m.app.paused, "the key pauses the new one");
        // Nothing came in: everything stays for later.
        let mut batch = vec![click(&mut m, |a, _| a == Act::Seek)];
        m.arrive(&mut batch);
        assert_eq!(batch.len(), 1);
    }

    #[test]
    fn a_song_that_came_in_on_the_beat_is_saved_as_the_playing_one() {
        let (mut m, _rx, t) = arriving();
        m.written = Some(m.app.session());
        assert!(m.written.as_ref().unwrap().same(&m.app.session()));
        m.arrive(&mut Vec::new());
        let s = m.app.session();
        assert!(!m.written.as_ref().unwrap().same(&s) && s.now == Some(t("b")) && s.at == 0.0);
        m.save_session(false);
        assert!(m.written.as_ref().unwrap().same(&s), "it is written");
        m.writer.take().map(|w| w.join());
    }

    /// A song got ready in the moment in which a key was pressed. The key means what plays now.
    #[test]
    fn a_song_that_has_started_cannot_be_cancelled() {
        let t = |id: &str| Track { service: Service::YouTube, id: id.into(), title: format!("Song {id}").into(), artist: "a".into(), secs: 200, cover: None };
        let (mut m, _rx) = desk();
        m.app.library.saved = vec![t("a"), t("b"), t("c")];
        m.app.open_list(0);
        let list = m.app.list.clone();
        let p = m.app.queue.pick_in_list(&list, 0).unwrap();
        m.app.queue.commit(p);
        m.app.hear(Event::Started(t("a")));
        m.app.key(Key::Char('n'));
        assert!(m.app.pending.is_some());
        m.app.cmds.clear();
        m.engine.news.push(News::Started(t("b")));
        let esc = event::KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        m.answers(vec![Msg::Input(Input::Key(esc))]);
        assert!(!m.app.cmds.iter().any(|c| matches!(c, Cmd::Cancel)) && !m.app.msg.contains("Cancelled"), "{}", m.app.msg);
        assert_eq!(m.app.now(), Some(&t("b")));
    }
}
