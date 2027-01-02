//! What TermiPlay does by itself around headphones, as plain decisions: no Windows, no clock, no screen. Times are given.

/// What the music should do. Never "the other way round": earphones often send a key of their own for the same thing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Pause,
    Play,
}

/// After a pause or start by `Ears`, a key for either that comes this soon is the earphones' own, for the same thing. Milliseconds, like all times of `Ears`.
const ECHO: f64 = 1500.0;
/// What they say this soon after they began to tell whether they are worn is only them finding out.
const SETTLE: f64 = 3000.0;
/// Whoever is away for longer starts the music himself.
const LATE: f64 = 600_000.0;

/// Pauses when an earphone is taken out, and goes on when it is back.
#[derive(Default, Debug)]
pub struct Ears {
    worn: Option<[bool; 2]>,
    since: f64,
    /// The pause is ours: the sides that were taken out, and when.
    ours: Option<([bool; 2], f64)>,
    did: Option<f64>,
}

impl Ears {
    /// What the output says now. `playing`: music is heard, or will be as soon as it is ready.
    pub fn worn(&mut self, now: Option<[bool; 2]>, playing: bool, t: f64) -> Option<Act> {
        if playing {
            self.ours = None;
        }
        let Some(new) = now else {
            (self.worn, self.ours) = (None, None);
            return None;
        };
        let Some(old) = self.worn.replace(new) else {
            self.since = t;
            return None;
        };
        if t < self.since + SETTLE {
            return None;
        }
        let out = [0, 1].map(|i| old[i] && !new[i]);
        if let Some((sides, at)) = &mut self.ours {
            // One that is taken out later has to come back too.
            *sides = [0, 1].map(|i| sides[i] || out[i]);
            let (back, all) = ((0..2).any(|i| new[i] && !old[i]), (0..2).all(|i| new[i] || !sides[i]));
            if !back || !all {
                return None;
            }
            let soon = t < *at + LATE;
            self.ours = None;
            return soon.then(|| self.does(Act::Play, t));
        }
        if !playing || out == [false; 2] {
            return None;
        }
        self.ours = Some((out, t));
        Some(self.does(Act::Pause, t))
    }

    fn does(&mut self, a: Act, t: f64) -> Act {
        self.did = Some(t);
        a
    }

    /// The user did something, so what follows is up to him.
    pub fn touched(&mut self) {
        self.ours = None;
    }

    /// Whether a play or pause key that comes now is only the earphones' own word for what was just done here.
    pub fn echo(&self, t: f64) -> bool {
        self.did.is_some_and(|at| t < at + ECHO)
    }
}

/// The sound went from one output to another. Whether the music should wait instead of playing there.
/// `worn`: the old one was headphones, or wireless. `there`: it still is, so somebody chose the new one. `onto`: the new one is headphones too.
pub fn hold_back(worn: bool, there: bool, onto: bool) -> bool {
    worn && !there && !onto
}

/// A gap of this many seconds: nobody knows what the battery did meanwhile.
const GAP: u64 = 900;
/// So many falls are enough, when they took a while; or one fall in so much time.
const FALLS: u32 = 3;
const WHILE: u64 = 300;
const LONG: u64 = 1800;

/// The battery of one part since it was last charged, from how it fell. Times in seconds.
#[derive(Clone, Copy, Default, Debug)]
pub struct Fall {
    /// Percent and time of the first number, of the one after the first fall, and of the last fall.
    from: Option<(u8, u64)>,
    edge: (u8, u64),
    last: (u8, u64),
    falls: u32,
    seen: u64,
}

impl Fall {
    pub fn hear(&mut self, percent: u8, charging: bool, at: u64) {
        if self.from.is_none() || charging {
            *self = Fall { from: (!charging).then_some((percent, at)), last: (percent, at), seen: at, ..Fall::default() };
            return;
        }
        if percent > self.last.0 || at < self.seen || at - self.seen > GAP {
            *self = Fall { from: Some((percent, at)), last: (percent, at), seen: at, ..Fall::default() };
            return;
        }
        self.seen = at;
        if percent < self.last.0 {
            self.falls += 1;
            self.last = (percent, at);
            if self.falls == 1 {
                self.edge = (percent, at);
            }
        }
    }

    /// Minutes until it is empty, when that is known well enough.
    pub fn left(&self, now: u64) -> Option<u64> {
        let from = self.from.filter(|_| now.saturating_sub(self.seen) <= GAP)?;
        let long = self.seen - from.1;
        if !(self.falls >= FALLS && long >= WHILE || self.falls > 0 && long >= LONG) {
            return None;
        }
        // From fall to fall is exact. With a single one, nobody knows how far it was from the next number at the beginning.
        let (fell, took) = if self.falls > 1 { (self.edge.0 - self.last.0, self.last.1 - self.edge.1) } else { (from.0 - self.last.0, long) };
        let secs = (self.last.0 as u64).saturating_mul(took) / fell.max(1) as u64;
        Some(secs.saturating_sub(self.seen - self.last.1) / 60)
    }
}

