use super::*;
use std::collections::VecDeque;
use std::sync::Mutex;

/// What the made-up PC and its earphones do. No sound, no Bluetooth, and time only passes when a test says so.
#[derive(Default)]
struct Made {
    now: Duration,
    output: Option<Output>,
    /// Which services are refused, and why. The others work.
    no: HashMap<u128, No>,
    opened: Vec<u128>,
    /// A second language, at service 9, that says this.
    second: Option<Vec<u8>>,
    /// What the earphones say next, and what was sent to them.
    says: VecDeque<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    /// They hang up.
    ends: bool,
    full: usize,
    noise: Option<Control>,
    refuses: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Made>>);

struct Cable(Arc<Mutex<Made>>, u128);

impl Wire for Cable {
    fn send(&self, b: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().sent.push(b.into());
        Ok(())
    }
    fn recv(&self, _: Duration) -> Result<Option<Vec<u8>>, String> {
        std::thread::sleep(Duration::from_millis(10));
        let mut m = self.0.lock().unwrap();
        if self.1 == 9 {
            return Ok(m.second.clone());
        }
        match m.says.pop_front() {
            None if m.ends => Err("closed".into()),
            s => Ok(s),
        }
    }
}

/// A language of letters: `l80` and so on are batteries, `n1` the noise control.
struct Letters(Vec<u128>);

impl Talk for Letters {
    fn services(&self) -> Vec<u128> {
        self.0.clone()
    }
    fn hello(&mut self) -> Vec<Vec<u8>> {
        vec![b"hello".to_vec()]
    }
    fn read(&mut self, bytes: &[u8], s: &mut State) -> Vec<Vec<u8>> {
        let n = bytes[1..].iter().fold(0u8, |n, b| n.wrapping_mul(10).wrapping_add(b.wrapping_sub(b'0')));
        let c = Some(Charge { percent: n, charging: false });
        match bytes[0] {
            b'l' => s.left = c,
            b'r' => s.right = c,
            // Only the right one is there.
            b'R' => (s.left, s.right) = (None, c),
            b'c' => s.case = c,
            b'n' => s.controls = vec![Control { what: What::Noise, choices: vec!["Off", "On"], now: Some(n as usize) }],
            b't' => s.controls = vec![Control { what: What::TwoDevices, choices: vec!["Off", "On"], now: Some(n as usize) }],
            b'a' => s.controls = vec![Control { what: What::Ambient, choices: vec!["1", "2"], now: None }],
            // A question: the order goes out as its answer.
            b'q' => return vec![b"order".to_vec()],
            b'f' => return vec![vec![0; 10]; 500],
            b'w' => s.worn = Some([true, false]),
            _ => {}
        }
        vec![]
    }
    fn set(&mut self, what: What, choice: usize, _: &State) -> Vec<Vec<u8>> {
        if what == What::Ambient {
            return vec![];
        }
        vec![format!("set{choice}").into_bytes()]
    }
    fn ask(&mut self) -> Vec<Vec<u8>> {
        vec![b"ask".to_vec()]
    }
}

impl World for Fake {
    fn id(&self) -> Option<String> {
        self.0.lock().unwrap().output.as_ref().map(|o| o.id.clone())
    }
    fn look(&self) -> Option<Output> {
        let mut m = self.0.lock().unwrap();
        m.full += 1;
        m.output.clone()
    }
    fn talks(&self, o: &Output) -> Vec<Box<dyn Talk>> {
        let mut all: Vec<Box<dyn Talk>> = Vec::new();
        if o.name.starts_with("Letters") {
            all.push(Box::new(Letters(vec![1, 2])));
        }
        if self.0.lock().unwrap().second.is_some() {
            all.push(Box::new(Letters(vec![9])));
        }
        all
    }
    fn open(&self, _: u64, at: At) -> Result<Box<dyn Wire>, No> {
        let At::Service(service) = at else { return Err(No::Unknown) };
        let mut m = self.0.lock().unwrap();
        m.opened.push(service);
        m.no.get(&service).map_or(Ok(Box::new(Cable(self.0.clone(), service)) as _), |no| Err(*no))
    }
    fn now(&self) -> Duration {
        self.0.lock().unwrap().now
    }
    fn listen(&self, _: &Output, _: &AtomicBool, say: &dyn Fn(State, Duration)) {
        say(State { case: Some(Charge { percent: 50, charging: true }), ..State::default() }, Duration::from_secs(40));
    }
    fn noise(&self) -> Option<Control> {
        self.0.lock().unwrap().noise.clone()
    }
    fn set_noise(&self, choice: usize) -> Result<(), String> {
        let mut m = self.0.lock().unwrap();
        if m.refuses {
            return Err("No.".into());
        }
        m.noise.as_mut().unwrap().now = Some(choice);
        Ok(())
    }
}

