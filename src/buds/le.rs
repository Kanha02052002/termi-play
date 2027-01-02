//! The connection over Bluetooth LE, for earphones that don't listen on RFCOMM.
//! Only devices that are paired with Windows already are opened; nothing is paired, and nothing is searched for over the air.
//!
//! Many earphones have two addresses: the classic one that plays the music, and another one for LE. Windows gives every part of the
//! same device the same container, so the LE part is found by that, and the address itself is only the first thing that is tried.
use super::Gatt;
use std::collections::VecDeque;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Condvar, Mutex, Once};
use std::time::{Duration, Instant};
use windows::Devices::Bluetooth::GenericAttributeProfile::{GattCharacteristic, GattCharacteristicProperties as Can, GattClientCharacteristicConfigurationDescriptorValue as Tell, GattCommunicationStatus as Status, GattDeviceService, GattValueChangedEventArgs, GattWriteOption};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Storage::Streams::{DataReader, DataWriter};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::core::{GUID, HSTRING, Interface, RuntimeType};
use windows_collections::IIterable;
use windows_future::IAsyncOperation;

/// For everything until the earphones can talk.
const OPEN: Duration = Duration::from_secs(12);
const SEND: Duration = Duration::from_secs(4);
/// Messages that wait to be read.
const WAITING: usize = 64;
/// A characteristic never holds more.
const LONGEST: usize = 512;

const AWAY: &str = "The earphones don't answer over Bluetooth LE.";
const GONE: &str = "The Bluetooth LE connection ended.";

/// What came in and wasn't read yet.
#[derive(Default)]
struct Inbox {
    all: Mutex<(VecDeque<Vec<u8>>, bool)>,
    new: Condvar,
}

impl Inbox {
    /// When nobody reads, the oldest goes: what came last is what is true now.
    fn put(&self, m: Vec<u8>) {
        if m.is_empty() || m.len() > LONGEST {
            return;
        }
        let mut all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        if all.0.len() == WAITING {
            all.0.pop_front();
        }
        all.0.push_back(m);
        self.new.notify_one();
    }

    fn end(&self) {
        self.all.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.new.notify_all();
    }

    fn ended(&self) -> bool {
        self.all.lock().unwrap_or_else(|e| e.into_inner()).1
    }

    /// What came before the end is still handed out.
    fn take(&self, wait: Duration) -> Result<Option<Vec<u8>>, String> {
        let all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        let (mut all, _) = self.new.wait_timeout_while(all, wait, |a| a.0.is_empty() && !a.1).unwrap_or_else(|e| e.into_inner());
        match all.0.pop_front() {
            Some(m) => Ok(Some(m)),
            None if all.1 => Err(GONE.into()),
            None => Ok(None),
        }
    }
}

/// Waits for Windows, but not longer than until `end`. None: too late, or it failed.
fn wait<T: RuntimeType + Send + 'static>(op: windows::core::Result<IAsyncOperation<T>>, end: Instant) -> Option<T> {
    let op = op.ok()?;
    let (done, answer) = sync_channel(1);
    op.when(move |r| {
        let _ = done.try_send(r);
    })
    .ok()?;
    let r = answer.recv_timeout(end.saturating_duration_since(Instant::now()));
    if r.is_err() {
        let _ = op.Cancel();
    }
    r.ok()?.ok()
}

/// The paired devices that `filter` finds: what Windows calls them, and their container.
/// Asked again for each, so that it doesn't hang on the filter alone.
fn paired(filter: windows::core::Result<HSTRING>, end: Instant) -> Vec<(HSTRING, Option<u128>)> {
    let key = HSTRING::from("System.Devices.Aep.ContainerId");
    let Ok(filter) = filter else { return Vec::new() };
    let more: IIterable<HSTRING> = vec![key.clone()].into();
    let Some(found) = wait(DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&filter, &more, DeviceInformationKind::AssociationEndpoint), end) else { return Vec::new() };
    let container = |d: &DeviceInformation| d.Properties().ok()?.Lookup(&key).ok()?.cast::<IPropertyValue>().ok()?.GetGuid().ok().map(|g| g.to_u128());
    found.into_iter().take(256).filter(|d| d.Pairing().and_then(|p| p.IsPaired()) == Ok(true)).filter_map(|d| Some((d.Id().ok()?, container(&d)))).collect()
}

/// Windows' name for a device ends with its address, such as "-aa:bb:cc:dd:ee:ff".
fn ends_with(id: &str, address: u64) -> bool {
    let b = address.to_be_bytes();
    let end = format!("-{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", b[2], b[3], b[4], b[5], b[6], b[7]);
    id.to_ascii_lowercase().ends_with(&end)
}

/// Windows' words for "no container known" and "part of this computer": many devices that have nothing to do with each other are in these.
const NOBODY: [u128; 2] = [0, 0x00000000_0000_0000_ffff_ffffffffffff];

