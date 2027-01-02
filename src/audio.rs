//! The one output device. Both services push sound into a short buffer; the device takes it from there.
use crate::dsp::{Dsp, Equalizer, FFT};
use crate::energy::Energy;
use crate::even::{Even, boost};
use crate::karaoke;
use crate::mix::{self, Glide, Hand, Hits, Low, Plan};
use crate::practice::{KEPT, Mark, Play};
use crate::spatial::Surround;
use crate::hearing::{Curves, Desk, Tone};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Everything runs at this rate. Windows converts for the device.
pub const RATE: u32 = 44100;
/// About 2 seconds of sound.
const HOLD: usize = RATE as usize * 2 * 2;
/// Frames the visualizers can look back: 0.7 seconds. Sound is taken by the device before it is heard, with wireless headphones long before.
const BACK: usize = 32768;

struct Ring {
    sound: VecDeque<f32>,
    /// Which song the sound belongs to. Sound from an older song is refused.
    turn: u64,
    /// The last turn that was given to a song.
    turns: u64,
    /// The song that comes in on a beat of this one.
    next: Option<Next>,
    /// Counts the songs. A jump stays in the same one.
    song: u64,
    ended: bool,
    /// The song before, while it fades out.
    old: Option<Old>,
    /// Its place, speed and pitch, and the part that is repeated.
    play: Play,
    /// Speed and pitch for the songs to come.
    pace: (f64, f64),
    /// A little faster or slower than that, to stay together with another player. 1 changes nothing.
    fine: f64,
    /// A song that has faded out. It is thrown away outside of the sound's thread.
    gone: Option<Old>,
}

/// A song that is fading out under the next one.
struct Old {
    sound: VecDeque<f32>,
    turn: u64,
    play: Play,
    /// What is still heard of the song before this one, as it goes to the speakers.
    under: Vec<f32>,
    /// Frames of the fade that were played, and its whole length.
    at: u32,
    of: u32,
    /// How loud it was when the fade began: less than 1 when it was still fading in itself.
    gain: f32,
    /// Beat on beat: the bass goes over at once and not with the rest.
    hand: Option<Hand>,
    /// How much louder than the rest its bass was when the fade began, in the middle of such a change.
    bass: Option<(f32, Low)>,
}

/// A song that is ready to come in by itself.
struct Next {
    sound: VecDeque<f32>,
    turn: u64,
    play: Play,
    ended: bool,
    plan: Plan,
    /// Whether the hits of both are where they should be. None until that was looked at.
    fits: Option<bool>,
    /// What was found in the next song's own sound: how late its hits are, and by what share they are further apart.
    own: Option<(f64, f64)>,
}

impl Old {
    /// How loud the new song and this one are now. Equal power: two different songs together stay as loud as one.
    fn levels(&self) -> (f32, f32) {
        let (new, old) = ((self.at as f32 / self.of.max(1) as f32).min(1.0) * std::f32::consts::FRAC_PI_2).sin_cos();
        (new, old * self.gain)
    }

    /// What is heard of this song at this moment of the fade.
    fn part(&mut self, x: [f32; 2], (new, old): (f32, f32)) -> [f32; 2] {
        if let Some(h) = &mut self.hand {
            // Such a change only begins with a song that is heard in full.
            let bass = h.levels(self.at, (new, old)).1;
            return mix::level(x, old, bass, &mut h.old);
        }
        match &mut self.bass {
            Some((more, low)) => mix::level(x, old, old * (1.0 + *more), low),
            None => [x[0] * old, x[1] * old],
        }
    }
}

impl Ring {
    /// The buffer of this song, if it is still wanted.
    fn of(&mut self, turn: u64) -> Option<&mut VecDeque<f32>> {
        if self.turn == turn {
            return Some(&mut self.sound);
        }
        if let Some(n) = self.next.as_mut().filter(|n| n.turn == turn) {
            return Some(&mut n.sound);
        }
        self.old.as_mut().filter(|o| o.turn == turn).map(|o| &mut o.sound)
    }

    /// How this song is played, if it still is or soon will be.
    fn song(&mut self, turn: u64) -> Option<&mut Play> {
        if self.turn == turn {
            return Some(&mut self.play);
        }
        self.next.as_mut().filter(|n| n.turn == turn).map(|n| &mut n.play).or(self.old.as_mut().filter(|o| o.turn == turn).map(|o| &mut o.play))
    }

    /// How many of the next frames belong to this song alone, when the next one comes in within so many; and whether it comes in because this one is over.
    fn until(&mut self, frames: usize) -> Option<(usize, bool)> {
        let n = self.next.as_mut().filter(|n| n.fits != Some(false))?;
        let gap = n.plan.start as i64 - self.play.place(0) as i64;
        if gap < 0 || (gap < frames as i64 && n.fits.is_none()) || self.old.is_some() || self.gone.is_some() || !self.play.plain() || self.pace != (1.0, 0.0) || self.fine != 1.0 {
            n.fits = Some(false);
            return None;
        }
        // It broke off or was shorter than expected: the next one is here, so nobody has to wait.
        let left = self.ended.then(|| self.play.stretch.held() + self.sound.len() / 2).filter(|l| (*l as i64) < gap);
        match left {
            Some(l) => (l < frames).then_some((l, true)),
            None => (gap < frames as i64).then_some((gap as usize, false)),
        }
    }

    /// The next song begins now. On the sound's thread: nothing is made or thrown away here.
    fn come_in(&mut self, over: bool) {
        let Some(mut n) = self.next.take() else { return };
        if over {
            n.play.glide = None;
            n.play.stretch.begin(1.0, 0.0);
        }
        let (play, sound) = (std::mem::replace(&mut self.play, n.play), std::mem::replace(&mut self.sound, n.sound));
        let old = Old { sound, turn: self.turn, play, under: Vec::new(), at: 0, of: n.plan.len, gain: 1.0, hand: Some(Hand::new(&n.plan)), bass: None };
        *(if over { &mut self.gone } else { &mut self.old }) = Some(old);
        (self.turn, self.ended) = (n.turn, n.ended);
        self.song += 1;
    }
}

struct Shared {
    ring: Mutex<Ring>,
    room: Condvar,
    paused: AtomicBool,
    /// Where the current song started, in seconds, as the bits of an f64. Exactly the place that was asked for: a frame less and a clicked line of the lyrics isn't reached.
    from: AtomicU64,
    volume: AtomicU16,
    eq: Mutex<Option<Equalizer>>,
    surround: Mutex<Option<Surround>>,
    /// How much of the singer is taken away, in percent and one more; 0 is off.
    karaoke: AtomicU16,
    /// What karaoke measured: the song's number, and three bits for the answer.
    found: AtomicU64,
    /// Frames that are on their way through `Dsp`: played, but not heard yet.
    inside: AtomicU32,
    /// The surround movement's clock, as the bits of an f32.
    clock: AtomicU32,
    heard: Mutex<Heard>,
    /// Microseconds from now until the sound the device takes now is heard.
    late: AtomicU32,
    broken: AtomicBool,
    /// Nothing is heard until it is clear which output this is.
    hold: AtomicBool,
    moods: crate::mood::Moods,
    energy: Energy,
    /// Quiet and loud songs sound equally loud.
    even: Even,
    /// A new hearing profile, and the tones of its test.
    ears: Mutex<Option<Option<Curves>>>,
    desk: Arc<Desk>,
}

struct Heard {
    last: Vec<f32>,
    /// Frames so far. The newest BACK of them are in `last`.
    at: u64,
    /// Frame `from` is heard at the moment `when`.
    from: u64,
    when: Instant,
}

/// The way in for decoded sound. Cheap to clone and send to a decoder thread.
#[derive(Clone)]
pub struct Feed(Arc<Shared>);

impl Feed {
    /// Add left and right samples. Waits while the buffer is full. False when this song is no longer wanted.
    pub fn push(&self, turn: u64, mut sound: &[f32]) -> bool {
        self.0.energy.add(turn, sound);
        self.0.moods.add(turn, sound);
        let gain = self.0.even.add(turn, sound);
        let mut r = self.0.ring.lock().unwrap();
        // It can have been switched off in this very moment.
        if let Some(p) = gain.filter(|_| self.0.even.on()).and_then(|g| r.song(turn).map(|p| (p, g))) {
            let (gain, soon) = p.1;
            if soon { p.0.even.room(gain) } else { p.0.even.aim(gain) }
        }
        while !sound.is_empty() {
            let Some(to) = r.of(turn) else { return false };
            let n = (HOLD - to.len().min(HOLD)).min(sound.len());
            if n == 0 {
                r = self.0.room.wait_timeout(r, Duration::from_millis(200)).unwrap().0;
                continue;
            }
            to.extend(&sound[..n]);
            sound = &sound[n..];
        }
        r.of(turn).is_some()
    }
    /// No more sound will come for this song.
    pub fn end(&self, turn: u64) {
        self.0.energy.end(turn);
        self.0.moods.end(turn);
        self.0.even.end(turn);
        let mut r = self.0.ring.lock().unwrap();
        if r.turn == turn {
            r.ended = true;
        } else if let Some(n) = r.next.as_mut().filter(|n| n.turn == turn) {
            n.ended = true;
        }
    }
    pub fn current(&self, turn: u64) -> bool {
        self.0.ring.lock().unwrap().of(turn).is_some()
    }
}

