//! Turns the singer down. A voice is nearly always mixed into the middle: the same on the left and the right.
//! The sound is cut into short overlapping pieces and those into notes. What is the same on both sides, within the notes of a voice,
//! is taken out of both. Bass, the sides and the first moment of every drum hit stay.
//! Runs where the device asks for sound: nothing here waits or takes memory after `new`.
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Not kept: nobody expects a missing singer the next day.
    #[serde(skip)]
    pub on: bool,
    /// How much of the voice is taken away, in percent.
    pub strength: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { on: false, strength: 90 }
    }
}

/// What was measured about the playing song.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Found {
    /// Too little was heard.
    #[default]
    Nothing,
    Good,
    /// Left and right are the same, so nothing tells the voice from the rest.
    Mono,
    /// Hardly anything is in the middle.
    Wide,
    /// Nearly everything is, as in an old mono recording with a little hiss of its own on each side.
    Middle,
}

impl Found {
    pub fn of(n: u64) -> Found {
        [Found::Nothing, Found::Good, Found::Mono, Found::Wide, Found::Middle][(n & 7).min(4) as usize]
    }

    /// What the user should know.
    pub fn say(self) -> Option<&'static str> {
        match self {
            Found::Mono => Some("No difference between left and right so far, so karaoke changes nothing."),
            Found::Wide => Some("Karaoke hardly works here: so far little of this song is in the middle."),
            Found::Middle => Some("Nearly everything is in the middle here, so the instruments get quieter too."),
            _ => None,
        }
    }
}

/// Longest piece, in seconds. This is also the delay.
const PIECE: f32 = 0.0475;
/// Pieces that overlap at every moment.
const OVER: usize = 4;
/// Notes of a voice, in Hz: it begins between the first two and ends between the last two. Below it is bass, above it cymbals.
const VOICE: [f32; 4] = [110.0, 190.0, 7000.0, 11000.0];
/// Sides weaker than this beside the middle (-40 dB) are only traces that compression leaves in a mono song.
const SIDES: f32 = 1e-4;
/// Seconds of sound before a song is called mono or nearly so, or wide. An intro is often played by instruments at the sides, so that takes longer.
const MONO: f32 = 20.0;
const WIDE: f32 = 50.0;
/// A song is judged by its latest seconds.
const LATEST: usize = 20;
/// The part of the sound that must be in the middle, and the part that is too much.
const MIDDLE: f64 = 0.2;
const NEARLY: f64 = 0.95;

