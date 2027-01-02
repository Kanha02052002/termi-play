//! Connects and disconnects headphones that are paired with Windows already, the way Windows' own sound settings do it:
//! a request to Windows' Bluetooth sound driver (KSPROPERTY_ONESHOT_RECONNECT and _DISCONNECT, sent through IKsControl).
//! Nothing is paired, unpaired, removed or searched for. A request can hang, so each has its own thread, one at a time.
use super::output::Kind;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// How often to look whether it has happened, and how many times.
const LOOK: Duration = Duration::from_secs(1);
const LOOKS: usize = 12;

/// A paired sound device.
#[derive(Clone, PartialEq, Debug)]
pub struct Near {
    /// Never shown or logged.
    pub address: u64,
    pub name: String,
    pub kind: Kind,
    pub connected: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Order {
    Look,
    /// Connect this one, or disconnect it.
    Turn(u64, bool),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// It isn't paired any more.
    Gone,
    /// The driver doesn't take the request.
    Refused,
    /// It was asked, and nothing happened.
    Nothing,
    /// The request before hasn't come back.
    Busy,
}

#[derive(Clone, PartialEq, Debug)]
pub enum News {
    All(Vec<Near>),
    Done(u64, bool, Result<(), Why>),
}

/// Windows, or what stands in for it in tests.
pub trait Hand {
    fn all(&self) -> Vec<Near>;
    /// True when the driver took the request. That doesn't say that it worked.
    fn ask(&self, to: u64, on: bool) -> bool;
}

fn turn(h: &dyn Hand, to: u64, on: bool, wait: &dyn Fn(Duration)) -> Result<(), Why> {
    let is = || h.all().into_iter().find(|n| n.address == to).map(|n| n.connected);
    if is().ok_or(Why::Gone)? == on {
        return Ok(());
    }
    if !h.ask(to, on) {
        return Err(Why::Refused);
    }
    for _ in 0..LOOKS {
        wait(LOOK);
        if is() == Some(on) {
            return Ok(());
        }
    }
    Err(Why::Nothing)
}

/// The same device has an output for music and one for calls.
fn once(all: impl Iterator<Item = Near>) -> Vec<Near> {
    let mut o: Vec<Near> = Vec::new();
    for n in all.take(64) {
        match o.iter_mut().find(|x| x.address == n.address) {
            Some(x) => x.connected |= n.connected,
            None => o.push(n),
        }
    }
    o.sort_by(|a, b| (!a.connected, a.name.to_lowercase(), a.address).cmp(&(!b.connected, b.name.to_lowercase(), b.address)));
    o
}

static BUSY: AtomicBool = AtomicBool::new(false);

struct Turn;

impl Drop for Turn {
    fn drop(&mut self) {
        BUSY.store(false, Relaxed);
    }
}

/// Never waits. The answers come from another thread.
pub fn work(o: Order, say: impl Fn(News) + Send + 'static) {
    if BUSY.swap(true, Relaxed) {
        if let Order::Turn(to, on) = o {
            say(News::Done(to, on, Err(Why::Busy)));
        }
        return;
    }
    let mine = Turn;
    let _ = std::thread::Builder::new().name("paired headphones".into()).stack_size(512 << 10).spawn(move || {
        let _mine = mine;
        let _com = super::output::Com::new();
        if let Order::Turn(to, on) = o {
            say(News::Done(to, on, turn(&Windows, to, on, &std::thread::sleep)));
        }
        say(News::All(Windows.all()));
    });
}

struct Windows;

impl Hand for Windows {
    fn all(&self) -> Vec<Near> {
        once(super::output::blue_all().into_iter().filter_map(|(o, connected)| Some(Near { address: o.address?, name: o.name, kind: o.kind, connected })))
    }
    fn ask(&self, to: u64, on: bool) -> bool {
        let mine = super::output::blue_all().into_iter().filter(|o| o.0.address == Some(to));
        // Both its outputs are asked, or the other one would stay connected.
        mine.fold(false, |took, (o, _)| request(&o.id, on).is_ok() || took)
    }
}

fn request(id: &str, on: bool) -> windows::core::Result<()> {
    use windows::Win32::Media::Audio::{IDeviceTopology, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::Media::KernelStreaming::{IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_DISCONNECT, KSPROPERTY_ONESHOT_RECONNECT, KSPROPSETID_BtAudio, KSPROPERTY_TYPE_GET};
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
    use windows::core::{HSTRING, PCWSTR};
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        // From the output to the driver behind it, as Microsoft describes under "Using the IKsControl Interface to Access Audio Properties".
        let end: IDeviceTopology = all.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None)?;
        let name = end.GetConnector(0)?.GetDeviceIdConnectedTo()?;
        let driver = all.GetDevice(PCWSTR(name.0));
        CoTaskMemFree(Some(name.0.cast()));
        let control: IKsControl = driver?.Activate(CLSCTX_ALL, None)?;
        let what = if on { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
        let ask = KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: what.0 as u32, Flags: KSPROPERTY_TYPE_GET } } };
        let mut n = 0;
        control.KsProperty(&ask, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fake {
        on: Cell<bool>,
        takes: bool,
        /// Looks until it happens.
        after: Cell<usize>,
        asked: RefCell<Vec<(u64, bool)>>,
    }

    fn near(address: u64, name: &str, connected: bool) -> Near {
        Near { address, name: name.into(), kind: Kind::Buds, connected }
    }

    impl Hand for Fake {
        fn all(&self) -> Vec<Near> {
            if let Some((_, to)) = self.asked.borrow().last() {
                match self.after.get() {
                    0 => self.on.set(*to),
                    n => self.after.set(n - 1),
                }
            }
            vec![near(1, "a", self.on.get()), near(2, "b", false)]
        }
        fn ask(&self, to: u64, on: bool) -> bool {
            self.asked.borrow_mut().push((to, on));
            self.takes
        }
    }

    #[test]
    fn it_only_counts_when_it_really_happened() {
        let try_it = |on: bool, takes: bool, after: usize, to: (u64, bool)| {
            let f = Fake { on: Cell::new(on), takes, after: Cell::new(after), asked: RefCell::default() };
            let waits = Cell::new(0);
            let r = turn(&f, to.0, to.1, &|_| waits.set(waits.get() + 1));
            (r, f.asked.borrow().len(), waits.get())
        };
        assert_eq!(try_it(false, true, 3, (1, true)), (Ok(()), 1, 4));
        assert_eq!(try_it(true, true, 0, (1, false)), (Ok(()), 1, 1));
        assert_eq!(try_it(true, true, 0, (1, true)), (Ok(()), 0, 0), "nothing to do");
        assert_eq!(try_it(false, true, 99, (1, true)), (Err(Why::Nothing), 1, LOOKS));
        assert_eq!(try_it(false, false, 0, (1, true)), (Err(Why::Refused), 1, 0));
        assert_eq!(try_it(false, true, 0, (3, true)), (Err(Why::Gone), 0, 0), "never one that isn't paired");
    }

    #[test]
    fn each_device_is_there_once_and_the_connected_ones_first() {
        let all = once([near(1, "b", false), near(2, "c", false), near(1, "b", true), near(3, "A", false)].into_iter());
        assert_eq!(all, [near(1, "b", true), near(3, "A", false), near(2, "c", false)]);
    }

    /// Lists what is paired, and looks for the driver behind each. Connects and disconnects nothing. cargo test live_paired -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_paired() {
        let _com = super::super::output::Com::new();
        let from = std::time::Instant::now();
        for n in Windows.all() {
            println!("{:?}, connected: {}", n.kind, n.connected);
        }
        println!("{} ms", from.elapsed().as_millis());
    }
}
