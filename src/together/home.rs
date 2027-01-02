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
}

/// What kind of network it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Cable or Wi-Fi, and Windows calls it private: the only kind that is used without a question.
    Own,
    Public,
    /// It belongs to a company or a school.
    Work,
    /// The card is made by a program, such as a VPN or a virtual machine.
    Made,
}

/// A network to ask about. A yes is for this one only.
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    card: String,
    /// Windows' number for the network.
    id: String,
    pub name: String,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub net: Net,
    pub home: Home,
}

impl Card {
    /// The same card, address and network, still of the same kind. Only its name may differ.
    pub fn same(&self, o: &Card) -> bool {
        (self.home, &self.net.card, &self.net.id, self.net.kind) == (o.home, &o.net.card, &o.net.id, o.net.kind)
    }

    /// Whether it is as it was. Windows may not know for a moment, so it is asked twice.
    pub fn stays(&self, look: &dyn Fn() -> Vec<Card>) -> bool {
        (0..2).any(|_| look().iter().any(|c| self.same(c)))
    }

    #[cfg(test)]
    pub fn of(home: Home, kind: Kind) -> Card {
        Card { net: Net { card: "{1}".into(), id: "{2}".into(), name: "Net".into(), kind }, home }
    }
}

fn kind(real: bool, category: Option<i32>) -> Kind {
    match category {
        _ if !real => Kind::Made,
        Some(1) => Kind::Own,
        Some(2) => Kind::Work,
        // Also when Windows says nothing.
        _ => Kind::Public,
    }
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

/// The networks to use: the one the user said yes to, or else the home's. Err with what has to be asked about when there is neither.
pub fn choose(mut all: Vec<Card>, yes: Option<&Net>) -> Result<Vec<Card>, Vec<Net>> {
    let mut nets: Vec<Net> = Vec::new();
    for c in &all {
        if c.net.kind != Kind::Own && !nets.iter().any(|n| n.card == c.net.card) {
            nets.push(c.net.clone());
        }
    }
    let agreed = |c: &Card| yes.is_some_and(|y| (&y.card, &y.id, y.kind) == (&c.net.card, &c.net.id, c.net.kind));
    let own = |c: &Card| c.net.kind == Kind::Own;
    if all.iter().any(agreed) {
        all.retain(agreed);
    } else if all.iter().any(own) {
        all.retain(own);
    } else if !all.is_empty() {
        return Err(nets);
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
        Some(Home { ip, bits: 0, scope }.socket(PORT))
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
/// Answers a second, in all.
const ANSWERS: usize = 50;

fn is_ask(b: &[u8]) -> bool {
    b.len() == ASKED && b[..8] == *ASK
}

/// The room's port in an answer to this question. Where the room is, only the sender's own address tells.
fn answered(b: &[u8], ask: &[u8; ASKED]) -> Option<u16> {
    let port = (b.len() == ANSWER && b[..8] == *YES && b[8..24] == ask[8..24]).then(|| u16::from_be_bytes([b[24], b[25]]))?;
    (port > 0).then_some(port)
}

/// Answers those who look for a room.
pub struct Bell {
    sockets: Vec<(UdpSocket, Home)>,
    /// Who got an answer a moment ago.
    done: Vec<(IpAddr, Instant)>,
}

impl Bell {
    pub fn new(homes: &[Home], port: u16) -> Bell {
        let sockets = homes.iter().filter(|h| h.ip.is_ipv4()).filter_map(|h| {
            let s = UdpSocket::bind(h.socket(port)).ok()?;
            s.set_nonblocking(true).ok()?;
            Some((s, *h))
        });
        Bell { sockets: sockets.collect(), done: Vec::new() }
    }

    #[cfg(test)]
    pub fn at(&self) -> SocketAddr {
        self.sockets[0].0.local_addr().unwrap()
    }

    /// This address isn't the home's any more.
    pub fn leave(&mut self, h: &Home) {
        self.sockets.retain(|s| s.1 != *h);
    }

    /// Answer what came in since the last time: each address once in 300 ms, as somebody who looks asks every 400.
    pub fn answer(&mut self, room: u16) {
        self.done.retain(|d| d.1.elapsed() < Duration::from_secs(1));
        for (s, h) in &self.sockets {
            let mut b = [0; 64];
            for _ in 0..20 {
                let (n, who) = match s.recv_from(&mut b) {
                    Ok(x) => x,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    // Too long, or an earlier answer couldn't be delivered.
                    Err(_) => continue,
                };
                let again = self.done.iter().any(|d| d.0 == who.ip() && d.1.elapsed() < Duration::from_millis(300));
                if !is_ask(&b[..n]) || !h.lets_in(who.ip()) || again || self.done.len() >= ANSWERS {
                    continue;
                }
                self.done.push((who.ip(), Instant::now()));
                let mut a = [0; ANSWER];
                a[..8].copy_from_slice(YES);
                a[8..24].copy_from_slice(&b[8..24]);
                a[24..].copy_from_slice(&room.to_be_bytes());
                let _ = s.send_to(&a, who);
            }
        }
    }
}

/// Answers that count, and ports of one address: somebody may forge an answer before the true one comes.
const FOUND: usize = 12;
const PORTS: usize = 2;

/// Ask all of the network who has a room open.
pub fn find(homes: &[Home], port: u16, wait: Duration, stop: &dyn Fn() -> bool) -> Vec<(SocketAddr, Home)> {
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
    let (from, mut asked, mut found) = (Instant::now(), 0, Vec::<(SocketAddr, Home)>::new());
    while from.elapsed() < wait && !stop() && found.len() < FOUND {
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
                let Some(port) = answered(&b[..n], &ask) else { continue };
                let room = SocketAddr::new(who.ip(), port);
                if h.lets_in(who.ip()) && !found.iter().any(|f| f.0 == room) && found.iter().filter(|f| f.0.ip() == who.ip()).count() < PORTS {
                    found.push((room, *h));
                }
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    found.truncate(FOUND);
    found
}

// ---- this PC's addresses ----

/// Whether the card is a thing with a plug or an antenna, and not made by a program.
#[cfg(windows)]
fn real(luid: windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH) -> bool {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetIfEntry2, MIB_IF_ROW2};
    const HARDWARE: u8 = 1;
    const CONNECTOR: u8 = 4;
    let mut r = MIB_IF_ROW2 { InterfaceLuid: luid, ..Default::default() };
    // SAFETY: Windows fills the row of the card that is named in it.
    unsafe { GetIfEntry2(&mut r) == 0 && r.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | CONNECTOR) == HARDWARE | CONNECTOR }
}

/// The addresses of everything that looks like cable or Wi-Fi. Other tunnels are left out.
#[cfg(windows)]
pub fn cards() -> Vec<Card> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH};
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
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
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
                let id = std::ffi::CStr::from_ptr(c.AdapterName.cast()).to_string_lossy().to_uppercase();
                let known = kinds.iter().find(|k| k.0 == id);
                let called = known.map(|k| k.2.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| if c.FriendlyName.is_null() { String::new() } else { text(c.FriendlyName) });
                let net = Net { card: id, id: known.map_or(String::new(), |k| k.1.clone()), name: super::clean(&called, 40), kind: kind(real(c.Luid), known.map(|k| k.3)) };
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
                        all.push((alone, Card { net: net.clone(), home: Home { ip, bits: u.OnLinkPrefixLength, scope } }));
                    }
                }
            }
        }
        // The addresses people can type come first, and a network with a router before one that only exists inside this PC.
        all.sort_by_key(|(alone, c)| (c.home.ip.is_ipv6(), *alone));
        return all.into_iter().map(|a| a.1).collect();
    }
    Vec::new()
}

