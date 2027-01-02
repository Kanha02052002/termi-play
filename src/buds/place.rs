//! Where the music plays, as far as the music itself must know: whether the headphones are gone, and whose sound is set now.
use super::habits::{self, Sound};
use super::output::{Kind, Output};
use crate::dsp::{Equalizer, MAX_VOLUME};
use crate::spatial::Surround;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Outputs whose sound is remembered, at most.
const MOST: usize = 24;

/// An output, as the engine remembers it.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Place {
    /// As cpal calls it.
    pub id: String,
    /// The same whenever it is back. It can hold an address, so it isn't for the log or a file.
    pub key: String,
    /// Headphones, or anything wireless: when it goes, others would hear the music.
    private: bool,
    head: bool,
}

/// What Windows says, or what stands in for it in tests. These calls can take a while.
pub trait World: Send + Sync {
    fn id(&self) -> Option<String>;
    fn look(&self) -> Option<Output>;
    fn there(&self, id: &str) -> bool;
    /// What to open there. Asked for here, so that the screen never waits for it.
    fn device(&self) -> Option<cpal::Device> {
        None
    }
    /// Windows can name the next output before it says that the headphones are gone.
    fn rest(&self) {
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

pub struct Windows;

impl World for Windows {
    fn id(&self) -> Option<String> {
        crate::audio::Output::default_id()
    }
    fn look(&self) -> Option<Output> {
        super::output::look()
    }
    fn there(&self, id: &str) -> bool {
        super::output::there(id)
    }
    fn device(&self) -> Option<cpal::Device> {
        use cpal::traits::HostTrait;
        cpal::default_host().default_output_device()
    }
}

/// Whether the music should go on where the sound goes now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Halt {
    No,
    /// The headphones are gone.
    Gone,
    /// Windows doesn't say where it goes.
    Unsure,
}

#[derive(PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Answer {
    pub id: Option<String>,
    /// Only when it is another one than before.
    pub place: Option<Place>,
    /// The headphones are gone, and the music would go on for everybody.
    pub gone: bool,
}

/// Windows' own name for it, without cpal's word before it.
fn plain(id: &str) -> &str {
    id.split_once(':').map_or(id, |p| p.1)
}

fn place(id: String, o: &Output) -> Place {
    let head = matches!(o.kind, Kind::Wired | Kind::Wireless | Kind::Buds);
    Place { id, key: o.key(), private: head || o.kind == Kind::Usb || o.address.is_some(), head }
}

pub fn ask(before: Option<&Place>, w: &dyn World) -> Answer {
    let id = w.id();
    if id.is_some() && before.map(|b| &b.id) == id.as_ref() {
        return Answer { id, place: None, gone: false };
    }
    // Should it have changed again in between, it is asked again soon.
    let new = id.clone().and_then(|id| w.look().filter(|o| o.id == plain(&id)).map(|o| place(id, &o)));
    let gone = before.is_some_and(|b| {
        // For calls Windows has a second output on the same headphones.
        let same = new.as_ref().is_some_and(|n| n.key == b.key);
        let gone = |there| habits::hold_back(b.private, same || there, new.as_ref().is_some_and(|n| n.head));
        gone(w.there(plain(&b.id))) || gone(false) && {
            w.rest();
            gone(w.there(plain(&b.id)))
        }
    });
    Answer { id, place: new, gone }
}

impl Place {
    pub fn private(&self) -> bool {
        self.private
    }
}

/// What TermiPlay does by itself around headphones, in the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    /// Pause when an earphone is taken out.
    pub ears: bool,
    /// Pause when the headphones are gone.
    pub gone: bool,
    /// Volume, equalizer and surround belong to each output.
    pub apart: bool,
    /// Random, so that nobody can find out from `all` which headphones they are.
    salt: String,
    /// The output that the present ones belong to.
    pub last: Option<String>,
    /// The newest last.
    pub all: Vec<Kept>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    of: String,
    volume: u16,
    equalizer: Equalizer,
    surround: Surround,
}

impl Default for Habits {
    fn default() -> Self {
        Habits { ears: true, gone: true, apart: false, salt: String::new(), last: None, all: Vec::new() }
    }
}

