//! The media keys and the song in Windows' own media panel.
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::{MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsTimelineProperties};
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::core::{HSTRING, Result, factory};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostMessageW, RegisterClassW, WM_APP, WM_CLOSE, WNDCLASSW, WS_OVERLAPPEDWINDOW};
use windows_sys::core::w;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    /// Windows turns the play/pause key into `Play` or `Pause` itself, so this one doesn't come from the panel.
    #[allow(dead_code)]
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    Seek(f64),
}

pub struct Now<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    /// An https address.
    pub cover: Option<&'a str>,
    pub secs: f64,
    pub at: f64,
    pub playing: bool,
    /// Seconds of the song that pass in one second.
    pub rate: f64,
}

/// What Windows was last told.
struct Told {
    title: String,
    artist: String,
    cover: Option<String>,
    secs: f64,
    at: f64,
    playing: bool,
    rate: f64,
    when: Instant,
}

#[derive(Debug, PartialEq)]
enum Change {
    Gone,
    To { song: Option<Song>, time: Option<(f64, f64)>, playing: Option<bool>, rate: Option<f64> },
}

#[derive(Debug, PartialEq)]
struct Song {
    title: String,
    artist: String,
    cover: Option<String>,
}

/// What has to be sent, and remember it as sent.
fn change(told: &mut Option<Told>, now: Option<&Now>, when: Instant) -> Option<Change> {
    let Some(n) = now else {
        return told.take().map(|_| Change::Gone);
    };
    let Some(t) = told else {
        *told = Some(Told { title: n.title.into(), artist: n.artist.into(), cover: n.cover.map(Into::into), secs: n.secs, at: n.at, playing: n.playing, rate: n.rate, when });
        return Some(Change::To { song: Some(Song { title: n.title.into(), artist: n.artist.into(), cover: n.cover.map(Into::into) }), time: Some((n.secs, n.at)), playing: Some(n.playing), rate: Some(n.rate) });
    };
    let song = (t.title != n.title || t.artist != n.artist || t.cover.as_deref() != n.cover).then(|| {
        (t.title, t.artist, t.cover) = (n.title.into(), n.artist.into(), n.cover.map(Into::into));
        Song { title: t.title.clone(), artist: t.artist.clone(), cover: t.cover.clone() }
    });
    // Windows counts on by itself; it needs the position after a jump, and every few seconds to stay right.
    let gone = when.duration_since(t.when).as_secs_f64();
    let expected = if t.playing { t.at + gone * t.rate } else { t.at };
    let playing = (t.playing != n.playing).then_some(n.playing);
    let rate = (t.rate != n.rate).then_some(n.rate);
    let time = (song.is_some() || playing.is_some() || rate.is_some() || span(t.secs) != span(n.secs) || (n.at - expected).abs() > 1.0 || (n.playing && gone >= 5.0)).then_some((n.secs, n.at));
    if time.is_some() {
        (t.secs, t.at, t.when) = (n.secs, n.at, when);
    }
    (t.playing, t.rate) = (n.playing, n.rate);
    (song.is_some() || time.is_some() || playing.is_some()).then_some(Change::To { song, time, playing, rate })
}

/// Seconds as Windows counts them. Not a number becomes 0.
fn span(secs: f64) -> TimeSpan {
    TimeSpan { Duration: (secs.clamp(0.0, 1e9) * 1e7) as i64 }
}

pub struct Panel {
    /// None once it is closing.
    send: Option<Sender<Change>>,
    told: Mutex<Option<Told>>,
    /// The hidden window, as a number so that any thread can use it.
    window: isize,
    ended: Mutex<Receiver<()>>,
}

impl Panel {
    /// None when Windows doesn't offer it; the player works without.
    pub fn new(press: impl Fn(Press) + Send + Sync + 'static) -> Option<Panel> {
        let (send, changes) = channel();
        let (ready, started) = channel();
        let (end, ended) = channel();
        std::thread::Builder::new()
            .name("media".into())
            .stack_size(256 << 10)
            .spawn(move || {
                run(Arc::new(press), &changes, &ready);
                let _ = end.send(());
            })
            .ok()?;
        let window = started.recv_timeout(Duration::from_secs(3)).ok()?;
        Some(Panel { send: Some(send), told: Mutex::new(None), window, ended: Mutex::new(ended) })
    }