pub struct Output {
    shared: Arc<Shared>,
    stream: Option<cpal::Stream>,
    device: Option<String>,
    ears: Option<Curves>,
}

impl Output {
    pub fn new() -> Output {
        let shared = Arc::new(Shared {
            ring: Mutex::new(Ring { sound: VecDeque::new(), turn: 0, turns: 0, next: None, song: 0, ended: false, old: None, play: Play::new(0), pace: (1.0, 0.0), fine: 1.0, gone: None }),
            room: Condvar::new(),
            paused: AtomicBool::new(false),
            from: AtomicU64::new(0),
            volume: AtomicU16::new(70),
            eq: Mutex::new(None),
            surround: Mutex::new(None),
            karaoke: AtomicU16::new(0),
            found: AtomicU64::new(0),
            inside: AtomicU32::new(0),
            clock: AtomicU32::new(0),
            heard: Mutex::new(Heard { last: vec![0.0; BACK], at: BACK as u64, from: BACK as u64, when: Instant::now() }),
            late: AtomicU32::new(0),
            broken: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            moods: crate::mood::all().clone(),
            energy: Energy::default(),
            even: Even::default(),
            ears: Mutex::new(None),
            desk: Arc::default(),
        });
        Output { shared, stream: None, device: None, ears: None }
    }

    pub fn feed(&self) -> Feed {
        Feed(self.shared.clone())
    }

    /// What is known about the songs that were heard.
    pub fn moods(&self) -> &crate::mood::Moods {
        &self.shared.moods
    }

    /// How loud the songs are at each place.
    pub fn energy(&self) -> Energy {
        self.shared.energy.clone()
    }

    /// How loud the songs are as a whole, and the gain of each.
    pub fn even(&self) -> Even {
        self.shared.even.clone()
    }

    /// The sound of this turn will be this song's. To be told before any of it comes, so that its gain is there from the first sample.
    pub fn level(&self, turn: u64, t: &crate::model::Track, at: f64, other: u64, eq: &Equalizer, around: &Surround) {
        let chain = (self.shared.volume.load(Relaxed), eq.clone(), around.kind != crate::spatial::Kind::Off);
        let more = boost(chain.0, &chain.1, chain.2);
        self.chain(|c| *c = chain);
        let gain = self.shared.even.begin(turn, t, at, other, more);
        if let Some(p) = self.shared.ring.lock().unwrap().song(turn) {
            p.even.set(gain);
        }
    }

    /// Songs that were made louder make room before something after them makes them louder still.
    fn chain(&self, change: impl FnOnce(&mut crate::even::Chain)) {
        let all = self.shared.even.chain(change);
        if all.is_empty() {
            return;
        }
        let mut r = self.shared.ring.lock().unwrap();
        for (turn, gain) in all {
            if let Some(p) = r.song(turn) {
                p.even.room(gain);
            }
        }
    }

    pub fn set_even(&self, on: bool) {
        let all = self.shared.even.switch(on);
        let mut r = self.shared.ring.lock().unwrap();
        for (turn, gain) in all {
            if let Some(p) = r.song(turn) {
                p.even.switch(gain);
            }
        }
        if let Some(o) = r.old.as_mut().filter(|_| !on) {
            o.play.even.switch(0.0);
        }
    }

    fn default_device() -> Option<(cpal::Device, String)> {
        let d = cpal::default_host().default_output_device()?;
        let id = d.id().ok()?.to_string();
        Some((d, id))
    }

    /// Which device Windows plays to now. Asking can take a while, so not on the thread that draws.
    pub fn default_id() -> Option<String> {
        Output::default_device().map(|d| d.1)
    }

    /// Whether `open` would have something to do, when this is the default device.
    pub fn elsewhere(&self, id: Option<&String>) -> bool {
        self.stream.is_none() || self.broken() || (id.is_some() && self.device.as_ref() != id)
    }

    /// Open the default device, or move to it when it has changed. True when sound can play.
    pub fn open(&mut self, eq: &Equalizer, around: &Surround) -> Result<(), String> {
        let (d, id) = Output::default_device().ok_or("No speakers or headphones were found.")?;
        self.open_on(d, id, eq, around).map(drop)
    }

    /// The same when it is known already which one is the default device: Windows isn't asked. True when it was opened anew.
    pub fn open_known(&mut self, d: cpal::Device, id: String, eq: &Equalizer, around: &Surround) -> Result<bool, String> {
        self.open_on(d, id, eq, around)
    }

    fn open_on(&mut self, d: cpal::Device, id: String, eq: &Equalizer, around: &Surround) -> Result<bool, String> {
        if self.stream.is_some() && self.device.as_ref() == Some(&id) && !self.shared.broken.load(Relaxed) {
            return Ok(false);
        }
        (self.stream, self.device) = (None, None);
        self.shared.broken.store(false, Relaxed);
        let (s, e) = (self.shared.clone(), self.shared.clone());
        let mut dsp = Dsp::new(RATE);
        dsp.set_equalizer(eq);
        dsp.set_surround(around);
        dsp.start_at(self.shared.volume.load(Relaxed));
        dsp.ears.start(self.ears);
        let mut tone = Tone::new(&s.desk);
        let config = cpal::StreamConfig { channels: 2, sample_rate: RATE, buffer_size: cpal::BufferSize::Default };
        let stream = d.build_output_stream(config, move |out: &mut [f32], info| {
            let t = info.timestamp();
            s.late.store(t.playback.saturating_duration_since(t.callback).as_micros().min(600_000) as u32, Relaxed);
            s.desk.late(s.late.load(Relaxed));
            fill(&s, &mut dsp, out);
            tone.mix(&s.desk, full(&s, &dsp), out);
        }, move |_| e.broken.store(true, Relaxed), Some(Duration::from_secs(2))).map_err(|_| "The sound device couldn't be opened.")?;
        stream.play().map_err(|_| "The sound device couldn't be started.")?;
        self.stream = Some(stream);
        self.device = Some(id);
        Ok(true)
    }

    /// Get ready for another song, or another place in this one. Returns the turn its sound must carry.
    pub fn start(&self, at_secs: f64) -> u64 {
        self.start_over(at_secs, 0.0)
    }

    /// Another place in the same song. A part that is repeated stays.
    pub fn jump(&self, at_secs: f64) -> u64 {
        let (was, turn) = (self.turn(), self.begin(at_secs, 0.0, true));
        self.shared.even.jump(was, turn, at_secs);
        turn
    }

    /// The same, while the song before fades out for so many seconds.
    pub fn start_over(&self, at_secs: f64, fade: f32) -> u64 {
        self.begin(at_secs, fade, false)
    }

