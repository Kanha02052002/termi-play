//! Keeps peaks under full scale without cutting their tops off. It hears the sound a few milliseconds before it is played,
//! so it can turn down gently in time and hold still while a low note swings.

/// How far it looks ahead, in seconds.
const AHEAD: f32 = 0.005;
/// How long it stays down after a peak. Longer than half a swing of the lowest notes, or it would shake with them.
const HOLD: f32 = 0.03;
/// How fast it lets go.
const RELEASE: f32 = 0.2;

pub struct Limiter {
    /// The sound on its way.
    late: Vec<(f32, f32)>,
    at: usize,
    /// (when, gain) of the peaks that still count, the lowest first. Never more than `keep`, so it never grows.
    low: std::collections::VecDeque<(u64, f32)>,
    keep: u64,
    now: u64,
    /// Goes down at once and up slowly.
    gain: f32,
    release: f32,
    /// The last gains; their mean is used, which turns every step into a slope.
    ramp: Vec<f32>,
    sum: f64,
    /// How many of them are below 1.
    busy: usize,
}

impl Limiter {
    pub fn new(rate: f32) -> Limiter {
        let n = ((AHEAD * rate) as usize).max(1);
        let keep = n as u64 + (HOLD * rate) as u64;
        Limiter {
            late: vec![(0.0, 0.0); n - 1],
            at: 0,
            low: std::collections::VecDeque::with_capacity(keep as usize + 2),
            keep,
            now: 0,
            gain: 1.0,
            release: 1.0 - (-1.0 / (RELEASE * rate)).exp(),
            ramp: vec![1.0; n],
            sum: n as f64,
            busy: 0,
        }
    }

    /// Let go in so many seconds.
    pub fn lets_go_in(&mut self, secs: f32, rate: f32) {
        self.release = 1.0 - (-1.0 / (secs * rate)).exp();
    }

    /// One frame in, and the one from a moment ago out. Nothing rises above `top`; None only passes the sound on.
    pub fn run(&mut self, l: f32, r: f32, top: Option<f32>) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let need = top.map_or(1.0, |t| if peak > t { t / peak } else { 1.0 });
        self.now += 1;
        while self.low.front().is_some_and(|p| p.0 + self.keep <= self.now) {
            self.low.pop_front();
        }
        if need < 1.0 {
            while self.low.back().is_some_and(|p| p.1 >= need) {
                self.low.pop_back();
            }
            self.low.push_back((self.now, need));
        }
        let to = self.low.front().map_or(1.0, |p| p.1);
        self.gain = if to <= self.gain { to } else { self.gain + (to - self.gain) * self.release };
        // The last steps would be too small to count.
        if self.gain > 0.999 && to == 1.0 {
            self.gain = 1.0;
        }
        let n = self.ramp.len();
        let old = std::mem::replace(&mut self.ramp[(self.now % n as u64) as usize], self.gain);
        self.sum += self.gain as f64 - old as f64;
        self.busy = self.busy + (self.gain < 1.0) as usize - (old < 1.0) as usize;
        if self.busy == 0 {
            self.sum = n as f64;
        }
        let gain = if self.busy == 0 { 1.0 } else { (self.sum / n as f64) as f32 };
        let (l, r) = if self.late.is_empty() { (l, r) } else { std::mem::replace(&mut self.late[self.at], (l, r)) };
        self.at = (self.at + 1) % self.late.len().max(1);
        (l * gain, r * gain)
    }

    #[cfg(test)]
    pub fn gain(&self) -> f32 {
        self.gain
    }

    /// Frames between in and out.
    pub fn delay(&self) -> usize {
        self.late.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 44100.0;

    #[test]
    fn quiet_sound_passes_unchanged_and_late() {
        let mut m = Limiter::new(RATE);
        let a: Vec<f32> = (0..5000).map(|i| (i as f32 * 0.07).sin() * 0.9).collect();
        let b: Vec<f32> = a.iter().map(|x| m.run(*x, -*x, Some(0.98)).0).collect();
        assert_eq!(b[m.delay()..], a[..a.len() - m.delay()]);
    }

    #[test]
    fn nothing_rises_above_the_top_and_nothing_jumps() {
        let mut m = Limiter::new(RATE);
        let mut seed = 3u32;
        let mut last = 1.0f32;
        let mut d = std::collections::VecDeque::from(vec![0.0; m.delay()]);
        for i in 0..200_000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * if (i / 9000) % 3 == 1 { 4.0 } else { 0.5 };
            d.push_back(x);
            let y = m.run(x, 0.0, Some(0.98)).0;
            let was: f32 = d.pop_front().unwrap();
            assert!(y.abs() <= 0.9801, "{y}");
            if was.abs() > 1e-3 {
                let g = y / was;
                assert!((g - last).abs() < 0.02, "the gain jumps from {last} to {g}");
                last = g;
            }
        }
    }

    #[test]
    fn it_lets_go_completely() {
        let mut m = Limiter::new(RATE);
        (0..1000).for_each(|_| _ = m.run(3.0, 3.0, Some(0.98)));
        (0..RATE as usize * 4).for_each(|_| _ = m.run(0.3, 0.3, Some(0.98)));
        assert_eq!(m.run(0.3, 0.3, Some(0.98)), (0.3, 0.3));
    }
}
