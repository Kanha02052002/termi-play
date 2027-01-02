//! Plays songs: gets them ready, hands them to the speakers, and reports what happened.
use crate::audio::{Feed, Output};
use crate::dsp::{Equalizer, FFT};
use crate::model::{Service, Track};
use crate::mood::mark::Played;
use crate::stream::{self, Song};
use crate::{playlist, youtube};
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

pub enum News {
    Started(Track),
    Failed(Track, String, bool),
    Prepared(Track),
    Ended,
}

struct Job {
    track: Track,
    number: u64,
    stop: Arc<AtomicBool>,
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
    checked: Instant,
    /// The answer to which speakers are in use, while Windows is asked.
    asked: Option<Receiver<Option<String>>>,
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

impl Drop for Engine {
    fn drop(&mut self) {
        self.quiet();
        self.drop_spotify();
    }
}

impl Engine {
    pub fn new(tx: Sender<Msg>, eq: Equalizer, around: Surround, volume: u16) -> Engine {
        let out = Output::new();
        out.set_volume(volume);
        Engine { tx, out, eq, around, turn: 0, now: None, ready: None, job: None, jobs: 0, wanted: None, told: false, checked: Instant::now(), asked: None, spotify: None, news: Vec::new(), files: HashMap::new(), fade: 0.0, last: None, twins: Twins::default(), next: None, owed: None, again: false, later: None, copy: None }
    }

    /// What plays or is about to must be found again.
    fn hold(&self) {
        let ids = [self.now.as_ref().map(|n| &n.0), self.wanted.as_ref().map(|w| &w.0), self.owed.as_ref().map(|o| &o.0), self.ready.as_ref().map(|r| &r.0), self.job.as_ref().map(|j| &j.track)];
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

    pub fn set_equalizer(&mut self, eq: &Equalizer) {
        self.eq = eq.clone();
        self.out.set_equalizer(eq);
    }

    pub fn set_surround(&mut self, s: &Surround) {
        self.around = s.clone();
        self.out.set_surround(s);
    }

    /// Get the speakers ready for the tones of the hearing test.
    pub fn test(&mut self) -> Result<(), String> {
        self.out.open(&self.eq, &self.around)
    }

    /// Play this song as soon as it is ready. The playing song carries on until then.
    pub fn start(&mut self, t: Track, at: f64) {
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
        if let Some(id) = self.spotify_id(&t) {
            self.drop_job();
            self.ready = None;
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
                if j.track.secs == 0 {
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
                store::log(&format!("youtube song failed: {e}"));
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
        if let Err(e) = self.out.open(&self.eq, &self.around) {
            self.wanted = None;
            self.fade = 0.0;
            self.lost(t);
            self.news.push(News::Failed(t.clone(), e, false));
            return false;
        }
        true
    }

    fn begin_ready(&mut self) {
        let Some((t, song, stop)) = self.ready.take() else { return };
        let at = self.wanted.as_ref().map_or(0.0, |w| w.1);
        if !self.device(&t) {
            return self.settle();
        }
        self.wanted = None;
        self.copy = song.copy.clone().map(|c| (c, song.secs));
        self.turn = self.change(at);
        // The same song can come from another file than before, and a Spotify song from YouTube isn't the same recording.
        let other = crate::mood::other(&t, song.stamp);
        self.out.energy().begin(self.turn, &t, at, other);
        self.out.moods().begin(self.turn, &t, at, other);
        // A song on this PC can be read to its end now. From the web nothing is fetched for this.
        if let Some(f) = crate::mood::file_of(&t, &self.files) {
            self.out.energy().read(&t, f, self.out.moods().want(&t, other));
        }
        self.told = false;
        let again = self.began();
        self.out.set_paused(again && self.out.paused());
        let (tx, rx) = channel();
        let (feed, turn, msgs) = (self.out.feed(), self.turn, self.tx.clone());
        let of = crate::mood::mark::all().played(&t, song.stamp);
        std::thread::spawn(move || decode(song, feed, turn, at, rx, msgs, of));
        self.now = Some((t.clone(), Player::YouTube(tx, stop)));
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
        self.out.moods().begin(self.turn, &t, at, 0);
        self.out.energy().begin(self.turn, &t, at, 0);
        self.told = false;
        self.out.set_paused(false);
        if let Some(s) = &self.spotify {
            s.load(&id, at, self.turn);
        }
        self.now = Some((t.clone(), Player::Spotify));
        self.news.push(News::Started(t));
    }

    pub fn seek(&mut self, at: f64) {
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
        self.out.moods().jump(self.turn, at);
        self.out.energy().jump(self.turn, at);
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
        if let Some(at) = self.out.mark(m) {
            self.seek(at);
        }
    }

    /// Repeat this part, which was marked before.
    pub fn set_part(&mut self, from: f64, to: Option<f64>) {
        if let Some(at) = self.out.set_part(from, to) {
            self.seek(at);
        }
    }

    /// The sound of the playing song broke off.
    pub fn broke(&mut self, turn: u64, e: String, gone: bool) {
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
                        self.later = self.job.as_ref().map(|j| &j.track).or(self.ready.as_ref().map(|r| &r.0)).filter(|n| **n != t).cloned();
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
        let wait = if self.out.broken() { 300 } else { 2000 };
        let desk = self.out.desk();
        if self.out.broken() {
            desk.lose();
        }
        if (self.now.is_some() || desk.on()) && self.checked.elapsed() > Duration::from_millis(wait) {
            self.checked = Instant::now();
            if self.asked.is_none() {
                let (tx, rx) = std::sync::mpsc::channel();
                self.asked = Some(rx);
                let _ = std::thread::Builder::new().name("speakers".into()).stack_size(256 << 10).spawn(move || tx.send(Output::default_id()));
            }
        }
        match self.asked.as_ref().map(|a| a.try_recv()) {
            Some(Ok(id)) => {
                self.asked = None;
                if self.out.elsewhere(id.as_ref()) {
                    desk.lose();
                }
                if self.now.is_some() && self.out.elsewhere(id.as_ref()) {
                    let _ = self.out.open(&self.eq, &self.around);
                }
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => self.asked = None,
            _ => {}
        }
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
}
