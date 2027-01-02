//! Listening by Bluetooth LE for the battery of AirPods and Beats, only while an `Ears` lives.
//!
//! Strangers' AirPods say the same things without a name or a lasting address. So one sender is chosen: of the wanted model, near
//! (-70 dBm), heard steadily for some seconds, and clearly (10 dB) nearer than every other one; it is followed while it is heard,
//! however near others come. When it went silent, only one that is alone and fits what was known takes its place.
//!
//! The limit that remains: AirPods change their address every few minutes, and then nobody can tell two alike pairs apart. A
//! stranger's pair that is alone, near and fits is taken for the own one; so is the nearest pair at the very start, or after ten
//! minutes of silence.
use super::apple::Said;
use super::{Charge, State};
use std::time::{Duration, Instant};

/// Farther away than this is not at this PC. In 16ths of a dBm, like all averages here.
const NEAR: i32 = -70 * 16;
const CLEARLY: i32 = 10 * 16;
/// A sender is forgotten this long after its last message.
const RECENT: Duration = Duration::from_secs(30);
const STEADY: Duration = Duration::from_secs(3);
const TIMES: u32 = 3;
/// Whether they are worn starts and stops the music: told only of a sender followed for this long ...
const FOLLOWED: Duration = Duration::from_secs(15);
/// ... and heard this lately.
const FRESH: Duration = Duration::from_secs(5);
/// The last good state is given for this long.
const KEEP: Duration = Duration::from_secs(600);

/// One sender. The address changes every few minutes, lives only here, and is never shown or stored.
#[derive(Clone, Copy)]
struct Seen {
    from: u64,
    said: Said,
    first: Instant,
    last: Instant,
    times: u32,
    /// Average.
    signal: i32,
}

/// What was clear last.
#[derive(Clone, Copy)]
struct Known {
    said: Said,
    at: Instant,
    /// The sender that is followed, and since when. None when several near ones said the same.
    who: Option<(u64, Instant)>,
}

/// Everybody around, in a fixed room.
struct Crowd {
    product: Option<u16>,
    seen: [Option<Seen>; 16],
    good: Option<Known>,
}

impl Crowd {
    fn new(product: Option<u16>) -> Crowd {
        Crowd { product, seen: [None; 16], good: None }
    }

    fn hear(&mut self, from: u64, dbm: i16, said: Said, now: Instant) {
        if self.product.is_some_and(|p| p != said.product) {
            return;
        }
        // -127: Windows couldn't measure it. A new one then counts as there, but far away.
        let measured = (-126..=20).contains(&dbm).then_some(i32::from(dbm) * 16);
        for s in &mut self.seen {
            *s = s.filter(|s| now.saturating_duration_since(s.last) <= RECENT);
        }
        if let Some(s) = self.seen.iter_mut().flatten().find(|s| s.from == from) {
            *s = Seen { said, last: now, times: s.times.saturating_add(1), signal: s.signal + (measured.unwrap_or(s.signal) - s.signal) / 4, ..*s };
        } else {
            let new = Seen { from, said, first: now, last: now, times: 1, signal: measured.unwrap_or(-127 * 16) };
            // When it is full, the farthest one goes, but never the one that is followed.
            let followed = self.good.and_then(|g| g.who).map(|w| w.0);
            let others = self.seen.iter_mut().filter(|s| s.is_none_or(|s| Some(s.from) != followed));
            let Some(place) = others.min_by_key(|s| s.map_or(i32::MIN, |s| s.signal)) else { return };
            if place.is_none_or(|s| s.signal < new.signal) {
                *place = Some(new);
            }
        }
        if let Some(good) = decide(&self.seen, self.good, now) {
            self.good = Some(good);
        }
    }

    fn now(&self, now: Instant) -> Option<(State, Instant)> {
        let g = self.good.filter(|g| now.saturating_duration_since(g.at) < KEEP)?;
        let sure = g.who.is_some_and(|(_, since)| now.saturating_duration_since(since) >= FOLLOWED) && now.saturating_duration_since(g.at) <= FRESH;
        Some((Said { worn: g.said.worn.filter(|_| sure), ..g.said }.state(), g.at))
    }
}