fn bt(name: &str, address: u64) -> Option<Output> {
    Some(Output { id: format!("{{{address}}}"), kind: Kind::Wireless, name: name.into(), address: Some(address), services: vec![], product: None, battery: Some(70) })
}

/// The thread that looks, stepped by hand. Connections run on their own threads, as in the program.
struct Bench {
    f: Fake,
    w: Watch,
    rx: Receiver<In>,
    news: Vec<News>,
}

impl Bench {
    fn new(o: Option<Output>) -> Bench {
        let f = Fake::default();
        f.0.lock().unwrap().now = Duration::from_secs(1000);
        f.0.lock().unwrap().output = o;
        let (tx, rx) = channel();
        Bench { w: Watch::new(Arc::new(f.clone()), tx, true), f, rx, news: vec![] }
    }
    fn step(&mut self, m: Option<In>) {
        let all = Mutex::new(vec![]);
        self.w.step(m, &|n| all.lock().unwrap().push(n));
        self.news.extend(all.into_inner().unwrap());
    }
    fn order(&mut self, o: Order) {
        self.step(Some(In::Order(o)));
    }
    fn with<T>(&self, f: impl FnOnce(&mut Made) -> T) -> T {
        f(&mut self.f.0.lock().unwrap())
    }
    fn later(&mut self, secs: u64) {
        self.with(|m| m.now += Duration::from_secs(secs));
    }
    /// Go on until this is so.
    fn until(&mut self, what: &str, ok: impl Fn(&Bench) -> bool) {
        for _ in 0..250 {
            if ok(self) {
                return;
            }
            let m = self.rx.recv_timeout(Duration::from_millis(20)).ok();
            self.step(m);
        }
        panic!("never: {what}; {:?}", self.w.view);
    }
    fn says(&mut self, t: &str) {
        self.with(|m| m.says.push_back(t.into()));
    }
    fn on(o: &str) -> Bench {
        let mut b = Bench::new(bt(o, 1));
        b.says("l80");
        b.until("connected", |b| b.w.view.line == Line::On);
        b
    }
    fn sent(&self, t: &str) -> usize {
        self.with(|m| m.sent.iter().filter(|s| &s[..] == t.as_bytes()).count())
    }
}

#[test]
fn speakers_are_told_and_nothing_is_opened() {
    let mut b = Bench::new(Some(Output { kind: Kind::Speakers, address: None, ..bt("Speakers", 1).unwrap() }));
    b.step(None);
    assert!(b.with(|m| m.opened.is_empty()));
    assert!(matches!(&b.news[..], [News::Moved { was: None, now: Some(d) }, News::View(v)] if d.key == "{1}" && v.kind() == Some(Kind::Speakers) && v.line == Line::None));
    // Nothing new, nothing told.
    b.later(2);
    b.step(None);
    assert_eq!(b.news.len(), 2);
}

#[test]
fn an_unknown_brand_gets_nothing_sent() {
    let mut b = Bench::new(bt("Other", 1));
    b.step(None);
    assert!(b.w.view.line == Line::None && b.w.call.is_none() && b.with(|m| m.opened.is_empty() && m.sent.is_empty()));
    assert_eq!(b.w.view.output.as_ref().unwrap().battery, Some(70));
}

#[test]
fn batteries_keep_the_time_they_were_heard() {
    let mut b = Bench::on("Letters");
    b.says("c60");
    b.until("case", |b| b.w.view.parts[2].is_some());
    let case = b.w.view.parts[2];
    assert_eq!(case, Some(Heard { charge: Charge { percent: 60, charging: false }, at: 1000 }));
    assert_eq!(b.w.view.kind(), Some(Kind::Buds));
    (0..5).for_each(|_| { b.later(10); b.step(None); std::thread::sleep(Duration::from_millis(200)) });
    b.says("l79");
    b.until("left", |b| b.w.view.parts[0].is_some_and(|h| h.charge.percent == 79));
    assert_eq!((b.w.view.parts[2], b.w.view.parts[0].unwrap().at), (case, 1050), "the case said nothing new");
    // 255 and the like mean unknown.
    b.says("l255");
    b.says("w");
    b.until("worn", |b| b.w.view.worn == Some([true, false]));
    assert_eq!(b.w.view.parts[0].unwrap().charge.percent, 79);
}

