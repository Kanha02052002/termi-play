//! Plays songs: gets them ready, hands them to the speakers, and reports what happened.
use crate::audio::{Feed, Output};
use crate::dsp::{Equalizer, FFT};
use crate::model::{Service, Track};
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
    /// The YouTube song that plays in place of a Spotify song, and its length.
    pub copy: Option<(String, u32)>,
    /// Which sound of its song plays now, as in `mood`.
    sound: u64,
    cue: Option<Cue>,
    /// A song that was about to come in and didn't. Its decoder waits for another turn.
    kept: Option<(Track, Player, u64)>,
    /// The next song may be listened to before it plays.
    pub ahead: bool,
}

/// One lookup at a time, so yt-dlp's memory is only ever used once.
pub static HELPER: Mutex<()> = Mutex::new(());

/// The song itself is the trouble, so the queue goes on to the next one.
fn hopeless(e: &str) -> bool {
    ["private", "no longer", "isn't available in your country", "no audio", "sign-in for this song", "paying members", "isn't out yet"].iter().any(|s| e.contains(s))
}

/// The same song on YouTube. Spotify plays only Premium accounts in other programs, so without one its songs come from there.
fn elsewhere(t: &Track) -> Result<String, (String, bool)> {
    let w = playlist::Wanted { title: t.title.to_string(), artist: t.artist.to_string(), secs: t.secs, track: None };
    let found = youtube::search(&playlist::words(&w)).map_err(|e| (e, false))?;
    playlist::best(&w, &found).map(|i| found[i].id.to_string()).ok_or_else(|| ("YouTube doesn't have this song, and Spotify only plays here with Premium.".into(), true))
}

fn open(t: &Track, file: Option<PathBuf>, stop: &Arc<AtomicBool>) -> Opened {
    if t.service == Service::Local {
        return Song::open_file(Path::new(&*t.id)).map(Box::new).map_err(|e| (e, true));
    }
    // A saved copy needs no network. Should it be gone or damaged, the song comes from YouTube as before.
    if let Some(s) = file.and_then(|f| Song::open_file(&f).ok()) {
        return Ok(Box::new(s));
    }
    let other = if t.service == Service::Spotify { Some(elsewhere(t)?) } else { None };
    let id = other.as_deref().unwrap_or(&t.id);
    let _one = HELPER.lock().unwrap_or_else(|e| e.into_inner());
    let link = youtube::lookup(id, stop).map_err(|e| {
        let gone = hopeless(&e);
        (e, gone)
    })?;
    Song::open(id, link, stop.clone()).map(|mut s| {
        s.copy = other.clone();
        Box::new(s)
    }).map_err(|e| (e, false))
}

