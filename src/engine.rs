//! Plays songs: gets them ready, hands them to the speakers, and reports what happened.
use crate::audio::{Feed, Output};
use crate::buds::place::{self, Answer, Halt, Place};
use crate::dsp::{Equalizer, FFT};
use crate::model::{Service, Track};
use crate::mood::mark::Played;
use crate::stream::{self, Song};
use crate::{mix, playlist, youtube};
use crate::spatial::Surround;
use crate::{Msg, store};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A song that is open, or the reason it isn't. The bool says it will never work.
pub type Opened = Result<Box<Song>, (String, bool)>;

/// The music comes to another output.
#[derive(Debug, PartialEq)]
pub struct Moved {
    pub halt: Halt,
    /// Which one it is now, when that is known and new.
    pub key: Option<String>,
}

/// Windows needs milliseconds for the answer. After this the music doesn't wait for it.
const PATIENCE: Duration = Duration::from_secs(3);
/// After this it is asked once more, but no more than so many questions may hang at once.
const AGAIN: Duration = Duration::from_secs(30);
const HANGING: usize = 3;

/// Windows is being asked which speakers are in use.
struct Question {
    answer: Receiver<(Answer, Option<cpal::Device>)>,
    since: Instant,
    /// Another one was answered meanwhile. It only counts as one that hangs.
    old: bool,
}

pub enum News {
    Started(Track),
    Failed(Track, String, bool),
    Prepared(Track),
    Ended,
    /// The next song comes in on a beat, at this second of the playing one; it did so just now; or it doesn't.
    Mixing(Track, f64),
    Mixed(Track),
    Unmixed(Track),
}

struct Job {
    track: Track,
    number: u64,
    stop: Arc<AtomicBool>,
}

/// The song that comes in on a beat of the playing one.
struct Cue {
    track: Track,
    player: Player,
    turn: u64,
    other: u64,
}

enum Player {
    /// The decoder thread takes jumps: (turn, seconds). Setting the flag frees it from a slow connection.
    YouTube(Sender<(u64, f64)>, Arc<AtomicBool>),
    Spotify,
}

pub struct Engine {
    tx: Sender<Msg>,
    pub out: Output,
    eq: Equalizer,
    around: Surround,
    turn: u64,
    now: Option<(Track, Player)>,
    ready: Option<(Track, Box<Song>, Arc<AtomicBool>)>,
    job: Option<Job>,
    jobs: u64,
    wanted: Option<(Track, f64)>,
    told: bool,
    /// None: ask at once.
    checked: Option<Instant>,
    /// The oldest one first.
    asked: Vec<Question>,
    /// It takes too long, and that was told.
    tired: bool,
    /// The output that was told of when the headphones were gone, while nobody can say which one it is.
    left: Option<String>,
    /// An output that took long and didn't open: how often, and when it is tried again.
    stuck: Option<(String, usize, Instant)>,
    outputs: Arc<dyn place::World>,
    /// Where the music plays, as far as that is known.
    here: Option<Place>,
    /// Where `follow` may take the sound, and whether its own volume is set by then. None: nowhere yet, and it stays silent.
    go: Option<(String, bool, Option<cpal::Device>)>,
    /// With a volume for each output: since when nobody can say which one this is.
    unsure: Option<Instant>,
    /// The volume that was asked for. Where nobody knows the output, no more than 100 % of it is used.
    volume: u16,
    capped: bool,
    /// Pause when the headphones are gone; and each output has its own volume.
    guard: bool,
    apart: bool,
    /// The sound has to go elsewhere. Once the screen knows, `follow` takes it there.
    pub moved: Option<Moved>,
    pub spotify: Option<crate::spotify::Spotify>,
    pub news: Vec<News>,
    /// Saved copies of YouTube songs, by the song's id.
    pub files: HashMap<String, PathBuf>,
    /// The next song that starts fades in over so many seconds.
    pub fade: f32,
    /// The song that is fading out.
    last: Option<Player>,
    twins: Twins,
    /// The song that Spotify got ready.
    next: Option<Arc<str>>,
    /// The song that plays for the screen but was refused, and where it was: it starts once more, from YouTube.
    owed: Option<(Track, f64)>,
    /// The wanted song is that one, so a pause stays one.
    again: bool,
    /// What should get ready after it.
    later: Option<Track>,
    /// The song that plays in place of another service's, and its length if it is known: YouTube's, or Spotify's for one of Apple Music.
    pub copy: Option<(String, u32)>,
    /// Which sound of its song plays now, as in `mood`.
    sound: u64,
    cue: Option<Cue>,
    /// A song that was about to come in and didn't. Its decoder waits for another turn.
    kept: Option<(Track, Player, u64)>,
    /// Spotify's own player evens out its songs too.
    even: bool,
    /// The speakers are left out.
    #[cfg(test)]
    deaf: bool,
}

/// Whether Spotify has the same song as one of Apple Music's.
#[derive(Clone, Debug, Default, PartialEq)]
enum There {
    /// It wasn't asked, or gave no answer.
    #[default]
    Unknown,
    /// It has no such song, or refused to play it.
    No,
    Yes(Arc<str>),
}

/// Where one of Apple Music's songs plays from.
#[derive(Clone, Default)]
struct Twin {
    spotify: There,
    /// It was found on YouTube.
    youtube: bool,
    cover: Option<Arc<str>>,
    /// When it was used last, for the order in which they are forgotten.
    used: u64,
}

const MAX_TWINS: usize = 500;

/// By the id of Apple's song.
#[derive(Default)]
struct Known {
    all: HashMap<Arc<str>, Twin>,
    uses: u64,
    /// The playing, the wanted and the prepared song are never forgotten.
    held: Vec<Arc<str>>,
}

impl Known {
    fn get(&mut self, id: &str) -> Option<Twin> {
        self.uses += 1;
        let n = self.uses;
        self.all.get_mut(id).map(|t| {
            t.used = n;
            t.clone()
        })
    }

    fn change(&mut self, id: &Arc<str>, f: impl FnOnce(&mut Twin)) {
        if self.all.len() >= MAX_TWINS && !self.all.contains_key(id) {
            let old = self.all.iter().filter(|(k, _)| !self.held.contains(k)).min_by_key(|(_, t)| t.used).map(|(k, _)| k.clone());
            old.and_then(|k| self.all.remove(&k));
        }
        self.uses += 1;
        let t = self.all.entry(id.clone()).or_default();
        t.used = self.uses;
        f(t);
    }
}

type Twins = Arc<Mutex<Known>>;

/// One lookup at a time, so yt-dlp's memory is only ever used once.
pub static HELPER: Mutex<()> = Mutex::new(());

/// The song itself is the trouble, so the queue goes on to the next one.
fn hopeless(e: &str) -> bool {
    ["private", "no longer", "isn't available in your country", "no audio", "sign-in for this song", "paying members", "isn't out yet"].iter().any(|s| e.contains(s))
}

/// The same song on YouTube. Spotify plays only Premium accounts in other programs, so without one its songs come from there.
fn elsewhere(t: &Track) -> Result<Track, (String, bool)> {
    let w = playlist::Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None };
    let found = youtube::search(&playlist::words(&w)).map_err(|e| (e, false))?;
    let none = if t.service == Service::Apple { "YouTube doesn't have this song, and Apple's own sound can't play here." } else { "YouTube doesn't have this song, and Spotify only plays here with Premium." };
    playlist::best(&w, &found).map(|i| found[i].clone()).ok_or_else(|| (none.into(), true))
}

/// The same song as Apple's on Spotify, looked for once. True when it was found there.
fn on_spotify(t: &Track, search: impl FnOnce(&str) -> Result<Vec<Track>, String>, twins: &Twins) -> bool {
    match twins.lock().unwrap().get(&t.id).unwrap_or_default().spotify {
        There::Yes(_) => return true,
        There::No => return false,
        There::Unknown => {}
    }
    let w = playlist::Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None };
    // Without an answer it is asked again the next time.
    let Ok(found) = search(&playlist::words(&w)) else { return false };
    let best = playlist::best(&w, &found).map(|i| &found[i]);
    twins.lock().unwrap().change(&t.id, |w| match best {
        Some(b) => (w.spotify, w.cover) = (There::Yes(b.id.clone()), b.cover.clone()),
        None => w.spotify = There::No,
    });
    best.is_some()
}

fn open(t: &Track, file: Option<PathBuf>, stop: &Arc<AtomicBool>, twins: &Twins) -> Opened {
    let marks = crate::mood::mark::all();
    if t.service == Service::Podcast {
        let Some(_here) = marks.hears(t, crate::podcast::STAMP) else { return Err(("This episode's sound can't be read.".into(), true)) };
        return crate::podcast::open(t, stop).map(Box::new);
    }
    if t.service == Service::Local {
        let Some(_here) = marks.plays(t, Path::new(&*t.id)) else { return Err(("This song's audio can't be read.".into(), true)) };
        return Song::open_file(Path::new(&*t.id)).map(Box::new).map_err(|e| (e, true));
    }
    // A saved copy needs no network. Should it be gone or damaged, the song comes from YouTube as before.
    if let Some(s) = file.and_then(|f| {
        let _here = marks.plays(t, &f)?;
        Song::open_file(&f).ok()
    }) {
        return Ok(Box::new(s));
    }
    let other = if matches!(t.service, Service::Spotify | Service::Apple) { Some(elsewhere(t)?) } else { None };
    if let (Service::Apple, Some(o)) = (t.service, &other) {
        twins.lock().unwrap().change(&t.id, |w| (w.youtube, w.cover) = (true, o.cover.clone()));
    }
    let id = other.as_ref().map_or(&*t.id, |o| &*o.id);
    let _one = HELPER.lock().unwrap_or_else(|e| e.into_inner());
    let link = youtube::lookup(id, stop).map_err(|e| {
        let gone = hopeless(&e);
        (e, gone)
    })?;
    Song::open(id, link, stop.clone()).map(|mut s| {
        s.copy = other.as_ref().map(|o| o.id.to_string());
        Box::new(s)
    }).map_err(|e| (e, false))
}

fn decode(mut song: Box<Song>, feed: Feed, mut turn: u64, mut at: f64, rx: Receiver<(u64, f64)>, tx: Sender<Msg>, mut of: Option<Played>) {
    let _here = of.as_ref().map(Played::here);
    loop {
        let r = if at > 0.0 { song.seek(at) } else { Ok(()) };
        if let Err(e) = r.and_then(|_| stream::play(&mut song, &feed, turn)) {
            if feed.current(turn) {
                let _ = tx.send(Msg::Broke(turn, e, false));
            }
        } else if let Some(p) = of.as_mut().filter(|_| song.over()) {
            p.well();
        }
        // Wait for a jump, and take only the newest. The song stays open so that jumping back is quick.
        let Ok(mut next) = rx.recv() else { return };
        while let Ok(n) = rx.try_recv() {
            next = n;
        }
        (turn, at) = next;
        if at == 0.0 {
            at = f64::MIN_POSITIVE; // back to the start is a jump too
        }
    }
}

/// What the log calls it.
fn named(t: &Track) -> &'static str {
    if t.service == Service::Podcast { "episode" } else { "youtube song" }
}

/// Opens and decodes a song on threads of their own, as the engine does, into speakers that aren't there.
#[cfg(test)]
pub fn play_aside(t: &Track) {
    let (out, t) = (Output::new(), t.clone());
    let song = std::thread::spawn({ let t = t.clone(); move || open(&t, None, &Arc::default(), &Twins::default()) }).join().unwrap();
    let Ok(song) = song else { return println!("refused") };
    let ((_jumps, rx), (tx, _answers)) = (channel(), channel());
    let (feed, turn) = (out.feed(), out.start(0.0));
    let of = crate::mood::mark::all().played(&t, song.stamp);
    std::thread::spawn(move || decode(song, feed, turn, 0.0, rx, tx, of));
    std::thread::sleep(Duration::from_millis(1500));
}