#[test]
fn a_switch_counts_when_the_earphones_confirm_it() {
    let mut b = Bench::on("Letters");
    b.order(Order::Set(What::Noise, 1));
    b.until("no such switch", |b| b.news.iter().any(|n| matches!(n, News::Unheeded(_))));
    assert_eq!(b.sent("set1"), 0);
    b.says("n0");
    b.until("noise", |b| !b.w.view.controls.is_empty());
    b.news.clear();
    b.order(Order::Set(What::Noise, 7));
    b.until("no such choice", |b| b.news.iter().any(|n| matches!(n, News::Unheeded(_))));
    b.news.clear();
    b.order(Order::Set(What::Noise, 1));
    b.until("wish", |b| b.w.view.wish == Some((What::Noise, 1)));
    assert_eq!(b.w.view.controls[0].now, Some(0), "not before they say so");
    // Confirmed, but the old mode is told once more: it is read back before it counts.
    b.says("n1");
    b.until("confirmed", |b| b.w.view.controls[0].now == Some(1));
    assert!(b.w.view.wish.is_some());
    b.says("n0");
    b.until("the old one", |b| b.w.view.controls[0].now == Some(0));
    let asks = b.sent("ask");
    b.later(1);
    b.until("read back", |b| b.sent("ask") == asks + 1);
    assert!(b.w.view.wish.is_some() && !b.news.iter().any(|n| matches!(n, News::Unheeded(_))));
    b.says("n1");
    b.until("done", |b| b.w.view.wish.is_none() && b.w.view.controls[0].now == Some(1));
    assert_eq!((b.sent("set1"), b.sent("set7")), (1, 0));
    // No word about it: it is read back once, and then told.
    b.news.clear();
    b.order(Order::Set(What::Noise, 0));
    b.until("wish", |b| b.w.view.wish.is_some());
    let asks = b.sent("ask");
    b.later(2);
    b.until("read back", |b| b.sent("ask") == asks + 1);
    b.later(2);
    b.until("told", |b| b.news.iter().any(|n| matches!(n, News::Unheeded(What::Noise))));
    assert!(b.w.view.wish.is_none() && b.w.view.controls[0].now == Some(1));
}

#[test]
fn a_break_after_two_devices_is_no_failure() {
    let mut b = Bench::on("Letters");
    b.says("t0");
    b.until("switch", |b| !b.w.view.controls.is_empty());
    b.news.clear();
    b.order(Order::Set(What::TwoDevices, 1));
    b.until("sent", |b| b.sent("set1") == 1);
    b.later(4);
    b.with(|m| m.ends = true);
    b.until("over", |b| b.w.call.is_none());
    assert_eq!(b.w.view.line, Line::Connecting);
    // Not there yet: still no failure.
    b.later(2);
    b.until("tried again", |b| b.sent("hello") == 2 && b.w.call.is_none());
    b.with(|m| m.ends = false);
    b.says("t1");
    b.later(2);
    b.until("back", |b| b.w.view.line == Line::On && b.w.view.controls.iter().any(|c| c.now == Some(1)));
    assert!(b.news.iter().all(|n| match n {
        News::View(v) => !matches!(v.line, Line::Waiting(_)),
        _ => false,
    }));
    // Long after it, an end is an end.
    for _ in 0..4 {
        b.later(10);
        b.step(None);
        std::thread::sleep(Duration::from_millis(60));
    }
    b.with(|m| m.ends = true);
    b.until("lost", |b| b.w.view.line == Line::Waiting(No::Lost));
}

#[test]
fn what_cannot_be_sent_now_is_told_as_that() {
    let mut b = Bench::on("Letters");
    b.says("a");
    b.until("switch", |b| !b.w.view.controls.is_empty());
    b.order(Order::Set(What::Ambient, 1));
    b.until("told", |b| b.news.iter().any(|n| matches!(n, News::Unsent(What::Ambient))));
    assert!(b.w.view.wish.is_none() && !b.news.iter().any(|n| matches!(n, News::Unheeded(_))));
}

