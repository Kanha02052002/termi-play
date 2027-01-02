//! The same connection over Bluetooth (RFCOMM), between PCs that are paired in Windows already. Nothing is paired or made visible here.
//! Untested between two PCs: it needs a second one. The messages and the code's proof are those of `net`, tested there.
use std::net::TcpStream;
use std::os::windows::io::FromRawSocket;
use windows_sys::Win32::Devices::Bluetooth::{BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS, BTHPROTO_RFCOMM, BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio, BluetoothFindNextDevice, BluetoothFindRadioClose, SO_BTH_AUTHENTICATE, SO_BTH_ENCRYPT, SOCKADDR_BTH, SOL_RFCOMM};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Networking::WinSock::{CSADDR_INFO, FIONBIO, INVALID_SOCKET, RNRSERVICE_DELETE, RNRSERVICE_REGISTER, SOCK_STREAM, SOCKADDR, SOCKET, SOCKET_ADDRESS, WSADATA, WSAEADDRNOTAVAIL, WSAGetLastError, WSAQUERYSETW, WSASERVICE_NOT_FOUND, WSASetServiceW, WSAStartup, WSATYPE_NOT_FOUND, accept, bind, closesocket, connect as call, getsockname, ioctlsocket, listen, setsockopt, socket};
use windows_sys::core::GUID;

const AF_BTH: u16 = 32;
const NS_BTH: u32 = 16;
/// By this number TermiPlay finds TermiPlay on the other PC.
const SERVICE: GUID = GUID::from_u128(0x8c1f6f0e_52b7_4d0a_9a5e_3b7c41d2e6a9);
const SIZE: i32 = size_of::<SOCKADDR_BTH>() as i32;

/// The paired computers and their names. None without a Bluetooth radio that is on.
pub fn paired() -> Option<Vec<(u64, String)>> {
    let mut all = Vec::new();
    devices(|d| {
        // Class 1 is computers; headphones and phones can't have a room.
        if d.ulClassofDevice >> 8 & 31 == 1 && all.len() < 20 {
            let n = d.szName.iter().position(|c| *c == 0).unwrap_or(d.szName.len());
            all.push((unsafe { d.Address.Anonymous.ullLong }, super::clean(&String::from_utf16_lossy(&d.szName[..n]), 40)));
        }
    })?;
    Some(all)
}

/// Whether this device is paired and connected to this PC now.
pub fn here(who: u64) -> bool {
    let mut found = false;
    devices(|d| found |= unsafe { d.Address.Anonymous.ullLong } == who && d.fConnected != 0);
    found
}

/// Everything that is paired. None without a Bluetooth radio that is on.
fn devices(mut each: impl FnMut(&BLUETOOTH_DEVICE_INFO)) -> Option<()> {
    unsafe {
        let mut radio = std::ptr::null_mut();
        let f = BluetoothFindFirstRadio(&BLUETOOTH_FIND_RADIO_PARAMS { dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 }, &mut radio);
        if f.is_null() {
            return None;
        }
        BluetoothFindRadioClose(f);
        CloseHandle(radio);
        // Only what Windows knows already: no search, so nobody around notices anything.
        let what = BLUETOOTH_DEVICE_SEARCH_PARAMS { dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32, fReturnAuthenticated: 1, ..std::mem::zeroed() };
        let mut d = BLUETOOTH_DEVICE_INFO { dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..std::mem::zeroed() };
        let f = BluetoothFindFirstDevice(&what, &mut d);
        if f.is_null() {
            return Some(());
        }
        loop {
            if d.fAuthenticated != 0 {
                each(&d);
            }
            if BluetoothFindNextDevice(f, &mut d) == 0 {
                break;
            }
        }
        BluetoothFindDeviceClose(f);
        Some(())
    }
}

/// Closed when dropped.
struct Sock(SOCKET);

impl Drop for Sock {
    fn drop(&mut self) {
        unsafe { closesocket(self.0) };
    }
}

