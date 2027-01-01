//! The focus timer in the player. Its place has one width, so nothing moves while the time runs.
use super::*;

/// The word, a gap and up to "180:00".
const ROOM: usize = 12;

impl Draw<'_> {
    /// What the song leaves free beside itself while the timer runs. With three groups the timer has its own place.
    pub(super) fn focus_room(&self) -> usize {
        if self.a.trio() || self.a.focus_time().is_none() { 0 } else { ROOM + 1 }
    }

    /// Beside the buttons when there is room for three groups, otherwise at the right of the title.
    pub(super) fn focus_time(&mut self, top: usize) {
        let Some((word, time)) = self.a.focus_time() else { return };
        let (dim, lit) = (self.th.pen(Dim), self.th.pen(if word == "work" { H2 } else { H3 }).bold());
        let open = Act::Key(Key::Char('N'));
        let time = format!("{time:>6}");
        if self.a.trio() {
            // Two cells or more before the volume. Words as buttons are wider, and only rounds of 100 minutes need the sixth cell.
            let x = self.zones().1 + if self.s.pics { MID - 6 } else if self.a.focus_long() { MID - 4 } else { MID - 5 };
            self.s.text(x, top, 6, &format!("{word:>6}"), dim);
            self.s.text(x, top + 1, 6, &time, lit);
            (0..2).for_each(|i| self.s.hit(x, top + i, 6, open));
        } else {
            let x = self.a.w - 2 - ROOM;
            self.s.text(x, top, 5, word, dim);
            self.s.text(x + 6, top, 6, &time, lit);
            self.s.hit(x, top, ROOM, open);
        }
    }
}