/// Which of the LE devices is the one with this classic address. More than one in the same container: none is sure.
fn same<I: Clone>(address: u64, classic: &[(I, Option<u128>)], le: &[(I, Option<u128>)]) -> Option<I>
where
    I: ToString,
{
    if let Some(d) = le.iter().find(|d| ends_with(&d.0.to_string(), address)) {
        return Some(d.0.clone());
    }
    let container = classic.iter().find(|d| ends_with(&d.0.to_string(), address))?.1.filter(|c| !NOBODY.contains(c))?;
    let mut all = le.iter().filter(|d| d.1 == Some(container));
    let one = all.next()?;
    all.next().is_none().then(|| one.0.clone())
}

pub struct Le {
    device: BluetoothLEDevice,
    service: Option<GattDeviceService>,
    write: Option<GattCharacteristic>,
    /// With the number to end it by.
    notify: Option<(GattCharacteristic, i64)>,
    status: Option<i64>,
    inbox: Arc<Inbox>,
}

/// Opens the earphones with this classic (or LE) address. Takes at most 12 seconds.
pub fn connect(address: u64, at: Gatt) -> Result<Le, String> {
    // Without an apartment of its own, this thread and Windows' threads share one.
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
    let end = Instant::now() + OPEN;
    let le = paired(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true), end);
    let classic = if le.iter().any(|d| ends_with(&d.0.to_string(), address)) { Vec::new() } else { paired(BluetoothDevice::GetDeviceSelectorFromPairingState(true), end) };
    let id = same(address, &classic, &le).ok_or("Windows has no Bluetooth LE connection for these earphones.")?;
    let device = wait(BluetoothLEDevice::FromIdAsync(&id), end).ok_or(AWAY)?;
    // From here on, leaving early closes what is open.
    let mut it = Le { device, service: None, write: None, notify: None, status: None, inbox: Arc::default() };
    it.open(at, end)?;
    Ok(it)
}

impl Le {
    fn open(&mut self, at: Gatt, end: Instant) -> Result<(), String> {
        let found = wait(self.device.GetGattServicesForUuidAsync(GUID::from_u128(at.service)), end).ok_or(AWAY)?;
        if found.Status() != Ok(Status::Success) {
            return Err(AWAY.into());
        }
        let unknown = "These earphones don't offer the service that is needed.";
        let service = found.Services().ok().and_then(|s| s.into_iter().next()).ok_or(unknown)?;
        self.service = Some(service.clone());
        let one = |id: u128| -> Result<GattCharacteristic, String> {
            let r = wait(service.GetCharacteristicsForUuidAsync(GUID::from_u128(id)), end).ok_or(AWAY)?;
            match r.Status() {
                Ok(Status::Success) => r.Characteristics().ok().and_then(|c| c.into_iter().next()).ok_or_else(|| unknown.into()),
                Ok(Status::AccessDenied) => Err("Another program is using these earphones.".into()),
                _ => Err(AWAY.into()),
            }
        };
        self.write = Some(one(at.write)?);
        let notify = one(at.notify)?;
        let can = notify.CharacteristicProperties().map_err(|_| unknown)?;
        let tell = if can.contains(Can::Notify) {
            Tell::Notify
        } else if can.contains(Can::Indicate) {
            Tell::Indicate
        } else {
            return Err(unknown.into());
        };
        let inbox = self.inbox.clone();
        let heard = TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(move |_, e| {
            if let Some(e) = e.as_ref() {
                let b = e.CharacteristicValue()?;
                let mut m = vec![0; (b.Length()? as usize).min(LONGEST + 1)];
                DataReader::FromBuffer(&b)?.ReadBytes(&mut m)?;
                inbox.put(m);
            }
            Ok(())
        });
        let token = notify.ValueChanged(&heard).map_err(|_| AWAY)?;
        self.notify = Some((notify.clone(), token));
        if wait(notify.WriteClientCharacteristicConfigurationDescriptorAsync(tell), end) != Some(Status::Success) {
            return Err(AWAY.into());
        }
        // Only now: until here it may have been connecting.
        let inbox = self.inbox.clone();
        let changed = TypedEventHandler::<BluetoothLEDevice, windows::core::IInspectable>::new(move |d, _| {
            if d.as_ref().is_some_and(|d| d.ConnectionStatus() == Ok(BluetoothConnectionStatus::Disconnected)) {
                inbox.end();
            }
            Ok(())
        });
        self.status = self.device.ConnectionStatusChanged(&changed).ok();
        if self.device.ConnectionStatus() == Ok(BluetoothConnectionStatus::Disconnected) {
            return Err(AWAY.into());
        }
        Ok(())
    }

