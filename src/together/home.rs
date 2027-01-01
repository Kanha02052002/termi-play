//! Which addresses belong to the home network, and how rooms are found there.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, UdpSocket};
use std::time::{Duration, Instant};

/// Rooms listen here if it is free, and are asked for here.
pub const PORT: u16 = 47853;

/// An address of this PC on a network, and how many bits of it name that network.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub ip: IpAddr,
    pub bits: u8,
    /// Which network card, for IPv6.
    pub scope: u32,
    pub public: bool,
}

/// Private and link-local addresses: nothing else is listened on, answered or called.
pub fn is_home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || (cfg!(test) && a.is_loopback()),
        IpAddr::V6(a) => a.is_unique_local() || a.is_unicast_link_local(),
    }
}

impl Home {
    pub fn socket(&self, port: u16) -> SocketAddr {
        match self.ip {
            IpAddr::V4(a) => SocketAddrV4::new(a, port).into(),
            IpAddr::V6(a) => SocketAddrV6::new(a, port, 0, self.scope).into(),
        }
    }

    /// Whether a caller comes from this very network.
    pub fn lets_in(&self, who: IpAddr) -> bool {
        let n = |ip: IpAddr| match ip {
            IpAddr::V4(a) => (u128::from(a.to_bits()) << 96, 32),
            IpAddr::V6(a) => (a.to_bits(), 128),
        };
        let ((a, long), (b, other)) = (n(self.ip), n(who.to_canonical()));
        let bits = self.bits.min(long);
        is_home(who) && long == other && bits > 0 && (a ^ b) >> (128 - bits as u32) == 0
    }

    /// Where everybody of this network hears it. Only IPv4 has that.
    fn all(&self) -> Option<Ipv4Addr> {
        let IpAddr::V4(a) = self.ip else { return None };
        Some(Ipv4Addr::from_bits(a.to_bits() | u32::MAX.checked_shr(self.bits as u32).unwrap_or(0)))
    }
}

/// Leave public networks out when there is another. Err when all of them are public and nobody agreed to that.
pub fn choose(mut all: Vec<Home>, public: bool) -> Result<Vec<Home>, ()> {
    if all.iter().any(|h| !h.public) {
        all.retain(|h| !h.public);
    } else if !public && !all.is_empty() {
        return Err(());
    }
    Ok(all)
}

/// The address of a room as it is typed: with or without the port.
pub fn read(s: &str) -> Option<SocketAddr> {
    let s = s.trim();
    let bare = |s: &str| {
        let (ip, scope) = s.split_once('%').map_or((s, None), |(a, b)| (a, Some(b)));
        let ip: IpAddr = ip.parse().ok()?;
        let scope = scope.map_or(Some(0), |s| s.parse().ok())?;
        Some(Home { ip, bits: 0, scope, public: false }.socket(PORT))
    };
    s.parse().ok().or_else(|| bare(s.trim_matches(['[', ']']))).filter(|a| is_home(a.ip()) && a.port() > 0)
}

// ---- finding a room ----

// A question carries random bytes, and only an answer with the same ones counts. Neither says anything about the code.
const ASK: &[u8; 8] = b"TProom?1";
const YES: &[u8; 8] = b"TProom!1";
/// Longer than the answer, so that nobody can use rooms to send much to others.
const ASKED: usize = 32;
const ANSWER: usize = 26;

/// Answers those who look for a room.
pub struct Bell {
    sockets: Vec<(UdpSocket, Home)>,
    second: (Instant, u32),
}

impl Bell {
    pub fn new(homes: &[Home], port: u16) -> Bell {
        let sockets = homes.iter().filter(|h| h.ip.is_ipv4()).filter_map(|h| {
            let s = UdpSocket::bind(h.socket(port)).ok()?;
            s.set_nonblocking(true).ok()?;
            Some((s, *h))
        });
        Bell { sockets: sockets.collect(), second: (Instant::now(), 0) }
    }

    #[cfg(test)]
    pub fn at(&self) -> SocketAddr {
        self.sockets[0].0.local_addr().unwrap()
    }

    /// Answer what came in since the last time, at most 20 a second.
    pub fn answer(&mut self, room: u16) {
        if self.second.0.elapsed() > Duration::from_secs(1) {
            self.second = (Instant::now(), 0);
        }
        for (s, h) in &self.sockets {
            let mut b = [0; 64];
            for _ in 0..20 {
                let (n, who) = match s.recv_from(&mut b) {
                    Ok(x) => x,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    // Too long, or an earlier answer couldn't be delivered.
                    Err(_) => continue,
                };
                if n != ASKED || b[..8] != *ASK || !h.lets_in(who.ip()) || self.second.1 >= 20 {
                    continue;
                }
                self.second.1 += 1;
                let mut a = [0; ANSWER];
                a[..8].copy_from_slice(YES);
                a[8..24].copy_from_slice(&b[8..24]);
                a[24..].copy_from_slice(&room.to_be_bytes());
                let _ = s.send_to(&a, who);
            }
        }
    }
}