/// Text of Windows that ends with a zero.
#[cfg(windows)]
unsafe fn text(p: *const u16) -> String {
    // SAFETY: the caller has it from Windows.
    unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(p, (0..256).take_while(|i| *p.add(*i) != 0).count())) }
}

/// Every connected card: its network's number and name, and what Windows calls it (0 public, 1 private, 2 a company's).
#[cfg(windows)]
fn kinds() -> Vec<(String, String, String, i32)> {
    use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager};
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
                    let Ok(n) = c.GetNetwork() else { continue };
                    let (Ok(card), Ok(id), Ok(kind)) = (c.GetAdapterId(), n.GetNetworkId(), n.GetCategory()) else { continue };
                    v.push((format!("{{{card:?}}}").to_uppercase(), format!("{id:?}"), n.GetName().map_or(String::new(), |s| s.to_string()), kind.0));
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
pub fn cards() -> Vec<Card> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(ip: &str, bits: u8) -> Home {
        Home { ip: ip.parse().unwrap(), bits, scope: 0 }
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
    fn only_a_real_card_on_a_private_network_is_used_without_a_question() {
        let card = |n: u8, kind: Kind| Card { net: Net { card: format!("{{{n}}}"), id: format!("net {n}"), name: format!("N{n}"), kind }, home: home(&format!("10.0.{n}.2"), 24) };
        let used = |r: Result<Vec<Card>, Vec<Net>>| r.map(|v| v.iter().map(|c| c.home).collect::<Vec<_>>()).map_err(|v| v.into_iter().map(|n| n.name).collect::<Vec<_>>());
        let own = card(1, Kind::Own);
        // A VPN with a card like a cable's, a café, and a company, as Windows describes them.
        assert_eq!([kind(true, Some(1)), kind(false, Some(1)), kind(false, None), kind(true, Some(0)), kind(true, Some(2)), kind(true, None)], [Kind::Own, Kind::Made, Kind::Made, Kind::Public, Kind::Work, Kind::Public]);
        for kind in [Kind::Made, Kind::Public, Kind::Work] {
            let other = card(2, kind);
            assert_eq!(used(choose(vec![own.clone(), other.clone()], None)), Ok(vec![own.home]), "{kind:?} isn't needed");
            assert_eq!(used(choose(vec![other.clone()], None)), Err(vec!["N2".into()]), "{kind:?}");
            assert_eq!(used(choose(vec![other.clone(), card(3, Kind::Public)], Some(&other.net))), Ok(vec![other.home]), "the yes is for one");
            // The same card on another network, or a network of another kind now: asked again.
            let moved = Card { net: Net { id: "net 9".into(), ..other.net.clone() }, ..other.clone() };
            assert!(choose(vec![moved], Some(&other.net)).is_err());
            let worse = Card { net: Net { kind: if kind == Kind::Made { Kind::Public } else { Kind::Made }, ..other.net.clone() }, ..other.clone() };
            assert!(choose(vec![worse], Some(&other.net)).is_err());
        }
        assert_eq!(used(choose(vec![], None)), Ok(vec![]));
    }

    #[test]
    fn a_change_of_the_network_is_noticed() {
        let c = Card::of(home("192.168.1.2", 24), Kind::Own);
        let now = |c: Card| move || vec![c.clone()];
        assert!(c.stays(&now(Card { net: Net { name: "Other name".into(), ..c.net.clone() }, ..c.clone() })));
        for other in [
            Card { home: home("192.168.1.3", 24), ..c.clone() },
            Card { home: home("192.168.1.2", 16), ..c.clone() },
            Card { net: Net { kind: Kind::Public, ..c.net.clone() }, ..c.clone() },
            Card { net: Net { id: "{3}".into(), ..c.net.clone() }, ..c.clone() },
            Card { net: Net { card: "{9}".into(), ..c.net.clone() }, ..c.clone() },
        ] {
            assert!(!c.stays(&now(other.clone())), "{other:?}");
        }
        // Once without an answer is no change.
        let n = std::cell::Cell::new(0);
        assert!(c.stays(&|| if n.replace(1) == 0 { vec![] } else { vec![c.clone()] }));
    }

    #[test]
    fn nonsense_from_the_network_is_no_answer() {
        let (mut r, mut ask, mut good) = (crate::together::tests::Dice(5), [0u8; ASKED], 0);
        ask[..8].copy_from_slice(ASK);
        let mut yes = [0u8; ANSWER];
        yes[..8].copy_from_slice(YES);
        yes[24..].copy_from_slice(&[0, 9]);
        assert_eq!((answered(&yes, &ask), is_ask(&ask)), (Some(9), true));
        for _ in 0..200_000 {
            let from: &[u8] = if r.up_to(2) == 0 { &yes } else { &ask };
            let b = r.change(from);
            let b = &b[..b.len().min(64)];
            good += answered(b, &ask).is_some() as u32 + is_ask(b) as u32;
        }
        assert!(good > 0 && good < 150_000, "{good}");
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
        assert_eq!(found, [("127.0.0.1:4242".parse().unwrap(), me[0])]);
        // Anything else gets no answer.
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
        for bad in [&b"TProom?1"[..], b"hello", &[0; 32], &[b'T'; 900]] {
            s.send_to(bad, ("127.0.0.1", port)).unwrap();
        }
        assert!(s.recv_from(&mut [0; 64]).is_err());
        // Many questions of one address: one answer.
        std::thread::sleep(Duration::from_millis(350));
        let mut q = [7; ASKED];
        q[..8].copy_from_slice(ASK);
        (0..60).for_each(|_| _ = s.send_to(&q, ("127.0.0.1", port)));
        let n = std::iter::from_fn(|| s.recv_from(&mut [0; 64]).ok()).count();
        assert_eq!(n, 1);
        t.join().unwrap();
    }

    #[test]
    fn a_forged_answer_hides_no_room_and_a_hundred_count_as_two() {
        let me = [home("127.0.0.1", 32)];
        // Somebody claims a hundred rooms.
        let liar = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = liar.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let mut b = [0; 64];
            let (_, who) = liar.recv_from(&mut b).unwrap();
            for i in 1..=100u16 {
                let mut a = [0; ANSWER];
                a[..8].copy_from_slice(YES);
                a[8..24].copy_from_slice(&b[8..24]);
                a[24..].copy_from_slice(&i.to_be_bytes());
                liar.send_to(&a, who).unwrap();
            }
        });
        let found = find(&me, port, Duration::from_millis(500), &|| false);
        assert_eq!(found, ["127.0.0.1:1", "127.0.0.1:2"].map(|a| (a.parse().unwrap(), me[0])));
        t.join().unwrap();
    }

    /// Asks only what Windows knows; opens nothing. cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_homes() {
        let t = Instant::now();
        let all = cards();
        let kinds = kinds();
        println!("{} of {} cards are known by name", kinds.iter().filter(|k| all.iter().any(|c| c.net.card == k.0)).count(), kinds.len());
        // No addresses and names: only what kind they are.
        println!("{:?} in {:?}", all.iter().map(|c| (c.home.ip.is_ipv4(), c.home.bits, c.net.kind, c.net.name.is_empty())).collect::<Vec<_>>(), t.elapsed());
        assert!(all.iter().all(|c| is_home(c.home.ip) && c.stays(&cards)));
    }
}