    /// `same`: it is another place in the song that plays, so its part stays, and so does what karaoke knows.
    fn begin(&self, at_secs: f64, fade: f32, same: bool) -> u64 {
        let mut play = Play::new(frame(at_secs));
        let mut r = self.shared.ring.lock().unwrap();
        play.stretch.begin(r.pace.0 * r.fine, r.pace.1);
        std::mem::swap(&mut r.play, &mut play);
        if same {
            r.play.take_part(&mut play);
            r.play.even = play.even;
            r.play.even.jump();
        } else {
            r.song += 1;
        }
        let (parts, next) = (play.leave(), r.next.take());
        // What is left over is thrown away after the lock, or the sound would wait for it.
        let (mut play, mut before) = (Some(play), r.old.take());
        r.old = play.take_if(|_| fade > 0.0).map(|play| {
            let (sound, mut gain, mut under, mut bass) = (std::mem::take(&mut r.sound), 1.0, Vec::new(), None);
            // Chosen again while two songs are heard: the newer goes on from its level, the older leaves within 20 ms.
            if let Some(o) = &mut before {
                let (new, old) = o.levels();
                gain = new.max(0.05);
                const OUT: usize = RATE as usize / 50 * 2;
                under.resize(OUT, 0.0);
                o.play.run(&mut o.sound, &mut under);
                for (i, x) in under.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let y = o.part(*x, (new, old));
                    for c in 0..2 {
                        x[c] = y[c] * (1.0 - (i * 2 + c) as f32 / OUT as f32) + o.under.get((o.at as usize + i) * 2 + c).unwrap_or(&0.0);
                    }
                }
                bass = o.hand.take().map(|h| (h.levels(o.at, (new, old)).0 / gain - 1.0, h.new));
            }
            Old { sound, turn: r.turn, play, under, at: 0, of: (fade * RATE as f32) as u32, gain, hand: None, bass }
        });
        r.sound.clear();
        r.ended = false;
        r.turns += 1;
        r.turn = r.turns;
        self.shared.from.store(at_secs.max(0.0).to_bits(), Relaxed);
        self.shared.room.notify_all();
        let turn = r.turn;
        drop(r);
        drop((play, before, parts, next));
        turn
    }

    /// The same with only the sound that is here already, for a player that can't go on with the old song.
    pub fn start_short(&self, at_secs: f64, fade: f32) -> u64 {
        let here = {
            let r = self.shared.ring.lock().unwrap();
            r.play.left(r.sound.len() / 2)
        };
        let turn = self.start_over(at_secs, here.map_or(fade, |h| fade.min(h)));
        if let Some(o) = &mut self.shared.ring.lock().unwrap().old {
            o.turn = u64::MAX;
        }
        self.shared.room.notify_all();
        turn
    }

    /// Speed as a factor and pitch in half steps, for this song and the next ones.
    pub fn set_pace(&self, speed: f64, half_steps: f64) {
        let mut r = self.shared.ring.lock().unwrap();
        r.pace = (speed, half_steps);
        let fine = r.fine;
        r.play.glide = None;
        r.play.stretch.set(speed * fine, half_steps);
    }

    /// For listening together: 0.98 to 1.02 times the chosen speed, until it is set to 1 again.
    pub fn set_fine(&self, fine: f64) {
        let mut r = self.shared.ring.lock().unwrap();
        let fine = fine.clamp(0.98, 1.02);
        if r.fine == fine {
            return;
        }
        r.fine = fine;
        let (speed, half_steps) = r.pace;
        let fine = r.fine;
        r.play.glide = None;
        r.play.stretch.set(speed * fine, half_steps);
    }

    /// The next song comes in by itself, as planned. Returns the turn its sound must carry. None when the playing one isn't heard as it is.
    pub fn cue(&self, plan: Plan) -> Option<u64> {
        let (mut play, sound) = (Play::new(0), VecDeque::with_capacity(HOLD));
        play.stretch.begin(plan.speed, 0.0);
        play.glide = Glide::new(&plan);
        let mut r = self.shared.ring.lock().unwrap();
        if r.next.is_some() || r.old.is_some() || !r.play.plain() || r.pace != (1.0, 0.0) || r.fine != 1.0 {
            return None;
        }
        r.turns += 1;
        let turn = r.turns;
        r.next = Some(Next { sound, turn, play, ended: false, plan, fits: None, own: None });
        Some(turn)
    }

    /// It doesn't come in after all. False when it has already.
    pub fn uncue(&self, turn: u64) -> bool {
        let mut r = self.shared.ring.lock().unwrap();
        let next = r.next.take_if(|n| n.turn == turn);
        let no = r.turn != turn;
        drop(r);
        self.shared.room.notify_all();
        drop(next);
        no
    }

    /// The newest song goes on at the speed that was chosen, also when it came in beat on beat a moment ago.
    pub fn steady(&self) {
        let mut r = self.shared.ring.lock().unwrap();
        let speed = r.pace.0 * r.fine;
        if r.play.glide.take().is_some() {
            r.play.stretch.set_speed(speed);
        }
    }

    /// Something speaks against it, so the ordinary fade should come.
    pub fn misfit(&self) -> bool {
        self.shared.ring.lock().unwrap().next.as_ref().is_some_and(|n| n.fits == Some(false))
    }

    /// The song that is heard, or the newer of two.
    pub fn turn(&self) -> u64 {
        self.shared.ring.lock().unwrap().turn
    }

    /// Look at the sound of both songs shortly before the change. It has its own thread, as neither the screen nor the speakers may wait for it.
    pub fn look(&self, turn: u64) {
        let s = self.shared.clone();
        let _ = std::thread::Builder::new().name("beats".into()).stack_size(128 << 10).spawn(move || {
            while let Some(wait) = judge(&s, turn) {
                std::thread::sleep(wait);
            }
        });
    }

    #[cfg(test)]
    pub fn judge(&self, turn: u64) -> Option<Duration> {
        judge(&self.shared, turn)
    }

    #[cfg(test)]
    pub fn fits(&self) -> Option<bool> {
        self.shared.ring.lock().unwrap().next.as_ref().and_then(|n| n.fits)
    }

    /// As if the sound had been looked at and were right.
    #[cfg(test)]
    pub fn agree(&self) {
        self.shared.ring.lock().unwrap().next.as_mut().unwrap().fits = Some(true);
    }

    /// Samples that this song can take without waiting. None when it isn't wanted.
    #[cfg(test)]
    pub fn room(&self, turn: u64) -> Option<usize> {
        self.shared.ring.lock().unwrap().of(turn).map(|s| HOLD - s.len().min(HOLD))
    }

    /// The speed of the newest song.
    #[cfg(test)]
    pub fn speed(&self) -> f64 {
        self.shared.ring.lock().unwrap().play.stretch.speed()
    }

    /// The gain of the newest song, in dB.
    #[cfg(test)]
    pub fn gain(&self) -> f32 {
        self.shared.ring.lock().unwrap().play.even.now()
    }

    /// Start or end a part that is repeated, or let it go. Gives the second to jump to when its sound isn't here.
    pub fn mark(&self, m: Mark) -> Option<f64> {
        let mut r = self.shared.ring.lock().unwrap();
        let waste = (r.gone.take(), r.play.sweep());
        let (n, mine) = r.play.parts();
        let n = n + r.old.as_ref().map_or(0, |o| o.play.parts().0);
        drop(r);
        drop(waste);
        // Never more than two parts: one that was let go and is played to its end, and this one. A third isn't kept and has to jump.
        let needed = match m {
            Mark::Start => n - usize::from(mine) < 2,
            Mark::End => !mine && n < 2,
            Mark::Off => false,
        };
        let room = if needed { Vec::with_capacity(KEPT) } else { Vec::new() };
        let mut r = self.shared.ring.lock().unwrap();
        let ring = &mut *r;
        let (to, gone) = ring.play.mark(m, &mut ring.sound, room);
        drop(r);
        drop(gone);
        to.map(second)
    }

    /// A part that was marked before, also without its end. Gives the second to jump to when the song is past it.
    pub fn set_part(&self, from: f64, to: Option<f64>) -> Option<f64> {
        let (from, to) = (frame(from), to.map(frame));
        let long = to.map_or(0, |to| to.saturating_sub(from) as usize);
        let room = Vec::with_capacity(if long <= KEPT { long } else { 0 });
        let mut r = self.shared.ring.lock().unwrap();
        let (at, gone) = r.play.set_part(from, to, room);
        drop(r);
        drop(gone);
        at.map(second)
    }

    /// The part that is repeated, in seconds.
    pub fn part(&self) -> Option<(f64, Option<f64>)> {
        self.shared.ring.lock().unwrap().play.part().map(|p| (second(p.0), p.1.map(second)))
    }

    /// Seconds until a part starts again that has to jump for it: then `tidy` should be called.
    pub fn until_again(&self) -> Option<f64> {
        if self.paused() || self.shared.desk.on() { None } else { self.shared.ring.lock().unwrap().play.until_again() }
    }

    /// Bytes that the sound of parts takes.
    #[cfg(test)]
    fn bytes(&self) -> usize {
        let r = self.shared.ring.lock().unwrap();
        r.play.bytes() + [&r.old, &r.gone].into_iter().flatten().map(|o| o.play.bytes()).sum::<usize>()
    }

    /// Now and then: throw away what the sound's thread has left. Gives the second to jump to when a long part starts again.
    pub fn tidy(&self) -> Option<f64> {
        let mut r = self.shared.ring.lock().unwrap();
        let waste = (r.gone.take(), r.play.sweep());
        let to = r.play.again().map(second);
        drop(r);
        drop(waste);
        to
    }

    /// Sound that comes from memory is heard: it goes on even when the song breaks off.
    pub fn repeats(&self) -> bool {
        self.shared.ring.lock().unwrap().play.repeats()
    }

    pub fn set_paused(&self, p: bool) {
        self.shared.paused.store(p, Relaxed);
    }
    pub fn paused(&self) -> bool {
        self.shared.paused.load(Relaxed)
    }
    pub fn set_volume(&self, percent: u16) {
        self.chain(|c| c.0 = percent);
        self.shared.volume.store(percent, Relaxed);
    }
    pub fn set_equalizer(&self, eq: &Equalizer) {
        self.chain(|c| c.1 = eq.clone());
        *self.shared.eq.lock().unwrap() = Some(eq.clone());
    }

    pub fn set_surround(&self, v: &Surround) {
        self.chain(|c| c.2 = v.kind != crate::spatial::Kind::Off);
        *self.shared.surround.lock().unwrap() = Some(v.clone());
    }

    pub fn set_karaoke(&self, k: karaoke::Settings) {
        self.shared.karaoke.store(if k.on { k.strength.min(100) + 1 } else { 0 }, Relaxed);
    }

    /// What karaoke measured about the song that plays now.
    pub fn karaoke_found(&self) -> karaoke::Found {
        let f = self.shared.found.load(Relaxed);
        if f >> 3 == self.shared.ring.lock().unwrap().song { karaoke::Found::of(f) } else { karaoke::Found::Nothing }
    }

    pub fn set_hearing(&mut self, c: Option<Curves>) {
        self.ears = c;
        *self.shared.ears.lock().unwrap() = Some(c);
    }

    pub fn desk(&self) -> Arc<Desk> {
        self.shared.desk.clone()
    }

    /// What the device would get, without one.
    #[cfg(test)]
    pub fn pull(&self, dsp: &mut Dsp, tone: &mut Tone, out: &mut [f32]) {
        fill(&self.shared, dsp, out);
        tone.mix(&self.shared.desk, full(&self.shared, dsp), out);
    }

    pub fn surround_clock(&self) -> f32 {
        f32::from_bits(self.shared.clock.load(Relaxed))
    }

    /// Seconds into the song, as far as it has left `Dsp`.
    pub fn position(&self) -> f64 {
        // Karaoke and the limiter hold some of it back. That was taken at the speed of the song.
        let inside = self.shared.inside.load(Relaxed) as usize;
        let r = self.shared.ring.lock().unwrap();
        // After its end, the last moment counts as heard: the whole length is shown.
        let over = r.ended && r.sound.is_empty() && r.play.dry();
        let from = f64::from_bits(self.shared.from.load(Relaxed));
        // A repeated part can lie before the place where the song was entered.
        let gone = r.play.place(if over { 0 } else { inside }).wrapping_sub(frame(from)) as i64;
        from + gone as f64 / RATE as f64
    }

    /// Seconds into the song that come out of the speakers now. `position` is ahead of that by what the device has taken.
    pub fn heard_place(&self) -> f64 {
        let on_its_way = if self.paused() { 0 } else { self.shared.late.load(Relaxed) };
        self.position() - on_its_way as f64 / 1e6
    }
    /// The song before is still heard.
    pub fn fading(&self) -> bool {
        self.shared.ring.lock().unwrap().old.is_some()
    }
    /// True once the last sound of the song has played.
    pub fn finished(&self) -> bool {
        let r = self.shared.ring.lock().unwrap();
        r.ended && r.sound.is_empty() && r.play.dry()
    }
    /// Seconds of sound that are left, when all of the song is here.
    pub fn left(&self) -> Option<f32> {
        let r = self.shared.ring.lock().unwrap();
        if r.ended { r.play.left(r.sound.len() / 2) } else { None }
    }
    /// Nothing left to play although the song isn't over.
    pub fn starved(&self) -> bool {
        let r = self.shared.ring.lock().unwrap();
        !r.ended && r.sound.is_empty() && r.play.dry()
    }
    /// The speakers are open, though they may be the wrong ones by now.
    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }
    pub fn plays_on(&self, id: &str) -> bool {
        self.device.as_deref() == Some(id)
    }
    pub fn close(&mut self) {
        (self.stream, self.device) = (None, None);
        self.shared.broken.store(false, Relaxed);
    }
    /// Silence, in which the song doesn't go on.
    pub fn set_hold(&self, on: bool) {
        self.shared.hold.store(on, Relaxed);
    }
    pub fn held(&self) -> bool {
        self.shared.hold.load(Relaxed)
    }
    /// As if it played on this one, without opening it.
    #[cfg(test)]
    pub fn pretend(&mut self, id: &str) {
        self.device = Some(id.into());
    }
    /// As when Windows took the device away.
    #[cfg(test)]
    pub fn break_off(&self) {
        self.shared.broken.store(true, Relaxed);
    }
    pub fn broken(&self) -> bool {
        self.shared.broken.load(Relaxed)
    }

    /// The sound that is heard now in the middle, oldest sample first.
    pub fn heard(&self, out: &mut [f32; FFT]) {
        self.heard_at(Instant::now(), out);
    }
    fn heard_at(&self, now: Instant, out: &mut [f32; FFT]) {
        let h = self.shared.heard.lock().unwrap();
        let secs = now.saturating_duration_since(h.when).as_secs_f64() - h.when.saturating_duration_since(now).as_secs_f64();
        let middle = h.from as i64 + (secs * RATE as f64) as i64;
        // The device may not have taken what comes after it yet; then the newest there is.
        let end = (middle + FFT as i64 / 2).clamp(h.at as i64 - (BACK - FFT) as i64, h.at as i64) as usize;
        for (i, o) in out.iter_mut().enumerate() {
            *o = h.last[(end - FFT + i) % BACK];
        }
    }
}