/// Which of the senders are the AirPods in use, and what they say. None when nothing new is clear.
fn decide(seen: &[Option<Seen>], before: Option<Known>, now: Instant) -> Option<Known> {
    let recent = || seen.iter().flatten().filter(|s| now.saturating_duration_since(s.last) <= RECENT);
    let before = before.filter(|b| now.saturating_duration_since(b.at) < KEEP);
    let followed = before.and_then(|b| b.who);
    if let Some(s) = followed.and_then(|w| recent().find(|s| s.from == w.0)) {
        return tells(s.said).then_some(Known { said: s.said, at: s.last, who: followed });
    }
    let best = recent().max_by_key(|s| s.signal)?;
    if best.signal < NEAR || best.times < TIMES || best.last.saturating_duration_since(best.first) < STEADY {
        return None;
    }
    let (mut said, mut alone) = (best.said, true);
    for s in recent().filter(|s| s.from != best.from) {
        // In place of a silent one only somebody who is alone: of two, the nearer one could be the stranger.
        if followed.is_some() {
            return None;
        }
        if s.signal + CLEARLY > best.signal {
            alike(best.said, s.said)?;
            said = alike(said, s.said)?;
            alone = false;
        }
    }
    let ok = tells(said) && before.is_none_or(|b| fits(b.said, said));
    ok.then_some(Known { said, at: best.last, who: alone.then_some((best.from, now)) })
}

/// Whether it says the battery of an earphone.
fn tells(s: Said) -> bool {
    s.left.or(s.right).or(s.whole).is_some()
}

/// What both say. None when they contradict each other.
fn alike(a: Said, b: Said) -> Option<Said> {
    let both = |a: Option<Charge>, b: Option<Charge>| match (a, b) {
        (Some(a), Some(b)) => (a == b).then_some(Some(a)),
        _ => Some(None),
    };
    (a.product == b.product).then_some(())?;
    Some(Said { product: a.product, left: both(a.left, b.left)?, right: both(a.right, b.right)?, case: both(a.case, b.case)?, whole: both(a.whole, b.whole)?, worn: a.worn.filter(|_| a.worn == b.worn) })
}

/// Whether the same pair could say this a little later. Without an earphone that both tell of, nothing shows that it is.
fn fits(a: Said, b: Said) -> bool {
    let all = || [a.left.zip(b.left), a.right.zip(b.right), a.whole.zip(b.whole)].into_iter().flatten();
    let near = |(a, b): (Charge, Charge)| a.charging == b.charging && a.percent.abs_diff(b.percent) <= 10;
    a.product == b.product && all().next().is_some() && all().chain(a.case.zip(b.case)).all(near)
}

// ---- Windows ----
use super::apple;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use windows::Devices::Bluetooth::Advertisement::{BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher, BluetoothLEAdvertisementWatcherStatus as Status, BluetoothLEManufacturerData, BluetoothLEScanningMode};
use windows::Devices::Bluetooth::BluetoothAdapter;
use windows::Foundation::TypedEventHandler;
use windows::Win32::System::WinRT::IBufferByteAccess;
use windows::core::{Interface, Result};

const APPLE: u16 = 0x004C;
/// An LE message of this kind has room for 27 bytes of Apple's.
const MOST: usize = 64;

/// Listens as long as it lives. Windows calls us for each message; no thread of ours waits, and nothing is sent.
pub struct Ears {
    radio: Radio,
    crowd: Arc<Mutex<Crowd>>,
    looked: Mutex<Instant>,
}

/// Start to listen for the earphones with this product number (`apple::product`). Without a number any model counts, which is
/// less sure. None: no Bluetooth LE here, or a model that can't be read.
/// While Bluetooth is switched off this is None or an `Ears` that hears nothing; it goes on when Bluetooth is back.
/// May take a moment (at most about 3 seconds), so not while drawing.
pub fn listen(product: Option<u16>) -> Option<Ears> {
    if product.is_some_and(|p| apple::model(p).is_none()) || !has_le() {
        return None;
    }
    let crowd = Arc::new(Mutex::new(Crowd::new(product)));
    let to = crowd.clone();
    let radio = Radio::start(move |from, dbm, data| {
        if let Some(said) = apple::said(data) {
            lock(&to).hear(from, dbm, said, Instant::now());
        }
    });
    Some(Ears { radio: radio.ok()?, crowd, looked: Mutex::new(Instant::now()) })
}

impl Ears {
    /// The newest state that was clear, and when it was heard. None when there was none in the last 10 minutes.
    /// `worn` is None while it isn't sure. Going from None to "not worn" doesn't mean that one was taken out just now.
    pub fn now(&self) -> Option<(State, Instant)> {
        self.again();
        lock(&self.crowd).now(Instant::now())
    }