    /// Never waits for Windows; only sends what changed.
    pub fn show(&self, now: Option<&Now>) {
        let Ok(mut told) = self.told.lock() else { return };
        if let (Some(c), Some(send)) = (change(&mut told, now, Instant::now()), &self.send) {
            let _ = send.send(c);
            self.wake();
        }
    }

    fn wake(&self) {
        unsafe { PostMessageW(self.window as HWND, WM_APP, 0, 0) };
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.send = None;
        self.wake();
        if let Ok(ended) = self.ended.get_mut() {
            let _ = ended.recv_timeout(Duration::from_millis(900));
        }
    }
}

/// Only the panel's own thread ends the window: being asked to close is ignored.
unsafe extern "system" fn on_message(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if m == WM_CLOSE { 0 } else { unsafe { DefWindowProcW(w, m, a, b) } }
}

/// The panel's thread: a window that is never shown, because Windows ties the media controls to one.
fn run(press: Arc<dyn Fn(Press) + Send + Sync>, changes: &Receiver<Change>, ready: &Sender<isize>) {
    unsafe {
        // Keeps COM up for as long as the program runs; `windows` holds on to what it got from it.
        let _ = CoIncrementMTAUsage();
        // Otherwise the panel gets the name of the exe file.
        SetCurrentProcessExplicitAppUserModelID(w!("TermiPlay"));
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), lpszClassName: w!("TermiPlayMedia"), ..std::mem::zeroed() };
        RegisterClassW(&class);
        let null = std::ptr::null_mut();
        let window = CreateWindowExW(0, class.lpszClassName, w!("TermiPlay"), WS_OVERLAPPEDWINDOW, 0, 0, 0, 0, null, null, null, std::ptr::null());
        if window.is_null() {
            return;
        }
        if let Ok(c) = controls(window, press) {
            if ready.send(window as isize).is_ok() {
                listen(&c, changes);
            }
            let _ = clear(&c);
        }
        DestroyWindow(window);
    }
}

fn controls(window: HWND, press: Arc<dyn Fn(Press) + Send + Sync>) -> Result<SystemMediaTransportControls> {
    let c: SystemMediaTransportControls = unsafe { factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?.GetForWindow(windows::Win32::Foundation::HWND(window))? };
    // Not listed before there is a song.
    c.SetIsEnabled(false)?;
    c.SetIsPlayEnabled(true)?;
    c.SetIsPauseEnabled(true)?;
    c.SetIsNextEnabled(true)?;
    c.SetIsPreviousEnabled(true)?;
    c.SetIsStopEnabled(true)?;
    let p = press.clone();
    c.ButtonPressed(&TypedEventHandler::new(move |_, e: windows::core::Ref<windows::Media::SystemMediaTransportControlsButtonPressedEventArgs>| {
        match e.ok()?.Button()? {
            Button::Play => p(Press::Play),
            Button::Pause => p(Press::Pause),
            Button::Next => p(Press::Next),
            Button::Previous => p(Press::Previous),
            Button::Stop => p(Press::Stop),
            _ => {}
        }
        Ok(())
    }))?;
    c.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, e: windows::core::Ref<windows::Media::PlaybackPositionChangeRequestedEventArgs>| {
        press(Press::Seek(e.ok()?.RequestedPlaybackPosition()?.Duration.max(0) as f64 / 1e7));
        Ok(())
    }))?;
    Ok(c)
}

/// Until the `Panel` is dropped.
fn listen(c: &SystemMediaTransportControls, changes: &Receiver<Change>) {
    use std::sync::mpsc::TryRecvError::{Disconnected, Empty};
    let mut m: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) } > 0 {
        if m.message != WM_APP {
            unsafe { DispatchMessageW(&m) };
            continue;
        }
        loop {
            match changes.try_recv() {
                // Music plays on without the panel, so nobody needs to hear of an error.
                Ok(x) => drop(apply(c, x)),
                Err(Empty) => break,
                Err(Disconnected) => return,
            }
        }
    }
}