/// The frame that holds this second.
fn frame(secs: f64) -> u64 {
    (secs.max(0.0) * RATE as f64) as u64
}

/// The middle of this frame, so that it is found again when seconds are cut to frames.
fn second(frame: u64) -> f64 {
    (frame as f64 + 0.5) / RATE as f64
}

/// How loud the loudest music would be now; 0 when it is paused or muted.
fn full(s: &Shared, dsp: &Dsp) -> f32 {
    if s.paused.load(Relaxed) { 0.0 } else { (s.volume.load(Relaxed).min(crate::dsp::MAX_VOLUME) as f32 / 100.0).powi(3) * dsp.ears.level() }
}

/// Whether the hits of the next song are where they were planned. Its first two seconds are here long before the change, so when they aren't,
/// the ordinary fade still has all of its time. None when nobody asks any more.
fn judge_next(s: &Shared, turn: u64) -> Option<()> {
    const PIECE: usize = mix::BLOCK * 32;
    let (there, (b, each)) = s.ring.lock().unwrap().next.as_ref().filter(|n| n.turn == turn).map(|n| (n.sound.len() / 2, n.plan.beats[1]))?;
    let (mut new, mut piece) = (Hits::default(), Vec::with_capacity(PIECE * 2));
    for at in (0..there.saturating_sub(PIECE)).step_by(PIECE) {
        piece.clear();
        let r = s.ring.lock().unwrap();
        piece.extend(r.next.as_ref().filter(|n| n.turn == turn)?.sound.range(at * 2..(at + PIECE) * 2));
        drop(r);
        new.add(&piece);
    }
    let own = new.beside(b, each).zip(new.stretch(each));
    let mut r = s.ring.lock().unwrap();
    let n = r.next.as_mut().filter(|n| n.turn == turn && n.fits.is_none())?;
    n.own = own;
    if own.is_none() {
        n.fits = Some(false);
        return None;
    }
    Some(())
}

/// Whether the hits of the playing song and of the next one are where they were planned, and if so, the last correction. Returns how long to wait
/// before asking again; None when that is settled.
fn judge(s: &Shared, turn: u64) -> Option<Duration> {
    /// The sound of the playing song is looked at from about half a second before the change up to where its buffer ends.
    const EARLY: i64 = RATE as i64 * 45 / 100;
    const AFTER: u64 = RATE as u64 * 13 / 10;
    /// The speakers take some while it is copied, a piece at a time: they never wait for more than one.
    const PIECE: usize = mix::BLOCK * 32;
    const MARGIN: u64 = RATE as u64 / 20;
    let asks = s.ring.lock().unwrap().next.as_ref().filter(|n| n.turn == turn && n.fits.is_none()).map(|n| n.own.is_none() && (n.ended || n.sound.len() / 2 >= HOLD / 2 - RATE as usize / 4))?;
    if asks {
        judge_next(s, turn)?;
    }
    let (plan, first, last, own) = {
        let mut r = s.ring.lock().unwrap();
        let (place, first, here, ended) = (r.play.place(0) as i64, r.play.next_frame(), r.sound.len() as u64 / 2, r.ended);
        let n = r.next.as_mut().filter(|n| n.turn == turn && n.fits.is_none())?;
        let gap = n.plan.start as i64 - place;
        if gap > EARLY + RATE as i64 / 50 {
            return Some(Duration::from_secs_f64(((gap - EARLY) as f64 / RATE as f64).min(if n.own.is_some() { 0.5 } else { 0.1 })));
        }
        let last = first + here;
        if ended && last <= n.plan.start {
            // It is over before the change. The next one follows then, without a fade and without a gap.
            return None;
        }
        // It ends much earlier than it should, so its beats may be others than were planned for. Unless an ordinary fade is asked for
        // before, the next song follows at its end.
        if ended && last < n.plan.start + n.plan.len as u64 / 2 {
            n.plan.start = u64::MAX / 4;
            return None;
        }
        if gap < RATE as i64 / 10 {
            n.fits = Some(false);
            return None;
        }
        let Some(own) = n.own.filter(|_| last >= n.plan.start + AFTER || ended) else { return Some(Duration::from_millis(20)) };
        (n.plan, first + MARGIN, last, own)
    };
    let (mut old, mut piece) = (Hits::default(), Vec::with_capacity(PIECE * 2));
    let mut whole = true;
    for at in (first..last.saturating_sub(PIECE as u64)).step_by(PIECE) {
        piece.clear();
        let r = s.ring.lock().unwrap();
        let from = (at as i64 - r.play.next_frame() as i64) * 2;
        if r.next.as_ref().is_none_or(|n| n.turn != turn) {
            return None;
        }
        if from < 0 || from as usize + PIECE * 2 > r.sound.len() {
            whole = false;
            break;
        }
        piece.extend(r.sound.range(from as usize..from as usize + PIECE * 2));
        drop(r);
        old.add(&piece);
    }
    let (at, every) = plan.beats[0];
    let from = first as f64 / RATE as f64;
    let off = || {
        let found = (old.beside((at - from).rem_euclid(every), every)?, own.0);
        mix::together(old.stretch(every)?, own.1, plan.len as f64 / RATE as f64).then_some(found)
    };
    let off = if whole { off() } else { None };
    let mut r = s.ring.lock().unwrap();
    let place = r.play.place(0);
    let n = r.next.as_mut().filter(|n| n.turn == turn && n.fits.is_none())?;
    let move_by = off.map(|(a, b)| ((a - b / plan.speed) * RATE as f64).round() as i64);
    let start = plan.start.saturating_add_signed(move_by.unwrap_or(0));
    n.fits = Some(move_by.is_some() && start > place + RATE as u64 / 50);
    n.plan.start = start;
    None
}