/// The same with a song that is about to come in on the beat, while another one plays.
#[cfg(test)]
pub fn next_aside(t: &Track) {
    let mut e = Engine::new(channel().0, Equalizer::default(), Surround::default(), 0);
    let Ok(song) = open(t, None, &Arc::default(), &Twins::default()) else { return println!("refused") };
    let a = Track { id: "playing".into(), secs: 200, ..t.clone() };
    e.turn = e.out.start(150.0);
    e.now = Some((a.clone(), Player::YouTube(channel().0, Arc::default())));
    let b = Track { secs: 200, ..t.clone() };
    let place = |at: f64| crate::mood::Place { bpm: 120.0, beat_at: at, sure: 1.0 };
    let turn = e.out.cue(mix::plan(150.0, place(170.0), 200, place(0.1), 200, 5.0).unwrap()).unwrap();
    let player = e.decoder(&b, song, Arc::default(), turn, 0.0);
    e.cue = Some(Cue { track: b, player, turn, other: 0 });
    std::thread::sleep(Duration::from_millis(1500));
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.uncue();
        self.unkeep();
        self.quiet();
        self.drop_spotify();
    }
}

impl Engine {
    pub fn new(tx: Sender<Msg>, eq: Equalizer, around: Surround, volume: u16) -> Engine {
        let out = Output::new();
        out.set_volume(volume);
        Engine { tx, out, eq, around, turn: 0, now: None, ready: None, job: None, jobs: 0, wanted: None, told: false, checked: Some(Instant::now()), asked: Vec::new(), tired: false, left: None, stuck: None, outputs: Arc::new(place::Windows), here: None, go: None, unsure: None, volume, capped: false, guard: false, apart: false, moved: None, spotify: None, news: Vec::new(), files: HashMap::new(), fade: 0.0, last: None, twins: Twins::default(), next: None, owed: None, again: false, later: None, copy: None, sound: 0, cue: None, kept: None, even: false, #[cfg(test)] deaf: false }
    }

    /// What plays or is about to must be found again.
    fn hold(&self) {
        let ids = [self.now.as_ref().map(|n| &n.0), self.wanted.as_ref().map(|w| &w.0), self.owed.as_ref().map(|o| &o.0), self.ready.as_ref().map(|r| &r.0), self.job.as_ref().map(|j| &j.track), self.cue.as_ref().map(|c| &c.track), self.kept.as_ref().map(|k| &k.0)];
        self.twins.lock().unwrap().held = ids.into_iter().flatten().map(|t| t.id.clone()).chain(self.next.clone()).collect();
    }

    /// The address by which Spotify plays this song, if it does.
    fn spotify_id(&self, t: &Track) -> Option<Arc<str>> {
        self.spotify.as_ref()?;
        match t.service {
            Service::Spotify => Some(t.id.clone()),
            Service::Apple => match self.twins.lock().unwrap().get(&t.id)?.spotify {
                There::Yes(id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    /// Where the sound of this song comes from, as far as that is known.
    pub fn source(&self, t: &Track) -> Option<Service> {
        if let (Service::Apple, Some((n, p))) = (t.service, &self.now) {
            if n == t {
                return Some(if matches!(p, Player::Spotify) { Service::Spotify } else { Service::YouTube });
            }
        }
        if self.owed.as_ref().is_some_and(|o| o.0 == *t) {
            return None;
        }
        match t.service {
            Service::Apple if self.spotify_id(t).is_some() => Some(Service::Spotify),
            Service::Apple => {
                let w = self.twins.lock().unwrap().get(&t.id)?;
                // With Spotify there, YouTube is only certain when Spotify doesn't have it.
                (w.youtube && (self.spotify.is_none() || w.spotify == There::No)).then_some(Service::YouTube)
            }
            Service::Spotify if self.spotify.is_none() => Some(Service::YouTube),
            s => Some(s),
        }
    }

    /// The cover of the song that plays in place of Apple's.
    pub fn cover_of(&self, t: &Track) -> Option<Arc<str>> {
        self.twins.lock().unwrap().get(&t.id)?.cover
    }

    pub fn set_volume(&mut self, percent: u16) {
        self.volume = percent;
        self.out.set_volume(if self.capped { percent.min(100) } else { percent });
    }

    pub fn set_equalizer(&mut self, eq: &Equalizer) {
        self.eq = eq.clone();
        self.out.set_equalizer(eq);
    }

    pub fn set_surround(&mut self, s: &Surround) {
        self.around = s.clone();
        self.out.set_surround(s);
    }

    /// Quiet and loud songs equally loud. A song that Spotify plays stays as it is, and the next one follows.
    pub fn set_even(&mut self, on: bool) {
        self.even = on;
        self.out.set_even(on);
    }

    /// Get the speakers ready for the tones of the hearing test.
    pub fn test(&mut self) -> Result<(), String> {
        self.uncue();
        self.out.open(&self.eq, &self.around)
    }

    /// Play this song as soon as it is ready. The playing song carries on until then.
    pub fn start(&mut self, t: Track, at: f64) {
        // Asked for in the very moment in which it came in by itself.
        if self.uncue() && at == 0.0 && self.now.as_ref().is_some_and(|n| n.0 == t) {
            self.fade = 0.0;
            return;
        }
        self.wanted = Some((t.clone(), at));
        self.again = false;
        self.hold();
        if self.spotify_id(&t).is_some() {
            self.drop_job();
            return self.begin_spotify(t, at);
        }
        if self.ready.as_ref().is_some_and(|r| r.0 == t) {
            return self.begin_ready();
        }
        if let Some(k) = self.kept.take_if(|k| k.0 == t) {
            return self.begin_kept(k);
        }
        self.get(t);
    }

    /// The refused song, from YouTube this time.
    fn restart(&mut self) {
        let Some((t, at)) = self.owed.clone() else { return };
        self.wanted = Some((t.clone(), at));
        self.again = true;
        self.hold();
        if self.ready.as_ref().is_some_and(|r| r.0 == t) {
            return self.begin_ready();
        }
        self.get(t);
    }

    /// Nothing is wanted any more: now it is the turn of what had to wait.
    fn settle(&mut self) {
        if self.wanted.is_some() {
        } else if self.owed.is_some() {
            self.restart();
        } else if let Some(t) = self.later.take() {
            self.prepare(t);
        }
    }

    /// This song began. True when it was the refused one.
    fn began(&mut self) -> bool {
        self.owed = None;
        let again = std::mem::take(&mut self.again);
        if !again {
            // The screen asks anew after every other start.
            self.later = None;
        }
        again
    }

    pub fn prepare(&mut self, t: Track) {
        // There is one lookup at a time, and the song that should be heard comes first.
        if self.wanted.is_some() || self.owed.is_some() {
            self.later = Some(t);
            return;
        }
        if self.holds(&t) {
            return self.news.push(News::Prepared(t));
        }
        self.uncue();
        if self.holds(&t) {
            return self.news.push(News::Prepared(t));
        }
        if let Some(id) = self.spotify_id(&t) {
            self.drop_job();
            self.ready = None;
            self.unkeep();
            self.next = Some(t.id.clone());
            self.hold();
            if let Some(s) = &self.spotify {
                s.preload(&id);
            }
            return self.news.push(News::Prepared(t));
        }
        if self.ready.as_ref().is_some_and(|r| r.0 == t) {
            return self.news.push(News::Prepared(t));
        }
        self.get(t);
    }

    pub fn cancel(&mut self) {
        self.wanted = None;
        self.again = false;
        self.drop_job();
        self.settle();
    }

    fn drop_job(&mut self) {
        if let Some(j) = self.job.take() {
            j.stop.store(true, Relaxed);
        }
    }

    fn get(&mut self, t: Track) {
        if self.job.as_ref().is_some_and(|j| j.track == t) {
            return;
        }
        // The beats of a song on this PC are known before it plays.
        if let Some(n) = crate::mood::file_of(&t, &self.files).and_then(|f| self.out.moods().next(&t, &f)) {
            self.out.energy().soon(n);
        }
        self.drop_job();
        self.ready = None;
        self.unkeep();
        self.jobs += 1;
        let (number, stop) = (self.jobs, Arc::new(AtomicBool::new(false)));
        self.job = Some(Job { track: t.clone(), number, stop: stop.clone() });
        self.hold();
        let (tx, file, twins) = (self.tx.clone(), self.files.get(&*t.id).cloned(), self.twins.clone());
        let session = self.spotify.as_ref().filter(|_| t.service == Service::Apple && file.is_none() && !self.again).map(|s| s.session.clone());
        std::thread::spawn(move || {
            // Found on Spotify: no sound comes from here then, and `opened` starts it there.
            let there = session.is_some_and(|s| on_spotify(&t, |words| crate::spotify::search(&s, words), &twins));
            let r = if there { Err((String::new(), false)) } else { open(&t, file, &stop, &twins) };
            let _ = tx.send(Msg::Opened(number, r));
        });
    }

    pub fn opened(&mut self, number: u64, r: Opened) {
        let Some(j) = self.job.take_if(|j| j.number == number) else { return };
        let wanted = self.wanted.as_ref().is_some_and(|w| w.0 == j.track);
        match r {
            Ok(song) => {
                let mut j = j;
                // The feed of a podcast only says how long an episode should be.
                if j.track.secs == 0 || (j.track.service == Service::Podcast && song.secs > 0) {
                    j.track.secs = song.secs;
                }
                self.ready = Some((j.track.clone(), song, j.stop));
                if wanted { self.begin_ready() } else { self.news.push(News::Prepared(j.track)) }
            }
            Err((e, _)) if e.is_empty() && self.spotify_id(&j.track).is_some() => match self.wanted.clone().filter(|_| wanted) {
                // This lookup was for later, before Spotify refused the song.
                Some(_) if self.again => self.restart(),
                Some((t, at)) => self.start(t, at),
                None => self.prepare(j.track),
            },
            Err((e, gone)) => {
                // Spotify was left while it was asked.
                let e = if e.is_empty() { "The Spotify connection was lost.".to_string() } else { e };
                store::log(&format!("{} failed: {e}", named(&j.track)));
                if wanted {
                    self.wanted = None;
                    self.fade = 0.0;
                    self.lost(&j.track);
                }
                self.news.push(News::Failed(j.track, e, gone));
                self.settle();
            }
        }
    }

    /// This song didn't start. The refused one isn't tried for ever.
    fn lost(&mut self, t: &Track) {
        self.owed.take_if(|o| o.0 == *t);
        self.again = false;
    }

    fn quiet(&mut self) {
        for p in [self.last.take(), self.now.take().map(|n| n.1)].into_iter().flatten() {
            self.end(p);
        }
    }

    /// Nothing plays or gets ready any more, and nothing of it is heard later.
    pub fn stop(&mut self) {
        if self.uncue() {
            self.unheard();
        }
        self.unkeep();
        (self.owed, self.later) = (None, None);
        self.cancel();
        self.fade = 0.0;
        self.quiet();
        self.turn = self.out.start(0.0);
    }

    fn end(&self, p: Player) {
        match p {
            Player::YouTube(_, stop) => stop.store(true, Relaxed),
            Player::Spotify => {
                if let Some(s) = &self.spotify {
                    s.stop();
                }
            }
        }
    }

    /// Make room for the next song: at once, or while the one before fades out. Returns the next song's turn.
    fn change(&mut self, at: f64) -> u64 {
        // What is left of a song that is nearly over can't fade for longer, and after its end there is nothing to fade.
        let fade = std::mem::take(&mut self.fade).min(self.out.left().unwrap_or(f32::MAX));
        let over = fade > 0.0 && self.now.is_some() && !self.out.paused();
        let old = if over { self.now.take().map(|n| n.1) } else { None };
        self.quiet();
        self.last = old;
        self.out.start_over(at, if over { fade } else { 0.0 })
    }

    fn device(&mut self, t: &Track) -> bool {
        #[cfg(test)]
        if self.deaf {
            return true;
        }
        // Whether it may go on at another output is decided in `watch`, in a moment.
        if self.out.is_open() {
            return true;
        }
        self.checked = None;
        if let Err(e) = self.out.open(&self.eq, &self.around) {
            self.wanted = None;
            self.fade = 0.0;
            self.lost(t);
            self.news.push(News::Failed(t.clone(), e, false));
            return false;
        }
        // Its own volume comes before its first sound.
        self.out.set_hold(self.apart);
        true
    }

    fn begin_ready(&mut self) {
        let Some((t, song, stop)) = self.ready.take() else { return };
        let copy = song.copy.clone().map(|c| (c, song.secs));
        // The same song can come from another file than before, and a Spotify song from YouTube isn't the same recording.
        let other = crate::mood::other(&t, song.stamp);
        let loud = crate::even::sound(&t, song.stamp, song.copy.as_deref());
        let name = t.clone();
        self.begin(t, copy, (other, loud), |e, turn, at| e.decoder(&name, song, stop, turn, at));
    }

    /// The same with a song that was about to come in by itself.
    fn begin_kept(&mut self, (t, player, other): (Track, Player, u64)) {
        self.begin(t, None, (other, other), |_, turn, at| {
            if let Player::YouTube(tx, _) = &player {
                let _ = tx.send((turn, at));
            }
            player
        });
    }

    /// A thread that turns this song into sound from now on.
    fn decoder(&self, t: &Track, song: Box<Song>, stop: Arc<AtomicBool>, turn: u64, at: f64) -> Player {
        let (tx, rx) = channel();
        let (feed, msgs) = (self.out.feed(), self.tx.clone());
        // Should the file break the decoder, it is known at the next start which one it was, also before it is heard.
        let of = crate::mood::mark::all().played(t, song.stamp);
        std::thread::spawn(move || decode(song, feed, turn, at, rx, msgs, of));
        Player::YouTube(tx, stop)
    }

    fn begin(&mut self, t: Track, copy: Option<(String, u32)>, (other, loud): (u64, u64), player: impl FnOnce(&Engine, u64, f64) -> Player) {
        let at = self.wanted.as_ref().map_or(0.0, |w| w.1);
        if !self.device(&t) {
            return self.settle();
        }
        self.wanted = None;
        self.copy = copy;
        self.turn = self.change(at);
        self.sound = other;
        // Nobody mixes episodes, chooses them by their mood, or compares them with songs.
        if t.service != Service::Podcast {
            self.out.energy().begin(self.turn, &t, at, other);
            self.out.moods().begin(self.turn, &t, at, other);
            self.out.level(self.turn, &t, at, loud, &self.eq, &self.around);
        }
        // A song on this PC can be read to its end now. From the web nothing is fetched for this.
        if let Some(f) = crate::mood::file_of(&t, &self.files) {
            self.out.energy().read(&t, f, self.out.moods().want(&t, other), self.out.even().want(&t, loud));
        }
        self.told = false;
        let again = self.began();
        self.out.set_paused(again && self.out.paused());
        let player = player(self, self.turn, at);
        self.now = Some((t.clone(), player));
        self.news.push(News::Started(t));
        self.settle();
    }

    fn begin_spotify(&mut self, t: Track, at: f64) {
        let id = self.spotify_id(&t).unwrap_or_else(|| t.id.clone());
        if self.spotify.is_none() {
            self.wanted = None;
            self.lost(&t);
            self.news.push(News::Failed(t, "Sign in to Spotify first. Press i.".into(), false));
            return self.settle();
        }
        if !self.device(&t) {
            return self.settle();
        }
        self.wanted = None;
        self.began();
        self.copy = (t.service == Service::Apple).then(|| (id.to_string(), 0));
        // Moving from one Spotify song to the next keeps its player running.
        // It has only one player, so its own songs fade only as far as their sound is here: about two seconds.
        self.turn = if matches!(self.now, Some((_, Player::Spotify))) || matches!(self.last, Some(Player::Spotify)) {
            self.last = None;
            let fade = std::mem::take(&mut self.fade);
            self.out.start_short(at, if self.out.paused() { 0.0 } else { fade })
        } else {
            self.change(at)
        };
        self.sound = 0;
        self.out.moods().begin(self.turn, &t, at, 0);
        self.out.energy().begin(self.turn, &t, at, 0);
        self.told = false;
        self.out.set_paused(false);
        if let Some(s) = &mut self.spotify {
            s.even(self.even);
            s.load(&id, at, self.turn);
        }
        self.now = Some((t.clone(), Player::Spotify));
        self.news.push(News::Started(t));
    }

    // ---- beat on beat ----

    /// Let this song, which is ready, come in on a beat near the end of the playing one. Nothing happens when that isn't certain.
    pub fn mix(&mut self, t: Track, fade: f32) {
        if self.cue.is_some() || self.last.is_some() || self.job.is_some() || self.wanted.is_some() || self.owed.is_some() {
            return;
        }
        let Some((plan, other)) = self.plan(&t, fade) else { return };
        let Some(turn) = self.out.cue(plan) else { return };
        self.out.energy().early(turn, &t, other);
        self.out.moods().early(turn, &t, other);
        // Spotify has evened out its own.
        if self.spotify_id(&t).is_none() {
            self.out.level(turn, &t, 0.0, other, &self.eq, &self.around);
        }
        let player = if let Some((_, song, stop)) = self.ready.take_if(|r| r.0 == t) {
            self.decoder(&t, song, stop, turn, 0.0)
        } else if let Some((_, player, _)) = self.kept.take_if(|k| k.0 == t) {
            if let Player::YouTube(tx, _) = &player {
                let _ = tx.send((turn, 0.0));
            }
            player
        } else {
            let id = self.spotify_id(&t);
            if let (Some(s), Some(id)) = (&mut self.spotify, id) {
                s.even(self.even);
                s.load(&id, 0.0, turn);
            }
            Player::Spotify
        };
        self.out.look(turn);
        self.news.push(News::Mixing(t.clone(), plan.start as f64 / crate::audio::RATE as f64));
        self.cue = Some(Cue { track: t, player, turn, other });
        self.hold();
    }

    /// How it would come in, and which sound of the song that is.
    fn plan(&self, t: &Track, fade: f32) -> Option<(mix::Plan, u64)> {
        let (now, player) = self.now.as_ref()?;
        // What YouTube has in place of a song of Spotify or Apple Music can be another recording.
        let own = |t: &Track, p: bool| !matches!(t.service, Service::Spotify | Service::Apple) || p;
        let spotify = self.spotify_id(t).is_some();
        let here = matches!(player, Player::Spotify);
        // Spotify has only one player.
        if !own(now, here) || !own(t, spotify) || (here && spotify) {
            return None;
        }
        let other = match (&self.ready, &self.kept) {
            _ if spotify => 0,
            (Some(r), _) if r.0 == *t => crate::mood::other(t, r.1.stamp),
            (_, Some(k)) if k.0 == *t => k.2,
            _ => return None,
        };
        let m = self.out.moods();
        if !m.is(now, self.sound) || !m.is(t, other) {
            return None;
        }
        let plan = mix::plan(self.out.position(), crate::mood::end(now)?, now.secs, crate::mood::start(t)?, t.secs, fade as f64)?;
        Some((plan, other))
    }

    /// The next song came in since this was asked last. It is the playing one now, and the one before is fading out.
    pub fn arrive(&mut self) -> bool {
        let Some(c) = self.cue.take_if(|c| c.turn == self.out.turn()) else { return false };
        if let Some(p) = self.last.take() {
            self.end(p);
        }
        self.last = self.now.take().map(|n| n.1);
        // Only Spotify's own player brings a song of another service in like this.
        let copy = self.spotify_id(&c.track).filter(|_| c.track.service == Service::Apple).map(|id| (id.to_string(), 0));
        (self.turn, self.sound, self.copy, self.told) = (c.turn, c.other, copy, false);
        self.began();
        self.out.energy().came(&c.track, c.other);
        self.out.moods().came(&c.track, c.other);
        if let Some(f) = crate::mood::file_of(&c.track, &self.files) {
            self.out.energy().read(&c.track, f, self.out.moods().want(&c.track, c.other), self.out.even().want(&c.track, c.other));
        }
        self.now = Some((c.track.clone(), c.player));
        self.hold();
        self.news.push(News::Mixed(c.track));
        true
    }

    /// The next song doesn't come in by itself after all. It stays ready. True when it has come in already.
    pub fn uncue(&mut self) -> bool {
        if self.cue.as_ref().is_some_and(|c| !self.out.uncue(c.turn)) {
            return self.arrive();
        }
        let Some(c) = self.cue.take() else { return false };
        self.out.energy().forget(c.turn);
        self.out.moods().forget(c.turn);
        self.out.even().forget(c.turn);
        match c.player {
            Player::Spotify => {
                self.end(Player::Spotify);
                // That dropped what was loaded, and the ordinary fade needs it soon.
                if let (Some(s), Some(id)) = (&self.spotify, self.spotify_id(&c.track)) {
                    s.preload(&id);
                }
            }
            p => self.kept = Some((c.track.clone(), p, c.other)),
        }
        self.news.push(News::Unmixed(c.track));
        false
    }

    /// Spotify plays one of the two, and is about to go.
    fn uncue_spotify(&mut self) -> bool {
        let is = |p: &Player| matches!(p, Player::Spotify);
        self.cue.as_ref().is_some_and(|c| is(&c.player) || self.now.as_ref().is_some_and(|n| is(&n.1))) && self.uncue()
    }

    /// The next song came in in the very moment in which everything was silenced. For everybody else it never did.
    fn unheard(&mut self) {
        for n in &mut self.news {
            if let News::Mixed(t) = n {
                *n = News::Unmixed(t.clone());
            }
        }
    }

    /// The second song came in a moment ago, and nobody was told yet. There is no sound.
    #[cfg(test)]
    pub fn just_in(&mut self, a: Track, b: Track) {
        let player = || Player::YouTube(channel().0, Arc::default());
        self.turn = self.out.start(a.secs as f64 - 9.0);
        self.now = Some((a, player()));
        let turn = self.out.start(0.0);
        self.cue = Some(Cue { track: b, player: player(), turn, other: 0 });
    }

    fn unkeep(&mut self) {
        if let Some((_, p, _)) = self.kept.take() {
            self.end(p);
        }
    }

    /// This song is ready in one of these ways.
    fn holds(&self, t: &Track) -> bool {
        self.cue.as_ref().is_some_and(|c| c.track == *t) || self.kept.as_ref().is_some_and(|k| k.0 == *t)
    }

    /// It has come in, and nobody was told yet.
    pub fn settling(&self) -> bool {
        self.cue.as_ref().is_some_and(|c| c.turn == self.out.turn())
    }

    /// The same, also when the news of it still waits.
    fn untold(&self) -> bool {
        self.settling() || self.news.iter().any(|n| matches!(n, News::Mixed(_)))
    }

    /// The second of the playing song. None when the next one came in and nobody was told yet.
    pub fn place(&self) -> Option<f64> {
        let at = self.out.position();
        (!self.untold()).then_some(at)
    }

    /// The same as it comes out of the speakers.
    pub fn heard_place(&self) -> Option<f64> {
        let at = self.out.heard_place();
        (!self.untold()).then_some(at)
    }

    pub fn seek(&mut self, at: f64) {
        // A place in the song before means nothing in this one.
        if self.uncue() || self.untold() {
            return;
        }
        if let Some(p) = self.last.take() {
            self.end(p);
        }
        let Some((t, p)) = &self.now else {
            // It is on its way from another place.
            if let Some(o) = &mut self.owed {
                o.1 = at;
                if let Some(w) = self.wanted.as_mut().filter(|_| self.again) {
                    w.1 = at;
                }
            }
            return;
        };
        self.turn = self.out.jump(at);
        if t.service != Service::Podcast {
            self.out.moods().jump(self.turn, at);
            self.out.energy().jump(self.turn, at);
        }
        self.told = false;
        match p {
            Player::YouTube(tx, _) => {
                let _ = tx.send((self.turn, at));
            }
            Player::Spotify => {
                let id = self.spotify_id(t).unwrap_or_else(|| t.id.clone());
                if let Some(s) = &self.spotify {
                    s.seek(&id, at, self.turn);
                }
            }
        }
    }

    /// Start, end or let go the part that is repeated.
    pub fn mark(&mut self, m: crate::practice::Mark) {
        if self.uncue() || self.untold() {
            return;
        }
        if let Some(at) = self.out.mark(m) {
            self.seek(at);
        }
    }

    /// Repeat this part, which was marked before.
    pub fn set_part(&mut self, from: f64, to: Option<f64>) {
        if self.uncue() || self.untold() {
            return;
        }
        if let Some(at) = self.out.set_part(from, to) {
            self.seek(at);
        }
    }

    /// The sound of the playing song broke off.
    pub fn broke(&mut self, turn: u64, e: String, gone: bool) {
        self.arrive();
        if self.cue.as_ref().is_some_and(|c| c.turn == turn || turn == self.turn) {
            let next = self.cue.as_ref().filter(|_| turn != self.turn).map(|c| (c.track.clone(), matches!(c.player, Player::Spotify)));
            self.uncue();
            if let Some((t, spotify)) = next {
                store::log(&format!("the next song stopped: {e}"));
                self.unkeep();
                // Spotify refused one of Apple Music's songs before it was heard: there is time to find it on YouTube.
                if gone && spotify && t.service == Service::Apple {
                    self.twins.lock().unwrap().change(&t.id, |w| w.spotify = There::No);
                    self.prepare(t);
                }
                return;
            }
        }
        if turn == self.turn {
            if let Some((t, p)) = &self.now {
                store::log(&format!("playback stopped: {e}"));
                // Spotify refused one of Apple Music's songs: YouTube has it too. A song that was chosen meanwhile comes first.
                if let (Service::Apple, Player::Spotify) = (t.service, p) {
                    let (t, at) = (t.clone(), self.out.position());
                    // A song that only couldn't be sent this time may come from Spotify the next time.
                    if gone {
                        self.twins.lock().unwrap().change(&t.id, |w| w.spotify = There::No);
                    }
                    // The next song was getting ready, or is: that is done again afterwards.
                    if self.wanted.is_none() {
                        self.later = self.job.as_ref().map(|j| &j.track).or(self.ready.as_ref().map(|r| &r.0)).or(self.kept.as_ref().map(|k| &k.0)).filter(|n| **n != t).cloned();
                    }
                    self.quiet();
                    self.owed = Some((t, at));
                    return self.settle();
                }
                self.news.push(News::Failed(t.clone(), e, gone));
            }
            self.quiet();
            // A part that is repeated comes from memory and would go on for ever, and one that was let go up to its end.
            if self.out.repeats() || matches!(self.out.part(), Some((_, Some(_)))) {
                self.turn = self.out.start(self.out.position());
            } else {
                self.out.mark(crate::practice::Mark::Off);
            }
        }
    }

    /// Spotify signed out or lost its connection.
    pub fn spotify_gone(&mut self) {
        self.uncue_spotify();
        if matches!(self.now, Some((_, Player::Spotify))) {
            // Nothing was refused, so nothing starts from elsewhere by itself.
            if let Some((t, _)) = &self.now {
                store::log("playback stopped: the Spotify connection was lost");
                self.news.push(News::Failed(t.clone(), "The Spotify connection was lost.".into(), false));
            }
            self.quiet();
        }
        self.drop_spotify();
    }

    /// Let go of the Spotify player. Its thread may be waiting for room in the sound buffer, so its turn ends first,
    /// and nobody here waits for it.
    pub fn drop_spotify(&mut self) {
        if self.uncue_spotify() && !matches!(self.now, Some((_, Player::YouTube(..)))) {
            self.unheard();
        }
        let Some(s) = self.spotify.take() else { return };
        if !matches!(self.now, Some((_, Player::YouTube(..)))) {
            self.now = None;
            self.turn = self.out.start(0.0);
        }
        std::thread::spawn(move || drop(s));
    }

    /// Look at the speakers now and then.
    pub fn watch(&mut self) {
        youtube::rest();
        if self.cue.is_some() && self.out.misfit() {
            self.uncue();
        }
        if let Some(at) = self.out.tidy() {
            self.seek(at);
        }
        if self.last.is_some() && !self.out.fading() {
            let p = self.last.take().unwrap();
            self.end(p);
        }
        if self.now.is_some() && !self.told && self.out.finished() {
            self.told = true;
            self.news.push(News::Ended);
        }
        // Follow a change of headphones or speakers.
        let wait = if self.out.broken() || self.out.held() { 300 } else { 2000 };
        let desk = self.out.desk();
        if self.out.broken() {
            desk.lose();
        }
        if (self.now.is_some() || desk.on() || self.apart || self.out.broken()) && self.checked.is_none_or(|c| c.elapsed() > Duration::from_millis(wait)) {
            self.checked = Some(Instant::now());
            let waits = self.asked.iter().rfind(|q| !q.old).is_some_and(|q| q.since.elapsed() < AGAIN);
            if !waits && self.asked.len() < HANGING {
                let (tx, answer) = std::sync::mpsc::channel();
                self.asked.push(Question { answer, since: Instant::now(), old: false });
                let (w, here) = (self.outputs.clone(), self.here.clone());
                let _ = std::thread::Builder::new().name("speakers".into()).stack_size(512 << 10).spawn(move || tx.send((place::ask(here.as_ref(), &*w), w.device())));
            }
        }
        let was = self.here.as_ref().filter(|h| self.guard && h.private() && self.out.plays_on(&h.id)).is_some();
        let mut answer = None;
        self.asked.retain(|q| match q.answer.try_recv() {
            Ok(a) => {
                if !q.old {
                    answer = Some(a);
                }
                false
            }
            Err(e) => e == std::sync::mpsc::TryRecvError::Empty,
        });
        match answer {
            Some((a, device)) => {
                self.asked.iter_mut().for_each(|q| q.old = true);
                self.tired = false;
                let elsewhere = self.out.elsewhere(a.id.as_ref());
                if elsewhere {
                    desk.lose();
                }
                let key = a.place.as_ref().map(|p| p.key.clone());
                let known = key.is_some() || self.here.as_ref().is_some_and(|h| Some(&h.id) == a.id.as_ref());
                // Without any output there is nothing to compare the next one with.
                if a.place.is_some() || a.id.is_none() {
                    self.here = a.place;
                }
                // The volume of the output before could be far too loud here. It is asked again soon.
                let strange = self.apart && !known && a.id.is_some();
                if strange && elsewhere {
                    self.out.set_hold(true);
                }
                self.unsure = self.unsure.filter(|_| strange).or(strange.then(Instant::now));
                let waits = self.unsure.is_some_and(|s| s.elapsed() < PATIENCE);
                // Told once: whoever goes on then isn't stopped again.
                let gone = was && a.gone && (a.id.is_none() || self.left != a.id);
                if known || a.id.is_none() {
                    self.left = None;
                } else if gone {
                    self.left = a.id.clone();
                }
                let needed = key.is_some() || elsewhere || self.out.held() || self.capped;
                self.go = a.id.filter(|_| needed && !waits).map(|id| (id, !strange, device));
                if gone || needed {
                    self.moved = Some(Moved { halt: if gone { Halt::Gone } else { Halt::No }, key });
                }
            }
            // Nobody knows where it would be heard, so it stays silent. The answer may still come.
            None if !self.tired && (self.out.broken() || self.out.held()) && self.asked.iter().any(|q| !q.old && q.since.elapsed() > PATIENCE) => {
                self.tired = true;
                self.go = None;
                self.moved = Some(Moved { halt: Halt::Unsure, key: None });
            }
            _ => {}
        }
    }

    /// Whether nothing is heard because Windows doesn't say where the sound goes.
    pub fn silent(&self) -> bool {
        self.tired && (self.out.broken() || self.out.held())
    }

    /// Let the sound go where Windows plays now. Volume and equalizer are right by now, and it is paused if it has to be.
    pub fn follow(&mut self) {
        if self.now.is_none() && self.out.broken() && !self.out.desk().on() {
            self.out.close();
        }
        let Some((id, sure, device)) = self.go.take() else { return };
        self.capped = !sure;
        self.set_volume(self.volume);
        #[cfg(test)]
        if self.deaf {
            self.out.close();
            self.out.pretend(&id);
            return self.out.set_hold(false);
        }
        // Windows isn't asked here. Should it have gone elsewhere since, that is noticed right afterwards.
        // While one hangs, each try stops the screen for 2 s, so there are fewer and fewer of them.
        let rests = self.stuck.as_ref().is_some_and(|s| s.0 == id && Instant::now() < s.2);
        if let Some(d) = device.filter(|_| self.now.is_some() && !rests) {
            let begun = Instant::now();
            let opened = self.out.open_known(d, id.clone(), &self.eq, &self.around);
            if opened == Ok(true) {
                self.checked = None;
            }
            self.stuck = (opened.is_err() && begun.elapsed() > Duration::from_secs(1)).then(|| {
                let n = self.stuck.take().filter(|s| s.0 == id).map_or(0, |s| s.1 + 1);
                (id, n, Instant::now() + Duration::from_secs([2, 10, 30][n.min(2)]))
            });
        }
        self.out.set_hold(false);
    }

    /// What the settings say about headphones that are gone, and about a volume for each output.
    pub fn set_habits(&mut self, guard: bool, apart: bool) {
        self.guard = guard;
        if apart && !self.apart {
            // Told once more which one it is.
            (self.here, self.checked) = (None, None);
        }
        self.apart = apart;
    }

    /// A song of Spotify or Apple Music is playing from YouTube.
    pub fn borrowed(&self) -> bool {
        matches!(&self.now, Some((t, Player::YouTube(..))) if matches!(t.service, Service::Spotify | Service::Apple))
    }

    pub fn playing(&self) -> bool {
        self.now.is_some()
    }

    pub fn heard(&self, out: &mut [f32; FFT]) {
        self.out.heard(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_knows_an_episode_from_a_song() {
        let t = |service| Track { service, id: "x".into(), title: "".into(), artist: "".into(), secs: 0, cover: None };
        assert_eq!((named(&t(Service::Podcast)), named(&t(Service::YouTube))), ("episode", "youtube song"));
    }
    use crate::audio::RATE;

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_spotify_songs_are_found_on_youtube() {
        for (title, artist, secs) in [("Come As You Are", "Nirvana", 219), ("Kesariya (From \"Brahmastra\")", "Pritam, Arijit Singh, Amitabh Bhattacharya", 268), ("Blinding Lights", "The Weeknd", 200)] {
            let t = Track { service: Service::Spotify, id: "spotify:track:x".into(), title: title.into(), artist: artist.into(), secs, cover: None };
            let id = elsewhere(&t).unwrap().id;
            println!("{title}: {:?}", youtube::one(&id).map(|v| format!("{} by {}, {} s", v[0].title, v[0].artist, v[0].secs)));
        }
    }

    /// A part that came from memory would go on for ever, and the key for it asks for a song that plays.
    #[test]
    fn a_song_that_breaks_off_lets_its_part_go() {
        use crate::practice::Mark;
        let (tx, _all) = channel();
        let mut e = Engine::new(tx, Equalizer::default(), Surround::default(), 50);
        let t = Track { service: Service::YouTube, id: "x".into(), title: "x".into(), artist: "x".into(), secs: 200, cover: None };
        for ended in [true, false] {
            let (to, _jumps) = channel();
            e.turn = e.out.start(10.0);
            e.now = Some((t.clone(), Player::YouTube(to, Arc::default())));
            e.mark(Mark::Start);
            if ended {
                e.mark(Mark::End);
            }
            assert!(e.out.part().is_some());
            e.broke(e.turn, "the connection".into(), false);
            assert!(e.out.part().is_none() && !e.playing());
            assert!((e.out.position() - 10.0).abs() < 0.01, "the place is kept for another try");
        }
        // One that was let go and would be played up to its end.
        let (mut d, mut tone, mut out) = (crate::dsp::Dsp::new(RATE), crate::hearing::Tone::new(&e.out.desk()), vec![0.0; 8820]);
        let (to, _jumps) = channel();
        e.turn = e.out.start(10.0);
        e.now = Some((t.clone(), Player::YouTube(to, Arc::default())));
        assert!(e.out.feed().push(e.turn, &[0.1; 88200]));
        e.mark(Mark::Start);
        e.out.pull(&mut d, &mut tone, &mut out);
        e.mark(Mark::End);
        e.mark(Mark::Off);
        assert!(e.out.repeats());
        e.broke(e.turn, "the connection".into(), false);
        assert!(!e.out.repeats());
        e.out.pull(&mut d, &mut tone, &mut out);
        assert!(out[2000..].iter().all(|x| *x == 0.0), "it is silent");
    }

    /// The output Windows plays to, and all that are there.
    struct Outs(Mutex<(Option<crate::buds::output::Output>, Vec<String>)>);

    impl place::World for Outs {
        fn id(&self) -> Option<String> {
            self.0.lock().unwrap().0.as_ref().map(|o| format!("wasapi:{}", o.id))
        }
        fn look(&self) -> Option<crate::buds::output::Output> {
            self.0.lock().unwrap().0.clone()
        }
        fn there(&self, id: &str) -> bool {
            self.0.lock().unwrap().1.iter().any(|x| x == id)
        }
    }

    /// A song plays in headphones, and the engine knows that.
    fn in_headphones(guard: bool, apart: bool) -> (Engine, Arc<Outs>) {
        let outs = Arc::new(Outs(Mutex::default()));
        let mut e = Engine::new(channel().0, Equalizer::default(), Surround::default(), 50);
        (e.deaf, e.outputs) = (true, outs.clone());
        e.set_habits(guard, apart);
        to(&outs, "head", &["head", "speakers"]);
        e.turn = e.out.start(10.0);
        e.now = Some((Track { service: Service::YouTube, id: "x".into(), title: "x".into(), artist: "x".into(), secs: 200, cover: None }, Player::YouTube(channel().0, Arc::default())));
        assert!(e.out.feed().push(e.turn, &[0.1; 88200]));
        e.out.pretend("wasapi:head");
        e.checked = None;
        assert!(asks(&mut e).is_some_and(|m| m.halt == Halt::No && m.key.is_some()));
        (e, outs)
    }

    fn to(outs: &Outs, id: &str, there: &[&str]) {
        use crate::buds::output::{Kind, Output};
        let kind = if id == "head" { Kind::Wired } else { Kind::Speakers };
        *outs.0.lock().unwrap() = (Some(Output { id: id.into(), kind, name: id.into(), address: None, services: vec![], product: None, battery: None }), there.iter().map(|s| s.to_string()).collect());
    }

    /// What is told after Windows was asked once.
    fn asks(e: &mut Engine) -> Option<Moved> {
        e.checked = None;
        for _ in 0..2000 {
            e.watch();
            if e.asked.iter().all(|q| q.old) || e.moved.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        e.moved.take()
    }

    #[test]
    fn nothing_is_heard_from_the_speakers_when_the_headphones_are_gone() {
        for (guard, there, gone) in [(true, &["speakers"][..], true), (true, &["speakers", "head"][..], false), (false, &["speakers"][..], false)] {
            let (mut e, outs) = in_headphones(guard, false);
            let (mut d, mut tone, mut out) = (crate::dsp::Dsp::new(RATE), crate::hearing::Tone::new(&e.out.desk()), vec![0.0; 8820]);
            e.out.pull(&mut d, &mut tone, &mut out);
            assert!(out.iter().any(|x| *x != 0.0));
            let mut rest = crate::dsp::Dsp::new(RATE);
            let at = e.out.position();
            // Windows plays on through the speakers by itself. That is silent, and the song waits.
            to(&outs, "speakers", there);
            e.out.break_off();
            e.out.pull(&mut rest, &mut tone, &mut out);
            assert!(out.iter().all(|x| *x == 0.0));
            assert!((e.out.position() - at).abs() < 0.02, "{} {at}", e.out.position());
            let m = asks(&mut e).expect("it has to go elsewhere");
            assert!((m.halt == Halt::Gone) == gone && m.key.is_some(), "{guard} {there:?}");
            e.out.set_paused(gone);
            e.follow();
            e.out.pull(&mut rest, &mut tone, &mut out);
            assert_eq!(out.iter().all(|x| *x == 0.0), gone);
        }
    }

    #[test]
    fn the_volume_of_an_output_comes_before_its_first_sound() {
        let (mut e, outs) = in_headphones(true, true);
        to(&outs, "speakers", &["speakers"]);
        e.out.set_hold(true);
        let (mut d, mut tone, mut out) = (crate::dsp::Dsp::new(RATE), crate::hearing::Tone::new(&e.out.desk()), vec![0.0; 882]);
        e.out.pull(&mut d, &mut tone, &mut out);
        assert!(out.iter().all(|x| *x == 0.0) && e.out.held());
        // Nothing plays yet, and still it is known which one it is.
        e.now = None;
        assert!(asks(&mut e).is_some_and(|m| m.key.is_some()));
        assert!(e.out.held(), "until the volume is set");
        e.follow();
        assert!(!e.out.held());
    }

    #[test]
    fn windows_that_does_not_answer_is_not_waited_for() {
        struct Hangs;
        impl place::World for Hangs {
            fn id(&self) -> Option<String> {
                std::thread::sleep(Duration::from_secs(20));
                None
            }
            fn look(&self) -> Option<crate::buds::output::Output> {
                None
            }
            fn there(&self, _: &str) -> bool {
                false
            }
        }
        let (mut e, _outs) = in_headphones(true, false);
        e.outputs = Arc::new(Hangs);
        e.out.break_off();
        e.checked = None;
        e.watch();
        assert!(e.moved.is_none());
        let Some(long) = Instant::now().checked_sub(PATIENCE * 2) else { return };
        e.asked[0].since = long;
        e.watch();
        assert_eq!(e.moved.take(), Some(Moved { halt: Halt::Unsure, key: None }));
        // It stays silent, and Windows isn't asked on this thread.
        e.follow();
        assert!(e.out.broken() && e.out.plays_on("wasapi:head"));
        e.watch();
        assert!(e.moved.is_none(), "told once, and no second thread is started");
    }

    /// It says nothing the first times, then that these are speakers, and never more about them.
    struct Sleepy(std::sync::atomic::AtomicUsize, usize);

    impl place::World for Sleepy {
        fn id(&self) -> Option<String> {
            if self.0.fetch_add(1, Relaxed) < self.1 {
                std::thread::sleep(Duration::from_secs(20));
            }
            Some("wasapi:speakers".into())
        }
        fn look(&self) -> Option<crate::buds::output::Output> {
            None
        }
        fn there(&self, _: &str) -> bool {
            false
        }
        fn rest(&self) {}
    }

    #[test]
    fn windows_is_asked_again_when_a_question_hangs() {
        let Some(long) = Instant::now().checked_sub(AGAIN * 2) else { return };
        for hangs in [1, 9] {
            let (mut e, _outs) = in_headphones(false, false);
            e.outputs = Arc::new(Sleepy(Default::default(), hangs));
            e.out.break_off();
            let (mut told, mut most) = (0, 0);
            for _ in 0..6 {
                e.checked = None;
                e.watch();
                most = most.max(e.asked.len());
                e.asked.iter_mut().for_each(|q| q.since = long);
                told += e.moved.take_if(|m| m.halt == Halt::Unsure).is_some() as u32;
                if e.moved.is_some() {
                    break;
                }
                assert!(told == 0 || e.silent());
                std::thread::sleep(Duration::from_millis(50));
            }
            assert_eq!(told, 1);
            if hangs == 1 {
                assert!(e.moved.take().is_some_and(|m| m.halt == Halt::No), "the second question is answered");
                e.follow();
                assert!(e.out.plays_on("wasapi:speakers") && !e.silent());
            } else {
                assert!(most == HANGING && e.silent(), "{most}");
            }
        }
    }

    #[test]
    fn headphones_that_are_gone_are_told_once() {
        let (mut e, outs) = in_headphones(true, true);
        let halts = |e: &mut Engine| {
            let m = asks(e).map(|m| m.halt);
            e.follow();
            m
        };
        for _ in 0..2 {
            e.outputs = Arc::new(Sleepy(Default::default(), 0));
            e.out.break_off();
            assert_eq!([halts(&mut e), halts(&mut e), halts(&mut e)], [Some(Halt::Gone), Some(Halt::No), Some(Halt::No)]);
            assert!(e.out.held());
            // They are back, and the next time it is told again.
            e.outputs = outs.clone();
            assert_eq!(halts(&mut e), Some(Halt::No));
            assert!(!e.out.held() && e.out.plays_on("wasapi:head"));
        }
    }

    #[test]
    fn an_unknown_output_is_never_louder_than_100_percent() {
        /// It can't be looked at.
        struct Strange(AtomicBool);
        impl place::World for Strange {
            fn id(&self) -> Option<String> {
                Some("wasapi:speakers".into())
            }
            fn look(&self) -> Option<crate::buds::output::Output> {
                use crate::buds::output::{Kind, Output};
                self.0.load(Relaxed).then(|| Output { id: "speakers".into(), kind: Kind::Speakers, name: String::new(), address: None, services: vec![], product: None, battery: None })
            }
            fn there(&self, _: &str) -> bool {
                true
            }
            fn rest(&self) {}
        }
        let (mut e, _outs) = in_headphones(true, true);
        e.set_volume(200);
        // The loudness that is heard for a quiet sound.
        let loud = |e: &Engine| {
            let (mut d, mut tone, mut out) = (crate::dsp::Dsp::new(RATE), crate::hearing::Tone::new(&e.out.desk()), vec![0.0; 882]);
            d.start_at(0);
            e.out.feed().push(e.turn, &[0.01; 17640]);
            for _ in 0..8 {
                e.out.pull(&mut d, &mut tone, &mut out);
            }
            out.iter().fold(0f32, |m, x| m.max(x.abs()))
        };
        e.turn = e.out.start(10.0);
        let windows = Arc::new(Strange(AtomicBool::new(false)));
        e.outputs = windows.clone();
        e.out.break_off();
        assert_eq!(asks(&mut e), Some(Moved { halt: Halt::No, key: None }));
        e.follow();
        assert!(e.out.held() && loud(&e) == 0.0, "it waits for the key");
        // It can't wait for ever.
        let Some(long) = Instant::now().checked_sub(PATIENCE * 2) else { return };
        e.unsure = Some(long);
        asks(&mut e);
        e.follow();
        assert!(!e.out.held() && e.out.plays_on("wasapi:speakers"));
        let v = loud(&e);
        assert!(v > 0.0 && v < 0.012, "{v}");
        e.set_volume(180);
        assert!(loud(&e) < 0.012);
        // The key comes, and with it the volume of this output.
        windows.0.store(true, Relaxed);
        assert!(asks(&mut e).is_some_and(|m| m.key.is_some()));
        e.set_volume(150);
        e.follow();
        assert!(loud(&e) > 0.02);
    }

    /// A file of drums, what is known of it, and its track.
    fn drums(name: &str, bpm: f64, first: f64, secs: u32) -> Track {
        let path = std::env::temp_dir().join(format!("termi-play-beat-{name}-{}.wav", std::process::id()));
        let sound = crate::mix::tests::drums(bpm, first, secs as f64).stereo();
        let n = sound.len() as u32 * 2;
        let mut b = Vec::with_capacity(n as usize + 44);
        b.extend(b"RIFF");
        b.extend((36 + n).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        [1u16, 2].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.extend(RATE.to_le_bytes());
        b.extend((RATE * 4).to_le_bytes());
        [4u16, 16].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.extend(b"data");
        b.extend(n.to_le_bytes());
        sound.iter().for_each(|v| b.extend(((v * 32767.0) as i16).to_le_bytes()));
        std::fs::write(&path, b).unwrap();
        let t = Track { service: Service::Local, id: path.to_str().unwrap().into(), title: name.into(), artist: "".into(), secs, cover: None };
        let mut r = crate::mood::all().want(&t, Song::stamp_of(std::fs::metadata(&path))).unwrap();
        sound.chunks(4096).for_each(|c| r.add(c));
        r.end(true);
        t
    }

    struct Player2 {
        e: Engine,
        d: crate::dsp::Dsp,
        t: crate::hearing::Tone,
        a: Track,
        b: Track,
    }

    /// One song plays from its 50th second on, and the other one is ready. No device is opened, and time passes as fast as it can.
    fn two(name: &str) -> Player2 {
        let (a, b) = (drums(&format!("{name}-a"), 120.0, 0.137, 70), drums(&format!("{name}-b"), 124.0, 0.21, 62));
        let mut e = Engine::new(channel().0, Equalizer::default(), Surround::default(), 100);
        // Nobody asks for the speakers here.
        e.checked = Some(Instant::now() + Duration::from_secs(3600));
        e.turn = e.out.start(50.0);
        let song = |t: &Track| Box::new(Song::open_file(Path::new(&*t.id)).unwrap());
        let s = song(&a);
        e.sound = s.stamp;
        let p = e.decoder(&a, s, Arc::default(), e.turn, 50.0);
        e.now = Some((a.clone(), p));
        e.ready = Some((b.clone(), song(&b), Arc::default()));
        Player2 { d: crate::dsp::Dsp::new(RATE), t: crate::hearing::Tone::new(&e.out.desk()), e, a, b }
    }

    impl Drop for Player2 {
        fn drop(&mut self) {
            self.e.stop();
            for t in [&self.a, &self.b] {
                let _ = std::fs::remove_file(&*t.id);
            }
        }
    }

    impl Player2 {
        /// As the program does with every picture.
        fn watch(&mut self) {
            self.e.arrive();
            self.e.watch();
        }
        fn go(&mut self, secs: f64, until: impl Fn(&Engine) -> bool) {
            let mut out = [0.0; 882];
            for _ in 0..(secs * 100.0) as usize {
                let turns = [Some(self.e.turn), self.e.cue.as_ref().map(|c| c.turn)];
                let end = Instant::now() + Duration::from_secs(10);
                // The decoders are quick, but this is quicker.
                while turns.into_iter().flatten().any(|t| self.e.out.room(t).is_some_and(|r| r > 20_000)) && self.e.out.left().is_none() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(1));
                }
                if let Some(c) = &self.e.cue {
                    self.e.out.judge(c.turn);
                }
                self.e.out.pull(&mut self.d, &mut self.t, &mut out);
                if until(&self.e) {
                    return;
                }
            }
        }
        fn news(&mut self) -> Vec<String> {
            std::mem::take(&mut self.e.news).into_iter().map(|n| match n {
                News::Started(t) => format!("started {}", t.title),
                News::Failed(t, ..) => format!("failed {}", t.title),
                News::Prepared(t) => format!("prepared {}", t.title),
                News::Ended => "ended".into(),
                News::Mixing(t, at) => format!("mixing {} {}", t.title, (60.0..65.0).contains(&at)),
                News::Mixed(t) => format!("mixed {}", t.title),
                News::Unmixed(t) => format!("unmixed {}", t.title),
            }).collect()
        }
    }

    #[test]
    fn the_next_song_comes_in_by_itself() {
        let mut p = two("comes");
        let b = p.b.clone();
        p.e.mix(b.clone(), 5.0);
        assert_eq!(p.news(), ["mixing comes-b true"]);
        let old = p.e.turn;
        p.go(20.0, |e| e.out.turn() != old);
        // Nobody was told yet, so the place isn't that of the song before.
        assert!(p.e.out.fading() && p.e.place().is_none() && p.e.now.as_ref().unwrap().0 == p.a);
        p.watch();
        assert_eq!(p.news(), ["mixed comes-b"]);
        assert!(p.e.now.as_ref().unwrap().0 == b && p.e.last.is_some() && p.e.place().is_some_and(|t| t < 0.1) && p.e.turn == p.e.out.turn());
        p.go(9.0, |e| !e.out.fading());
        p.watch();
        assert!(p.e.last.is_none() && p.news().is_empty(), "the song before is let go");
        // The next one is heard to its end as any other.
        p.go(70.0, |e| e.out.finished());
        p.watch();
        assert_eq!(p.news(), ["ended"]);
        assert!((p.e.out.position() - 62.0).abs() < 0.01 && p.e.out.speed() == 1.0);
    }

    #[test]
    fn a_jump_or_another_song_takes_it_back_and_it_stays_ready() {
        let mut p = two("back");
        let b = p.b.clone();
        p.e.mix(b.clone(), 5.0);
        p.go(2.0, |_| false);
        p.e.seek(55.0);
        assert_eq!(p.news(), ["mixing back-b true", "unmixed back-b"]);
        assert!(p.e.cue.is_none() && p.e.kept.is_some() && (p.e.out.position() - 55.0).abs() < 1e-3);
        p.e.prepare(b.clone());
        assert_eq!(p.news(), ["prepared back-b"]);
        // It can come in from there too, from its very start.
        p.e.mix(b.clone(), 5.0);
        p.go(20.0, |e| e.settling());
        assert!(p.e.arrive() && p.e.now.as_ref().unwrap().0 == b && p.e.out.position() < 0.1);
        assert_eq!(p.news(), ["mixing back-b true", "mixed back-b"]);
        // Asked for in the moment in which it came in.
        let mut p = two("same");
        let b = p.b.clone();
        p.e.mix(b.clone(), 5.0);
        p.go(20.0, |e| e.settling());
        p.e.start(b.clone(), 0.0);
        assert_eq!(p.news(), ["mixing same-b true", "mixed same-b"]);
        assert!(p.e.wanted.is_none() && p.e.out.fading());
        // A jump that was meant for the song before does nothing to this one.
        let mut p = two("late");
        let b = p.b.clone();
        p.e.mix(b, 5.0);
        p.go(20.0, |e| e.settling());
        p.e.seek(3.0);
        assert!(p.e.out.position() < 0.1 && p.e.out.fading());
    }

    #[test]
    fn the_next_song_is_let_go_when_it_breaks_or_another_follows() {
        let mut p = two("breaks");
        let b = p.b.clone();
        p.e.mix(b.clone(), 5.0);
        let turn = p.e.cue.as_ref().unwrap().turn;
        p.e.broke(turn, "the connection".into(), false);
        assert_eq!(p.news(), ["mixing breaks-b true", "unmixed breaks-b"]);
        assert!(p.e.kept.is_none() && p.e.playing() && p.e.out.room(turn).is_none());
        // The playing one breaks off: the other stays ready.
        let mut p = two("stops");
        let b = p.b.clone();
        p.e.mix(b.clone(), 5.0);
        p.e.broke(p.e.turn, "the connection".into(), false);
        assert_eq!(p.news(), ["mixing stops-b true", "unmixed stops-b", "failed stops-a"]);
        assert!(p.e.kept.is_some() && !p.e.playing());
        p.e.stop();
        assert!(p.e.kept.is_none());
    }

    /// The same track, as one of Apple Music that Spotify plays. The web is never asked: its file is here.
    fn as_apple(e: &mut Engine, t: &Track) -> Track {
        let id = format!("apple:{}", t.title);
        e.files.insert(id.clone(), PathBuf::from(&*t.id));
        let a = Track { service: Service::Apple, id: id.into(), ..t.clone() };
        e.twins.lock().unwrap().change(&a.id, |w| w.spotify = There::Yes("spotify:track:x".into()));
        a
    }

    #[test]
    fn a_song_that_spotify_refuses_while_another_waits_to_come_in_goes_on_from_youtube() {
        let mut p = two("refused");
        let (a, b) = (as_apple(&mut p.e, &p.a), p.b.clone());
        p.e.mix(b.clone(), 5.0);
        p.e.now = Some((a.clone(), Player::Spotify));
        p.e.broke(p.e.turn, "no".into(), true);
        assert_eq!(p.news(), ["mixing refused-b true", "unmixed refused-b"], "nothing failed");
        assert!(p.e.owed.as_ref().is_some_and(|o| o.0 == a && o.1 >= 50.0) && p.e.again && p.e.cue.is_none());
        assert!(p.e.job.as_ref().is_some_and(|j| j.track == a) && p.e.later == Some(b.clone()), "the next one gets ready afterwards");
        // No mix while it is looked for.
        p.e.mix(b.clone(), 5.0);
        assert!(p.e.cue.is_none() && p.news().is_empty());
        let n = p.e.job.as_ref().unwrap().number;
        p.e.opened(n, Err(("no".into(), true)));
        assert_eq!(p.news(), ["failed refused-a"]);
        assert!(p.e.job.as_ref().is_some_and(|j| j.track == b) && p.e.later.is_none());
    }

    #[test]
    fn a_song_that_spotify_refuses_while_it_comes_in_goes_on_from_youtube() {
        let mut p = two("running");
        let b = as_apple(&mut p.e, &p.b);
        p.e.mix(p.b.clone(), 5.0);
        p.go(20.0, |e| e.settling());
        let c = p.e.cue.as_mut().unwrap();
        (c.track, c.player) = (b.clone(), Player::Spotify);
        p.news();
        p.e.broke(p.e.cue.as_ref().unwrap().turn, "no".into(), true);
        assert_eq!(p.news(), ["mixed running-b"], "it is the playing one already, and nothing failed");
        assert!(p.e.owed.as_ref().is_some_and(|o| o.0 == b && o.1 < 0.1) && p.e.job.as_ref().is_some_and(|j| j.track == b) && p.e.last.is_none());
    }

    #[test]
    fn a_song_that_spotify_refuses_before_it_comes_in_is_found_on_youtube_in_time() {
        for gone in [true, false] {
            let mut p = two("before");
            let b = as_apple(&mut p.e, &p.b);
            p.e.mix(p.b.clone(), 5.0);
            let c = p.e.cue.as_mut().unwrap();
            (c.track, c.player) = (b.clone(), Player::Spotify);
            let turn = c.turn;
            p.news();
            p.e.broke(turn, "no".into(), gone);
            assert_eq!(p.news(), ["unmixed before-b"]);
            assert!(p.e.playing() && p.e.kept.is_none() && p.e.owed.is_none());
            assert_eq!(p.e.job.as_ref().map(|j| j.track.clone()), gone.then_some(b.clone()));
            assert_eq!(p.e.twins.lock().unwrap().get(&b.id).unwrap().spotify == There::No, gone);
        }
    }

    #[test]
    fn a_song_of_apple_music_is_mixed_only_as_the_recording_that_was_listened_to() {
        // (which sound is known, it plays through Spotify)
        for (known, spotify, yes) in [(0, true, true), (1, true, false), (1, false, false), (0, false, false)] {
            let mut p = two("apple");
            let a = Track { id: format!("apple:{known}{spotify}").into(), ..as_apple(&mut p.e, &p.a) };
            let mut s = Song::open_file(Path::new(&*p.a.id)).unwrap();
            let mut r = crate::mood::all().want(&a, known).unwrap();
            while s.next().unwrap() {
                r.add(&s.out);
            }
            r.end(true);
            let (_, player) = p.e.now.take().unwrap();
            p.e.now = Some((a.clone(), if spotify { Player::Spotify } else { player }));
            p.e.sound = if spotify { 0 } else { crate::mood::other(&a, 5) };
            p.e.mix(p.b.clone(), 5.0);
            assert_eq!(p.e.cue.is_some(), yes, "playing {known} {spotify}");
            // As the next song, from YouTube. Spotify itself isn't here.
            let mut q = two("apple");
            let file = Box::new(Song::open_file(Path::new(&*q.b.id)).unwrap());
            q.e.ready = Some((a.clone(), file, Arc::default()));
            q.e.mix(a, 5.0);
            assert!(q.e.cue.is_none(), "next {known}");
        }
    }

    #[test]
    fn the_next_song_waits_while_another_is_wanted_and_a_kept_one_counts_as_ready() {
        let mut p = two("waits");
        let b = p.b.clone();
        p.e.mix(b.clone(), 5.0);
        p.e.prepare(b.clone());
        assert!(p.e.cue.is_some(), "it is on its way already");
        p.e.start(other(), 0.0);
        assert_eq!(p.news(), ["mixing waits-b true", "prepared waits-b", "unmixed waits-b"]);
        p.e.prepare(b.clone());
        assert!(p.e.later == Some(b.clone()) && p.news().is_empty() && p.e.job.as_ref().is_some_and(|j| j.track == other()));
        p.e.mix(b.clone(), 5.0);
        assert!(p.e.cue.is_none(), "not while another one is about to start");
        let n = p.e.job.as_ref().unwrap().number;
        p.e.opened(n, Err(("no".into(), true)));
        assert!(p.e.later.is_none() && p.e.job.as_ref().is_some_and(|j| j.track == b));
    }

    #[test]
    fn nothing_comes_in_after_spotify_is_gone() {
        let mut p = two("gone");
        p.e.mix(p.b.clone(), 5.0);
        p.e.spotify_gone();
        assert!(p.e.cue.is_some(), "Spotify had no part in it");
        p.e.now.as_mut().unwrap().1 = Player::Spotify;
        p.e.spotify_gone();
        assert!(p.e.cue.is_none() && !p.e.playing() && p.e.kept.is_some());
        p.go(20.0, |_| false);
        p.watch();
        assert_eq!(p.news(), ["mixing gone-b true", "unmixed gone-b", "failed gone-a"]);
        assert!(!p.e.playing());
    }

    #[test]
    fn a_change_in_the_moment_of_a_stop_is_never_told() {
        let mut p = two("stop");
        p.e.mix(p.b.clone(), 5.0);
        p.go(20.0, |e| e.settling());
        p.e.stop();
        assert_eq!(p.news(), ["mixing stop-b true", "unmixed stop-b"]);
        assert!(!p.e.playing() && p.e.last.is_none());
        // The same when Spotify goes, which plays the new song.
        for spotify in [true, false] {
            let mut p = two("drop");
            p.e.mix(p.b.clone(), 5.0);
            p.go(20.0, |e| e.settling());
            if spotify {
                p.e.cue.as_mut().unwrap().player = Player::Spotify;
            } else {
                p.e.now.as_mut().unwrap().1 = Player::Spotify;
            }
            p.e.drop_spotify();
            assert_eq!(p.news(), ["mixing drop-b true", if spotify { "unmixed drop-b" } else { "mixed drop-b" }]);
        }
    }

    #[test]
    fn nobody_sees_the_place_of_a_song_that_was_not_told_yet() {
        let mut p = two("place");
        p.e.mix(p.b.clone(), 5.0);
        p.go(20.0, |e| e.settling());
        p.e.watch();
        assert!(p.e.place().is_none() && p.e.heard_place().is_none(), "only the main loop asks for it");
        p.e.uncue();
        assert!(p.e.place().is_none() && p.e.heard_place().is_none(), "the news still waits");
        p.news();
        assert!(p.e.place().is_some_and(|t| t < 0.1));
    }

    #[test]
    fn a_jump_before_the_news_was_told_does_not_move_the_new_song() {
        use crate::practice::Mark;
        let jumps: [fn(&mut Engine); 3] = [|e| e.seek(30.0), |e| e.set_part(20.0, Some(30.0)), |e| { e.mark(Mark::Start); e.mark(Mark::End); }];
        for (i, jump) in jumps.into_iter().enumerate() {
            let mut p = two(&format!("untold{i}"));
            p.e.mix(p.b.clone(), 5.0);
            p.go(20.0, |e| e.settling());
            assert!(p.e.arrive());
            let turn = p.e.turn;
            jump(&mut p.e);
            assert!(p.e.turn == turn && p.e.out.position() < 0.1 && p.e.out.part().is_none() && p.e.out.fading(), "{i}");
            // Once it is told, a jump means this song.
            p.news();
            p.e.seek(30.0);
            assert!((p.e.out.position() - 30.0).abs() < 1e-3, "{i}");
        }
    }

    /// The song didn't come in on the beat, so its decoder has read on already and has to go back to the start.
    #[test]
    fn the_ordinary_fade_after_a_refusal_plays_the_song_from_its_start() {
        let temp = |kind: &str, b: &[u8]| {
            let p = std::env::temp_dir().join(format!("termi-play-kept-{}.{kind}", std::process::id()));
            std::fs::write(&p, b).unwrap();
            p
        };
        let wav = drums("kept", 124.0, 0.21, 20);
        let files = [PathBuf::from(&*wav.id), temp("mp3", include_bytes!("samples/jump.mp3")), temp("m4a", include_bytes!("samples/jump.m4a"))];
        let open = |i: usize| if i < 3 { Song::open_file(&files[i]).unwrap() } else { crate::stream::tests::web("kept", 7000) };
        for (i, (kind, near)) in [("wav", 0), ("mp3", 0), ("m4a", 0), ("the web", 44)].into_iter().enumerate() {
            let (mut want, mut s) = (Vec::new(), open(i));
            while want.len() < 300_000 && s.next().unwrap() {
                want.extend_from_slice(&s.out);
            }
            let mut e = Engine::new(channel().0, Equalizer::default(), Surround::default(), 100);
            e.deaf = true;
            e.checked = Some(Instant::now() + Duration::from_secs(3600));
            let t = |id: &str| Track { service: Service::YouTube, id: format!("{kind} {id}").into(), title: id.into(), artist: "".into(), secs: 200, cover: None };
            e.turn = e.out.start(150.0);
            e.now = Some((t("a"), Player::YouTube(channel().0, Arc::default())));
            let place = |at: f64| crate::mood::Place { bpm: 120.0, beat_at: at, sure: 1.0 };
            let turn = e.out.cue(mix::plan(150.0, place(170.0), 200, place(0.1), 200, 5.0).unwrap()).unwrap();
            let player = e.decoder(&t("b"), Box::new(open(i)), Arc::default(), turn, 0.0);
            e.cue = Some(Cue { track: t("b"), player, turn, other: 0 });
            let wait = |f: &dyn Fn() -> bool| {
                let end = Instant::now() + Duration::from_secs(20);
                while !f() {
                    assert!(Instant::now() < end, "{kind}");
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            // Its two seconds are here, and the decoder waits for room, or is at its end.
            wait(&|| e.out.room(turn).is_some_and(|r| r < 20_000));
            assert!(!e.uncue());
            e.start(t("b"), 0.0);
            assert!(e.kept.is_none() && e.playing() && e.job.is_none(), "{kind}: the same decoder goes on");
            assert!(matches!(&e.news[..], [News::Unmixed(x), News::Started(y)] if *x == t("b") && *y == t("b")));
            let (mut d, mut tone) = (crate::dsp::Dsp::new(RATE), crate::hearing::Tone::new(&e.out.desk()));
            let mut all = Vec::new();
            for _ in 0..150 {
                wait(&|| e.out.room(e.turn).is_some_and(|r| r < 100_000) || e.out.left().is_some());
                let mut out = [0.0; 882];
                e.out.pull(&mut d, &mut tone, &mut out);
                all.extend(out);
            }
            let got = &all[d.delay() * 2..];
            let off = |by: usize, back: bool| {
                let (a, b) = if back { (&want[by * 2..], got) } else { (&want[..], &got[by * 2..]) };
                a.iter().zip(b).skip(2000).take(80_000).map(|(a, b)| (a - b).abs()).sum::<f32>()
            };
            let (best, _) = (0..1500).flat_map(|n| [(n, true), (n, false)]).map(|(n, back)| (n, off(n, back))).fold((9999, f32::MAX), |a, b| if b.1 < a.1 { b } else { a });
            assert!(best <= near && got.iter().any(|v| v.abs() > 0.01), "{kind}: {best} frames beside its start");
        }
        files.iter().for_each(|f| _ = std::fs::remove_file(f));
    }

    #[test]
    fn another_recording_is_not_mixed() {
        let mut p = two("other");
        let b = p.b.clone();
        p.e.sound += 1;
        p.e.mix(b.clone(), 5.0);
        p.e.sound -= 1;
        // The file was replaced since it was listened to.
        p.e.ready.as_mut().unwrap().1.stamp += 1;
        p.e.mix(b.clone(), 5.0);
        p.e.ready.as_mut().unwrap().1.stamp -= 1;
        // Not without the next song, and not while two are heard.
        let r = p.e.ready.take();
        p.e.mix(b.clone(), 5.0);
        p.e.ready = r;
        p.e.last = Some(Player::YouTube(channel().0, Arc::default()));
        p.e.mix(b.clone(), 5.0);
        p.e.last = None;
        assert!(p.news().is_empty() && p.e.cue.is_none());
        // A Spotify song that comes from YouTube.
        let (a, player) = p.e.now.take().unwrap();
        p.e.now = Some((Track { service: Service::Spotify, ..a }, player));
        p.e.mix(b, 5.0);
        assert!(p.news().is_empty());
    }

    #[test]
    fn songs_of_apple_music_are_looked_for_on_spotify_once() {
        let t = |service, id: &str, title: &str| Track { service, id: id.into(), title: title.into(), artist: "Nirvana".into(), secs: 219, cover: Some("c".into()) };
        let (twins, asked) = (Twins::default(), std::cell::Cell::new(0));
        let search = |_: &str| {
            asked.set(asked.get() + 1);
            Ok(vec![t(Service::Spotify, "spotify:track:live", "Come As You Are (Live)"), t(Service::Spotify, "spotify:track:x", "Come As You Are")])
        };
        let a = t(Service::Apple, "apple:1", "Come As You Are");
        assert!(on_spotify(&a, search, &twins) && on_spotify(&a, search, &twins));
        assert_eq!((twins.lock().unwrap().get(&a.id).unwrap().spotify, asked.get()), (There::Yes("spotify:track:x".into()), 1));
        // Without an answer it is asked again, also when YouTube helped out meanwhile. Only an answer without the song counts.
        let b = t(Service::Apple, "apple:2", "Lithium");
        assert!(!on_spotify(&b, |_| Err("away".into()), &twins));
        twins.lock().unwrap().change(&b.id, |w| w.youtube = true);
        assert!(!on_spotify(&b, search, &twins) && asked.get() == 2);
        assert!(!on_spotify(&b, |_| panic!("asked"), &twins));
    }

    #[test]
    fn what_plays_next_is_not_forgotten() {
        let mut k = Known { held: vec!["a".into(), "b".into()], ..Default::default() };
        for id in ["a", "b", "c", "d"] {
            k.change(&id.into(), |w| w.youtube = true);
        }
        for i in 0..MAX_TWINS * 2 {
            k.change(&format!("x{i}").into(), |_| ());
            // Used again and again, so others go first.
            assert!(k.get("c").is_some());
        }
        assert!(k.all.len() == MAX_TWINS && k.get("a").is_some() && k.get("b").is_some() && k.get("d").is_none());
    }

    /// An engine in which this song of Apple Music plays through Spotify, and YouTube's answer is on its way already: no test asks the web.
    fn refused(at: f64) -> (Engine, Track, Receiver<Msg>) {
        let t = Track { service: Service::Apple, id: "apple:1".into(), title: "Lithium".into(), artist: "Nirvana".into(), secs: 257, cover: None };
        let (tx, rx) = channel();
        let mut e = Engine::new(tx, Equalizer::default(), Surround::default(), 100);
        e.twins.lock().unwrap().change(&t.id, |w| w.spotify = There::Yes("spotify:track:x".into()));
        e.turn = e.out.start(at);
        e.now = Some((t.clone(), Player::Spotify));
        e.job = Some(Job { track: t.clone(), number: 7, stop: Arc::default() });
        // Should it be looked up after all, there is a silent copy of it.
        let wav = std::env::temp_dir().join(format!("tp-silent-{}-{:?}.wav", std::process::id(), std::thread::current().id()));
        let n = 44_100u32 * 4;
        let head = [b"RIFF", &(36 + n).to_le_bytes()[..], b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 2, 0], &44_100u32.to_le_bytes(), &(44_100u32 * 4).to_le_bytes(), &[4, 0, 16, 0], b"data", &n.to_le_bytes()].concat();
        std::fs::write(&wav, [head, vec![0; n as usize]].concat()).unwrap();
        e.files.insert("apple:1".into(), wav);
        e.out.set_volume(0);
        e.out.set_paused(true);
        (e, t, rx)
    }

    /// Another song, which fails at once without asking the web.
    fn other() -> Track {
        Track { service: Service::Local, id: "C:\\nowhere\\next.mp3".into(), title: "Next".into(), artist: "".into(), secs: 9, cover: None }
    }

    /// Hand over the next answer of a lookup.
    fn answer(e: &mut Engine, rx: &Receiver<Msg>) {
        while let Ok(m) = rx.recv_timeout(Duration::from_secs(20)) {
            if let Msg::Opened(n, r) = m {
                return e.opened(n, r);
            }
        }
        panic!("no answer");
    }

    fn silent(e: &Engine) {
        e.files.values().for_each(|f| _ = std::fs::remove_file(f));
    }

    #[test]
    fn the_next_song_waits_for_the_refused_one() {
        // The screen asks for the next song while the refused one is looked up. It fails, or starts.
        for fails in [true, false] {
            let (mut e, t, rx) = refused(30.0);
            e.broke(e.turn, "no".into(), true);
            e.prepare(other());
            assert!(e.job.as_ref().is_some_and(|j| j.track == t && j.number == 7 && !j.stop.load(Relaxed)), "its lookup goes on");
            assert!(e.news.is_empty());
            let r = if fails { Err(("no".into(), true)) } else { Song::open_file(&e.files["apple:1"]).map(Box::new).map_err(|e| (e, false)) };
            e.opened(7, r);
            // Without speakers it can't start; that is told like any failure.
            assert!(matches!(&e.news[..], [News::Failed(f, ..) | News::Started(f)] if *f == t));
            assert!(e.job.as_ref().is_some_and(|j| j.track == other()) && e.wanted.is_none() && e.owed.is_none() && e.later.is_none());
            answer(&mut e, &rx);
            assert!(matches!(e.news.last(), Some(News::Failed(f, ..)) if *f == other()), "the screen hears of it");
            silent(&e);
        }
    }

    #[test]
    fn a_lookup_for_the_next_song_comes_back_after_a_refusal() {
        let (mut e, t, rx) = refused(0.0);
        e.job = Some(Job { track: other(), number: 8, stop: Arc::default() });
        e.broke(e.turn, "no".into(), true);
        assert!(e.job.as_ref().is_some_and(|j| j.track == t) && e.later == Some(other()));
        answer(&mut e, &rx);
        assert!(e.job.as_ref().is_some_and(|j| j.track == other()) && e.out.paused(), "a pause stays one");
        silent(&e);
    }

    #[test]
    fn the_refused_song_is_owed_until_another_one_plays() {
        // Another song was chosen meanwhile, and is called off or fails: the screen still shows the refused one.
        for cancel in [true, false] {
            let (mut e, t, _rx) = refused(30.0);
            e.broke(e.turn, "no".into(), true);
            e.job = Some(Job { track: other(), number: 9, stop: Arc::default() });
            e.start(other(), 0.0);
            e.seek(50.0);
            if cancel { e.cancel() } else { e.opened(9, Err(("no".into(), true))) }
            assert!(e.wanted.as_ref().is_some_and(|w| w.0 == t && w.1 == 50.0) && e.again);
            e.stop();
            assert!(e.wanted.is_none() && e.job.is_none() && e.owed.is_none(), "a stop is a stop");
            silent(&e);
        }
    }

    #[test]
    fn only_a_song_that_spotify_lacks_is_remembered_so() {
        for (gone, want) in [(true, There::No), (false, There::Yes("spotify:track:x".into()))] {
            let (mut e, t, _rx) = refused(0.0);
            e.broke(e.turn, "no".into(), gone);
            assert_eq!(e.twins.lock().unwrap().get(&t.id).unwrap().spotify, want);
            assert!(e.again && e.job.is_some() && e.source(&t).is_none());
            silent(&e);
        }
    }

    #[test]
    fn a_song_that_spotify_refuses_comes_from_youtube_by_itself() {
        for gone in [true, false] {
            let (mut e, t, _rx) = refused(30.0);
            assert_eq!(e.source(&t), Some(Service::Spotify));
            e.broke(e.turn, "no".into(), gone);
            assert!(e.news.is_empty(), "nothing failed");
            assert_eq!(e.wanted.as_ref().map(|w| (w.0.id.to_string(), w.1)), Some(("apple:1".into(), 30.0)), "from the same place");
            assert!(e.again && e.now.is_none());
            assert_eq!(e.source(&t), None, "not before it is found");
            // A jump meanwhile counts for the start.
            e.seek(80.0);
            assert_eq!(e.wanted.as_ref().unwrap().1, 80.0);
            // YouTube doesn't have it either: now it is said, once.
            e.opened(7, Err(("YouTube doesn't have this song".into(), true)));
            assert!(matches!(&e.news[..], [News::Failed(f, _, true)] if *f == t) && e.wanted.is_none());
            silent(&e);
        }
        // Another song was chosen meanwhile.
        let (mut e, t, _rx) = refused(0.0);
        let other = Track { service: Service::YouTube, id: "other".into(), ..t };
        e.wanted = Some((other.clone(), 0.0));
        e.broke(e.turn, "no".into(), true);
        assert!(e.wanted.as_ref().unwrap().0 == other && e.news.is_empty());
        silent(&e);
    }

    #[test]
    fn a_lost_connection_and_spotifys_own_songs_start_nothing_elsewhere() {
        let (mut e, t, _rx) = refused(0.0);
        e.spotify_gone();
        assert!(matches!(&e.news[..], [News::Failed(f, _, false)] if *f == t) && e.wanted.is_none());
        let (mut e, t, _rx) = refused(0.0);
        let own = Track { service: Service::Spotify, id: "spotify:track:x".into(), ..t };
        e.now = Some((own.clone(), Player::Spotify));
        e.broke(e.turn, "Spotify doesn't offer this song in your country.".into(), true);
        assert!(matches!(&e.news[..], [News::Failed(f, _, true)] if *f == own) && e.wanted.is_none());
    }

    #[test]
    fn a_stop_leaves_nothing_that_plays_or_gets_ready() {
        let t = |id: &str| Track { service: Service::YouTube, id: id.into(), title: id.into(), artist: "".into(), secs: 9, cover: None };
        let (tx, _rx) = channel();
        let mut e = Engine::new(tx, Equalizer::default(), Surround::default(), 100);
        let (jumps, ends) = channel();
        let flags: Vec<Arc<AtomicBool>> = (0..3).map(|_| Arc::default()).collect();
        e.turn = e.out.start(5.0);
        let (feed, turn) = (e.out.feed(), e.turn);
        assert!(feed.push(turn, &[0.5; 2000]));
        e.now = Some((t("a"), Player::YouTube(jumps, flags[0].clone())));
        e.last = Some(Player::YouTube(channel().0, flags[1].clone()));
        e.job = Some(Job { track: t("b"), number: 1, stop: flags[2].clone() });
        (e.wanted, e.fade) = (Some((t("b"), 0.0)), 2.0);
        e.stop();
        assert!(!e.playing() && flags.iter().all(|f| f.load(Relaxed)), "every thread is told");
        assert!(ends.recv().is_err() && !feed.current(turn) && !feed.push(turn, &[0.5; 2]));
        assert!(e.out.starved() && e.fade == 0.0);
        // No end is reported, and an answer that comes later starts nothing.
        e.watch();
        e.opened(1, Err(("late".into(), false)));
        assert!(e.news.is_empty());
    }

    #[test]
    fn the_queue_passes_songs_that_cannot_play_but_waits_for_the_connection() {
        for e in ["Private video", "Video unavailable", "Please sign in. This helps protect our community.", "Sign in to confirm your age", "not available in your country", "Join this channel to get access to members-only content like this video, and other exclusive perks.", "This live event will begin in 3 hours.", "Premieres in 5 hours"] {
            assert!(hopeless(&youtube::explain(e)), "{e}");
        }
        for e in ["getaddrinfo failed", "timed out", "Sign in to confirm you're not a bot", "HTTP Error 503: Service Unavailable", "something new"] {
            assert!(!hopeless(&youtube::explain(e)), "{e}");
        }
    }

    #[test]
    fn each_song_begins_with_its_own_gain_however_it_begins() {
        let mut p = two("gains");
        let (a, b) = (p.a.clone(), p.b.clone());
        p.e.deaf = true;
        p.e.set_even(true);
        for (t, lufs) in [(&a, -6.0), (&b, -18.0)] {
            p.e.out.even().learn(t, lufs, Song::stamp_of(std::fs::metadata(&*t.id)));
        }
        // Chosen, then another place, and then the next one on the beat.
        p.e.ready = Some((a.clone(), Box::new(Song::open_file(Path::new(&*a.id)).unwrap()), Arc::default()));
        p.e.start(a, 50.0);
        assert!((p.e.out.gain() + 8.0).abs() < 0.01, "{}", p.e.out.gain());
        p.e.seek(50.0);
        assert!((p.e.out.gain() + 8.0).abs() < 0.01);
        p.e.ready = Some((b.clone(), Box::new(Song::open_file(Path::new(&*b.id)).unwrap()), Arc::default()));
        p.e.mix(b, 5.0);
        p.go(20.0, |e| e.settling());
        assert!(p.e.out.fading() && (p.e.out.gain() - 4.0).abs() < 0.01, "{}", p.e.out.gain());
    }

    #[test]
    fn another_video_in_place_of_a_song_is_another_sound() {
        let mut p = two("videos");
        p.e.deaf = true;
        p.e.set_even(true);
        let (file, t) = (p.a.id.to_string(), Track { service: Service::Apple, id: "apple:9".into(), ..p.a.clone() });
        let stamp = Song::stamp_of(std::fs::metadata(&file));
        p.e.out.even().learn(&t, -18.0, crate::even::sound(&t, stamp, Some("v1")));
        for (video, raised) in [(Some("v2"), false), (None, false), (Some("v1"), true)] {
            p.e.stop();
            let mut s = Song::open_file(Path::new(&file)).unwrap();
            s.copy = video.map(String::from);
            p.e.ready = Some((t.clone(), Box::new(s), Arc::default()));
            p.e.start(t.clone(), 0.0);
            assert!(p.e.now.as_ref().is_some_and(|n| n.0 == t));
            assert_eq!(p.e.out.gain() > 3.9, raised, "{video:?}: {}", p.e.out.gain());
        }
    }
}
