//! The web client for podcasts. Their addresses come from anybody, so it opens only what lies out in the internet: never this PC, a router or anything else at home.
//! A name is looked up once, what it stands for is checked, and exactly that is connected to. Each redirect goes through the same checks.
use std::io::Read;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport};
use ureq::{Agent, Error};

/// Podcasts count their listeners on the way, so an episode's address can lead on many times.
const HOPS: usize = 12;
const LONGEST: usize = 4000;
pub const SLOW: &str = "The podcast's server is too slow.";
pub const INSIDE: &str = "This address leads into a home network or to this PC, so it isn't opened.";
pub const ODD: &str = "This isn't an address of a podcast. It begins with https://";

/// Whether this address belongs to the internet as everybody sees it.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [a, b, c, _] = a.octets();
            !matches!((a, b, c),
                (0 | 10 | 127 | 224..=255, ..) | (100, 64..=127, _) | (169, 254, _) | (172, 16..=31, _) | (192, 168, _)
                | (192, 0, 0 | 2) | (192, 88, 99) | (198, 18 | 19, _) | (198, 51, 100) | (203, 0, 113))
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            // One of the older kind in a new coat counts as what it is.
            let inner = |a: Ipv6Addr| { let o = a.octets(); IpAddr::from([o[12], o[13], o[14], o[15]]) };
            if s[..6] == [0, 0, 0, 0, 0, 0xffff] || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return public(inner(a));
            }
            s[0] & 0xe000 == 0x2000 && !(s[0] == 0x2001 && (s[1] < 0x200 || s[1] == 0xdb8)) && s[0] != 0x2002 && !(s[0] == 0x3fff && s[1] < 0x1000)
        }
    }
}

/// Devices at home can have public addresses too. Windows says by which of its own addresses this PC would go there; nothing is sent.
fn next_door(ip: IpAddr) -> bool {
    let own = || {
        let s = UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
        s.connect((ip, 443)).ok()?;
        Some(s.local_addr().ok()?.ip())
    };
    own().is_some_and(|own| beside(own, ip))
}

fn beside(own: IpAddr, ip: IpAddr) -> bool {
    match (own, ip) {
        (IpAddr::V4(a), IpAddr::V4(b)) => a.octets()[..3] == b.octets()[..3],
        // A home gets up to 256 networks of this kind.
        (IpAddr::V6(a), IpAddr::V6(b)) => a.octets()[..7] == b.octets()[..7],
        _ => false,
    }
}

/// Which names stand for what, for tests: they have a server of their own and never ask for a real name.
pub type Names = Arc<dyn Fn(&str) -> Vec<SocketAddr> + Send + Sync>;

struct Look {
    names: Option<Names>,
    fine: fn(IpAddr) -> bool,
}

impl std::fmt::Debug for Look {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Look")
    }
}

impl Resolver for Look {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, Error> {
        let all: Vec<SocketAddr> = match &self.names {
            Some(n) => n(uri.host().unwrap_or_default()),
            None => DefaultResolver::default().resolve(uri, config, timeout)?.iter().copied().collect(),
        };
        let mut o = self.empty();
        all.iter().filter(|a| (self.fine)(a.ip())).take(8).for_each(|a| o.push(*a));
        if !o.is_empty() {
            Ok(o)
        } else if all.is_empty() {
            Err(Error::HostNotFound)
        } else {
            Err(Error::Other(INSIDE.into()))
        }
    }
}

/// Counts what comes in, before it is unpacked, and ends it when it is too much.
#[derive(Debug)]
struct Meter(Arc<AtomicU64>, u64);

#[derive(Debug)]
struct Metered<T> {
    inner: T,
    came: Arc<AtomicU64>,
    most: u64,
}

impl<In: Transport> Connector<In> for Meter {
    type Out = Metered<In>;
    fn connect(&self, _: &ConnectionDetails, chained: Option<In>) -> Result<Option<Metered<In>>, Error> {
        Ok(chained.map(|inner| Metered { inner, came: self.0.clone(), most: self.1 }))
    }
}

impl<T: Transport> Transport for Metered<T> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }
    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.inner.transmit_output(amount, timeout)
    }
    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        let was = self.inner.buffers().input().len();
        let r = self.inner.await_input(timeout)?;
        let n = self.inner.buffers().input().len().saturating_sub(was) as u64;
        if self.came.fetch_add(n, Relaxed) + n > self.most { Err(Error::BodyExceedsLimit(self.most)) } else { Ok(r) }
    }
    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }
    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}