impl Sock {
    /// Windows refuses every connection on it that isn't paired and encrypted.
    fn new() -> Result<Sock, String> {
        static READY: std::sync::Once = std::sync::Once::new();
        READY.call_once(|| unsafe {
            let mut d: WSADATA = std::mem::zeroed();
            WSAStartup(0x202, &mut d);
        });
        let s = unsafe { socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
        if s == INVALID_SOCKET {
            return Err("Bluetooth is off, or this PC has none.".into());
        }
        let s = Sock(s);
        let on = 1u32;
        for o in [SO_BTH_AUTHENTICATE, SO_BTH_ENCRYPT] {
            if unsafe { setsockopt(s.0, SOL_RFCOMM as i32, o as i32, (&raw const on).cast(), 4) } != 0 {
                return Err("Windows doesn't offer a protected Bluetooth connection.".into());
            }
        }
        Ok(s)
    }

    fn call(&self, to: u64, service: GUID) -> bool {
        let a = SOCKADDR_BTH { addressFamily: AF_BTH, btAddr: to, serviceClassId: service, port: 0 };
        unsafe { call(self.0, (&raw const a).cast::<SOCKADDR>(), SIZE) == 0 }
    }

    /// The standard library reads, writes and closes it from here on.
    fn stream(self) -> TcpStream {
        let s = self.0;
        std::mem::forget(self);
        // SAFETY: a connected stream socket that nobody else holds.
        unsafe { TcpStream::from_raw_socket(s as _) }
    }
}

pub fn connect(to: u64) -> Result<TcpStream, String> {
    let s = Sock::new()?;
    if !s.call(to, SERVICE) {
        return Err("No room was found there. Open one by Bluetooth on the other PC, and keep both near each other.".into());
    }
    Ok(s.stream())
}

/// Connect to a service of a paired device. The error is Windows' number. This can hang for half a minute.
pub fn open(to: u64, service: u128) -> Result<TcpStream, i32> {
    let s = Sock::new().map_err(|_| 0)?;
    if !s.call(to, GUID::from_u128(service)) {
        return Err(unsafe { WSAGetLastError() });
    }
    Ok(s.stream())
}

/// Whether this number means that the device doesn't have the service.
pub fn no_service(e: i32) -> bool {
    matches!(e, WSASERVICE_NOT_FOUND | WSATYPE_NOT_FOUND | WSAEADDRNOTAVAIL)
}

pub struct Listener {
    sock: Sock,
    at: SOCKADDR_BTH,
}

impl Listener {
    pub fn new() -> Result<Listener, String> {
        let sock = Sock::new()?;
        let mut at = SOCKADDR_BTH { addressFamily: AF_BTH, btAddr: 0, serviceClassId: GUID::from_u128(0), port: u32::MAX };
        let (mut n, mut on) = (SIZE, 1);
        let ok = unsafe { bind(sock.0, (&raw const at).cast::<SOCKADDR>(), SIZE) == 0 && getsockname(sock.0, (&raw mut at).cast::<SOCKADDR>(), &mut n) == 0 && listen(sock.0, 4) == 0 && ioctlsocket(sock.0, FIONBIO, &mut on) == 0 };
        let l = Listener { sock, at };
        if !ok || !l.service(true) {
            return Err("Windows didn't let TermiPlay open a room by Bluetooth.".into());
        }
        Ok(l)
    }

    /// Tell paired PCs that ask for it where the room is, or that it is gone.
    fn service(&self, there: bool) -> bool {
        let (mut at, mut class) = (self.at, SERVICE);
        let mut name: Vec<u16> = "TermiPlay\0".encode_utf16().collect();
        let a = SOCKET_ADDRESS { lpSockaddr: (&raw mut at).cast(), iSockaddrLength: SIZE };
        let mut c = CSADDR_INFO { LocalAddr: a, RemoteAddr: a, iSocketType: SOCK_STREAM, iProtocol: BTHPROTO_RFCOMM as i32 };
        let q = WSAQUERYSETW { dwSize: size_of::<WSAQUERYSETW>() as u32, lpszServiceInstanceName: name.as_mut_ptr(), lpServiceClassId: &mut class, dwNameSpace: NS_BTH, dwNumberOfCsAddrs: 1, lpcsaBuffer: &mut c, ..Default::default() };
        unsafe { WSASetServiceW(&q, if there { RNRSERVICE_REGISTER } else { RNRSERVICE_DELETE }, 0) == 0 }
    }

    pub fn accept(&self) -> Option<(TcpStream, u64)> {
        let mut a = SOCKADDR_BTH { addressFamily: 0, btAddr: 0, serviceClassId: GUID::from_u128(0), port: 0 };
        let mut n = SIZE;
        let s = unsafe { accept(self.sock.0, (&raw mut a).cast::<SOCKADDR>(), &mut n) };
        if s == INVALID_SOCKET {
            return None;
        }
        let s = Sock(s).stream();
        s.set_nonblocking(false).ok()?;
        // Windows asks for the pairing already; this makes sure of it.
        let who = a.btAddr;
        paired()?.iter().any(|d| d.0 == who).then_some((s, who))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.service(false);
    }
}

#[cfg(test)]
mod tests {
    /// Asks only what Windows knows; opens nothing. cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_radio() {
        println!("{:?}", super::paired().map(|v| v.len()));
    }
}
