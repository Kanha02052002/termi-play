//! Focus: a round of work, then a break, and again. Only the times are here; what happens to the music is in `ui/app/focus.rs`.
//! It counts on the real clock, so a PC that was asleep doesn't make a round longer. The time is always handed in.
use serde::{Deserialize, Serialize};

/// Work and break in minutes, offered ready made.
pub const READY: [(u16, u16); 2] = [(25, 5), (50, 10)];
const WORK: (u16, u16) = (5, 180);
const REST: (u16, u16) = (1, 60);

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Phase {
    Work,
    Rest,
}

/// What the user chose, kept in the settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub work: u16,
    pub rest: u16,
    /// The user's own lengths, kept while ready made ones are used.
    pub own: (u16, u16),
    /// The playlist made here that plays in the break; None for no music.
    pub list: Option<u64>,
}

impl Default for Plan {
    fn default() -> Self {
        Plan { work: 25, rest: 5, own: (45, 15), list: None }
    }
}

/// A line of the page that left and right change.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Length {
    Both,
    Work,
    Rest,
}

impl Plan {
    /// Minutes, also when the file holds nonsense.
    pub fn minutes(&self, p: Phase) -> u16 {
        match p {
            Phase::Work => self.work.clamp(WORK.0, WORK.1),
            Phase::Rest => self.rest.clamp(REST.0, REST.1),
        }
    }

    fn seconds(&self, p: Phase) -> u64 {
        self.minutes(p) as u64 * 60
    }

    fn ready(&self) -> Option<usize> {
        READY.iter().position(|r| *r == (self.work, self.rest))
    }

    /// One step up or down. Lengths end at their limits, the choice between them goes round.
    pub fn change(&mut self, l: Length, d: i32) {
        let step = |v: u16, by: i32, (lo, hi): (u16, u16)| (v as i32 + d.signum() * by).clamp(lo as i32, hi as i32) as u16;
        match l {
            Length::Both => {
                let n = (self.ready().unwrap_or(READY.len()) as i32 + d.signum()).rem_euclid(READY.len() as i32 + 1) as usize;
                (self.work, self.rest) = READY.get(n).copied().unwrap_or(self.own);
            }
            Length::Work => self.work = step(self.work, 5, WORK),
            Length::Rest => self.rest = step(self.rest, 1, REST),
        }
        if l != Length::Both {
            self.own = (self.work, self.rest);
        }
    }

    /// Name, value and explanation, as on the settings page.
    pub fn line(&self, l: Length) -> (&'static str, String, &'static str) {
        match l {
            Length::Both => ("Lengths", if self.ready().is_some() { format!("{} / {}", self.work, self.rest) } else { "your own".into() }, "minutes of work and of break"),
            Length::Work => ("Work", format!("{} min", self.minutes(Phase::Work)), "a change counts from the next round on"),
            Length::Rest => ("Break", format!("{} min", self.minutes(Phase::Rest)), "a change counts from the next break on"),
        }
    }
}

/// A round of work or a break that is under way. Times are seconds since 1970.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Run {
    pub phase: Phase,
    ends: u64,
    of: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn {
    Same,
    Next(Run),
    /// The PC was asleep until even the next part was over.
    Missed,
}

impl Run {
    pub fn start(plan: &Plan, phase: Phase, now: u64) -> Run {
        let of = plan.seconds(phase);
        Run { phase, ends: now + of, of }
    }

    /// What follows when this is over or cut short now.
    pub fn next(&self, plan: &Plan, now: u64) -> Run {
        Run::start(plan, if self.phase == Phase::Work { Phase::Rest } else { Phase::Work }, now)
    }

    pub fn left(&self, now: u64) -> u64 {
        self.ends.saturating_sub(now).min(self.of)
    }

    /// Still under way; a file may say anything.
    pub fn holds(&self, now: u64) -> bool {
        self.ends > now && self.ends - now <= self.of && self.of <= WORK.1 as u64 * 60
    }