fn decode(mut song: Box<Song>, feed: Feed, mut turn: u64, mut at: f64, rx: Receiver<(u64, f64)>, tx: Sender<Msg>) {
    loop {
        let r = if at > 0.0 { song.seek(at) } else { Ok(()) };
        if let Err(e) = r.and_then(|_| stream::play(&mut song, &feed, turn)) {
            if feed.current(turn) {
                let _ = tx.send(Msg::Broke(turn, e, false));
            }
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
        Engine { tx, out, eq, around, turn: 0, now: None, ready: None, job: None, jobs: 0, wanted: None, told: false, checked: Instant::now(), asked: None, spotify: None, news: Vec::new(), files: HashMap::new(), fade: 0.0, last: None, copy: None, sound: 0, cue: None, kept: None, ahead: false }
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
        if t.service == Service::Spotify && self.spotify.is_some() {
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

    pub fn prepare(&mut self, t: Track) {
        if self.holds(&t) {
            return self.news.push(News::Prepared(t));
        }
        self.uncue();
        if self.holds(&t) {
            return self.news.push(News::Prepared(t));
        }
        if t.service == Service::Spotify && self.spotify.is_some() {
            self.drop_job();
            self.ready = None;
            self.unkeep();
            if let Some(s) = &self.spotify {
                s.preload(&t.id);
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
        self.drop_job();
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
        if let Some(f) = crate::mood::file_of(&t, &self.files) {
            if self.ahead {
                let (energy, item) = (self.out.energy(), self.out.moods().item(&t, f));
                // Asking about the drive can take a while.
                std::thread::spawn(move || if mix::may_listen(&item.file) { energy.soon(item) });
            }
        }
        self.drop_job();
        self.ready = None;
        self.unkeep();
        self.jobs += 1;
        let (number, stop) = (self.jobs, Arc::new(AtomicBool::new(false)));
        self.job = Some(Job { track: t.clone(), number, stop: stop.clone() });
        let (tx, file) = (self.tx.clone(), self.files.get(&*t.id).cloned());
        std::thread::spawn(move || {
            let r = open(&t, file, &stop);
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
            Err((e, gone)) => {
                store::log(&format!("youtube song failed: {e}"));
                if wanted {
                    self.wanted = None;
                    self.fade = 0.0;
                }
                self.news.push(News::Failed(j.track, e, gone));
            }
        }
    }

    fn quiet(&mut self) {
        for p in [self.last.take(), self.now.take().map(|n| n.1)].into_iter().flatten() {
            self.end(p);
        }
    }

    /// Nothing plays or gets ready any more, and nothing of it is heard later.
    pub fn stop(&mut self) {
        self.uncue();
        self.unkeep();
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
            self.news.push(News::Failed(t.clone(), e, false));
            return false;
        }
        true
    }

    fn begin_ready(&mut self) {
        let Some((t, song, stop)) = self.ready.take() else { return };
        let copy = song.copy.clone().map(|c| (c, song.secs));
        // The same song can come from another file than before, and a Spotify song from YouTube isn't the same recording.
        let other = crate::mood::other(&t, song.stamp);
        self.begin(t, copy, other, |e, turn, at| e.decoder(song, stop, turn, at));
    }

    /// The same with a song that was about to come in by itself.
    fn begin_kept(&mut self, (t, player, other): (Track, Player, u64)) {
        self.begin(t, None, other, |_, turn, at| {
            if let Player::YouTube(tx, _) = &player {
                let _ = tx.send((turn, at));
            }
            player
        });
    }

    /// A thread that turns this song into sound from now on.
    fn decoder(&self, song: Box<Song>, stop: Arc<AtomicBool>, turn: u64, at: f64) -> Player {
        let (tx, rx) = channel();
        let (feed, msgs) = (self.out.feed(), self.tx.clone());
        std::thread::spawn(move || decode(song, feed, turn, at, rx, msgs));
        Player::YouTube(tx, stop)
    }

    fn begin(&mut self, t: Track, copy: Option<(String, u32)>, other: u64, player: impl FnOnce(&Engine, u64, f64) -> Player) {
        let at = self.wanted.as_ref().map_or(0.0, |w| w.1);
        if !self.device(&t) {
            return;
        }
        self.wanted = None;
        self.copy = copy;
        self.turn = self.change(at);
        self.sound = other;
        self.out.energy().begin(self.turn, &t, at, other);
        self.out.moods().begin(self.turn, &t, at, other);
        // A song on this PC can be read to its end now. From the web nothing is fetched for this.
        if let Some(f) = crate::mood::file_of(&t, &self.files) {
            self.out.energy().read(&t, f, self.out.moods().want(&t, other));
        }
        self.told = false;
        self.out.set_paused(false);
        let player = player(self, self.turn, at);
        self.now = Some((t.clone(), player));
        self.news.push(News::Started(t));
    }

    fn begin_spotify(&mut self, t: Track, at: f64) {
        if self.spotify.is_none() {
            self.wanted = None;
            return self.news.push(News::Failed(t, "Sign in to Spotify first. Press i.".into(), false));
        }
        if !self.device(&t) {
            return;
        }
        self.wanted = None;
        self.copy = None;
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
        if let Some(s) = &self.spotify {
            s.load(&t.id, at, self.turn);
        }
        self.now = Some((t.clone(), Player::Spotify));
        self.news.push(News::Started(t));
    }

    // ---- beat on beat ----

    /// Let this song, which is ready, come in on a beat near the end of the playing one. Nothing happens when that isn't certain.
    pub fn mix(&mut self, t: Track, fade: f32) {
        if self.cue.is_some() || self.last.is_some() || self.job.is_some() {
            return;
        }
        let Some((plan, other)) = self.plan(&t, fade) else { return };
        let Some(turn) = self.out.cue(plan) else { return };
        self.out.energy().early(turn, &t, other);
        self.out.moods().early(turn, &t, other);
        let player = if let Some((_, song, stop)) = self.ready.take_if(|r| r.0 == t) {
            self.decoder(song, stop, turn, 0.0)
        } else if let Some((_, player, _)) = self.kept.take_if(|k| k.0 == t) {
            if let Player::YouTube(tx, _) = &player {
                let _ = tx.send((turn, 0.0));
            }
            player
        } else {
            if let Some(s) = &self.spotify {
                s.load(&t.id, 0.0, turn);
            }
            Player::Spotify
        };
        self.out.look(turn);
        self.news.push(News::Mixing(t.clone(), plan.start as f64 / crate::audio::RATE as f64));
        self.cue = Some(Cue { track: t, player, turn, other });
    }

    /// How it would come in, and which sound of the song that is.
    fn plan(&self, t: &Track, fade: f32) -> Option<(mix::Plan, u64)> {
        let (now, player) = self.now.as_ref()?;
        // What YouTube has in place of a Spotify song can be another recording.
        let own = |t: &Track, p: bool| t.service != Service::Spotify || p;
        let spotify = t.service == Service::Spotify && self.spotify.is_some();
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
    pub fn settle(&mut self) -> bool {
        let Some(c) = self.cue.take_if(|c| c.turn == self.out.turn()) else { return false };
        if let Some(p) = self.last.take() {
            self.end(p);
        }
        self.last = self.now.take().map(|n| n.1);
        (self.turn, self.sound, self.copy, self.told) = (c.turn, c.other, None, false);
        self.out.energy().came(&c.track, c.other);
        self.out.moods().came(&c.track, c.other);
        if let Some(f) = crate::mood::file_of(&c.track, &self.files) {
            self.out.energy().read(&c.track, f, self.out.moods().want(&c.track, c.other));
        }
        self.now = Some((c.track.clone(), c.player));
        self.news.push(News::Mixed(c.track));
        true
    }

    /// The next song doesn't come in by itself after all. It stays ready. True when it has come in already.
    pub fn uncue(&mut self) -> bool {
        if self.cue.as_ref().is_some_and(|c| !self.out.uncue(c.turn)) {
            return self.settle();
        }
        let Some(c) = self.cue.take() else { return false };
        self.out.energy().forget(c.turn);
        self.out.moods().forget(c.turn);
        match c.player {
            Player::Spotify => self.end(Player::Spotify),
            p => self.kept = Some((c.track.clone(), p, c.other)),
        }
        self.news.push(News::Unmixed(c.track));
        false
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
    fn settling(&self) -> bool {
        self.cue.as_ref().is_some_and(|c| c.turn == self.out.turn())
    }

    /// The second of the playing song. None when the next one came in and nobody was told yet.
    pub fn place(&self) -> Option<f64> {
        let at = self.out.position();
        (!self.settling()).then_some(at)
    }

    pub fn seek(&mut self, at: f64) {
        // A place in the song before means nothing in this one.
        if self.uncue() {
            return;
        }
        if let Some(p) = self.last.take() {
            self.end(p);
        }
        let Some((t, p)) = &self.now else { return };
        self.turn = self.out.jump(at);
        self.out.moods().jump(self.turn, at);
        self.out.energy().jump(self.turn, at);
        self.told = false;
        match p {
            Player::YouTube(tx, _) => {
                let _ = tx.send((self.turn, at));
            }
            Player::Spotify => {
                if let Some(s) = &self.spotify {
                    s.seek(&t.id, at, self.turn);
                }
            }
        }
    }

    /// Start, end or let go the part that is repeated.
    pub fn mark(&mut self, m: crate::practice::Mark) {
        if self.uncue() {
            return;
        }
        if let Some(at) = self.out.mark(m) {
            self.seek(at);
        }
    }

    /// Repeat this part, which was marked before.
    pub fn set_part(&mut self, from: f64, to: Option<f64>) {
        if self.uncue() {
            return;
        }
        if let Some(at) = self.out.set_part(from, to) {
            self.seek(at);
        }
    }

    /// The sound of the playing song broke off.
    pub fn broke(&mut self, turn: u64, e: String, gone: bool) {
        self.settle();
        if self.cue.as_ref().is_some_and(|c| c.turn == turn || turn == self.turn) {
            let next = turn != self.turn;
            self.uncue();
            if next {
                store::log(&format!("the next song stopped: {e}"));
                return self.unkeep();
            }
        }
        if turn == self.turn {
            if let Some((t, _)) = &self.now {
                store::log(&format!("playback stopped: {e}"));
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
        if self.cue.as_ref().is_some_and(|c| matches!(c.player, Player::Spotify)) {
            self.uncue();
        }
        if matches!(self.now, Some((_, Player::Spotify))) {
            self.broke(self.turn, "The Spotify connection was lost.".into(), false);
        }
        self.drop_spotify();
    }

    /// Let go of the Spotify player. Its thread may be waiting for room in the sound buffer, so its turn ends first,
    /// and nobody here waits for it.
    pub fn drop_spotify(&mut self) {
        if self.cue.as_ref().is_some_and(|c| matches!(c.player, Player::Spotify)) {
            self.uncue();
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
        self.settle();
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

    /// A Spotify song is playing from YouTube.
    pub fn borrowed(&self) -> bool {
        matches!(&self.now, Some((t, Player::YouTube(..))) if t.service == Service::Spotify)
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
            let id = elsewhere(&t).unwrap();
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
        e.checked = Instant::now() + Duration::from_secs(3600);
        e.turn = e.out.start(50.0);
        let song = |t: &Track| Box::new(Song::open_file(Path::new(&*t.id)).unwrap());
        let s = song(&a);
        e.sound = s.stamp;
        let p = e.decoder(s, Arc::default(), e.turn, 50.0);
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
        p.e.watch();
        assert_eq!(p.news(), ["mixed comes-b"]);
        assert!(p.e.now.as_ref().unwrap().0 == b && p.e.last.is_some() && p.e.place().is_some_and(|t| t < 0.1) && p.e.turn == p.e.out.turn());
        p.go(9.0, |e| !e.out.fading());
        p.e.watch();
        assert!(p.e.last.is_none() && p.news().is_empty(), "the song before is let go");
        // The next one is heard to its end as any other.
        p.go(70.0, |e| e.out.finished());
        p.e.watch();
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
        assert!(p.e.settle() && p.e.now.as_ref().unwrap().0 == b && p.e.out.position() < 0.1);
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