    /// Waits until the earphones have it, at most 4 seconds.
    pub fn send(&self, bytes: &[u8]) -> Result<(), String> {
        if self.inbox.ended() {
            return Err(GONE.into());
        }
        if bytes.is_empty() || bytes.len() > LONGEST {
            return Err("This message is too long for Bluetooth LE.".into());
        }
        let w = self.write.as_ref().ok_or(GONE)?;
        // With an answer where they can: then Windows also cuts a long message in pieces, and it is known that it arrived.
        let how = match w.CharacteristicProperties() {
            Ok(can) if can.contains(Can::Write) => GattWriteOption::WriteWithResponse,
            _ => GattWriteOption::WriteWithoutResponse,
        };
        let buffer = || {
            let w = DataWriter::new()?;
            w.WriteBytes(bytes)?;
            w.DetachBuffer()
        };
        let buffer = buffer().map_err(|_| "Windows couldn't send this over Bluetooth LE.")?;
        match wait(w.WriteValueWithOptionAsync(&buffer, how), Instant::now() + SEND) {
            Some(Status::Success) => Ok(()),
            Some(Status::ProtocolError) => Err("The earphones refused the message.".into()),
            Some(Status::AccessDenied) => Err("Windows doesn't allow writing to these earphones.".into()),
            _ => Err(AWAY.into()),
        }
    }

    /// One message as it came. None: nothing came in that time.
    pub fn recv(&self, wait: Duration) -> Result<Option<Vec<u8>>, String> {
        self.inbox.take(wait)
    }
}

impl Drop for Le {
    fn drop(&mut self) {
        if let Some((c, token)) = self.notify.take() {
            let _ = c.RemoveValueChanged(token);
        }
        if let Some(token) = self.status.take() {
            let _ = self.device.RemoveConnectionStatusChanged(token);
        }
        self.write = None;
        if let Some(s) = self.service.take() {
            let _ = s.Close();
        }
        let _ = self.device.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_most_64_messages_wait_and_the_newest_stay() {
        let b = Inbox::default();
        for i in 0..100u8 {
            b.put(vec![i]);
        }
        b.put(Vec::new());
        b.put(vec![0; LONGEST + 1]);
        let all: Vec<u8> = std::iter::from_fn(|| b.take(Duration::ZERO).unwrap()).map(|m| m[0]).collect();
        assert_eq!(all, (36..100).collect::<Vec<u8>>());
    }

    #[test]
    fn nothing_in_time_is_none_and_the_end_is_an_error_after_the_rest() {
        let b = Arc::new(Inbox::default());
        let start = Instant::now();
        assert_eq!(b.take(Duration::from_millis(30)), Ok(None));
        assert!(start.elapsed() >= Duration::from_millis(30));
        b.put(vec![7]);
        b.end();
        assert_eq!(b.take(Duration::ZERO), Ok(Some(vec![7])));
        assert_eq!(b.take(Duration::from_secs(9)), Err(GONE.into()));
        // Somebody who waits is woken.
        let b = Arc::new(Inbox::default());
        let other = b.clone();
        let t = std::thread::spawn(move || other.take(Duration::from_secs(60)));
        b.end();
        assert!(t.join().unwrap().is_err());
    }

    #[test]
    fn the_le_part_is_found_by_address_or_by_container() {
        const A: u64 = 0x0102_0304_0506;
        let classic = [("Bluetooth#aa-01:02:03:04:05:06", Some(1)), ("Bluetooth#aa-01:02:03:04:05:07", Some(2)), ("Bluetooth#aa-01:02:03:04:05:08", None)];
        let le = [("BluetoothLE#aa-c0:00:00:00:00:01", Some(1)), ("BluetoothLE#aa-c0:00:00:00:00:02", None), ("BluetoothLE#aa-01:02:03:04:05:09", Some(3))];
        assert_eq!(same(A, &classic, &le), Some(le[0].0));
        assert_eq!(same(A + 3, &classic, &le), Some(le[2].0));
        assert_eq!(same(A + 1, &classic, &le), None);
        assert_eq!(same(A + 2, &classic, &le), None, "no container is not the same as another without one");
        assert_eq!(same(A + 9, &classic, &le), None);
        let twice = [le[0], ("BluetoothLE#aa-c0:00:00:00:00:05", Some(1))];
        assert_eq!(same(A, &classic, &twice), None);
        for nobody in NOBODY {
            assert_eq!(same(A, &[(classic[0].0, Some(nobody))], &[(le[0].0, Some(nobody))]), None);
        }
    }

    #[test]
    fn an_unknown_address_is_refused_in_time_and_without_naming_it() {
        let start = Instant::now();
        let e = connect(0x0102_0304_0506, Gatt { service: 1, write: 2, notify: 3 }).err().unwrap();
        assert!(!e.contains("01") && !e.contains("0102"), "{e}");
        assert!(start.elapsed() < OPEN + Duration::from_secs(1));
    }
}