/// So many minutes in words, as exact as they are.
pub fn about(minutes: u64) -> String {
    match minutes {
        0..25 => "less than half an hour".into(),
        25..45 => "about half an hour".into(),
        45..75 => "about 1 h".into(),
        75..105 => "about 1.5 h".into(),
        105..1470 => format!("about {} h", (minutes + 30) / 60),
        _ => "more than a day".into(),
    }
}

/// The choice after this one, going round. `now`: None when nobody knows it, `failed`: the one that couldn't be had a moment ago.
pub fn next(choices: usize, now: Option<usize>, failed: Option<usize>) -> Option<usize> {
    if choices < 2 {
        return None;
    }
    let now = now.filter(|n| *n < choices);
    let after = |n: usize| (n + 1) % choices;
    let to = after(failed.filter(|n| *n < choices).or(now).unwrap_or(0));
    Some(if Some(to) == now { after(to) } else { to })
}

/// What to do with volume, equalizer and surround when the sound comes to an output.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    /// They belong to this output already.
    Stay,
    /// Put away what is set for the output before, and take what was kept for this one.
    Take,
    /// The same, but this one is new: what is set stays, only never louder than 100 %.
    New,
}

/// `last`: whose sound is set now; None when it was never kept apart before.
pub fn sound(last: Option<&str>, now: &str, known: bool) -> Sound {
    match last {
        None => Sound::Stay,
        Some(l) if l == now => Sound::Stay,
        _ if known => Sound::Take,
        _ => Sound::New,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: Option<[bool; 2]> = Some([true, true]);
    const LEFT: Option<[bool; 2]> = Some([true, false]);
    const RIGHT: Option<[bool; 2]> = Some([false, true]);
    const NONE: Option<[bool; 2]> = Some([false, false]);

    /// Both worn for ten seconds.
    fn worn() -> Ears {
        let mut e = Ears::default();
        assert_eq!(e.worn(BOTH, true, 0.0), None);
        e
    }

    #[test]
    fn taking_one_out_pauses_and_putting_it_back_goes_on() {
        let mut e = worn();
        assert_eq!(e.worn(BOTH, true, 9_000.0), None);
        assert_eq!(e.worn(LEFT, true, 10_000.0), Some(Act::Pause));
        assert_eq!(e.worn(LEFT, false, 11_000.0), None);
        assert_eq!(e.worn(BOTH, false, 20_000.0), Some(Act::Play));
        assert_eq!(e.worn(BOTH, true, 21_000.0), None);
        assert_eq!(e.worn(NONE, true, 30_000.0), Some(Act::Pause), "both at once");
        assert_eq!(e.worn(LEFT, false, 31_000.0), None, "one of them is still out");
        assert_eq!(e.worn(BOTH, false, 32_000.0), Some(Act::Play));
    }

    #[test]
    fn the_other_one_in_the_ear_is_not_the_one_that_is_back() {
        let mut e = Ears::default();
        e.worn(LEFT, true, 0.0);
        assert_eq!(e.worn(NONE, true, 10_000.0), Some(Act::Pause));
        assert_eq!(e.worn(RIGHT, false, 11_000.0), None);
        assert_eq!(e.worn(BOTH, false, 12_000.0), Some(Act::Play));
        // The second one taken out later has to come back too.
        assert_eq!(e.worn(LEFT, true, 20_000.0), Some(Act::Pause));
        assert_eq!(e.worn(NONE, false, 21_000.0), None);
        assert_eq!(e.worn(RIGHT, false, 22_000.0), None);
        assert_eq!(e.worn(BOTH, false, 23_000.0), Some(Act::Play));
    }

    #[test]
    fn beginning_to_know_is_no_event() {
        let mut e = Ears::default();
        assert_eq!(e.worn(None, true, 0.0), None);
        assert_eq!(e.worn(NONE, true, 10_000.0), None);
        assert_eq!(e.worn(BOTH, false, 11_000.0), None);
        // Right after that they may still be finding out.
        assert_eq!(e.worn(LEFT, true, 12_000.0), None);
        assert_eq!(e.worn(BOTH, true, 14_000.0), None);
        assert_eq!(e.worn(LEFT, true, 15_000.0), Some(Act::Pause));
        // Not known for a while: what comes then starts nothing.
        assert_eq!(e.worn(None, false, 16_000.0), None);
        assert_eq!(e.worn(BOTH, false, 17_000.0), None);
        assert_eq!(e.worn(BOTH, false, 30_000.0), None);
    }

    #[test]
    fn only_our_own_pause_ends_by_itself() {
        // Paused already.
        let mut e = worn();
        assert_eq!(e.worn(LEFT, false, 10_000.0), None);
        assert_eq!(e.worn(BOTH, false, 11_000.0), None);
        // Something was pressed.
        assert_eq!(e.worn(LEFT, true, 20_000.0), Some(Act::Pause));
        e.touched();
        assert_eq!(e.worn(BOTH, false, 21_000.0), None);
        // Away for ten minutes.
        assert_eq!(e.worn(LEFT, true, 30_000.0), Some(Act::Pause));
        assert_eq!(e.worn(BOTH, false, 30_000.0 + LATE), None);
        // Somebody else started it meanwhile: it is no longer ours, and the next one taken out counts anew.
        assert_eq!(e.worn(LEFT, true, 1_000_000.0), Some(Act::Pause));
        assert_eq!(e.worn(NONE, true, 1_010_000.0), Some(Act::Pause));
        assert_eq!(e.worn(RIGHT, false, 1_011_000.0), None);
        assert_eq!(e.worn(LEFT, false, 1_012_000.0), None, "the right one is out now");
    }

    #[test]
    fn the_earphones_own_key_does_not_undo_it() {
        let mut e = worn();
        assert!(!e.echo(9_999.0));
        e.worn(LEFT, true, 10_000.0);
        assert!(e.echo(10_000.0) && e.echo(11_400.0) && !e.echo(11_600.0));
        e.worn(BOTH, false, 20_000.0);
        assert!(e.echo(20_500.0) && !e.echo(22_000.0));
    }

    #[test]
    fn only_headphones_that_are_gone_hold_the_music_back() {
        assert!(hold_back(true, false, false));
        assert!(!hold_back(true, true, false), "chosen in Windows");
        assert!(!hold_back(true, false, true), "other headphones are there");
        assert!(!hold_back(false, false, false), "a screen was switched off");
    }

    #[test]
    fn the_time_left_comes_from_three_falls_or_half_an_hour() {
        let mut f = Fall::default();
        // 1 % in 3 minutes.
        for m in 0..=8 {
            f.hear(80 - (m / 3) as u8, false, 1000 + m * 60);
        }
        assert_eq!(f.left(1480), None, "two falls");
        f.hear(77, false, 1000 + 9 * 60);
        assert_eq!(f.left(1540), Some(77 * 3));
        // In steps of ten, one fall is enough after half an hour.
        let mut f = Fall::default();
        for m in 0..30 {
            f.hear(if m < 20 { 90 } else { 80 }, false, m * 60);
        }
        assert_eq!(f.left(29 * 60), None);
        f.hear(80, false, 30 * 60);
        assert!(f.left(30 * 60).is_some_and(|m| (150..=250).contains(&m)), "{f:?}");
        // No fall says nothing, however long.
        let mut f = Fall::default();
        (0..100).for_each(|m| f.hear(100, false, m * 60));
        assert_eq!(f.left(99 * 60), None);
        // Three falls in a moment are a number put right.
        let mut f = Fall::default();
        (0..5).for_each(|s| f.hear(80 - s as u8, false, s * 10));
        assert_eq!(f.left(40), None);
    }

    #[test]
    fn the_time_left_is_forgotten() {
        let known = || {
            let mut f = Fall::default();
            (0..=10).for_each(|m| f.hear(80 - m as u8, false, m * 120));
            assert!(f.left(1200).is_some());
            f
        };
        let mut f = known();
        f.hear(70, true, 1210);
        assert_eq!(f.left(1210), None, "charging");
        let mut f = known();
        f.hear(71, false, 1210);
        assert_eq!(f.left(1210), None, "a rise");
        let mut f = known();
        assert_eq!(f.left(1200 + GAP + 1), None, "not heard for long");
        f.hear(69, false, 1200 + GAP + 1);
        assert_eq!(f.left(1200 + GAP + 1), None, "off meanwhile");
        // A clock that was put back breaks nothing.
        let mut f = known();
        f.hear(60, false, 5);
        f.left(0);
        f.hear(0, false, u64::MAX);
        f.left(u64::MAX);
    }

    #[test]
    fn the_time_left_is_told_in_round_words() {
        for (m, w) in [(0, "less than half an hour"), (20, "less than half an hour"), (30, "about half an hour"), (60, "about 1 h"), (85, "about 1.5 h"), (170, "about 3 h"), (231, "about 4 h"), (1439, "about 24 h"), (9999, "more than a day")] {
            assert_eq!(about(m), w, "{m}");
        }
    }

    #[test]
    fn the_modes_go_round() {
        assert_eq!((next(3, Some(0), None), next(3, Some(2), None)), (Some(1), Some(0)));
        // Unknown: most are switched off then, so the first press does something.
        assert_eq!(next(3, None, None), Some(1));
        // One that couldn't be had is passed over, and not the one that is on.
        assert_eq!((next(3, Some(0), Some(1)), next(3, Some(1), Some(2))), (Some(2), Some(0)));
        assert_eq!(next(2, Some(0), Some(1)), Some(1), "there is no other");
        assert_eq!((next(0, None, None), next(1, None, None), next(1, Some(0), None)), (None, None, None));
        assert_eq!((next(2, Some(usize::MAX), None), next(2, Some(0), Some(9))), (Some(1), Some(1)), "numbers that can't be");
    }

    #[test]
    fn each_output_gets_its_sound_back() {
        assert_eq!(sound(None, "a", true), Sound::Stay, "switched on just now");
        assert_eq!(sound(Some("a"), "a", true), Sound::Stay);
        assert_eq!(sound(Some("a"), "b", true), Sound::Take);
        assert_eq!(sound(Some("a"), "b", false), Sound::New);
    }
}