#[test]
fn an_order_that_follows_an_answer_goes_out_and_is_read_back() {
    let mut b = Bench::on("Letters");
    b.says("n0");
    b.until("switch", |b| !b.w.view.controls.is_empty());
    b.order(Order::Set(What::Noise, 1));
    b.until("wish", |b| b.w.view.wish.is_some());
    b.later(1);
    b.until("read back", |b| b.sent("ask") == 1);
    b.says("q");
    b.until("the order", |b| b.sent("order") == 1);
    b.later(1);
    b.until("read back again", |b| b.sent("ask") == 2);
    b.says("n1");
    b.until("done", |b| b.w.view.wish.is_none() && b.w.view.controls[0].now == Some(1));
}

#[test]
fn an_earphone_that_is_gone_keeps_no_battery() {
    let mut b = Bench::on("Letters");
    b.says("r90");
    b.until("right", |b| b.w.view.parts[1].is_some());
    b.later(10);
    b.step(None);
    b.says("R89");
    b.until("only right", |b| b.w.view.parts[1].unwrap().charge.percent == 89);
    assert_eq!(b.w.view.parts[0], None);
    // The same number told again is a new one.
    b.later(14);
    b.step(None);
    std::thread::sleep(Duration::from_millis(50));
    b.later(14);
    b.says("r89");
    b.until("heard again", |b| b.w.view.parts[1].unwrap().at == 1038);
}

/// Each language: a name, what makes it known which model it is, and a message about a switch. All taken from the tests of that language.
const ELSE: [(&str, &[&str], &str); 20] = [
    ("CMF Buds 2", &[], "5560011e400300090103008bdc"),
    ("OnePlus Buds Pro 3", &["aa0b0000038101040000144006"], "aa0b00000c81010400 00010101"),
    ("Galaxy Buds2 Pro", &["fd1b10610d00575401001165000000030022010401040100000003001e55dd"], "fd05004278027fd2dd"),
    ("Galaxy Buds2", &["fd2810610a0364640101113300033f2201003c013c0102000366000100100000000011020101000000bea3dd"], "fd05004278027fd2dd"),
    ("WF-1000XM5", &["3e010100000000023c3e0c00000000080100030000000000183c"], "3e010000000000013c3e0c00000000076717010101000a9e3c"),
    ("WH-1000XM4", &["3e010100000000023c3e0c000000000401007000813c"], "3e010100000000023c3e0c0000000008670201020001010f913c"),
    ("Bose QC45", &["00030303403901"], "010a030107"),
    ("MOMENTUM 4", &["ff03000d0495130641434145425420426c61636b00"], "ff0300010495190501"),
    ("soundcore Liberty 4 NC", &[], "09ff000001060111000015000000000036"),
    ("JBL Live Pro 2 TWS", &[], "aa910712010002010300"),
    ("HUAWEI FreeBuds Pro 3", &[], "5a0007002b2a010202025311"),
    ("Redmi Buds 6 Lite", &[], "fedcbac7f400064e04000b0203ef"),
    ("EarFun Air Pro 4", &[], "ff040002000a83150001"),
    ("GOBOULT Z40", &["0327020003ff01ff"], "03270200030c0105"),
    ("QCY MeloBuds Pro", &[], "ff051703010302"),
    ("boAt Nirvana Lucid", &[], "055b08000109050000030000"),
    ("EAH-AZ100", &["055b09000000 00a10000faf901", "055b0400d40c0000"], "055b06000a000001354c"),
    ("Baseus Bass BP1 Pro", &[], "aa330165"),
    ("Pixel Buds Pro 2", &[], "7e00ab03080110151dea71de7d5e2551aed0ae2a042202100150736b5f7e"),
    ("SoundPEATS Air4 Pro", &[], "ff040002000a83100001"),
];