fn apply(c: &SystemMediaTransportControls, x: Change) -> Result<()> {
    let Change::To { song, time, playing, rate } = x else { return clear(c) };
    if let Some(s) = song {
        c.SetIsEnabled(true)?;
        let d = c.DisplayUpdater()?;
        d.SetType(MediaPlaybackType::Music)?;
        let m = d.MusicProperties()?;
        m.SetTitle(&HSTRING::from(s.title))?;
        m.SetArtist(&HSTRING::from(s.artist))?;
        let cover = s.cover.filter(|u| u.starts_with("https://")).and_then(|u| RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&HSTRING::from(u)).ok()?).ok());
        d.SetThumbnail(cover.as_ref())?;
        d.Update()?;
    }
    if let Some(p) = playing {
        c.SetPlaybackStatus(if p { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
    }
    if let Some(r) = rate {
        c.SetPlaybackRate(r)?;
    }
    if let Some((secs, at)) = time {
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        let (end, at) = (span(secs), span(at.min(secs)));
        t.SetEndTime(end)?;
        t.SetMaxSeekTime(end)?;
        t.SetPosition(at)?;
        c.UpdateTimelineProperties(&t)?;
    }
    Ok(())
}

fn clear(c: &SystemMediaTransportControls) -> Result<()> {
    c.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
    let d = c.DisplayUpdater()?;
    d.ClearAll()?;
    d.Update()?;
    c.SetIsEnabled(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(title: &str, at: f64, playing: bool) -> Now<'_> {
        Now { title, artist: "b", cover: None, secs: 200.0, at, playing, rate: 1.0 }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let (mut told, t) = (None, Instant::now());
        let after = |s: f64| t + Duration::from_secs_f64(s);
        assert_eq!(change(&mut told, None, t), None);
        let song = |title: &str| Some(Song { title: title.into(), artist: "b".into(), cover: None });
        assert_eq!(change(&mut told, Some(&now("a", 0.0, true)), t), Some(Change::To { song: song("a"), time: Some((200.0, 0.0)), playing: Some(true), rate: Some(1.0) }));
        // It plays on as expected.
        assert_eq!(change(&mut told, Some(&now("a", 2.0, true)), after(2.0)), None);
        // A jump.
        assert_eq!(change(&mut told, Some(&now("a", 90.0, true)), after(3.0)), Some(Change::To { song: None, time: Some((200.0, 90.0)), playing: None, rate: None }));
        // Now and then.
        assert_eq!(change(&mut told, Some(&now("a", 95.0, true)), after(8.0)), Some(Change::To { song: None, time: Some((200.0, 95.0)), playing: None, rate: None }));
        // Paused, and then nothing for as long as it stays so.
        assert_eq!(change(&mut told, Some(&now("a", 96.0, false)), after(9.0)), Some(Change::To { song: None, time: Some((200.0, 96.0)), playing: Some(false), rate: None }));
        assert_eq!(change(&mut told, Some(&now("a", 96.0, false)), after(99.0)), None);
        assert_eq!(change(&mut told, Some(&now("c", 96.0, false)), after(99.0)), Some(Change::To { song: song("c"), time: Some((200.0, 96.0)), playing: None, rate: None }));
        // A length nobody knows isn't sent over and over.
        let unknown = Now { secs: f64::NAN, ..now("c", 0.0, false) };
        assert!(change(&mut told, Some(&unknown), after(99.0)).is_some());
        assert_eq!(change(&mut told, Some(&unknown), after(99.0)), None);
        assert_eq!(change(&mut told, None, after(99.0)), Some(Change::Gone));
        assert_eq!(change(&mut told, None, after(99.0)), None);
    }

    #[test]
    fn a_slow_song_is_counted_slowly() {
        let (mut told, t) = (None, Instant::now());
        let after = |s: f64| t + Duration::from_secs_f64(s);
        let at = |at: f64, rate: f64| Now { rate, ..now("a", at, true) };
        change(&mut told, Some(&at(0.0, 0.5)), t);
        assert_eq!(change(&mut told, Some(&at(2.0, 0.5)), after(4.0)), None, "half as far in four seconds");
        assert!(change(&mut told, Some(&at(4.0, 0.5)), after(4.5)).is_some(), "a jump");
        // Another speed has to be told at once, or Windows counts on with the old one.
        assert!(change(&mut told, Some(&at(4.5, 1.5)), after(5.5)).is_some());
        assert_eq!(change(&mut told, Some(&at(10.5, 1.5)), after(9.5)), None);
    }

    #[test]
    fn times_are_always_usable() {
        assert_eq!(span(1.5).Duration, 15_000_000);
        for bad in [f64::NAN, -3.0, f64::NEG_INFINITY] {
            assert_eq!(span(bad).Duration, 0);
        }
        assert!(span(f64::INFINITY).Duration > 0);
    }
}