impl Habits {
    /// The sound goes to this output from now on. True when volume, equalizer or surround are others now.
    pub fn come(&mut self, to: &str, volume: &mut u16, equalizer: &mut Equalizer, surround: &mut Surround) -> bool {
        if !self.apart {
            return false;
        }
        let Some(to) = self.code(to) else { return false };
        let at = self.all.iter().position(|k| k.of == to);
        let what = habits::sound(self.last.as_deref(), &to, at.is_some());
        let before = self.last.replace(to);
        if what == Sound::Stay {
            return false;
        }
        let new = at.map(|i| self.all.remove(i)).filter(|_| what == Sound::Take);
        let was = Kept { of: before.unwrap_or_default(), volume: *volume, equalizer: equalizer.clone(), surround: surround.clone() };
        match new {
            Some(k) => {
                (*volume, *equalizer, *surround) = (k.volume.min(MAX_VOLUME), k.equalizer.clone(), k.surround.clone());
                self.keep(k);
            }
            None => *volume = (*volume).min(100),
        }
        let other = was.volume != *volume || was.equalizer != *equalizer || was.surround != *surround;
        self.keep(was);
        other
    }

    /// What this output is called in the settings.
    fn code(&mut self, key: &str) -> Option<String> {
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        if self.salt.is_empty() {
            let mut b = [0u8; 16];
            getrandom::fill(&mut b).ok()?;
            // What was kept without it could be turned back into an address.
            (self.salt, self.last, self.all) = (hex(&b), None, Vec::new());
        }
        Some(hex(&Sha256::digest(format!("{} {key}", self.salt))[..8]))
    }

    fn keep(&mut self, k: Kept) {
        self.all.retain(|o| o.of != k.of);
        self.all.push(k);
        let over = self.all.len().saturating_sub(MOST);
        self.all.drain(..over);
    }

    /// Start to keep them apart, or stop. What is set now belongs to the output in use.
    pub fn split(&mut self, on: bool) {
        (self.apart, self.last) = (on, None);
    }