pub struct Client {
    agent: Agent,
    /// Bytes that came, as they were sent.
    pub came: Arc<AtomicU64>,
    /// Time for everything together, redirects as well.
    total: Option<Duration>,
    /// How an address begins that may be remembered as the lasting one. Tests have no encryption.
    pub safe: &'static str,
}

pub struct Reply {
    /// Where the redirects ended.
    pub url: String,
    /// Where it is for good now, if the server said so.
    pub moved: Option<String>,
    pub status: u16,
    head: ureq::http::HeaderMap,
    pub body: Box<dyn Read + Send>,
}

impl Reply {
    pub fn head(&self, name: &str) -> Option<&str> {
        self.head.get(name)?.to_str().ok()
    }

    /// At most this much, or an error.
    pub fn all(self, limit: u64) -> Result<Vec<u8>, String> {
        if self.status != 200 {
            return Err(format!("The server answered {}.", self.status));
        }
        let mut o = Vec::new();
        self.body.take(limit + 1).read_to_end(&mut o).map_err(|_| "The connection broke off.")?;
        if o.len() as u64 > limit { Err("The answer is larger than expected.".into()) } else { Ok(o) }
    }
}

impl Client {
    /// `most` bytes may come in with it altogether, within this time.
    pub fn new(most: u64, total: Option<Duration>) -> Client {
        Client::with(None, |ip| public(ip) && !next_door(ip), most, total)
    }

    pub fn with(names: Option<Names>, fine: fn(IpAddr) -> bool, most: u64, total: Option<Duration>) -> Client {
        let config = Agent::config_builder()
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
            // Another one in between would look names up by itself.
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent("TermiPlay")
            .timeout_resolve(Some(Duration::from_secs(8)))
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_recv_response(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(15)))
            .max_idle_connections(3)
            .build();
        let came = Arc::<AtomicU64>::default();
        Client { agent: Agent::with_parts(config, DefaultConnector::new().chain(Meter(came.clone(), most)), Look { names, fine }), came, total, safe: "https://" }
    }

    /// Ask for this address and follow where it leads.
    pub fn get(&self, url: &str, more: &[(&str, &str)]) -> Result<Reply, String> {
        self.get_by(url, more, self.total.map(|t| Instant::now() + t), None, true)
    }

    /// The same until then, and not once it is stopped. `whole`: what comes belongs to that time too.
    pub fn get_by(&self, url: &str, more: &[(&str, &str)], end: Option<Instant>, stop: Option<&AtomicBool>, whole: bool) -> Result<Reply, String> {
        let mut at = fine(url)?;
        let (mut moved, mut lasting) = (None, at.starts_with(self.safe));
        for _ in 0..HOPS {
            if stop.is_some_and(|s| s.load(Relaxed)) {
                return Err("stopped".into());
            }
            if end.is_some_and(|e| Instant::now() >= e) {
                return Err(SLOW.into());
            }
            let left = end.filter(|_| whole).map(|e| e.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
            let q = more.iter().fold(self.agent.get(&at), |q, (k, v)| q.header(*k, *v));
            let r = q.config().timeout_global(left).build().call().map_err(|e| say(&e))?;
            let status = r.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let to = r.headers().get("location").and_then(|l| l.to_str().ok()).ok_or("The server leads on to nowhere.")?;
                at = fine(&join(&at, to))?;
                // Anybody in between can change what isn't encrypted, and would have the podcast for good.
                lasting &= matches!(status, 301 | 308) && at.starts_with(self.safe);
                if lasting {
                    moved = Some(at.clone());
                }
                continue;
            }
            let (head, body) = r.into_parts();
            return Ok(Reply { url: at, moved, status, head: head.headers, body: Box::new(body.into_reader()) });
        }
        Err("This address leads on and on.".into())
    }
}

/// Addresses stay out of it: they can hold private tokens.
fn say(e: &Error) -> String {
    match e {
        Error::Other(e) if e.to_string() == INSIDE => INSIDE.into(),
        Error::BodyExceedsLimit(_) => "The answer is larger than expected.".into(),
        e => crate::net::plain(e),
    }
}