#[test]
fn a_message_about_something_else_keeps_the_batteries() {
    let hex = |t: &str| -> Vec<u8> {
        let d: Vec<u32> = t.chars().filter_map(|c| c.to_digit(16)).collect();
        d.chunks(2).map(|p| (p[0] * 16 + p[1]) as u8).collect()
    };
    for (name, before, message) in ELSE {
        let mut talk = crate::buds::talks(name, &[]).into_iter().next().unwrap_or_else(|| panic!("{name}"));
        let (mut s, mut none) = (State::default(), [None; 4]);
        talk.hello();
        for m in before {
            read(&mut *talk, &hex(m), &mut s, &mut none, 1);
        }
        talk.ask();
        let old = [1, 50, 99, 100].map(|percent| Some(Heard { charge: Charge { percent, charging: percent == 50 }, at: 1 }));
        let (mut parts, was) = (old, s.controls.clone());
        let (_, told) = read(&mut *talk, &hex(message), &mut s, &mut parts, 2);
        assert!(s.controls != was, "{name} doesn't understand it: {was:?}");
        assert!(parts == old && !told, "{name}: {parts:?}");
        assert!([s.left, s.right, s.case, s.whole] == [None; 4]);
    }
}

#[test]
fn only_what_is_told_again_gets_a_new_time() {
    let mut talk = Letters(vec![1]);
    let (mut s, mut parts) = (State::default(), [None; 4]);
    let heard = |percent, at| Some(Heard { charge: Charge { percent, charging: false }, at });
    for (at, says, told, want) in [
        (1, "l80", true, [heard(80, 1), None, None, None]),
        (2, "r80", true, [heard(80, 1), heard(80, 2), None, None]),
        (3, "l80", true, [heard(80, 3), heard(80, 2), None, None]),
        (4, "n1", false, [heard(80, 3), heard(80, 2), None, None]),
        (5, "R7", true, [None, heard(7, 5), None, None]),
        (6, "l255", false, [None, heard(7, 5), None, None]),
    ] {
        assert_eq!((read(&mut talk, says.as_bytes(), &mut s, &mut parts, at).1, parts), (told, want), "{says}");
    }
}

#[test]
fn listening_to_airpods_begins_again() {
    /// Bluetooth isn't ready: gives up at once.
    struct Deaf(Fake, AtomicUsize);
    impl World for Deaf {
        fn id(&self) -> Option<String> {
            self.0.id()
        }
        fn look(&self) -> Option<Output> {
            self.0.look()
        }
        fn talks(&self, _: &Output) -> Vec<Box<dyn Talk>> {
            vec![]
        }
        fn open(&self, _: u64, _: At) -> Result<Box<dyn Wire>, No> {
            Err(No::Refused)
        }
        fn now(&self) -> Duration {
            self.0.now()
        }
        fn listen(&self, _: &Output, _: &AtomicBool, _: &dyn Fn(State, Duration)) {
            self.1.fetch_add(1, Relaxed);
        }
        fn noise(&self) -> Option<Control> {
            None
        }
        fn set_noise(&self, _: usize) -> Result<(), String> {
            Ok(())
        }
    }
    let mut b = Bench::new(bt("AirPods", 1));
    let d = Arc::new(Deaf(b.f.clone(), AtomicUsize::new(0)));
    let (tx, rx) = channel();
    (b.w, b.rx) = (Watch::new(d.clone(), tx, true), rx);
    let pass = |b: &mut Bench, secs: u64| {
        for _ in 0..secs / 10 {
            b.later(10);
            b.step(None);
            while let Ok(m) = b.rx.recv_timeout(Duration::from_millis(5)) {
                b.step(Some(m));
            }
        }
    };
    let times = || d.1.load(Relaxed);
    b.step(None);
    pass(&mut b, 20);
    assert_eq!(times(), 1);
    pass(&mut b, 20);
    assert_eq!(times(), 2, "after half a minute");
    pass(&mut b, 280);
    assert_eq!(times(), 2);
    pass(&mut b, 40);
    assert_eq!(times(), 3, "after five minutes");
    b.order(Order::Again);
    b.until("at once by hand", |_| times() == 4);
    assert_eq!(b.w.view.line, Line::Listening);
}

#[test]
fn what_they_do_not_have_is_tried_twice() {
    let mut b = Bench::new(bt("Letters", 1));
    b.with(|m| m.no = HashMap::from([(1, No::Unknown), (2, No::Unknown)]));
    let quarter = |b: &mut Bench| {
        for _ in 0..90 {
            b.later(10);
            b.step(None);
            while let Ok(m) = b.rx.recv_timeout(Duration::from_millis(1)) {
                b.step(Some(m));
            }
        }
        b.until("over", |b| b.w.call.is_none());
        b.with(|m| std::mem::take(&mut m.opened).len() / 2)
    };
    assert_eq!(quarter(&mut b), 2);
    assert_eq!(b.w.view.line, Line::Waiting(No::Unknown));
    b.order(Order::Again);
    assert_eq!(quarter(&mut b), 2, "by hand it begins anew");
    b.with(|m| m.output = bt("Letters", 2));
    assert_eq!(quarter(&mut b), 2, "others are others");
}