    /// Take in what another window changed. Whose sound is set here is this window's own matter.
    pub fn theirs(&mut self, kept: &Habits, file: Habits) {
        if self.ears == kept.ears {
            self.ears = file.ears;
        }
        if self.gone == kept.gone {
            self.gone = file.gone;
        }
        if self.apart == kept.apart && self.apart != file.apart {
            self.split(file.apart);
        }
        // With another salt, the other window's entries mean nothing here.
        if self.all == kept.all && (self.salt.is_empty() || self.salt == file.salt) {
            (self.salt, self.all) = (file.salt, file.all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The default output, and the others that are there.
    pub struct Fake(pub Mutex<(Option<Output>, Vec<String>)>);

    impl World for Fake {
        fn id(&self) -> Option<String> {
            self.0.lock().unwrap().0.as_ref().map(|o| format!("wasapi:{}", o.id))
        }
        fn look(&self) -> Option<Output> {
            self.0.lock().unwrap().0.clone()
        }
        fn there(&self, id: &str) -> bool {
            self.0.lock().unwrap().1.iter().any(|x| x == id)
        }
        /// In this time Windows notices that they are gone.
        fn rest(&self) {
            self.0.lock().unwrap().1.retain(|x| x != "going");
        }
    }

    fn out(id: &str, kind: Kind, address: Option<u64>) -> Output {
        Output { id: id.into(), kind, name: "Somebody's headphones".into(), address, services: vec![], product: None, battery: None }
    }

    /// From one output to another, while these are there.
    fn go(from: &Output, to: Option<Output>, there: &[&str]) -> Answer {
        let w = Fake(Mutex::new((Some(from.clone()), vec![])));
        let a = ask(None, &w);
        assert!(!a.gone);
        let before = a.place.expect("it is new");
        assert_eq!(ask(Some(&before), &w), Answer { id: Some(before.id.clone()), place: None, gone: false });
        *w.0.lock().unwrap() = (to, there.iter().map(|s| s.to_string()).collect());
        ask(Some(&before), &w)
    }

    #[test]
    fn the_music_waits_only_when_the_headphones_are_gone() {
        let speakers = || Some(out("s", Kind::Speakers, None));
        for (kind, address) in [(Kind::Wired, None), (Kind::Usb, None), (Kind::Wireless, Some(1)), (Kind::Buds, Some(1)), (Kind::Speakers, Some(1))] {
            let h = out("h", kind, address);
            assert!(go(&h, speakers(), &["s"]).gone, "{kind:?}");
            assert!(go(&h, None, &[]).gone, "no other output");
            assert!(!go(&h, speakers(), &["s", "h"]).gone, "{kind:?}: chosen in Windows");
            assert!(!go(&h, Some(out("w", Kind::Wired, None)), &["w"]).gone, "other headphones");
        }
        assert!(!go(&out("s", Kind::Speakers, None), Some(out("t", Kind::Screen, None)), &["t"]).gone);
        // Windows named the speakers first.
        assert!(go(&out("going", Kind::Buds, Some(1)), speakers(), &["s", "going"]).gone);
        // A call: the same earphones with Windows' other output.
        assert!(!go(&out("music", Kind::Buds, Some(7)), Some(out("calls", Kind::Buds, Some(7))), &["calls"]).gone);
    }

    #[test]
    fn nothing_kept_says_which_headphones_they_are() {
        let key = place("wasapi:h".into(), &out("h", Kind::Buds, Some(0xabcdef123456))).key;
        let kept = || {
            let mut n = now(50);
            n.come(&key);
            n.come("other");
            n.come(&key);
            (n.0.last.clone().unwrap(), serde_json::to_string(&n.0).unwrap())
        };
        let (a, b) = (kept(), kept());
        assert!(!a.1.contains("abcdef123456") && !a.1.contains("Somebody"));
        assert!(a.0.len() == 16 && a.0 != b.0, "another PC has another code for the same headphones");
        // An entry from before there was a salt is forgotten.
        let mut n = now(50);
        n.0.last = Some("old".into());
        n.0.all.push(Kept { of: "old".into(), volume: 200, equalizer: Equalizer::default(), surround: Surround::default() });
        assert!(!n.come(&key) && n.0.all.is_empty() && n.1 == 50);
    }

    struct Now(Habits, u16, Equalizer, Surround);

    impl Now {
        fn come(&mut self, to: &str) -> bool {
            self.0.come(to, &mut self.1, &mut self.2, &mut self.3)
        }
    }

    fn now(volume: u16) -> Now {
        let mut h = Habits::default();
        assert!(h.ears && h.gone && !h.apart, "what is on by itself");
        h.split(true);
        Now(h, volume, Equalizer::default(), Surround::default())
    }

    #[test]
    fn each_output_has_its_own_sound() {
        let mut n = now(150);
        assert!(!n.come("a") && n.1 == 150, "what is set belongs to this one");
        assert!(n.come("b") && n.1 == 100, "never louder than 100% on a new one");
        (n.1, n.2.on, n.3.amount) = (40, true, 7);
        assert!(n.come("a"));
        assert_eq!((n.1, n.2.on, n.3.amount), (150, Equalizer::default().on, Surround::default().amount));
        // It stays so after a new start.
        n.0 = serde_json::from_str(&serde_json::to_string(&n.0).unwrap()).unwrap();
        assert!(!n.come("a") && n.1 == 150);
        assert!(n.come("b") && !n.come("c"));
        assert_eq!((n.1, n.2.on, n.3.amount), (40, true, 7), "a new one keeps what is set");
        for i in 0..100 {
            n.come(&format!("x{i}"));
        }
        assert_eq!(n.0.all.len(), MOST);
    }

    #[test]
    fn switched_off_it_changes_nothing() {
        let mut n = now(150);
        n.0.split(false);
        assert!(!n.come("a") && !n.come("b") && n.1 == 150 && n.0.all.is_empty() && n.0.last.is_none());
        // A number that can't be.
        n.0.split(true);
        n.come("a");
        let b = n.0.code("b").unwrap();
        n.0.all.push(Kept { of: b, volume: 9000, equalizer: Equalizer::default(), surround: Surround::default() });
        assert!(n.come("b") && n.1 == MAX_VOLUME);
    }

    #[test]
    fn two_windows_keep_their_own_place() {
        let kept = Habits::default();
        let (mut mine, mut file) = (kept.clone(), kept.clone());
        mine.ears = false;
        (file.gone, file.apart, file.last) = (false, true, Some("there".into()));
        mine.theirs(&kept, file);
        assert!(!mine.ears && !mine.gone && mine.apart && mine.last.is_none());
    }
}