/// The next sound of the song that is heard, and of the one that fades out.
fn both(r: &mut Ring, out: &mut [f32]) {
    r.play.run(&mut r.sound, out);
    let Some(o) = &mut r.old else { return };
    let mut last = [0.0; 512];
    for out in out.chunks_mut(last.len()) {
        let last = &mut last[..out.len()];
        o.play.run(&mut o.sound, last);
        for (f, x) in out.as_chunks_mut::<2>().0.iter_mut().zip(last.as_chunks::<2>().0) {
            let ((new, old), at) = (o.levels(), o.at as usize * 2);
            *f = match &mut o.hand {
                Some(h) => mix::level(*f, new, h.levels(o.at, (new, old)).0, &mut h.new),
                None => [f[0] * new, f[1] * new],
            };
            let x = o.part(*x, (new, old));
            f[0] = f[0] + x[0] + o.under.get(at).unwrap_or(&0.0);
            f[1] = f[1] + x[1] + o.under.get(at + 1).unwrap_or(&0.0);
            o.at += 1;
        }
    }
    if o.at >= o.of {
        r.gone = r.old.take();
    }
}

fn fill(s: &Shared, dsp: &mut Dsp, out: &mut [f32]) {
    let now = Instant::now();
    if let Some(eq) = s.eq.try_lock().ok().and_then(|mut e| e.take()) {
        dsp.set_equalizer(&eq);
    }
    if let Some(v) = s.surround.try_lock().ok().and_then(|mut v| v.take()) {
        dsp.set_surround(&v);
    }
    if let Some(c) = s.ears.try_lock().ok().and_then(|mut c| c.take()) {
        dsp.ears.set(c);
    }
    s.clock.store(dsp.clock().to_bits(), Relaxed);
    let k = s.karaoke.load(Relaxed);
    dsp.set_karaoke(karaoke::Settings { on: k > 0, strength: k.saturating_sub(1) });
    dsp.set_volume(s.volume.load(Relaxed));
    // Windows moves the sound to the next output by itself, before anybody here knows which one that is: until then it is silent.
    let lost = s.broken.load(Relaxed) || s.hold.load(Relaxed);
    if !s.paused.load(Relaxed) && !s.desk.on() && !lost {
        let mut ring = s.ring.lock().unwrap();
        let r = &mut *ring;
        let change = r.until(out.len() / 2);
        let (one, two) = out.split_at_mut(change.map_or(out.len(), |c| c.0 * 2));
        both(r, one);
        if let Some((_, over)) = change {
            r.come_in(over);
            s.from.store(0f64.to_bits(), Relaxed);
            both(r, two);
        }
        dsp.karaoke.song(r.song, r.old.is_some());
        drop(ring);
        s.room.notify_all();
    } else {
        out.fill(0.0);
    }
    match s.heard.try_lock() {
        Ok(mut h) => {
            // The limiter holds the sound back a little more.
            (h.from, h.when) = (h.at, now + Duration::from_micros(s.late.load(Relaxed) as u64) + Duration::from_secs_f64(dsp.rest() as f64 / RATE as f64));
            dsp.process(out, |x| {
                let at = h.at as usize % BACK;
                h.last[at] = x;
                h.at += 1;
            })
        }
        Err(_) => dsp.process(out, |_| {}),
    }
    s.inside.store(dsp.delay() as u32, Relaxed);
    s.found.store(dsp.karaoke.number() << 3 | dsp.karaoke.found() as u64, Relaxed);
}

/// Turn decoded sound of any rate or channel count into stereo at RATE. Keeps its place between calls.
pub struct Fit {
    step: f64,
    at: f64,
    last: [[f32; 2]; 4],
    primed: bool,
}