#[test]
fn values_that_change_all_the_time_are_shown_calmly() {
    let mut b = Bench::on("Letters");
    b.news.clear();
    (0..100).for_each(|i| b.says(&format!("n{}", i % 2)));
    b.says("l33");
    let from = Instant::now();
    b.until("all read", |b| b.w.view.parts[0].unwrap().charge.percent == 33);
    let shown = b.news.len() as u128;
    assert!(shown <= from.elapsed().as_millis() / 250 + 2, "{shown} in {:?}", from.elapsed());
    // The last one isn't lost, and a wish doesn't wait.
    b.until("shown", |b| b.w.told.as_ref() == Some(&b.w.view));
    b.order(Order::Set(What::Noise, 0));
    b.until("wish", |b| b.w.view.wish.is_some());
    assert!(b.w.told.as_ref() == Some(&b.w.view));
}

#[test]
fn they_are_asked_again_at_once_and_then_now_and_then() {
    let mut b = Bench::new(bt("Letters", 1));
    b.until("hello", |b| b.sent("hello") == 1);
    let wait = |b: &mut Bench, secs: u64| {
        (0..secs / 10).for_each(|_| { b.later(10); b.step(None); std::thread::sleep(Duration::from_millis(60)) });
    };
    assert_eq!(b.sent("ask"), 0);
    b.later(1);
    b.until("no answer, so once more", |b| b.sent("ask") == 1);
    b.says("l80");
    b.until("connected", |b| b.w.view.line == Line::On);
    wait(&mut b, 110);
    assert_eq!(b.sent("ask"), 1);
    wait(&mut b, 10);
    b.until("two minutes", |b| b.sent("ask") == 2);
    b.order(Order::Page(true));
    wait(&mut b, 20);
    assert_eq!(b.sent("ask"), 2);
    wait(&mut b, 10);
    b.until("half a minute", |b| b.sent("ask") == 3);
    // One that answers the first message isn't asked twice.
    let mut b = Bench::on("Letters");
    b.later(2);
    b.step(None);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(b.sent("ask"), 0);
}

#[test]
fn a_held_line_is_tried_again_slowly() {
    let mut b = Bench::new(bt("Letters", 1));
    b.with(|m| m.no = HashMap::from([(1, No::Unknown), (2, No::Refused)]));
    b.until("refused", |b| b.w.view.line == Line::Waiting(No::Refused));
    assert_eq!(b.with(|m| m.opened.clone()), [1, 2], "each service once, in order");
    let tries = |b: &Bench| b.with(|m| m.opened.len()) / 2;
    let wait = |b: &mut Bench, secs: u64| (0..secs / 10).for_each(|_| { b.later(10); b.step(None) });
    wait(&mut b, 20);
    assert_eq!(tries(&b), 1);
    wait(&mut b, 10);
    b.until("second try", |b| tries(b) == 2 && b.w.call.is_none());
    wait(&mut b, 290);
    assert_eq!(tries(&b), 2);
    wait(&mut b, 10);
    b.until("third try", |b| tries(b) == 3 && b.w.call.is_none());
    // By hand it is tried at once.
    b.with(|m| m.no.clear());
    b.says("l80");
    b.order(Order::Again);
    b.until("connected", |b| b.w.view.line == Line::On);
}