/// An address as it may be asked for, or why it may not.
pub fn fine(url: &str) -> Result<String, &'static str> {
    let url = url.trim();
    let url = url.split('#').next().unwrap_or_default();
    if url.len() > LONGEST || url.chars().any(char::is_control) {
        return Err(ODD);
    }
    // What many write as it is belongs there as a number.
    let url = url.bytes().fold(String::with_capacity(url.len()), |mut o, b| {
        if b > 0x20 && b < 0x7f && !b"\"<>\\^`{|}".contains(&b) { o.push(b as char) } else { o += &format!("%{b:02X}") }
        o
    });
    let u: Uri = url.parse().map_err(|_| ODD)?;
    let (Some(kind), Some(whole)) = (u.scheme_str(), u.authority()) else { return Err(ODD) };
    if whole.as_str().contains('@') {
        return Err("This address holds a name and a password. Such podcasts can't be opened here.");
    }
    if !matches!(kind, "http" | "https") || whole.host().is_empty() {
        return Err(ODD);
    }
    // Lower ones belong to mail, files and the like.
    let port = whole.as_str().get(whole.host().len()..).unwrap_or_default();
    if !port.is_empty() && (port.starts_with(":+") || !port[1..].parse::<u16>().is_ok_and(|p| p == 80 || p == 443 || p >= 1024)) {
        return Err("This address uses a port that isn't for web pages, so it isn't opened.");
    }
    Ok(url)
}