/// From 0 at `a` to 1 at `b`, without corners.
fn ramp(x: f32, a: f32, b: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub struct Karaoke {
    n: usize,
    /// Seconds from one piece to the next.
    hop: f32,
    /// The last `n` frames, and what has to be taken away from them.
    last: Vec<[f32; 2]>,
    away: Vec<f32>,
    at: usize,
    window: Vec<f32>,
    /// Cosines and sines for every round of the transform, one round after the other, so that several are worked on at once.
    cos: Vec<f32>,
    sin: Vec<f32>,
    swap: Vec<u16>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// The first note of a voice, and how much each one from there on belongs to it.
    first: usize,
    share: Vec<f32>,
    /// For each of these notes: how much of it is in the middle, the part of it that is new, and its usual strength.
    mask: Vec<f32>,
    fresh: Vec<f32>,
    usual: Vec<f32>,

    on: bool,
    strength: f32,
    /// From the plain sound (0) to the delayed one without the voice (1).
    mix: f32,
    glide: f32,
    /// How much is taken away now.
    level: f32,
    /// Left and right differ, so there is a middle.
    stereo: bool,
    sides: u8,
    /// Seconds without any difference.
    same: f32,

    song: u64,
    /// Pieces that still hold sound of the song before.
    mixed: usize,
    /// Seconds of this song with sound, and whether its two sides ever differed.
    heard: f32,
    differs: bool,
    /// Seconds in which they did. Only these tell where the voice is.
    judged: f32,
    /// For each of the latest of them: all of the strength, and the part of it that is in the middle.
    past: [[f64; 2]; LATEST],
    found: Found,
}

impl Karaoke {
    pub fn new(rate: f32) -> Karaoke {
        // The longest power of two that fits.
        let most = ((PIECE * rate) as usize).clamp(64, 32768);
        let n = 1usize << most.ilog2();
        let bits = n.trailing_zeros();
        let hz = |k: usize| k as f32 * rate / n as f32;
        let first = (1..n / 2).find(|k| hz(*k) > VOICE[0]).unwrap_or(1);
        let share: Vec<f32> = (first..n / 2).map(hz).take_while(|f| *f < VOICE[3]).map(|f| ramp(f, VOICE[0], VOICE[1]) * (1.0 - ramp(f, VOICE[2], VOICE[3]))).collect();
        let notes = share.len();
        let turns: Vec<f32> = (0..bits).flat_map(|b| (0..1 << b).map(move |k| -PI * k as f32 / (1 << b) as f32)).collect();
        Karaoke {
            n,
            hop: (n / OVER) as f32 / rate,
            last: vec![[0.0; 2]; n],
            away: vec![0.0; n],
            at: 0,
            window: (0..n).map(|i| (PI * i as f32 / n as f32).sin()).collect(),
            cos: turns.iter().map(|t| t.cos()).collect(),
            sin: turns.iter().map(|t| t.sin()).collect(),
            swap: (0..n).map(|i| ((i as u32).reverse_bits() >> (32 - bits)) as u16).collect(),
            re: vec![0.0; n],
            im: vec![0.0; n],
            first,
            share,
            mask: vec![0.0; notes],
            fresh: vec![0.0; notes],
            usual: vec![0.0; notes],
            on: false,
            strength: 0.0,
            mix: 0.0,
            glide: 1.0 / (0.05 * rate),
            level: 0.0,
            stereo: false,
            sides: 0,
            same: 0.0,
            song: 0,
            mixed: 0,
            heard: 0.0,
            differs: false,
            judged: 0.0,
            past: [[0.0; 2]; LATEST],
            found: Found::Nothing,
        }
    }

    pub fn set(&mut self, s: Settings) {
        self.on = s.on;
        self.strength = s.strength.min(100) as f32 / 100.0;
    }

    /// Which song this is (a jump stays in the same one), and whether the one before is still heard: then nothing is learned about the new one.
    pub fn song(&mut self, id: u64, mixed: bool) {
        if id != self.song {
            self.song = id;
            self.mixed = OVER + 1;
            (self.heard, self.same, self.differs, self.judged, self.past, self.found) = (0.0, 0.0, false, 0.0, [[0.0; 2]; LATEST], Found::Nothing);
        }
        if mixed {
            self.mixed = OVER + 1;
        }
    }

    pub fn found(&self) -> Found {
        self.found
    }
    pub fn number(&self) -> u64 {
        self.song
    }

    /// Whether the sound passes through here at all.
    pub fn works(&self) -> bool {
        self.on || self.mix > 0.0
    }

    /// Frames between in and out.
    pub fn delay(&self) -> usize {
        if self.mix > 0.5 { self.n } else { 0 }
    }

    pub fn run(&mut self, l: f32, r: f32) -> (f32, f32) {
        let i = self.at;
        self.at = (i + 1) & (self.n - 1);
        let [a, b] = std::mem::replace(&mut self.last[i], [l, r]);
        if !self.works() {
            return (l, r);
        }
        let away = std::mem::take(&mut self.away[i]);
        if self.at & (self.n / OVER - 1) == 0 {
            self.piece();
        }
        self.mix = if self.on { (self.mix + self.glide).min(1.0) } else { self.mix - self.glide };
        if self.mix <= 0.0 {
            self.rest();
            return (l, r);
        }
        let (a, b) = (a - away, b - away);
        if self.mix == 1.0 { (a, b) } else { (l + (a - l) * self.mix, r + (b - r) * self.mix) }
    }

    /// It was turned off: begin from nothing the next time.
    fn rest(&mut self) {
        (self.mix, self.level) = (0.0, 0.0);
        self.away.fill(0.0);
        self.mask.fill(0.0);
        self.usual.fill(0.0);
    }

    /// The newest `n` frames: find the voice in them.
    fn piece(&mut self) {
        let (n, at, notes) = (self.n, self.at, self.share.len());
        let loud = self.last.iter().fold(0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
        // Nothing to hear, nothing to learn. It also keeps numbers from becoming so small that they are slow.
        if loud < 1e-5 {
            return;
        }
        // Both sides in one go: left as the real part, right as the imaginary one.
        for i in 0..n {
            let (f, w, j) = (self.last[(at + i) & (n - 1)], self.window[i], self.swap[i] as usize);
            (self.re[j], self.im[j]) = (f[0] * w, f[1] * w);
        }
        self.turn_around();

        // How much of each note is in the middle, and which notes have just begun.
        let (mut mid, mut side, mut all, mut inside) = (0f32, 0f32, 0f32, 0f32);
        let (mut new, mut new2, mut sum) = (0f32, 0f32, 0f32);
        for i in 0..notes {
            let k = self.first + i;
            let (l, r) = self.sides_of(k);
            let (ll, rr, lr) = (l.0 * l.0 + l.1 * l.1, r.0 * r.0 + r.1 * r.1, l.0 * r.0 + l.1 * r.1);
            let both = ll + rr;
            let alike = 2.0 * lr / (both + 1e-12);
            // Slowly, or what is left would flicker.
            self.mask[i] += (ramp(alike, 0.3, 0.8) - self.mask[i]) * 0.35;
            mid += both + 2.0 * lr;
            side += both - 2.0 * lr;
            all += both * self.share[i];
            // Stricter than what is taken away: this is about what surely is in the middle.
            inside += both * self.share[i] * ramp(alike, 0.6, 0.92);
            let now = (both + 2.0 * lr).max(0.0).sqrt();
            let rise = (now - self.usual[i]).max(0.0);
            self.usual[i] += (now - self.usual[i]) * 0.25;
            self.fresh[i] = rise / (now + 1e-12);
            (new, new2, sum) = (new + rise, new2 + rise * rise, sum + now);
        }
        self.learn(mid, side, all, inside);
        let goal = if self.stereo && self.on { self.strength } else { 0.0 };
        self.level += (goal - self.level) * 0.3;
        if (goal - self.level).abs() < 1e-4 {
            self.level = goal;
        }
        if self.level == 0.0 {
            return;
        }

        // A drum hit begins on all notes at once, a voice only on its own few. What is new in a hit stays.
        let even = new / ((notes as f32 * new2).sqrt() + 1e-12);
        let hit = ramp(even, 0.5, 0.7) * ramp(new / (sum + 1e-12), 0.2, 0.45);
        // The voice alone, turned back into sound. Of a real sound the upper half mirrors the lower one.
        // Both sides came twice as strong, and the windows of all pieces together make OVER / 2.
        let scale = self.level / (2 * n * OVER) as f32;
        for i in 0..notes {
            let k = self.first + i;
            let (l, r) = self.sides_of(k);
            let g = self.share[i] * self.mask[i] * (1.0 - hit * self.fresh[i]) * scale;
            (self.re[k], self.im[k]) = ((l.0 + r.0) * g, (l.1 + r.1) * g);
        }
        for k in 0..=n / 2 {
            if k < self.first || k >= self.first + notes {
                (self.re[k], self.im[k]) = (0.0, 0.0);
            }
            if k > 0 && k < n / 2 {
                // Turned the other way, the same way back gives the sound.
                (self.re[n - k], self.im[n - k]) = (self.re[k], self.im[k]);
                self.im[k] = -self.im[k];
            }
        }
        for i in 0..n {
            let j = self.swap[i] as usize;
            if i < j {
                self.re.swap(i, j);
                self.im.swap(i, j);
            }
        }
        self.turn_around();
        for i in 0..n {
            self.away[(at + i) & (n - 1)] += self.re[i] * self.window[i];
        }
    }

    /// Note `k` on the left and on the right, twice as strong.
    fn sides_of(&self, k: usize) -> ((f32, f32), (f32, f32)) {
        let (a, b, c, d) = (self.re[k], self.im[k], self.re[self.n - k], self.im[self.n - k]);
        ((a + c, b - d), (b + d, c - a))
    }

    /// From sound to notes (a Fourier transform). `re` and `im` are in swapped order before.
    fn turn_around(&mut self) {
        let (n, mut half) = (self.n, 1);
        while half < n {
            // The rounds before this one took 1, 2, 4... of them.
            let (cos, sin) = (&self.cos[half - 1..half * 2 - 1], &self.sin[half - 1..half * 2 - 1]);
            for (re, im) in self.re.chunks_exact_mut(half * 2).zip(self.im.chunks_exact_mut(half * 2)) {
                let ((ra, rb), (ia, ib)) = (re.split_at_mut(half), im.split_at_mut(half));
                let (rb, ia, ib) = (&mut rb[..half], &mut ia[..half], &mut ib[..half]);
                for k in 0..half {
                    let (x, y) = (rb[k] * cos[k] - ib[k] * sin[k], rb[k] * sin[k] + ib[k] * cos[k]);
                    (rb[k], ib[k]) = (ra[k] - x, ia[k] - y);
                    (ra[k], ia[k]) = (ra[k] + x, ia[k] + y);
                }
            }
            half *= 2;
        }
    }

    /// What this piece says about the song.
    fn learn(&mut self, mid: f32, side: f32, all: f32, inside: f32) {
        let differs = side > mid * SIDES;
        self.sides = if differs { (self.sides + 1).min(2) } else { 0 };
        if self.sides == 2 {
            (self.stereo, self.same) = (true, 0.0);
            // While two songs are heard it may be the other one.
            self.differs |= self.mixed == 0;
        }
        if self.mixed > 0 {
            self.mixed -= 1;
            return;
        }
        self.heard += self.hop;
        if !differs {
            self.same += self.hop;
            // A voice alone in the middle of a song in stereo is no mono song, unless it goes on for long.
            if self.same > if self.differs { 8.0 } else { 1.5 } {
                self.stereo = false;
            }
        } else {
            let was = self.judged as usize;
            self.judged += self.hop;
            let second = self.judged as usize;
            if second != was {
                self.past[second % LATEST] = [0.0; 2];
            }
            let p = &mut self.past[second % LATEST];
            *p = [p[0] + all as f64, p[1] + inside as f64];
        }
        let [all, middle] = self.past.iter().fold([0.0; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
        self.found = if !self.differs {
            if self.heard > MONO { Found::Mono } else { Found::Nothing }
        } else if self.judged > MONO && middle > all * NEARLY {
            Found::Middle
        } else if self.judged <= WIDE {
            Found::Nothing
        } else if middle < all * MIDDLE {
            Found::Wide
        } else {
            Found::Good
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{Dsp, Equalizer};
    const RATE: u32 = 44100;

    fn tone(hz: f32, i: usize, rate: u32) -> f32 {
        (2.0 * PI * (hz * i as f32 / rate as f32).fract()).sin()
    }
    /// The level of one note on one side, over the last part of the sound.
    fn note(b: &[f32], side: usize, hz: f32, rate: u32) -> f32 {
        let v: Vec<f32> = b.iter().skip(side).step_by(2).copied().collect();
        let v = &v[v.len() / 2..];
        let (mut s, mut c) = (0f64, 0f64);
        for (i, x) in v.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / v.len() as f64).cos();
            let p = 2.0 * std::f64::consts::PI * hz as f64 * i as f64 / rate as f64;
            (s, c) = (s + *x as f64 * w * p.sin(), c + *x as f64 * w * p.cos());
        }
        ((s * s + c * c).sqrt() * 4.0 / v.len() as f64) as f32
    }
    fn db(a: f32, b: f32) -> f32 {
        20.0 * (a.max(1e-9) / b.max(1e-9)).log10()
    }
    /// A voice with overtones in the middle, bass in the middle, a guitar on the left, strings on the right.
    fn song(rate: u32, secs: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).flat_map(|i| {
            let w = |hz| tone(hz, i, rate);
            let voice = 0.15 * w(330.0) + 0.1 * w(660.0) + 0.07 * w(990.0) + 0.05 * w(2640.0);
            let (bass, guitar, strings) = (0.2 * w(70.0), 0.12 * w(440.0) + 0.05 * w(1320.0), 0.1 * w(550.0) + 0.04 * w(1650.0));
            [voice + bass + guitar, voice + bass + strings]
        }).collect()
    }
    fn on(strength: u16) -> Settings {
        Settings { on: true, strength }
    }
    fn through(rate: u32, s: Settings, a: &[f32]) -> Vec<f32> {
        let mut k = Karaoke::new(rate as f32);
        k.set(s);
        a.chunks_exact(2).flat_map(|f| <[f32; 2]>::from(k.run(f[0], f[1]))).collect()
    }
    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
    fn jump(b: &[f32]) -> f32 {
        b.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn the_voice_goes_and_the_rest_stays() {
        for rate in [22050, 44100, 48000, 96000, 192000] {
            let a = song(rate, 3.0);
            let b = through(rate, on(90), &a);
            let change = |side, hz| db(note(&b, side, hz, rate), note(&a, side, hz, rate));
            for hz in [330.0, 660.0, 990.0, 2640.0] {
                let v = change(0, hz).max(change(1, hz));
                println!("{rate}: voice at {hz} Hz {v:.1} dB");
                assert!(v < -12.0, "{rate}: {hz} Hz by {v} dB");
            }
            for (side, hz) in [(0, 440.0), (0, 1320.0), (1, 550.0), (1, 1650.0), (0, 70.0), (1, 70.0)] {
                let v = change(side, hz);
                println!("{rate}: the rest at {hz} Hz {v:.1} dB");
                assert!(v.abs() < 3.0, "{rate}: {hz} Hz by {v} dB");
            }
        }
    }

    /// Nearer to a real song: a voice that wavers and has many overtones, in a little room, over wide and busy instruments.
    #[test]
    fn a_wavering_voice_in_a_busy_song_goes_too() {
        let (mut seed, mut phase, mut low) = (4, 0f32, [0f32; 2]);
        let (mut voice, mut rest) = (Vec::new(), Vec::new());
        for i in 0..RATE as usize * 4 {
            let t = i as f32 / RATE as f32;
            phase = (phase + 240.0 * (1.0 + 0.02 * (2.0 * PI * 5.5 * t).sin() + 0.2 * (2.0 * PI * 0.4 * t).sin()) / RATE as f32).fract();
            voice.push((1..14).map(|h| (2.0 * PI * phase * h as f32).sin() / h as f32).sum::<f32>() * 0.12);
            for (side, l) in low.iter_mut().enumerate() {
                *l += (noise(&mut seed) - *l) * 0.15;
                rest.push(*l * 0.12 + 0.05 * tone([392.0, 523.0][side], i, RATE));
            }
        }
        let both: Vec<f32> = rest.iter().enumerate().map(|(i, x)| x + voice[i / 2]).collect();
        let out = through(RATE, on(100), &both);
        let late = Karaoke::new(RATE as f32).n * 2;
        let (mut left, mut was) = (0f32, 0f32);
        for i in RATE as usize..both.len() - late {
            left += (out[i + late] - rest[i]).powi(2);
            was += voice[i / 2].powi(2);
        }
        let v = db(left.sqrt(), was.sqrt());
        println!("busy song: what differs from the song without a voice is {v:.1} dB beside the voice");
        assert!(v < -8.0, "{v}");
    }

    #[test]
    fn the_first_moment_of_a_drum_stays() {
        let mut seed = 3;
        let beat = RATE as usize / 2;
        let drum: Vec<f32> = (0..RATE as usize * 4).map(|i| noise(&mut seed) * 0.5 * (-((i % beat) as f32) / (0.05 * RATE as f32)).exp()).collect();
        let plain = song(RATE, 4.0);
        let all: Vec<f32> = plain.iter().enumerate().map(|(i, x)| x + drum[i / 2]).collect();
        let (with, without) = (through(RATE, on(100), &all), through(RATE, on(100), &plain));
        let late = Karaoke::new(RATE as f32).n;
        // What the drum adds, in the first 25 ms of each hit.
        let (mut was, mut is) = (0f32, 0f32);
        for hit in 2..7 {
            for i in hit * beat..hit * beat + RATE as usize / 40 {
                was += drum[i] * drum[i];
                is += (with[(i + late) * 2] - without[(i + late) * 2]).powi(2);
            }
        }
        let v = db(is.sqrt(), was.sqrt());
        println!("attack {v:.1} dB");
        assert!(v.abs() < 3.0, "{v}");
        // And it doesn't bring the voice back.
        let v = db(note(&with, 0, 330.0, RATE), note(&all, 0, 330.0, RATE));
        assert!(v < -12.0, "{v}");
    }

    #[test]
    fn more_strength_takes_more_and_wild_values_do_no_harm() {
        let a = song(RATE, 2.0);
        let level = |s| db(note(&through(RATE, on(s), &a), 0, 330.0, RATE), note(&a, 0, 330.0, RATE));
        let all = [0, 25, 50, 75, 100].map(level);
        println!("{all:.1?}");
        assert!(all[0].abs() < 0.01 && all.windows(2).all(|w| w[1] < w[0] - 1.5) && all[4] < -20.0, "{all:?}");
        assert_eq!(through(RATE, on(u16::MAX), &a), through(RATE, on(100), &a));
        // At 0 it is the sound itself, only later.
        let (b, late) = (through(RATE, on(0), &a), Karaoke::new(RATE as f32).n * 2);
        assert_eq!(b[late * 4..], a[late * 3..a.len() - late]);
    }

    #[test]
    fn off_is_bit_for_bit_the_same_and_has_no_delay() {
        let a = song(RATE, 0.5);
        assert_eq!(through(RATE, Settings::default(), &a), a);
        let k = Karaoke::new(RATE as f32);
        assert!(k.delay() == 0 && !k.works());
        for rate in [8000, 22050, 44100, 48000, 96000, 192000] {
            let n = Karaoke::new(rate as f32).n as f32 / rate as f32;
            assert!(n < 0.05, "{rate}: {n}");
        }
    }

    #[test]
    fn on_and_off_make_no_jump() {
        let a = song(RATE, 4.0);
        // Also in the middle of getting there.
        for at in [[1.0, 2.0, 3.0], [1.0, 1.02, 1.03], [1.0, 1.3, 1.31]] {
            let (mut k, mut b) = (Karaoke::new(RATE as f32), Vec::new());
            for (i, f) in a.chunks_exact(2).enumerate() {
                let times = at.iter().filter(|t| i as f32 / RATE as f32 > **t).count();
                k.set(Settings { on: times % 2 == 1, strength: 100 });
                b.extend(<[f32; 2]>::from(k.run(f[0], f[1])));
            }
            let (was, is) = (jump(&a), jump(&b));
            assert!(is < was * 1.15, "{at:?}: {is}, and {was} without");
        }
        // And back to nothing.
        let mut k = Karaoke::new(RATE as f32);
        for (i, f) in a.chunks_exact(2).enumerate() {
            k.set(Settings { on: i < 50_000, strength: 100 });
            let out = k.run(f[0], f[1]);
            assert!(i < 60_000 || out == (f[0], f[1]), "{i}");
        }
        assert!(!k.works());
    }

    #[test]
    fn mono_stays_as_it_is_and_is_told() {
        let a: Vec<f32> = song(RATE, 22.0).chunks_exact(2).flat_map(|f| [(f[0] + f[1]) * 0.5; 2]).collect();
        let (mut k, mut b) = (Karaoke::new(RATE as f32), Vec::new());
        k.set(on(100));
        for (i, f) in a.chunks_exact(2).enumerate() {
            b.extend(<[f32; 2]>::from(k.run(f[0], f[1])));
            assert!(i > RATE as usize * 19 || k.found() == Found::Nothing);
        }
        let late = k.delay() * 2;
        assert!(b[late * 4..] == a[late * 3..a.len() - late], "changed");
        assert_eq!(k.found(), Found::Mono);
        assert!(k.found().say().is_some());
        // After a song in stereo it lets go soon.
        let mut k = Karaoke::new(RATE as f32);
        k.set(on(100));
        song(RATE, 2.0).chunks_exact(2).for_each(|f| { k.run(f[0], f[1]); });
        assert!(k.level > 0.9);
        k.song(1, false);
        a.chunks_exact(2).take(RATE as usize * 2).for_each(|f| { k.run(f[0], f[1]); });
        assert!(k.level < 0.01, "{}", k.level);
    }

    #[test]
    fn a_song_is_judged_by_its_middle() {
        let judge = |a: Vec<f32>| {
            let mut k = Karaoke::new(RATE as f32);
            k.set(on(0));
            a.chunks_exact(2).for_each(|f| { k.run(f[0], f[1]); });
            k.found()
        };
        let found = judge(song(RATE, 52.0));
        assert_eq!(found, Found::Good);
        // Two instruments, each on its own side.
        let apart = song(RATE, 52.0).chunks_exact(2).enumerate().flat_map(|(i, f)| { let v = (f[0] - f[1]) * 0.5; [v + 0.1 * tone(3000.0, i, RATE), v * 0.3 - 0.1 * tone(900.0, i, RATE)] }).collect();
        let found = judge(apart);
        assert_eq!(found, Found::Wide);
        // Two rooms full of noise that have nothing in common.
        let mut seed = 8;
        let found = judge((0..RATE * 52 * 2).map(|_| noise(&mut seed) * 0.3).collect());
        assert_eq!(found, Found::Wide);
        assert_eq!(judge(vec![0.0; RATE as usize * 104]), Found::Nothing, "silence tells nothing");
    }

    fn both_the_same(a: &[f32]) -> Vec<f32> {
        a.chunks_exact(2).flat_map(|f| [(f[0] + f[1]) * 0.5; 2]).collect()
    }
    /// Plays it, and gives every answer in turn.
    fn answers(k: &mut Karaoke, a: &[f32]) -> Vec<Found> {
        let mut v = vec![k.found()];
        for f in a.chunks_exact(2) {
            k.run(f[0], f[1]);
            if v.last() != Some(&k.found()) {
                v.push(k.found());
            }
        }
        v
    }

    #[test]
    fn a_mono_beginning_or_passage_is_no_mono_song() {
        let mut k = Karaoke::new(RATE as f32);
        k.set(on(90));
        k.song(3, false);
        let mono = both_the_same(&song(RATE, 15.0));
        assert_eq!(answers(&mut k, &mono), [Found::Nothing]);
        assert!(!answers(&mut k, &song(RATE, 10.0)).contains(&Found::Mono));
        // A jump into a passage without any difference, however long it stays there.
        k.song(3, false);
        assert!(!answers(&mut k, &[mono.clone(), mono.clone()].concat()).contains(&Found::Mono), "it was stereo once");
        // Another song knows nothing of it.
        k.song(4, false);
        assert_eq!(*answers(&mut k, &[mono.clone(), mono].concat()).last().unwrap(), Found::Mono);
    }

    #[test]
    fn a_long_wide_intro_is_not_the_whole_song() {
        let mut k = Karaoke::new(RATE as f32);
        k.set(on(90));
        let wide: Vec<f32> = (0..RATE as usize * 40).flat_map(|i| [0.2 * tone(440.0, i, RATE), 0.15 * tone(555.0, i, RATE)]).collect();
        assert_eq!(answers(&mut k, &wide), [Found::Nothing]);
        assert!(!answers(&mut k, &song(RATE, 25.0)).contains(&Found::Wide));
        assert_eq!(k.found(), Found::Good);
        // Only the latest 20 seconds count.
        assert_eq!(*answers(&mut k, &wide[..RATE as usize * 2 * 25]).last().unwrap(), Found::Wide);
    }

    #[test]
    fn nearly_mono_is_told_too() {
        let mut seed = 6;
        for hiss in [0.006, 0.02] {
            let a: Vec<f32> = both_the_same(&song(RATE, 22.0)).iter().map(|x| x + noise(&mut seed) * hiss).collect();
            let mut k = Karaoke::new(RATE as f32);
            k.set(on(90));
            assert_eq!(answers(&mut k, &a), [Found::Nothing, Found::Middle], "{hiss}");
        }
    }

    #[test]
    fn what_it_says_fits_in_a_narrow_window() {
        let all = [Found::Mono, Found::Wide, Found::Middle].map(|f| f.say().unwrap());
        assert!(all.iter().all(|m| m.chars().count() <= 76), "{all:?}");
        assert!(all[0].contains("so far") && all[1].contains("so far") && all[2].contains("instruments"));
        for f in [Found::Nothing, Found::Good, Found::Mono, Found::Wide, Found::Middle] {
            assert_eq!(Found::of(f as u64), f);
        }
    }

    #[test]
    fn two_songs_at_once_teach_nothing() {
        let mut k = Karaoke::new(RATE as f32);
        k.set(on(90));
        song(RATE, 8.0).chunks_exact(2).for_each(|f| {
            k.song(1, true);
            k.run(f[0], f[1]);
        });
        assert!(k.heard == 0.0 && k.found() == Found::Nothing && k.level > 0.8, "but the voice goes");
    }

    #[test]
    fn silence_and_full_scale_are_safe() {
        assert!(through(RATE, on(100), &vec![0.0; 100_000]).iter().all(|x| *x == 0.0));
        let mut seed = 5;
        let hard: Vec<f32> = (0..RATE as usize * 4).map(|i| if noise(&mut seed) + tone(180.0, i / 2, RATE) + 0.3 * (i % 2) as f32 > 0.0 { 1.0 } else { -1.0 }).collect();
        for volume in [100, 200] {
            let mut d = Dsp::new(RATE);
            d.set_equalizer(&Equalizer::default());
            d.set_karaoke(on(100));
            d.start_at(volume);
            let mut b = hard.clone();
            d.process(&mut b, |_| {});
            assert!(b.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
            if volume == 100 {
                let cut = b.iter().skip(20_000).filter(|x| x.abs() > 0.9999).count();
                assert_eq!(cut, 0, "peaks are turned down, not cut off");
            }
        }
    }

    #[test]
    fn a_pause_lets_the_last_moment_out() {
        let mut a = song(RATE, 1.0);
        let len = a.len();
        a.resize(len + RATE as usize, 0.0);
        let b = through(RATE, on(90), &a);
        let late = Karaoke::new(RATE as f32).n * 2;
        let most = |v: &[f32]| v.iter().fold(0f32, |m, x| m.max(x.abs()));
        let after = most(&b[len + late..]);
        println!("after the end: {after:.4}, before: {:.4}", most(&b[..len]));
        // A sudden end leaves a faint trace for one more piece, and then nothing at all.
        assert!(most(&b[len..len + late]) > 0.05 && after < 0.1 && most(&b[len + late * 2..]) == 0.0);
    }

    #[test]
    fn old_settings_load() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings { on: false, strength: 90 });
        let s: Settings = serde_json::from_str(r#"{"on":true,"strength":40}"#).unwrap();
        assert_eq!(s, Settings { on: false, strength: 40 });
        let s: crate::store::Settings = serde_json::from_str(r#"{"volume":50}"#).unwrap();
        assert_eq!((s.volume, s.karaoke), (50, Settings::default()));
    }

    /// Time for one second of sound: cargo test --release -- --nocapture karaoke::tests::cost
    #[test]
    fn cost() {
        let a = song(RATE, 20.0);
        let time = |s: Settings| {
            let mut d = Dsp::new(RATE);
            d.set_karaoke(s);
            let (mut b, mut longest) = (a.clone(), 0f64);
            let t = std::time::Instant::now();
            for c in b.chunks_mut(882) {
                let t = std::time::Instant::now();
                d.process(c, |_| {});
                longest = longest.max(t.elapsed().as_secs_f64() * 1000.0);
            }
            (t.elapsed().as_secs_f64() * 1000.0 / 20.0, longest)
        };
        // The best of a few rounds: other programs take their share too.
        let best = |s: Settings| (0..8).map(|_| time(s)).fold((f64::MAX, f64::MAX), |m, t| (m.0.min(t.0), m.1.min(t.1)));
        let (off, with) = (best(Settings::default()), best(on(90)));
        println!("{:.2} ms for a second of sound, {:.2} without; slowest 10 ms: {:.2} ms", with.0, off.0, with.1);
        // Far more than it takes, for a busy PC and a build that isn't optimised.
        assert!(with.0 - off.0 < 100.0);
    }
}