/// Ask all of the network who has a room open. At most 8 answers count.
pub fn find(homes: &[Home], port: u16, wait: Duration, stop: &dyn Fn() -> bool) -> Vec<SocketAddr> {
    let mut ask = [0; ASKED];
    ask[..8].copy_from_slice(ASK);
    if getrandom::fill(&mut ask[8..24]).is_err() {
        return Vec::new();
    }
    let sockets: Vec<(UdpSocket, Home, Ipv4Addr)> = homes.iter().filter_map(|h| {
        let all = h.all()?;
        let s = UdpSocket::bind(h.socket(0)).ok()?;
        s.set_broadcast(true).ok()?;
        s.set_nonblocking(true).ok()?;
        Some((s, *h, all))
    }).collect();
    let (from, mut asked, mut found) = (Instant::now(), 0, Vec::new());
    while from.elapsed() < wait && !stop() && found.len() < 8 {
        // Three times, as one may get lost.
        if asked < 3 && from.elapsed() >= wait / 4 * asked {
            asked += 1;
            sockets.iter().for_each(|(s, _, all)| _ = s.send_to(&ask, (*all, port)));
        }
        for (s, h, _) in &sockets {
            let mut b = [0; 64];
            for _ in 0..20 {
                let (n, who) = match s.recv_from(&mut b) {
                    Ok(x) => x,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => continue,
                };
                let room = SocketAddr::new(who.ip(), u16::from_be_bytes([b[24], b[25]]));
                if n == ANSWER && b[..8] == *YES && b[8..24] == ask[8..24] && h.lets_in(who.ip()) && room.port() > 0 && !found.contains(&room) {
                    found.push(room);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    found.truncate(8);
    found
}

// ---- this PC's addresses ----

/// The addresses of cables and Wi-Fi. Tunnels such as a VPN's are left out.
#[cfg(windows)]
pub fn homes() -> Vec<Home> {
    cards().into_iter().map(|c| c.1).collect()
}

/// The same, each with the name of its card.
#[cfg(windows)]
fn cards() -> Vec<(String, Home)> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_FRIENDLY_NAME, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6};
    const CABLE: u32 = 6;
    const WIFI: u32 = 71;
    let kinds = kinds();
    let mut size = 32u32 << 10;
    for _ in 0..4 {
        // In u64 so that it lies right for the pointers inside.
        let mut b = vec![0u64; size as usize / 8 + 1];
        let first = b.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME;
        match unsafe { GetAdaptersAddresses(AF_UNSPEC as u32, flags, std::ptr::null(), first, &mut size) } {
            0 => {}
            // ERROR_BUFFER_OVERFLOW: `size` says how much it needs.
            111 => continue,
            _ => return Vec::new(),
        }
        let mut all = Vec::new();
        let mut card = first;
        // SAFETY: Windows filled the list, which ends with a null pointer and lies in `b`.
        unsafe {
            while let Some(c) = card.as_ref() {
                card = c.Next;
                if c.OperStatus != IfOperStatusUp || !matches!(c.IfType, CABLE | WIFI) {
                    continue;
                }
                let name = std::ffi::CStr::from_ptr(c.AdapterName.cast()).to_string_lossy().to_uppercase();
                let public = kinds.iter().find(|k| k.0 == name).is_none_or(|k| k.1);
                let alone = c.FirstGatewayAddress.is_null();
                let mut one = c.FirstUnicastAddress;
                while let Some(u) = one.as_ref() {
                    one = u.Next;
                    let a = u.Address.lpSockaddr;
                    if a.is_null() {
                        continue;
                    }
                    let (ip, scope): (IpAddr, u32) = match (*a).sa_family {
                        AF_INET => (Ipv4Addr::from(u32::from_be((*a.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr)).into(), 0),
                        AF_INET6 => {
                            let a = &*a.cast::<SOCKADDR_IN6>();
                            (Ipv6Addr::from(a.sin6_addr.u.Byte).into(), a.Anonymous.sin6_scope_id)
                        }
                        _ => continue,
                    };
                    if is_home(ip) {
                        all.push((alone, name.clone(), Home { ip, bits: u.OnLinkPrefixLength, scope, public }));
                    }
                }
            }
        }
        // The addresses people can type come first, and a network with a router before one that only exists inside this PC.
        all.sort_by_key(|(alone, _, h)| (h.ip.is_ipv6(), *alone));
        return all.into_iter().map(|(_, name, h)| (name, h)).collect();
    }
    Vec::new()
}

/// Every connected card, and whether Windows calls its network public. One that Windows says nothing about counts as public.
#[cfg(windows)]
fn kinds() -> Vec<(String, bool)> {
    use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NLM_NETWORK_CATEGORY_PUBLIC, NetworkListManager};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    let mut v = Vec::new();
    // SAFETY: this thread's own use of COM, given back at the end.
    unsafe {
        let mine = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        if let Ok(m) = CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL) {
            if let Ok(all) = m.GetNetworkConnections() {
                loop {
                    let mut one = [None];
                    if all.Next(&mut one, None).is_err() {
                        break;
                    }
                    let Some(c) = one[0].take() else { break };
                    let public = c.GetNetwork().and_then(|n| n.GetCategory()).map_or(true, |k| k == NLM_NETWORK_CATEGORY_PUBLIC);
                    v.extend(c.GetAdapterId().map(|g| (format!("{{{g:?}}}").to_uppercase(), public)));
                }
            }
        }
        if mine {
            CoUninitialize();
        }
    }
    v
}

#[cfg(not(windows))]
pub fn homes() -> Vec<Home> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(ip: &str, bits: u8) -> Home {
        Home { ip: ip.parse().unwrap(), bits, scope: 0, public: false }
    }

    #[test]
    fn only_the_same_network_is_let_in() {
        let h = home("192.168.1.20", 24);
        for (who, ok) in [("192.168.1.7", true), ("::ffff:192.168.1.7", true), ("192.168.2.7", false), ("10.0.0.1", false), ("8.8.8.8", false), ("::ffff:8.8.8.8", false), ("fe80::1", false), ("100.64.0.1", false), ("0.0.0.0", false)] {
            assert_eq!(h.lets_in(who.parse().unwrap()), ok, "{who}");
        }
        // Even on a network that is set up with public addresses.
        assert!(!home("8.8.8.1", 24).lets_in("8.8.8.8".parse().unwrap()));
        assert!(!home("192.168.1.20", 0).lets_in("192.168.1.7".parse().unwrap()));
        let six = home("fe80::1:2", 64);
        for (who, ok) in [("fe80::9", true), ("fd00::1", false), ("2001:4860::8", false), ("192.168.1.7", false)] {
            assert_eq!(six.lets_in(who.parse().unwrap()), ok, "{who}");
        }
        assert_eq!(home("192.168.1.20", 20).all(), Some("192.168.15.255".parse().unwrap()));
        assert_eq!(home("10.0.0.1", 32).all(), Some("10.0.0.1".parse().unwrap()));
    }

    #[test]
    fn a_public_network_needs_a_yes() {
        let (a, b) = (home("192.168.1.2", 24), Home { public: true, ..home("10.0.0.2", 8) });
        assert_eq!(choose(vec![a, b], false), Ok(vec![a]));
        assert_eq!(choose(vec![a, b], true), Ok(vec![a]), "the other one isn't needed");
        assert_eq!(choose(vec![b], false), Err(()));
        assert_eq!(choose(vec![b], true), Ok(vec![b]));
        assert_eq!(choose(vec![], false), Ok(vec![]));
    }

    #[test]
    fn typed_addresses_stay_at_home() {
        assert_eq!(read(" 192.168.1.20 "), Some("192.168.1.20:47853".parse().unwrap()));
        assert_eq!(read("10.1.2.3:99"), Some("10.1.2.3:99".parse().unwrap()));
        assert_eq!(read("[fe80::1%7]:99"), Some("[fe80::1%7]:99".parse().unwrap()));
        assert_eq!(read("fe80::1%7"), Some("[fe80::1%7]:47853".parse().unwrap()));
        for bad in ["8.8.8.8", "1.1.1.1:80", "example.com", "", "2001:4860::8", "192.168.1.20:0", "192.168.1", "http://192.168.1.2"] {
            assert!(read(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_room_is_found_and_says_only_where_it_is() {
        let me = [home("127.0.0.1", 32)];
        let mut bell = Bell::new(&me, 0);
        let port = bell.at().port();
        let t = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end {
                bell.answer(4242);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let found = find(&me, port, Duration::from_millis(600), &|| false);
        assert_eq!(found, ["127.0.0.1:4242".parse().unwrap()]);
        // Anything else gets no answer.
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
        for bad in [&b"TProom?1"[..], b"hello", &[0; 32], &[b'T'; 900]] {
            s.send_to(bad, ("127.0.0.1", port)).unwrap();
        }
        assert!(s.recv_from(&mut [0; 64]).is_err());
        // Too many questions: most stay unanswered.
        let mut q = [7; ASKED];
        q[..8].copy_from_slice(ASK);
        (0..60).for_each(|_| _ = s.send_to(&q, ("127.0.0.1", port)));
        let n = std::iter::from_fn(|| s.recv_from(&mut [0; 64]).ok()).count();
        assert!((1..=40).contains(&n), "{n}");
        t.join().unwrap();
    }

    /// Asks only what Windows knows; opens nothing. cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_homes() {
        let t = Instant::now();
        let all = cards();
        let kinds = kinds();
        println!("{} of {} cards are known by name", kinds.iter().filter(|k| all.iter().any(|c| c.0 == k.0)).count(), kinds.len());
        let all: Vec<Home> = all.into_iter().map(|c| c.1).collect();
        // No addresses: only what kind they are.
        println!("{:?} in {:?}", all.iter().map(|h| (h.ip.is_ipv4(), h.bits, h.public)).collect::<Vec<_>>(), t.elapsed());
        assert!(all.iter().all(|h| is_home(h.ip)));
    }
}