/// Where a redirect from `at` leads.
fn join(at: &str, to: &str) -> String {
    let to = to.trim();
    let lower = to.get(..8).unwrap_or(to).to_ascii_lowercase();
    if lower.starts_with("http:") || lower.starts_with("https:") {
        return to.into();
    }
    let kind = at.find("://").map_or(0, |i| i + 3);
    if let Some(rest) = to.strip_prefix("//") {
        return format!("{}{rest}", &at[..kind]);
    }
    // Any other kind of address is refused by `fine`.
    if to.split(['/', '?']).next().is_some_and(|s| s.contains(':')) {
        return to.into();
    }
    let host = at[kind..].find(['/', '?']).map_or(at.len(), |i| kind + i);
    let path = at[host..].split('?').next().unwrap_or_default();
    let folder = path.rfind('/').map_or("/", |i| &path[..=i]);
    match to.chars().next() {
        Some('/') => format!("{}{to}", &at[..host]),
        Some('?') => format!("{}{path}{to}", &at[..host]),
        _ => format!("{}{folder}{to}", &at[..host]),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    /// What somebody asked for: the host, the path, and the other lines in small letters.
    #[derive(Clone, Debug)]
    pub struct Asked {
        pub host: String,
        pub path: String,
        pub lines: Vec<String>,
    }

    impl Asked {
        pub fn line(&self, name: &str) -> Option<String> {
            self.lines.iter().find_map(|l| l.strip_prefix(name)?.strip_prefix(": ").map(String::from))
        }
        pub fn range(&self) -> Option<(usize, usize)> {
            let r = self.line("range")?;
            let (a, b) = r.strip_prefix("bytes=")?.split_once('-')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        }
    }

    pub struct Server {
        pub at: SocketAddr,
        pub asked: Arc<Mutex<Vec<Asked>>>,
    }

    pub fn answer(status: &str, more: &str, body: &[u8]) -> Vec<u8> {
        let mut o = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{more}\r\n", body.len()).into_bytes();
        o.extend(body);
        o
    }

    /// A server on this PC, which closes each connection after one answer.
    pub fn server(f: impl Fn(&Asked) -> Vec<u8> + Send + Sync + 'static) -> Server {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (at, asked) = (l.local_addr().unwrap(), Arc::<Mutex<Vec<Asked>>>::default());
        let (f, all) = (Arc::new(f), asked.clone());
        std::thread::spawn(move || {
            for s in l.incoming().take(2000).flatten() {
                let (f, all) = (f.clone(), all.clone());
                std::thread::spawn(move || {
                    let mut s = s;
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let lines: Vec<String> = BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect();
                    let Some(path) = lines.first().and_then(|l| l.split(' ').nth(1)) else { return };
                    let small: Vec<String> = lines[1..].iter().map(|l| l.split_once(':').map_or(l.clone(), |(k, v)| format!("{}:{v}", k.to_lowercase()))).collect();
                    let mut a = Asked { host: String::new(), path: path.into(), lines: small };
                    a.host = a.line("host").unwrap_or_default();
                    all.lock().unwrap().push(a.clone());
                    let _ = s.write_all(&f(&a));
                });
            }
        });
        Server { at, asked }
    }

    impl Server {
        /// A client that knows only made-up names. "home.test" stands for an address at home, "gone.test" for nothing.
        pub fn client(&self, most: u64, total: Option<Duration>) -> Client {
            let at = self.at;
            let names = move |n: &str| match n {
                "gone.test" => vec![],
                "home.test" => vec!["192.168.1.1:80".parse().unwrap(), "[fe80::1]:80".parse().unwrap()],
                // A name that stands for both: only the one outside counts.
                "both.test" => vec!["10.0.0.1:80".parse().unwrap(), at],
                n => match n.trim_matches(['[', ']']).parse::<IpAddr>() {
                    Ok(ip) => vec![SocketAddr::new(ip, 80)],
                    _ => vec![at],
                },
            };
            // The test's own server is the one exception. Everything else goes by the real rule.
            Client::with(Some(Arc::new(names)), |ip| public(ip) || ip == IpAddr::from([127, 0, 0, 1]), most, total)
        }
        pub fn paths(&self) -> Vec<String> {
            self.asked.lock().unwrap().iter().map(|a| a.path.clone()).collect()
        }
    }

    #[test]
    fn only_addresses_of_the_internet_count_as_public() {
        for a in ["0.0.0.0", "10.1.2.3", "100.64.0.1", "100.127.255.255", "127.0.0.1", "127.9.9.9", "169.254.169.254", "172.16.0.1", "172.31.255.255", "192.0.0.1", "192.0.2.1", "192.88.99.1", "192.168.0.1", "198.18.0.1", "198.19.0.1", "198.51.100.1", "203.0.113.1", "224.0.0.1", "239.1.1.1", "255.255.255.255",
            "::", "::1", "::127.0.0.1", "::ffff:127.0.0.1", "::ffff:192.168.1.1", "64:ff9b::10.0.0.1", "64:ff9b:1::1", "fe80::1", "fec0::1", "fc00::1", "fd12::1", "ff02::1", "2001::1", "2001:db8::1", "2002:7f00:1::", "2002:808:808::", "3fff::1", "100::1", "5f00::1"] {
            assert!(!public(a.parse().unwrap()), "{a}");
        }
        for a in ["1.1.1.1", "8.8.8.8", "100.63.0.1", "100.128.0.1", "172.15.0.1", "172.32.0.1", "192.0.1.1", "192.167.1.1", "198.17.0.1", "223.255.255.1", "::ffff:8.8.8.8", "64:ff9b::8.8.8.8", "2606:4700::1111", "2a00:1450::1", "2001:4860::8888"] {
            assert!(public(a.parse().unwrap()), "{a}");
        }
        let near = |a: &str, b: &str| beside(a.parse().unwrap(), b.parse().unwrap());
        assert!(near("81.2.3.4", "81.2.3.200") && !near("81.2.3.4", "81.2.4.4") && !near("81.2.3.4", "2a00::1"));
        assert!(near("2a02:8070:1:2200::5", "2a02:8070:1:22ff::1") && !near("2a02:8070:1:2200::5", "2a02:8070:1:2300::1"));
    }

    #[test]
    fn odd_addresses_are_refused() {
        for a in ["", "x", "ftp://a.test/", "file:///C:/Windows/win.ini", "https://", "https:///x", "//a.test/x", "javascript:alert(1)", "https://u:p@a.test/", "https://a.test@b.test/", "https://a.test:22/", "http://a.test:25/", "http://a.test:0/", "http://a.test:99999/", "http://a.test:/", "http://a.test:+80/", "http://[::1]:22/", "http://a.test/\r\nX: y", "http://a b.test/", "\\\\a.test\\x", &format!("https://a.test/{}", "x".repeat(5000))] {
            assert!(fine(a).is_err(), "{a}");
        }
        assert_eq!(fine(" https://a.test:8443/ä b?x=\"1\"#part ").unwrap(), "https://a.test:8443/%C3%A4%20b?x=%221%22");
        assert_eq!(fine("http://a.test/a%20b?token=x&y=%2F").unwrap(), "http://a.test/a%20b?token=x&y=%2F");
    }

    #[test]
    fn a_redirect_is_joined_to_where_it_came_from() {
        let at = "https://a.test:8443/one/two?x=/y";
        for (to, want) in [("http://b.test/", "http://b.test/"), ("HTTPS://b.test/", "HTTPS://b.test/"), ("//b.test/z", "https://b.test/z"), ("/z?q=a:b", "https://a.test:8443/z?q=a:b"), ("z", "https://a.test:8443/one/z"), ("?z", "https://a.test:8443/one/two?z"), ("file:///c:/x", "file:///c:/x"), ("ä", "https://a.test:8443/one/ä")] {
            assert_eq!(join(at, to), want);
        }
        assert_eq!(join("http://a.test", "z"), "http://a.test/z");
        assert_eq!(join("http://a.test?q", "z"), "http://a.test/z");
    }

    #[test]
    fn every_step_of_the_way_is_checked() {
        let s = server(|a| {
            let to = |t: &str| answer("302 Found", &format!("Location: {t}\r\n"), b"");
            match a.path.as_str() {
                "/fine" => to("//other.test/end"),
                "/end" => answer("200 OK", "", a.host.as_bytes()),
                "/home" => to("http://home.test/secret"),
                "/pc" => to("http://127.0.0.2:8080/secret"),
                "/six" => to("http://[::1]/secret"),
                "/link" => to("http://169.254.169.254/latest"),
                "/file" => to("file:///C:/secret"),
                "/port" => to("http://other.test:22/secret"),
                "/round" => to("/round"),
                "/nowhere" => answer("302 Found", "", b""),
                _ => answer("404 Not Found", "", b""),
            }
        });
        let c = s.client(1 << 20, Some(Duration::from_secs(20)));
        let r = c.get("http://a.test/fine", &[]).unwrap();
        assert_eq!(r.url, "http://other.test/end");
        assert_eq!(r.all(100).unwrap(), b"other.test");
        assert_eq!(c.get("http://both.test/end", &[]).unwrap().all(100).unwrap(), b"both.test");
        for (way, why) in [("/home", INSIDE), ("/pc", INSIDE), ("/six", INSIDE), ("/link", INSIDE), ("/file", ODD), ("/port", "port"), ("/round", "on and on"), ("/nowhere", "nowhere")] {
            let e = c.get(&format!("http://a.test{way}"), &[]).err().unwrap();
            assert!(e.contains(why), "{way}: {e}");
            assert!(!e.contains("secret") && !e.contains(".test"), "{e}");
        }
        for (a, why) in [("http://home.test/", INSIDE), ("http://192.168.1.1/", INSIDE), ("http://gone.test/", "No connection.")] {
            assert_eq!(c.get(a, &[]).err().unwrap(), why);
        }
        assert!(!s.paths().iter().any(|p| p.contains("secret")));
        assert_eq!(s.paths().iter().filter(|p| *p == "/round").count(), HOPS);
    }

    /// The real rule, with the names Windows knows: nothing of this leaves the PC.
    #[test]
    fn this_pc_is_never_reached() {
        let s = server(|_| answer("200 OK", "", b"secret"));
        let c = Client::new(1 << 20, Some(Duration::from_secs(10)));
        for host in ["127.0.0.1", "localhost", "[::1]", "[::ffff:127.0.0.1]", "127.1", "2130706433"] {
            let r = c.get(&format!("http://{host}:{}/", s.at.port()), &[]);
            assert!(r.is_err(), "{host}");
        }
        assert!(s.paths().is_empty());
    }

    #[test]
    fn too_much_is_cut_off_before_it_is_unpacked() {
        let s = server(|_| answer("200 OK", "", &vec![7; 4_000_000]));
        let c = s.client(300_000, None);
        let mut b = Vec::new();
        let r = c.get("http://a.test/", &[]).unwrap();
        assert!({ r.body }.read_to_end(&mut b).is_err());
        assert!(b.len() <= 300_000 && c.came.load(Relaxed) < 500_000, "{}", b.len());
        let c = s.client(1 << 20, None);
        assert!(c.get("http://a.test/", &[]).unwrap().all(1000).is_err());
    }
}