#[test]
fn the_line_goes_when_the_output_changes() {
    let mut b = Bench::on("Letters");
    let stop = b.w.call.as_ref().unwrap().stop.clone();
    // For calls Windows has a second output on the same earphones.
    b.with(|m| m.output.as_mut().unwrap().id = "calls".into());
    b.later(2);
    b.step(None);
    assert!(!stop.load(Relaxed) && b.w.view.parts[0].is_some());
    b.news.clear();
    b.with(|m| m.output = Some(Output { kind: Kind::Speakers, address: None, ..bt("Speakers", 1).unwrap() }));
    b.later(2);
    b.step(None);
    assert!(stop.load(Relaxed) && b.w.view.parts == [None; 4] && b.w.view.controls.is_empty());
    assert!(matches!(&b.news[0], News::Moved { was: Some(a), now: Some(n) } if a.key == "bluetooth:000000000001" && n.kind == Kind::Speakers));
    // What the old line still says is about other earphones.
    let n = b.w.number;
    b.step(Some(In::Said(n, Said::State(Box::new(State::default()), [Some(Heard { charge: Charge { percent: 1, charging: false }, at: 1 }); 4], None))));
    assert_eq!(b.w.view.parts, [None; 4]);
    b.until("the thread ends", |b| b.w.hanging.load(Relaxed) == 0);
}

#[test]
fn a_sleep_of_the_pc_ends_the_line() {
    let mut b = Bench::on("Letters");
    let first = b.w.number;
    b.with(|m| m.now += Duration::from_secs(3600));
    b.step(None);
    assert!(b.w.call.is_none());
    // The old line would take the words of the new one.
    b.until("the old line ends", |b| b.w.hanging.load(Relaxed) == 0);
    b.says("l50");
    b.later(2);
    b.until("connected anew", |b| b.w.number > first && b.w.view.line == Line::On);
}

#[test]
fn earphones_that_hang_up_or_say_nothing_are_left_alone() {
    let mut b = Bench::on("Letters");
    b.with(|m| m.ends = true);
    b.until("lost", |b| b.w.view.line == Line::Waiting(No::Lost));
    assert!(b.w.view.parts == [None; 4] && b.w.view.controls.is_empty() && b.w.view.model.is_none(), "nothing old stays");
    assert_eq!(b.w.view.output.as_ref().unwrap().battery, Some(70), "what Windows knows does");
    let mut b = Bench::new(bt("Letters", 1));
    b.says("x");
    b.until("hello", |b| b.sent("hello") == 1);
    assert_eq!(b.w.view.line, Line::Connecting);
    (0..2).for_each(|_| { std::thread::sleep(Duration::from_millis(200)); b.later(3); b.step(None) });
    b.until("silent", |b| b.w.view.line == Line::Waiting(No::Silent));
}

#[test]
fn a_flood_of_answers_is_cut_off() {
    let mut b = Bench::on("Letters");
    b.says("f");
    b.says("r70");
    b.until("right", |b| b.w.view.parts[1].is_some());
    assert_eq!(b.with(|m| m.sent.iter().filter(|s| s.len() == 10).count()), MESSAGES);
}

#[test]
fn it_can_be_switched_off() {
    let mut b = Bench::on("Letters");
    b.order(Order::Talk(false));
    assert!(b.w.call.is_none() && b.w.view.line == Line::Off);
    b.news.clear();
    b.order(Order::Set(What::Noise, 1));
    assert!(matches!(b.news[..], [News::Unheeded(What::Noise)]));
    let n = b.with(|m| m.opened.len());
    (0..40).for_each(|_| { b.later(10); b.step(None) });
    assert_eq!(b.with(|m| m.opened.len()), n);
    b.until("the old line ends", |b| b.w.hanging.load(Relaxed) == 0);
    b.says("l80");
    b.order(Order::Talk(true));
    b.until("connected", |b| b.w.view.line == Line::On);
}

#[test]
fn airpods_are_listened_to_and_switched_by_the_other_program() {
    let mut b = Bench::new(bt("Somebody's AirPods", 1));
    b.until("case", |b| b.w.view.parts[2].is_some());
    assert_eq!(b.w.view.parts[2].unwrap().at, 960, "the time it was heard");
    assert!(b.w.view.line == Line::Listening && b.w.view.controls.is_empty() && b.with(|m| m.opened.is_empty()));
    b.with(|m| m.noise = Some(Control { what: What::Noise, choices: vec!["Off", "On"], now: None }));
    b.order(Order::Again);
    b.until("offered", |b| !b.w.view.controls.is_empty());
    b.order(Order::Set(What::Noise, 1));
    b.until("switched", |b| b.w.view.controls.first().is_some_and(|c| c.now == Some(1)) && b.w.view.wish.is_none());
    assert!(b.news.iter().any(|n| matches!(n, News::Handed)));
    b.with(|m| m.refuses = true);
    b.order(Order::Set(What::Noise, 0));
    b.until("told", |b| b.news.iter().any(|n| matches!(n, News::Trouble(e) if e == "No.")));
    b.until("as it was", |b| b.w.view.controls.first().is_some_and(|c| c.now == Some(1)) && b.w.view.wish.is_none());
}