impl Fit {
    pub fn new(rate: u32) -> Fit {
        Fit { step: rate as f64 / RATE as f64, at: 0.0, last: [[0.0; 2]; 4], primed: false }
    }
    pub fn run(&mut self, sound: &[f32], channels: usize, out: &mut Vec<f32>) {
        out.clear();
        for f in sound.chunks_exact(channels.max(1)) {
            let s = match channels {
                0 | 1 => [f[0], f[0]],
                2 => [f[0], f[1]],
                // centre and surrounds fold into both sides
                _ => {
                    let rest: f32 = f[2..].iter().sum::<f32>() * 0.5;
                    [f[0] * 0.7 + rest * 0.4, f[1] * 0.7 + rest * 0.4]
                }
            };
            if self.step == 1.0 {
                out.extend(s);
                continue;
            }
            if !self.primed {
                self.last = [s; 4];
                self.primed = true;
            }
            self.last.rotate_left(1);
            self.last[3] = s;
            while self.at < 1.0 {
                let t = self.at as f32;
                for c in 0..2 {
                    let [a, b, d, e] = [0, 1, 2, 3].map(|i| self.last[i][c]);
                    out.push(b + 0.5 * t * (d - a + t * (2.0 * a - 5.0 * b + 4.0 * d - e + t * (3.0 * (b - d) + e - a))));
                }
                self.at += self.step;
            }
            self.at -= 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frames of the song that the device has taken.
    fn played(o: &Output) -> u64 {
        o.shared.ring.lock().unwrap().play.place(0) - frame(f64::from_bits(o.shared.from.load(Relaxed)))
    }

    /// What the screen could have to wait for, on this PC: cargo test -- --ignored --nocapture live_waits
    #[test]
    #[ignore]
    fn live_waits() {
        use std::time::{Duration, Instant};
        let show = |what: &str, n: usize, f: &mut dyn FnMut()| {
            let mut v: Vec<f64> = (0..n).map(|_| { let t = Instant::now(); f(); let d = t.elapsed().as_secs_f64() * 1000.0; std::thread::sleep(Duration::from_millis(120)); d }).collect();
            v.sort_by(f64::total_cmp);
            println!("{what}: middle {:.1} ms, longest {:.1} ms", v[n / 2], v[n - 1]);
        };
        show("asking for the speakers", 40, &mut || { let _ = Output::default_device(); });
        show("saving the place", 40, &mut || { let _ = crate::store::save("waits.json", &vec![1u32; 4000]); });
        show("memory figure", 10, &mut || { crate::win::memory_mb(); });
        show("giving memory back", 10, &mut crate::win::trim);
    }

    #[test]
    fn sound_of_an_older_song_is_refused() {
        let o = Output::new();
        let f = o.feed();
        let a = o.start(0.0);
        assert!(f.push(a, &[0.1; 100]));
        let b = o.start(30.0);
        assert!(!f.push(a, &[0.1; 100]));
        assert!(f.push(b, &[0.1; 100]));
        assert_eq!(o.position(), 30.0);
        f.end(a);
        assert!(!o.finished());
    }

    #[test]
    fn each_song_gets_the_loudness_of_its_own_sound() {
        let song = |id: &str| crate::model::Track { service: crate::model::Service::YouTube, id: id.into(), title: "".into(), artist: "".into(), secs: 2, cover: None };
        let (o, a, b) = (Output::new(), song("a"), song("b"));
        let (f, e) = (o.feed(), o.energy());
        let one = o.start(0.0);
        e.begin(one, &a, 0.0, 0);
        assert!(f.push(one, &[0.5; RATE as usize]));
        let two = o.start_over(0.0, 5.0);
        e.begin(two, &b, 0.0, 0);
        // Both decode at once while the first fades out.
        assert!(f.push(two, &[0.02; RATE as usize]) && f.push(one, &[0.5; RATE as usize / 2]));
        let (a, b) = (e.steps(Some(&a)), e.steps(Some(&b)));
        assert!(a[..40].iter().all(|v| *v == a[0]) && b[..28].iter().all(|v| *v == b[0]) && a[0] > b[0] && b[0] > 0, "{a:?} {b:?}");
        assert!(a[50] == 0 && b[35] == 0);
    }

    #[test]
    fn one_song_fades_into_the_next() {
        let o = Output::new();
        let f = o.feed();
        o.set_volume(100);
        let a = o.start(0.0);
        assert!(f.push(a, &[0.5; 2000]));
        let b = o.start_over(0.0, 1000.0 / RATE as f32);
        // The old song goes on decoding while it fades.
        assert!(f.push(a, &[0.5; 200]) && f.push(b, &[-0.5; 4000]) && o.fading());
        let mut d = Dsp::new(RATE);
        let (mut all, mut out) = (Vec::new(), [0.0; 200]);
        for _ in 0..14 {
            fill(&o.shared, &mut d, &mut out);
            all.extend(out);
        }
        all.drain(..d.delay() * 2);
        assert!(all[0] > 0.49 && (all[1000]).abs() < 0.01 && (all[2100] + 0.5).abs() < 1e-3, "{} {} {}", all[0], all[1000], all[2100]);
        assert!(all.windows(3).all(|w| (w[2] - w[0]).abs() < 0.01), "a click");
        assert!(!o.fading() && !f.push(a, &[0.5; 2]) && !f.current(a));
        assert_eq!(played(&o), 1400);
        // A jump ends a fade at once.
        let c = o.start_over(0.0, 5.0);
        assert!(f.current(b));
        o.start(9.0);
        assert!(!f.current(b) && !f.current(c) && !o.fading());
    }

    #[test]
    fn a_short_fade_uses_only_the_sound_that_is_here() {
        let o = Output::new();
        let f = o.feed();
        let a = o.start(0.0);
        assert!(f.push(a, &[0.5; 2000]));
        let b = o.start_short(0.0, 2.0);
        // The old song takes no more sound, so its player is free for the new one.
        assert!(o.fading() && !f.push(a, &[0.5; 2]) && f.push(b, &[0.1; 4000]));
        assert_eq!(o.shared.ring.lock().unwrap().old.as_ref().map(|x| x.of), Some(1000));
        // With nothing here, it starts at once.
        o.start(0.0);
        o.start_short(0.0, 2.0);
        assert!(!o.fading());
    }

    #[test]
    fn switching_again_during_a_fade_makes_no_jump() {
        let o = Output::new();
        let f = o.feed();
        o.set_volume(100);
        let a = o.start(0.0);
        assert!(f.push(a, &[0.4; 40_000]));
        let b = o.start_over(0.0, 0.2);
        assert!(f.push(b, &[0.2; 40_000]));
        let mut d = Dsp::new(RATE);
        let (mut all, mut out) = (Vec::new(), [0.0; 200]);
        let mut run = |n: usize, all: &mut Vec<f32>| (0..n).for_each(|_| { fill(&o.shared, &mut d, &mut out); all.extend(out); });
        run(30, &mut all);
        let c = o.start_over(0.0, 0.2);
        assert!(f.push(c, &[-0.3; 40_000]));
        run(60, &mut all);
        let most = all.windows(3).skip(2000).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
        assert!(most < 0.01, "a jump of {most}");
    }

    #[test]
    fn a_waiting_decoder_is_released_when_the_song_changes() {
        let o = Output::new();
        let f = o.feed();
        let a = o.start(0.0);
        let t = std::thread::spawn(move || f.push(a, &vec![0.0; HOLD * 2]));
        std::thread::sleep(Duration::from_millis(50));
        o.start(0.0);
        assert!(!t.join().unwrap());
    }

    #[test]
    fn device_side_plays_counts_and_finishes() {
        let o = Output::new();
        let f = o.feed();
        let a = o.start(0.0);
        f.push(a, &[0.5; 8]);
        f.end(a);
        o.set_volume(100);
        let mut d = Dsp::new(RATE);
        // The limiter's few milliseconds first.
        let late = d.delay() * 2;
        let mut out = vec![9.0; late + 12];
        fill(&o.shared, &mut d, &mut out);
        let out = &mut out[late..];
        assert!((out[7] - 0.5).abs() < 1e-3 && out[8] == 0.0);
        assert!(o.finished());
        assert_eq!(played(&o), 4);
        o.set_paused(true);
        let b = o.start(0.0);
        f.push(b, &[0.5; 8]);
        fill(&o.shared, &mut d, out);
        assert_eq!(out, [0.0; 12]);
    }

    /// Everything `fill` makes of it, without the limiter's delay.
    fn play(o: &Output, d: &mut Dsp, secs: f32) -> Vec<f32> {
        let mut all = vec![0.0; (secs * RATE as f32) as usize / 441 * 882];
        all.chunks_mut(882).for_each(|out| fill(&o.shared, d, out));
        all
    }
    fn tone(hz: f32, secs: f32, level: f32) -> Vec<f32> {
        (0..(secs * RATE as f32) as usize).flat_map(|i| [(i as f32 * hz / RATE as f32 * std::f32::consts::TAU).sin() * level; 2]).collect()
    }

    #[test]
    fn a_slow_song_ends_and_counts_by_its_own_time() {
        for speed in [0.5, 0.75, 1.25, 1.5] {
            let o = Output::new();
            let f = o.feed();
            o.set_pace(speed, 0.0);
            let a = o.start(30.0);
            assert!(f.push(a, &tone(300.0, 1.5, 0.5)));
            f.end(a);
            let mut d = Dsp::new(RATE);
            let want = 1.5 / speed as f32;
            assert!((o.left().unwrap() - want).abs() < 0.001);
            play(&o, &mut d, want / 2.0);
            assert!((o.position() - 30.75).abs() < 0.02 && (o.left().unwrap() - want / 2.0).abs() < 0.03, "{speed}: {} {:?}", o.position(), o.left());
            play(&o, &mut d, want / 2.0 - 0.1);
            assert!(!o.finished(), "{speed}");
            play(&o, &mut d, 0.2);
            assert!(o.finished() && (o.position() - 31.5).abs() < 1e-3, "{speed}: {}", o.position());
        }
    }

    #[test]
    fn songs_fade_into_each_other_at_any_speed() {
        for (speed, half) in [(0.5, 0.0), (1.5, 0.0), (1.0, 4.0)] {
            let o = Output::new();
            let f = o.feed();
            o.set_volume(100);
            o.set_pace(speed, half);
            let a = o.start(0.0);
            assert!(f.push(a, &tone(200.0, 1.9, 0.4)));
            let mut d = Dsp::new(RATE);
            let mut all = play(&o, &mut d, 0.3);
            let b = o.start_over(0.0, 0.3);
            assert!(f.push(b, &tone(200.0, 1.9, 0.4)));
            assert!(o.position() == 0.0);
            all.extend(play(&o, &mut d, 0.15));
            // Another choice in the middle of it.
            let c = o.start_over(0.0, 0.3);
            assert!(f.push(c, &tone(200.0, 1.9, 0.4)));
            all.extend(play(&o, &mut d, 0.29));
            assert!(o.fading());
            all.extend(play(&o, &mut d, 0.1));
            assert!(!o.fading() && (o.position() - 0.38 * speed).abs() < 0.02, "the fade lasts as long as at the usual speed");
            let most = all.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
            assert!(most < 0.03, "{speed}: a jump of {most}");
            assert!(o.tidy().is_none() && o.shared.ring.lock().unwrap().gone.is_none());
        }
    }

    #[test]
    fn a_repeated_part_through_the_speakers() {
        let o = Output::new();
        let f = o.feed();
        o.set_volume(100);
        let a = o.start(10.0);
        let all = tone(200.0, 1.0, 0.5);
        assert!(f.push(a, &all));
        f.end(a);
        let mut d = Dsp::new(RATE);
        play(&o, &mut d, 0.2);
        assert_eq!(o.mark(Mark::Start), None);
        play(&o, &mut d, 0.4);
        assert_eq!(o.mark(Mark::End), None);
        let (from, to) = o.part().unwrap();
        assert!((from - 10.2).abs() < 1e-3 && (to.unwrap() - 10.6).abs() < 1e-3);
        // All of the song is here, but it doesn't end.
        play(&o, &mut d, 3.1);
        assert!(!o.finished() && !o.starved() && o.left().is_none() && (o.position() - 10.5).abs() < 0.01, "{}", o.position());
        // A jump before the place where the song was entered last.
        let b = o.jump(10.3);
        assert!(f.push(b, &all[13230 * 2..]));
        assert!(!f.push(a, &all) && o.part().is_some());
        play(&o, &mut d, 0.4);
        assert!((o.position() - 10.3).abs() < 0.01, "{}", o.position());
        play(&o, &mut d, 0.35);
        assert!((o.position() - 10.25).abs() < 0.01, "before the place of the jump: {}", o.position());
        o.mark(Mark::Off);
        f.end(b);
        play(&o, &mut d, 0.7);
        assert!(!o.finished());
        play(&o, &mut d, 0.1);
        assert!(o.finished() && o.part().is_none());
        // The next song knows nothing of it.
        o.mark(Mark::Start);
        o.start(0.0);
        assert!(o.part().is_none());
    }

    #[test]
    fn parts_take_little_memory() {
        let most = 2 * 45 * RATE as usize * 4;
        let (o, mut d) = (Output::new(), Dsp::new(RATE));
        let f = o.feed();
        let a = o.start(0.0);
        assert!(f.push(a, &tone(200.0, 1.9, 0.5)));
        play(&o, &mut d, 0.1);
        o.mark(Mark::Start);
        assert!(o.bytes() > 0 && o.bytes() <= most / 2, "a start without an end: {}", o.bytes());
        play(&o, &mut d, 0.3);
        o.mark(Mark::End);
        // Let go, and at once again.
        let mut widest = 0;
        for m in [Mark::Off, Mark::Start, Mark::End, Mark::Off, Mark::Start, Mark::Off, Mark::Start] {
            if let Some(at) = o.mark(m) {
                let b = o.jump(at);
                assert!(f.push(b, &tone(200.0, 1.0, 0.5)));
            }
            play(&o, &mut d, 0.02);
            widest = widest.max(o.bytes());
        }
        // A part of this song fades out with it, and the next song gets its own at once.
        for _ in 0..3 {
            let b = o.start_over(0.0, 1.5);
            assert!(f.push(b, &tone(200.0, 1.9, 0.5)));
            play(&o, &mut d, 0.05);
            for m in [Mark::Start, Mark::End, Mark::Off, Mark::Start] {
                if let Some(at) = o.mark(m) {
                    o.jump(at);
                }
                play(&o, &mut d, 0.1);
                widest = widest.max(o.bytes());
            }
        }
        assert!(widest <= most, "{widest} bytes, not {most}");
    }

    /// It is kept once it was heard from its start, and then it starts again without a gap.
    #[test]
    fn a_part_that_was_marked_before_comes_back() {
        for (at, past) in [(10.0, false), (10.3, false), (10.9, true)] {
            let (o, mut d) = (Output::new(), Dsp::new(RATE));
            let f = o.feed();
            let all = tone(200.0, 1.9, 0.5);
            let sound = |at: f64| &all[((at - 10.0) * RATE as f64) as usize * 2..];
            let a = o.start(at);
            assert!(f.push(a, sound(at)));
            let to = o.set_part(10.2, Some(10.6));
            assert_eq!(to.is_some(), past);
            if let Some(to) = to {
                assert!((to - 10.2).abs() < 1e-3);
                assert!(f.push(o.jump(to), sound(to)));
            }
            let mut jumps = 0;
            for _ in 0..30 {
                play(&o, &mut d, 0.1);
                if let Some(to) = o.tidy() {
                    jumps += 1;
                    assert!(f.push(o.jump(to), sound(to)));
                }
                assert!(o.position() < 10.601, "{}", o.position());
            }
            assert_eq!((jumps, o.repeats()), (usize::from(at == 10.3), true), "{at}");
            let (from, to) = o.part().unwrap();
            assert!((from - 10.2).abs() < 1e-3 && (to.unwrap() - 10.6).abs() < 1e-3);
        }
        // Only its start was marked.
        let (o, mut d) = (Output::new(), Dsp::new(RATE));
        let a = o.start(10.3);
        assert!(o.feed().push(a, &tone(200.0, 1.0, 0.5)));
        assert_eq!(o.set_part(10.2, None), None);
        play(&o, &mut d, 0.3);
        assert!(o.mark(Mark::End).is_some_and(|to| (to - 10.2).abs() < 1e-3));
    }

    /// A guest whose speakers are beside the room comes near without a jump, and then plays the song as it is.
    #[test]
    fn a_gap_to_the_room_closes_in_the_speakers() {
        use crate::together::{Keeper, Move};
        for gap in [0.2, -0.2] {
            let (o, mut d, mut k) = (Output::new(), Dsp::new(RATE), Keeper::default());
            let (f, all) = (o.feed(), tone(200.0, 0.5, 0.4));
            let a = o.start(30.0);
            o.shared.late.store(60_000, Relaxed);
            let (mut pushed, mut near) = (0.0, 0.0);
            for i in 0..3000 {
                let t = i as f64 / 100.0;
                while pushed < o.position() - 30.0 + 0.6 {
                    assert!(f.push(a, &all));
                    pushed += 0.5;
                }
                play(&o, &mut d, 0.01);
                assert_eq!(k.step(30.0 - 0.06 - gap + t, o.heard_place(), t * 1000.0), Move::Stay);
                o.set_fine(k.pace());
                let off = o.heard_place() - (30.0 - 0.06 - gap + t);
                if off.abs() > 0.05 { near = t }
            }
            let off = o.heard_place() - (30.0 - 0.06 - gap + 29.99);
            assert!(near < 9.0 && off.abs() < 0.015 && k.pace() == 1.0, "{gap}: {off} after {near} s, {}", k.pace());
        }
    }

    /// Karaoke holds the sound back, and while it does the song goes on at its own speed.
    #[test]
    fn the_place_is_right_with_karaoke_at_any_speed() {
        for (speed, half) in [(1.0, 0.0), (0.5, 0.0), (1.5, 0.0), (1.0, 5.0), (0.5, -6.0), (1.5, 6.0)] {
            let (o, mut d, mut out) = (Output::new(), Dsp::new(RATE), [0.0; 882]);
            let f = o.feed();
            o.set_karaoke(karaoke::Settings { on: true, strength: 90 });
            o.set_pace(speed, half);
            let a = o.start(30.0);
            assert!(f.push(a, &tone(300.0, 1.9, 0.4)));
            let mut last = 0.0;
            for n in 1..=100 {
                fill(&o.shared, &mut d, &mut out);
                let at = o.position();
                assert!(at >= 30.0 && at >= last - 0.03, "{speed}, {half}: {at} after {last}");
                last = at;
                if n > 20 {
                    let want = 30.0 + (n as f64 * 441.0 - d.delay() as f64) / RATE as f64 * speed;
                    assert!(d.delay() > 2048 && (at - want).abs() < 0.002, "{speed}, {half}: {at}, not {want}");
                }
            }
        }
    }

    #[test]
    fn the_place_wraps_at_the_seam_of_a_part_with_karaoke() {
        for speed in [1.0, 0.5, 1.5] {
            let (o, mut d, mut out) = (Output::new(), Dsp::new(RATE), [0.0; 882]);
            let f = o.feed();
            o.set_karaoke(karaoke::Settings { on: true, strength: 90 });
            o.set_pace(speed, 0.0);
            let a = o.start(10.0);
            assert!(f.push(a, &tone(200.0, 1.9, 0.4)));
            play(&o, &mut d, 0.3);
            assert_eq!(o.mark(Mark::Start), None);
            play(&o, &mut d, 0.5);
            assert_eq!(o.mark(Mark::End), None);
            let (from, to) = o.part().map(|(a, b)| (a, b.unwrap())).unwrap();
            let mut steps = |n: usize, from: f64| {
                let (mut last, mut seams) = (o.position(), 0);
                for _ in 0..n {
                    fill(&o.shared, &mut d, &mut out);
                    let at = o.position();
                    assert!(at > from - 1e-4 && at < to, "{speed}: {at} is not in {from} to {to}");
                    let gone = if at < last { seams += 1; at - last + to - from } else { at - last };
                    // The first step after a jump can be shorter, as what is inside is from before it.
                    assert!(gone < 0.010 * speed + 0.0005, "{speed}: {last} to {at}");
                    last = at;
                }
                seams
            };
            let seams = steps(300, from);
            assert!((3.0 * speed / (to - from) - seams as f64).abs() < 1.5, "{speed}: {seams}");
            // Into the part. At its end it goes back before the place of the jump.
            let middle = (from + to) / 2.0;
            let b = o.jump(middle);
            assert_eq!(o.position(), middle);
            assert!(f.push(b, &tone(200.0, 1.0, 0.4)));
            steps(((to - middle) / speed * 100.0) as usize - 1, middle);
            assert!(steps(300, from) >= 3);
        }
    }

    #[test]
    fn karaoke_knows_a_song_also_when_only_a_part_of_it_repeats() {
        let (o, mut d, mut out) = (Output::new(), Dsp::new(RATE), [0.0; 882]);
        let f = o.feed();
        o.set_karaoke(karaoke::Settings { on: true, strength: 100 });
        // A voice in the middle, and an instrument on each side.
        let w = |hz: f32, i: usize| (std::f32::consts::TAU * (hz * i as f32 / RATE as f32).fract()).sin() * 0.2;
        let a = o.start(0.0);
        assert!(f.push(a, &(0..RATE as usize * 19 / 10).flat_map(|i| [w(660.0, i) + w(440.0, i), w(660.0, i) + w(550.0, i)]).collect::<Vec<f32>>()));
        o.mark(Mark::Start);
        (0..100).for_each(|_| fill(&o.shared, &mut d, &mut out));
        assert_eq!(o.mark(Mark::End), None);
        let one = d.karaoke.number();
        (0..5500).for_each(|_| fill(&o.shared, &mut d, &mut out));
        assert_eq!((d.karaoke.number(), o.karaoke_found()), (one, karaoke::Found::Good));
        let (mut s, mut c, mut n) = (0.0, 0.0, 0);
        for _ in 0..20 {
            fill(&o.shared, &mut d, &mut out);
            for f in out.chunks(2) {
                let p = std::f32::consts::TAU * (660.0 * n as f32 / RATE as f32).fract();
                (s, c, n) = (s + f[0] * p.sin(), c + f[0] * p.cos(), n + 1);
            }
        }
        assert!((s * s + c * c).sqrt() * 2.0 / (n as f32) < 0.03, "the voice is back");
    }

    #[test]
    fn a_fine_speed_comes_back_to_exactly_the_same_sound() {
        let (o, mut d) = (Output::new(), Dsp::new(RATE));
        let f = o.feed();
        o.set_volume(100);
        let all = tone(200.0, 1.9, 0.4);
        let a = o.start(0.0);
        assert!(f.push(a, &all));
        o.set_fine(1.02);
        play(&o, &mut d, 0.5);
        assert!((o.position() - 0.51).abs() < 0.01, "{}", o.position());
        o.set_fine(1.0);
        play(&o, &mut d, 0.3);
        let mut raw = [0.0; 882];
        let mut r = o.shared.ring.lock().unwrap();
        let at = r.play.place(0) as usize * 2;
        let r = &mut *r;
        r.play.run(&mut r.sound, &mut raw);
        assert!(raw[..] == all[at..at + 882]);
    }

    #[test]
    fn each_song_of_a_fade_has_its_own_speed() {
        let (o, mut d) = (Output::new(), Dsp::new(RATE));
        let f = o.feed();
        let a = o.start(0.0);
        assert!(f.push(a, &tone(200.0, 1.9, 0.4)));
        play(&o, &mut d, 0.1);
        let b = o.start_over(0.0, 1.0);
        assert!(f.push(b, &tone(200.0, 1.9, 0.4)));
        {
            let mut r = o.shared.ring.lock().unwrap();
            r.old.as_mut().unwrap().play.stretch.set_speed(1.06);
            r.play.stretch.set_speed(0.94);
        }
        play(&o, &mut d, 0.5);
        let r = o.shared.ring.lock().unwrap();
        let (old, new) = (r.old.as_ref().unwrap().play.place(0) as f64 / RATE as f64, r.play.place(0) as f64 / RATE as f64);
        assert!((old - 0.1 - 0.53).abs() < 0.002 && (new - 0.47).abs() < 0.002, "{old} {new}");
        assert!(r.play.stretch.beside().abs() < 1000.0);
    }

    #[test]
    fn a_long_part_says_when_it_starts_again() {
        for speed in [1.0, 0.5] {
            let (o, mut d) = (Output::new(), Dsp::new(RATE));
            let f = o.feed();
            o.set_pace(speed, 0.0);
            let a = o.start(0.0);
            assert!(f.push(a, &tone(200.0, 1.9, 0.5)));
            play(&o, &mut d, 0.1);
            o.mark(Mark::Start);
            play(&o, &mut d, 0.8);
            assert_eq!(o.until_again(), None);
            // As if it were longer than what is kept.
            o.shared.ring.lock().unwrap().play.forget();
            let b = o.jump(o.mark(Mark::End).unwrap());
            assert!(f.push(b, &tone(200.0, 1.9, 0.5)));
            o.shared.ring.lock().unwrap().play.forget();
            let (from, to) = o.part().unwrap();
            let long = (to.unwrap() - from) / speed;
            assert!((o.until_again().unwrap() - long).abs() < 0.001, "{:?}, not {long}", o.until_again());
            play(&o, &mut d, long as f32 - 0.1);
            // Slowed down, the very last moment is played at the song's own speed.
            assert!(o.tidy().is_none() && (o.until_again().unwrap() - 0.1).abs() < 0.05, "{:?}", o.until_again());
            play(&o, &mut d, 0.12);
            assert!(o.until_again() == Some(0.0) && o.tidy().is_some() && o.until_again().is_none());
        }
    }

    /// The visualizers must see what is heard at this moment, not what the device has taken for later.
    #[test]
    fn the_place_that_is_heard_is_behind_the_one_that_is_sent() {
        let o = Output::new();
        let mut d = Dsp::new(RATE);
        let turn = o.start(50.0);
        o.feed().push(turn, &vec![0.1; RATE as usize * 2]);
        o.shared.late.store(200_000, Relaxed);
        (0..10).for_each(|_| fill(&o.shared, &mut d, &mut vec![0.0; RATE as usize / 50]));
        // The sound effects hold some of it back, karaoke far more than the rest. That counts once.
        let held = |d: &Dsp| d.delay() as f64 / RATE as f64;
        assert!((o.heard_place() - (50.1 - 0.2 - held(&d))).abs() < 0.001, "{} {}", o.position(), o.heard_place());
        let before = d.delay();
        o.set_karaoke(karaoke::Settings { on: true, strength: 90 });
        (0..50).for_each(|_| fill(&o.shared, &mut d, &mut vec![0.0; RATE as usize / 50]));
        assert!(d.delay() > before + 500, "{}", d.delay());
        assert!((o.heard_place() - (50.6 - 0.2 - held(&d))).abs() < 0.001, "{} {}", o.position(), o.heard_place());
        o.set_paused(true);
        assert_eq!(o.heard_place(), o.position(), "nothing is on its way any more");
    }

    #[test]
    fn what_is_shown_is_what_is_heard_now() {
        let o = Output::new();
        let f = o.feed();
        let turn = o.start(60.0);
        // Every frame carries its own number.
        let all: Vec<f32> = (0..20_000).flat_map(|i| [i as f32 / 20_000.0; 2]).collect();
        assert!(f.push(turn, &all));
        let (mut d, mut out, mut seen) = (Dsp::new(RATE), [0.0; 882], [0.0; FFT]);
        for late in [30u32, 200] {
            o.shared.late.store(late * 1000, Relaxed);
            (0..20).for_each(|_| fill(&o.shared, &mut d, &mut out));
            // The first frame of the last piece is heard `late` after the device took it.
            let first = played(&o) as f32 - 441.0;
            let taken = o.shared.heard.lock().unwrap().when;
            for ms in [0i64, 8, -25, -100] {
                if ms < 0 && late == 30 && ms < -40 {
                    continue;
                }
                let now = if ms < 0 { taken - Duration::from_millis(-ms as u64) } else { taken + Duration::from_millis(ms as u64) };
                o.heard_at(now, &mut seen);
                let (want, got) = (first + ms as f32 * 44.1, seen[FFT / 2] * 20_000.0);
                // Without what comes after it, the middle is as near as the device lets it be.
                let newest = first + 441.0 - FFT as f32 / 2.0;
                assert!((got - want.min(newest)).abs() < 3.0, "{late} ms late, {ms} ms on: frame {got}, not {want}");
            }
        }
        // A jump: the old place is heard until the device has played what it took.
        let when = o.shared.heard.lock().unwrap().when;
        o.start(5.0);
        o.heard_at(when, &mut seen);
        assert!(seen[FFT / 2] > 0.0);
    }

    /// Karaoke holds the sound back. The time for the lyrics and the pictures must know.
    #[test]
    fn karaoke_stays_in_time_through_pauses_jumps_and_fades() {
        let o = Output::new();
        let f = o.feed();
        o.set_volume(100);
        let turn = o.start(60.0);
        // Every frame carries its own number, a little different on the two sides.
        let all: Vec<f32> = (0..40_000).flat_map(|i| [i as f32 / 50_000.0, i as f32 / 52_000.0]).collect();
        assert!(f.push(turn, &all));
        o.set_karaoke(karaoke::Settings { on: true, strength: 0 });
        let (mut d, mut out, mut seen) = (Dsp::new(RATE), [0.0; 882], [0.0; FFT]);
        (0..40).for_each(|_| fill(&o.shared, &mut d, &mut out));
        assert!(d.delay() > 2000 && d.delay() as f32 / (RATE as f32) < 0.055);
        let here = ((o.position() - 60.0) * RATE as f64) as f32;
        let last = out[880] * 50_000.0;
        assert!((here - last).abs() < 3.0, "the time says frame {here}, and {last} came out");
        // The picture of the moment that the last piece is heard.
        let when = o.shared.heard.lock().unwrap().when;
        o.heard_at(when - Duration::from_millis(30), &mut seen);
        let mean = (1.0 / 50_000.0 + 1.0 / 52_000.0) / 2.0;
        let (want, got) = (out[0] * 50_000.0 + (d.rest() as f32) - 0.03 * RATE as f32, seen[FFT / 2] / mean);
        assert!((got - want).abs() < 3.0, "frame {got}, not {want}");

        // Now with everything that can happen to it.
        o.set_karaoke(karaoke::Settings { on: true, strength: 100 });
        let sound = |hz: f32| -> Vec<f32> { (0..RATE as usize).flat_map(|i| { let w = |h: f32| (std::f32::consts::TAU * (h * i as f32 / RATE as f32).fract()).sin() * 0.2; [w(hz) + w(200.0), w(hz)] }).collect() };
        let a = o.start(0.0);
        assert!(f.push(a, &sound(300.0)));
        let mut run = |n: usize| (0..n).flat_map(|_| { fill(&o.shared, &mut d, &mut out); out }).collect::<Vec<f32>>();
        run(20);
        let b = o.start_over(0.0, 0.3);
        assert!(f.push(b, &sound(350.0)));
        let fade = run(50);
        assert!(!o.fading());
        // 200 Hz with 0.4 rises by 0.0114 from one frame to the next, both notes together by less than 0.03.
        let most = fade.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
        assert!(most < 0.03, "a jump of {most}");
        o.set_paused(true);
        let rest = run(10);
        assert!(rest[..2000].iter().any(|x| x.abs() > 0.05) && rest[8400..].iter().all(|x| x.abs() < 1e-3));
        let at = o.position();
        run(5);
        assert_eq!(o.position(), at);
        // Right after a jump the time never lies before the place that was chosen.
        o.start(30.0);
        assert_eq!(o.position(), 30.0);
    }

    #[test]
    fn the_time_is_never_before_the_chosen_place_and_reaches_the_end() {
        let o = Output::new();
        let f = o.feed();
        o.set_karaoke(karaoke::Settings { on: true, strength: 90 });
        let (mut d, mut out) = (Dsp::new(RATE), [0.0; 882]);
        // A line of the lyrics is lit as soon as it was clicked, also between two frames.
        for at in [12.345678f32 as f64, 0.1f32 as f64, 199.99999] {
            let turn = o.jump(at);
            assert!(f.push(turn, &vec![0.1; 8820]));
            for _ in 0..8 {
                assert!(o.position() >= at, "{} before {at}", o.position());
                fill(&o.shared, &mut d, &mut out);
            }
        }
        let turn = o.start(0.0);
        assert!(f.push(turn, &vec![0.1; 8820]));
        f.end(turn);
        (0..10).for_each(|_| fill(&o.shared, &mut d, &mut out));
        assert!(o.finished() && o.position() == 0.1, "{}", o.position());
    }

    #[test]
    fn a_jump_stays_in_the_same_song() {
        let o = Output::new();
        let (mut d, mut out) = (Dsp::new(RATE), [0.0; 882]);
        o.start(0.0);
        fill(&o.shared, &mut d, &mut out);
        let one = d.karaoke.number();
        o.jump(50.0);
        fill(&o.shared, &mut d, &mut out);
        assert_eq!(d.karaoke.number(), one);
        o.start_over(0.0, 1.0);
        fill(&o.shared, &mut d, &mut out);
        assert_ne!(d.karaoke.number(), one);
    }

    #[test]
    fn rate_change_keeps_length_and_pitch() {
        let mut f = Fit::new(48000);
        let (mut all, mut o) = (Vec::new(), Vec::new());
        let src: Vec<f32> = (0..48000).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin()).collect();
        for c in src.chunks(1000) {
            f.run(c, 1, &mut o);
            all.extend_from_slice(&o);
        }
        assert!((all.len() as i64 / 2 - 44100).abs() < 4);
        let ups = all.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((439..=441).contains(&ups), "{ups}");
    }
}