    /// Windows stops listening when Bluetooth is switched off, or the PC slept. Looks at most every 30 seconds.
    fn again(&self) {
        let mut looked = lock(&self.looked);
        if looked.elapsed() >= Duration::from_secs(30) {
            *looked = Instant::now();
            if self.radio.0.Status().is_ok_and(|s| s == Status::Aborted || s == Status::Stopped) {
                let _ = self.radio.0.Start();
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn has_le() -> bool {
    let ask = || -> Result<bool> {
        let adapter = BluetoothAdapter::GetDefaultAsync()?;
        let end = Instant::now() + Duration::from_secs(3);
        while adapter.Status()?.0 == 0 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        // An error when there is no adapter, or no answer yet.
        adapter.GetResults()?.IsLowEnergySupported()
    };
    ask().unwrap_or(false)
}

struct Radio(BluetoothLEAdvertisementWatcher, i64);

impl Radio {
    /// `heard` gets the sender, the strength in dBm, and Apple's bytes.
    fn start(heard: impl Fn(u64, i16, &[u8]) + Send + 'static) -> Result<Radio> {
        let w = BluetoothLEAdvertisementWatcher::new()?;
        // Passive: it only listens, and asks nobody for more.
        w.SetScanningMode(BluetoothLEScanningMode::Passive)?;
        let apple = BluetoothLEManufacturerData::new()?;
        apple.SetCompanyId(APPLE)?;
        w.AdvertisementFilter()?.Advertisement()?.ManufacturerData()?.Append(&apple)?;
        let token = w.Received(&TypedEventHandler::new(move |_, e: windows::core::Ref<BluetoothLEAdvertisementReceivedEventArgs>| {
            // One that can't be read is left out.
            let _ = e.ok().and_then(|e| each(e, &heard));
            Ok(())
        }))?;
        let radio = Radio(w, token);
        radio.0.Start()?;
        Ok(radio)
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        let _ = self.0.Stop();
        let _ = self.0.RemoveReceived(self.1);
    }
}

fn each(e: &BluetoothLEAdvertisementReceivedEventArgs, heard: &impl Fn(u64, i16, &[u8])) -> Result<()> {
    let parts = e.Advertisement()?.ManufacturerData()?;
    for i in 0..parts.Size()?.min(4) {
        let part = parts.GetAt(i)?;
        if part.CompanyId()? != APPLE {
            continue;
        }
        let data = part.Data()?;
        let len = data.Length()? as usize;
        if len == 0 || len > MOST {
            continue;
        }
        let at = unsafe { data.cast::<IBufferByteAccess>()?.Buffer()? };
        if !at.is_null() {
            // The buffer holds `len` bytes, and `data` keeps it until the end of this round.
            heard(e.BluetoothAddress()?, e.RawSignalStrengthInDBm()?, unsafe { std::slice::from_raw_parts(at, len) });
        }
    }
    Ok(())
}

// ---- tests ----
#[cfg(test)]
mod tests {
    use super::*;

    const PRO: u16 = 0x2014;

    fn said(left: u8, right: u8) -> Said {
        let c = |n: u8| (n <= 10).then_some(Charge { percent: n * 10, charging: false });
        Said { product: PRO, left: c(left), right: c(right), case: None, whole: None, worn: Some([true, true]) }
    }

    struct Room {
        crowd: Crowd,
        start: Instant,
    }

    impl Room {
        fn new() -> Room {
            Room { crowd: Crowd::new(Some(PRO)), start: Instant::now() }
        }
        fn hear(&mut self, ms: u64, from: u64, dbm: i16, said: Said) {
            self.crowd.hear(from, dbm, said, self.start + Duration::from_millis(ms));
        }
        /// Left and right in steps of 10 %, 15 for unknown.
        fn shows(&self, ms: u64) -> Option<(u8, u8)> {
            let p = |c: Option<Charge>| c.map_or(15, |c| c.percent / 10);
            self.crowd.now(self.start + Duration::from_millis(ms)).map(|(s, _)| (p(s.left), p(s.right)))
        }
    }

    #[test]
    fn air_shows_near_and_steady_ones_only() {
        let mut r = Room::new();
        for (i, ms) in [0, 1000, 2000].into_iter().enumerate() {
            r.hear(ms, 1, -55, said(8, 7));
            assert_eq!(r.shows(ms), None, "{i}");
        }
        r.hear(3000, 1, -55, said(8, 7));
        assert_eq!(r.shows(3000), Some((8, 7)));
        // Someone at the other end of the room, alone; one that can't be measured; another model.
        let mut r = Room::new();
        for ms in (0..60_000).step_by(1000) {
            r.hear(ms, 1, -78, said(8, 7));
            r.hear(ms, 2, -127, said(8, 7));
            r.hear(ms, 3, -40, Said { product: 0x200E, ..said(8, 7) });
        }
        assert_eq!(r.shows(60_000), None);
    }

    #[test]
    fn air_a_stranger_as_near_shows_nothing() {
        let mut r = Room::new();
        for ms in (0..60_000).step_by(500) {
            r.hear(ms, 1, -55, said(8, 7));
            r.hear(ms + 100, 2, -58, said(3, 7));
        }
        assert_eq!(r.shows(60_000), None);
        // He goes away: clear. He comes back: the one that is followed stays.
        for ms in (60_000..95_000).step_by(500) {
            r.hear(ms, 1, -55, said(8, 7));
        }
        assert_eq!(r.shows(95_000), Some((8, 7)));
        for ms in (95_000..120_000).step_by(500) {
            r.hear(ms, 2, -52, said(3, 7));
            r.hear(ms + 100, 1, -55, said(8, 7));
        }
        assert_eq!(r.shows(120_000), Some((8, 7)));
        let heard = r.crowd.now(r.start + Duration::from_secs(120)).unwrap().1;
        assert!(heard >= r.start + Duration::from_secs(119));
    }

    #[test]
    fn air_a_stranger_farther_away_is_ignored() {
        let mut r = Room::new();
        for ms in (0..20_000).step_by(500) {
            r.hear(ms, 2, -69, said(3, 2));
            r.hear(ms + 100, 1, -50, said(8, 7));
            assert!(matches!(r.shows(ms + 100), None | Some((8, 7))), "{ms}");
        }
        assert_eq!(r.shows(20_000), Some((8, 7)));
    }

    #[test]
    fn air_only_what_all_near_ones_say() {
        // Both earphones of one pair send; only one knows the case.
        let case = Some(Charge { percent: 50, charging: false });
        let mut r = Room::new();
        for ms in (0..5000).step_by(500) {
            r.hear(ms, 1, -55, said(8, 7));
            r.hear(ms + 100, 2, -60, Said { case, worn: Some([true, false]), ..said(8, 7) });
        }
        let s = r.crowd.now(r.start + Duration::from_secs(5)).unwrap().0;
        assert_eq!((s.left.map(|c| c.percent), s.right.map(|c| c.percent), s.case, s.worn), (Some(80), Some(70), None, None));
        // With any model: two different ones as near are not clear either.
        let mut r = Room::new();
        r.crowd = Crowd::new(None);
        for ms in (0..5000).step_by(500) {
            r.hear(ms, 1, -55, said(8, 7));
            r.hear(ms + 100, 2, -60, Said { product: 0x200E, ..said(8, 7) });
        }
        assert_eq!(r.shows(5000), None);
    }

    #[test]
    fn air_gone_and_back() {
        let mut r = Room::new();
        for ms in (0..5000).step_by(500) {
            r.hear(ms, 1, -55, said(8, 7));
        }
        // Silent: the last one stays for a while, with its time, and then goes.
        assert_eq!(r.shows(300_000), Some((8, 7)));
        assert_eq!(r.shows(700_000), None);
        // Back with a new address: steady first.
        r.hear(700_000, 9, -55, said(6, 5));
        assert_eq!(r.shows(700_000), None);
        for ms in (700_500..704_000).step_by(500) {
            r.hear(ms, 9, -55, said(6, 5));
        }
        assert_eq!(r.shows(704_000), Some((6, 5)));
        // Gone; someone else of the same model sits down here. Nothing of his is shown until the own one is forgotten.
        for ms in (740_000..1_303_000).step_by(500) {
            r.hear(ms, 5, -55, said(2, 2));
            assert_eq!(r.shows(ms), Some((6, 5)), "{ms}");
        }
        for ms in (1_303_000..1_310_000).step_by(500) {
            r.hear(ms, 5, -55, said(2, 2));
        }
        assert_eq!(r.shows(1_310_000), Some((2, 2)));
    }

    #[test]
    fn air_empty_messages_and_a_full_room() {
        let mut r = Room::new();
        for ms in (0..5000).step_by(500) {
            r.hear(ms, 1, -55, said(15, 15));
        }
        assert_eq!(r.shows(5000), None);
        // A thousand far ones don't push out the near one, and need no more room.
        for n in 0..1000u64 {
            r.hear(5000 + n * 10, 100 + n, -90, said(1, 1));
            r.hear(5001 + n * 10, 1, -50, said(8, 7));
        }
        assert_eq!(r.shows(15_000), Some((8, 7)));
    }

    /// Recorded with AirPods 4 by a user of AirPodsDesktop who saw the numbers jump between his own and strangers' ones.
    /// Milliseconds, sender, left, right, dBm. His own were 90 and 90, sender 2.
    #[test]
    fn air_recorded_crowds() {
        const A: &[(u64, u64, u8, u8, i16)] = &[(110, 1, 4, 15, -69), (370, 2, 9, 9, -52), (483, 1, 4, 15, -70), (1775, 1, 4, 15, -70), (2520, 1, 4, 15, -71), (2598, 2, 9, 9, -56), (2706, 1, 4, 15, -66), (3531, 2, 9, 9, -48), (3895, 2, 9, 9, -52), (4267, 2, 9, 9, -53), (6135, 2, 9, 9, -55), (6987, 1, 4, 15, -61), (7071, 2, 9, 9, -53), (7908, 1, 4, 15, -74), (8287, 1, 4, 15, -67), (10035, 2, 9, 9, -56), (10400, 2, 9, 9, -56), (10880, 1, 4, 15, -74), (11693, 2, 9, 9, -53), (12279, 1, 4, 15, -70)];
        const B: &[(u64, u64, u8, u8, i16)] = &[(139, 1, 15, 9, -74), (857, 2, 9, 9, -50), (1812, 3, 1, 15, -76), (1817, 1, 15, 9, -73), (2158, 2, 9, 9, -53), (3102, 3, 1, 15, -72), (3448, 2, 9, 9, -55), (3687, 1, 15, 9, -75), (3826, 2, 9, 9, -55), (4047, 3, 1, 15, -68), (4058, 1, 15, 9, -73), (4765, 2, 9, 9, -53), (4979, 1, 15, 9, -72), (5343, 3, 1, 15, -73), (5718, 3, 1, 15, -73), (6641, 3, 1, 15, -72), (7017, 3, 1, 15, -72), (7366, 2, 9, 9, -55), (7575, 3, 1, 15, -70), (7946, 3, 1, 15, -69), (8311, 2, 9, 9, -53)];
        for all in [A, B] {
            let mut r = Room::new();
            for &(ms, from, left, right, dbm) in all {
                r.hear(ms, from, dbm, said(left, right));
                assert!(matches!(r.shows(ms), None | Some((9, 9))), "{ms}");
            }
            assert_eq!(r.shows(12_300), Some((9, 9)));
        }
    }

    fn wearing(worn: [bool; 2], said: Said) -> Said {
        Said { worn: Some(worn), ..said }
    }

    impl Room {
        fn worn(&self, ms: u64) -> Option<[bool; 2]> {
            self.crowd.now(self.start + Duration::from_millis(ms)).and_then(|s| s.0.worn)
        }
        /// The own pair, 90 and 90, both worn, heard for a minute.
        fn own() -> Room {
            let mut r = Room::new();
            for ms in (0..60_000).step_by(500) {
                r.hear(ms, 1, -64, said(9, 9));
            }
            assert_eq!((r.shows(60_000), r.worn(60_000)), (Some((9, 9)), Some([true, true])));
            r
        }
    }

    #[test]
    fn air_own_are_silent_and_a_like_pair_comes() {
        let mut r = Room::own();
        for ms in (60_000..86_000).step_by(500) {
            r.hear(ms, 2, -45, wearing([false, false], said(10, 9)));
            assert_eq!(r.shows(ms), Some((9, 9)), "{ms}");
            assert_ne!(r.worn(ms), Some([false, false]), "{ms}");
        }
        // Silent for half a minute: now he could be ours under a new address. Whether he wears them comes later.
        for ms in (86_000..100_000).step_by(500) {
            r.hear(ms, 2, -45, wearing([false, false], said(10, 9)));
            assert_ne!(r.worn(ms), Some([false, false]), "{ms}");
        }
        assert_eq!(r.shows(100_000), Some((10, 9)));
        for ms in (100_000..130_000).step_by(500) {
            r.hear(ms, 2, -45, wearing([false, false], said(10, 9)));
        }
        assert_eq!(r.worn(130_000), Some([false, false]));
    }

    #[test]
    fn air_the_followed_one_stays_while_it_is_heard() {
        for other in [said(10, 9), said(9, 9), said(2, 2)] {
            let mut r = Room::own();
            for ms in (60_000..300_000).step_by(500) {
                r.hear(ms, 2, -45, wearing([false, false], other));
                r.hear(ms + 100, 1, -64, said(9, 8));
                assert_eq!((r.shows(ms + 200), r.worn(ms + 200)), (Some((9, 8)), Some([true, true])), "{ms}");
            }
            // Out of the ear: told at once.
            r.hear(300_000, 1, -64, wearing([true, false], said(9, 8)));
            assert_eq!(r.worn(300_000), Some([true, false]));
        }
        // Not even a full room pushes it out, and neither does a message Windows couldn't measure.
        let mut r = Room::own();
        for n in 0..100 {
            r.hear(60_000 + n * 10, 100 + n, -40, said(2, 2));
        }
        r.hear(61_500, 1, -127, said(8, 8));
        assert_eq!((r.shows(61_500), r.worn(61_500)), (Some((8, 8)), Some([true, true])));
    }

    #[test]
    fn air_what_does_not_fit_does_not_take_over() {
        let charging = Said { left: Some(Charge { percent: 90, charging: true }), ..said(9, 9) };
        for other in [said(2, 2), said(9, 7), charging, said(15, 15)] {
            let mut r = Room::own();
            for ms in (60_000..600_000).step_by(1000) {
                r.hear(ms, 2, -45, other);
                assert_eq!(r.shows(ms), Some((9, 9)), "{ms}");
            }
        }
        // Only the right one known, and then only the left one.
        let mut r = Room::new();
        for ms in (0..60_000).step_by(500) {
            r.hear(ms, 1, -55, said(15, 9));
        }
        for ms in (60_000..600_000).step_by(1000) {
            r.hear(ms, 2, -45, said(9, 15));
            assert_eq!(r.shows(ms), Some((15, 9)), "{ms}");
        }
    }

    #[test]
    fn air_two_that_fit_show_nothing_new() {
        // Ours has a new address, and a stranger with the same battery is nearer.
        let mut r = Room::own();
        for ms in (60_000..600_000).step_by(1000) {
            r.hear(ms, 2, -45, wearing([false, false], said(9, 8)));
            r.hear(ms + 100, 3, -64, said(9, 8));
            assert_eq!(r.shows(ms + 200), Some((9, 9)), "{ms}");
            assert_ne!(r.worn(ms + 200), Some([false, false]), "{ms}");
        }
    }

    #[test]
    fn air_wearing_is_only_told_fresh() {
        let r = Room::own();
        assert_eq!(r.worn(63_000), Some([true, true]));
        assert_eq!((r.shows(66_000), r.worn(66_000)), (Some((9, 9)), None));
        assert_eq!((r.shows(600_000), r.worn(600_000)), (Some((9, 9)), None));
        // Just found: not yet.
        let mut r = Room::new();
        for ms in (0..5000).step_by(500) {
            r.hear(ms, 1, -55, said(8, 7));
        }
        assert_eq!((r.shows(5000), r.worn(5000)), (Some((8, 7)), None));
    }

    /// Listens on this PC for 10 seconds. Prints two numbers, no addresses and no names.
    #[test]
    #[ignore = "needs Bluetooth"]
    fn air_listens_here() {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        println!("Bluetooth LE here: {}", has_le());
        let count = Arc::new([AtomicU32::new(0), AtomicU32::new(0)]);
        let to = count.clone();
        let Ok(radio) = Radio::start(move |_, _, data| {
            to[0].fetch_add(1, Relaxed);
            to[1].fetch_add(u32::from(apple::said(data).is_some()), Relaxed);
        }) else {
            return println!("This PC can't listen.");
        };
        std::thread::sleep(Duration::from_secs(10));
        println!("Still listening at the end: {}", radio.0.Status().is_ok_and(|s| s == Status::Started));
        drop(radio);
        let all = count[0].load(Relaxed);
        println!("Messages from Apple devices: {all}, from AirPods or Beats: {}", if count[1].load(Relaxed) > 0 { "yes" } else { "no" });
        std::thread::sleep(Duration::from_secs(1));
        assert!(count[0].load(Relaxed) <= all + 1, "still listening after the drop");
        if let Some(ears) = listen(None) {
            assert!(ears.now().is_none());
        }
    }
}