    /// Look at the clock. However much time has passed, there is at most one change.
    pub fn step(&mut self, plan: &Plan, now: u64) -> Turn {
        if now < self.ends {
            // The clock was set back, and waiting longer than the whole part helps nobody.
            self.ends = self.ends.min(now + self.of);
            return Turn::Same;
        }
        // It began when this part ended, whenever that was noticed.
        let next = self.next(plan, self.ends);
        if next.ends > now { Turn::Next(next) } else { Turn::Missed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: u64 = 1_800_000_000;

    #[test]
    fn work_and_break_take_turns_without_drifting() {
        let p = Plan::default();
        let mut r = Run::start(&p, Phase::Work, T);
        assert_eq!((r.left(T), r.left(T + 1), r.left(T + 9999)), (1500, 1499, 0));
        assert_eq!(r.step(&p, T + 1499), Turn::Same);
        // Noticed two seconds late: the break still ends on time.
        let Turn::Next(mut b) = r.step(&p, T + 1502) else { panic!() };
        assert_eq!((b.phase, b.left(T + 1502)), (Phase::Rest, 298));
        let Turn::Next(w) = b.step(&p, T + 1800) else { panic!() };
        assert_eq!((w.phase, w.left(T + 1800)), (Phase::Work, 1500));
    }

    #[test]
    fn a_sleeping_pc_never_runs_through_missed_parts() {
        let p = Plan::default();
        let r = Run::start(&p, Phase::Work, T);
        // Asleep within the work: less is left.
        assert_eq!((r.clone().step(&p, T + 1200), r.left(T + 1200)), (Turn::Same, 300));
        // Awake in the middle of the break, and after it.
        assert!(matches!(r.clone().step(&p, T + 1700), Turn::Next(b) if b.phase == Phase::Rest && b.left(T + 1700) == 100));
        assert_eq!(r.clone().step(&p, T + 1800), Turn::Missed);
        assert_eq!(r.clone().step(&p, T + 86_400), Turn::Missed);
    }

    #[test]
    fn a_clock_that_is_set_back_starts_the_part_again_at_most() {
        let p = Plan::default();
        let mut r = Run::start(&p, Phase::Rest, T);
        assert_eq!(r.step(&p, T - 7200), Turn::Same);
        assert_eq!(r.left(T - 7200), 300);
        assert!(matches!(r.step(&p, T - 7200 + 300), Turn::Next(_)));
    }

    #[test]
    fn lengths_have_limits_and_own_ones_are_kept() {
        let mut p = Plan::default();
        p.change(Length::Both, 1);
        assert_eq!((p.work, p.rest), (50, 10));
        p.change(Length::Both, 1);
        assert_eq!((p.work, p.rest, p.line(Length::Both).1.as_str()), (45, 15, "your own"));
        (0..99).for_each(|_| p.change(Length::Work, 1));
        (0..99).for_each(|_| p.change(Length::Rest, -1));
        assert_eq!((p.work, p.rest), (180, 1));
        p.change(Length::Both, 1);
        assert_eq!((p.work, p.rest), (25, 5));
        p.change(Length::Both, -1);
        assert_eq!((p.work, p.rest), (180, 1));
    }

    #[test]
    fn files_with_nonsense_or_nothing_are_fine() {
        let p: Plan = serde_json::from_str("{}").unwrap();
        assert_eq!(p, Plan::default());
        let p: Plan = serde_json::from_str(r#"{"work":0,"rest":65535}"#).unwrap();
        assert_eq!((p.minutes(Phase::Work), p.minutes(Phase::Rest)), (5, 60));
        let r: Run = serde_json::from_str(r#"{"phase":"Work","ends":18446744073709551615,"of":18446744073709551615}"#).unwrap();
        assert!(!r.holds(T));
        assert!(Run::start(&p, Phase::Work, T).holds(T + 5) && !Run::start(&p, Phase::Work, T).holds(T + 300));
    }
}