#[test]
fn everything_is_read_only_now_and_then() {
    let mut b = Bench::new(bt("Other", 1));
    (0..30).for_each(|_| { b.step(None); b.later(2) });
    assert_eq!(b.with(|m| m.full), 2);
}

#[test]
fn the_language_that_is_understood_is_used_and_remembered() {
    let mut b = Bench::new(bt("Letters", 1));
    // The first one connects, and only rubbish comes.
    b.says("x");
    b.with(|m| m.second = Some(b"l42".to_vec()));
    b.until("first", |b| b.sent("hello") == 1);
    assert!(b.w.view.line == Line::Connecting && b.w.speaks.is_empty());
    (0..2).for_each(|_| { std::thread::sleep(Duration::from_millis(100)); b.later(3); b.step(None) });
    b.until("second", |b| b.w.view.line == Line::On);
    assert_eq!((b.with(|m| m.opened.clone()), b.w.speaks.get(&1)), (vec![1, 9], Some(&1)));
    assert_eq!(b.w.view.parts[0].unwrap().charge.percent, 42);
    // After a sleep it is asked first.
    b.with(|m| m.now += Duration::from_secs(3600));
    b.step(None);
    b.later(2);
    b.until("again", |b| b.w.view.line == Line::On);
    assert_eq!(b.with(|m| m.opened.clone()), [1, 9, 9]);
}

#[test]
fn a_held_first_language_gives_way_and_the_reason_stays() {
    let mut b = Bench::new(bt("Letters", 1));
    b.with(|m| (m.no, m.second) = (HashMap::from([(1, No::Refused), (2, No::Unknown), (9, No::Unknown)]), Some(vec![])));
    b.until("refused", |b| b.w.view.line == Line::Waiting(No::Refused));
    assert_eq!(b.with(|m| m.opened.clone()), [1, 2, 9]);
}

#[test]
fn a_socket_sends_waits_and_tells_its_end() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let a = Socket::new(std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap()).unwrap();
    let b = Socket::new(l.accept().unwrap().0).unwrap();
    assert_eq!(b.recv(Duration::from_millis(1)), Ok(None));
    a.send(b"abc").unwrap();
    assert_eq!(b.recv(Duration::from_secs(2)), Ok(Some(b"abc".to_vec())));
    drop(a);
    assert!(b.recv(Duration::from_secs(2)).is_err());
}

#[test]
fn a_hanging_connection_holds_nothing_up() {
    /// Connecting never comes back while the test runs.
    struct Hangs(Fake, Mutex<Receiver<()>>);
    impl World for Hangs {
        fn id(&self) -> Option<String> { self.0.id() }
        fn look(&self) -> Option<Output> { self.0.look() }
        fn talks(&self, o: &Output) -> Vec<Box<dyn Talk>> { self.0.talks(o) }
        fn open(&self, _: u64, _: At) -> Result<Box<dyn Wire>, No> {
            let _ = self.1.lock().unwrap().recv();
            Err(No::Refused)
        }
        fn now(&self) -> Duration { self.0.now() }
        fn listen(&self, _: &Output, _: &AtomicBool, _: &dyn Fn(State, Duration)) {}
        fn noise(&self) -> Option<Control> { None }
        fn set_noise(&self, _: usize) -> Result<(), String> { Ok(()) }
    }
    let f = Fake::default();
    f.0.lock().unwrap().now = Duration::from_secs(1000);
    f.0.lock().unwrap().output = bt("Letters", 1);
    let (let_go, rx) = channel();
    let (tx, _in) = channel();
    let mut w = Watch::new(Arc::new(Hangs(f.clone(), Mutex::new(rx))), tx, true);
    let from = std::time::Instant::now();
    for i in 0..20 {
        // Another pair each time: no more than a few threads may hang.
        f.0.lock().unwrap().output = bt("Letters", i + 1);
        f.0.lock().unwrap().now += Duration::from_secs(3);
        w.step(None, &|_| {});
    }
    assert_eq!(w.hanging.load(Relaxed), HANGING);
    drop(w);
    assert!(from.elapsed() < Duration::from_secs(2));
    drop(let_go);
}
