//! Rows of followed artists and of what is new from them.
use super::*;
use crate::ui::app::follow::FollowRow;

impl Draw<'_> {
    /// "new" before the row. Its place is always kept free, so nothing moves when it goes.
    fn follow_mark(&mut self, n: usize, x: usize, y: usize, bg: Color) {
        if self.a.artists.news(n).is_some_and(|(_, r)| !r.seen) {
            let pen = self.th.pen(Accent).on(bg).bold();
            self.s.text(x, y, 3, "new", pen);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow_song(&mut self, p: usize, i: usize, t: &Track, n: usize, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        self.song(p, i, t, From::News(n), x, y, w, bg, sel);
        if !sel && self.a.now() != Some(t) {
            self.follow_mark(n, x, y, bg);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow_row(&mut self, r: FollowRow, p: usize, i: usize, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        let a = self.a;
        let th = self.th.clone();
        let ink = |r| if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(r).on(bg) };
        let (from, end) = (x + 4, x + w - 1);
        let (at, room) = (x + 8, end.saturating_sub(x + 8));
        match r {
            FollowRow::News(n) => {
                let Some((who, r)) = a.artists.news(n) else { return };
                if !sel {
                    self.follow_mark(n, x, y, bg);
                }
                self.icon(from, y, Icon::Note, "all", ink(H4));
                let tw = (room * 6 / 10).min(54);
                self.s.text(at, y, tw.saturating_sub(2), &r.name, ink(Fg));
                self.s.text(at + tw, y, (room - tw).min(40), &App::follow_by(who, r), ink(Dim));
            }
            FollowRow::Artist(n) => {
                let Some(who) = a.artists.all.artists.get(n) else { return };
                self.icon(from, y, Icon::Cross, "cut", ink(Dim));
                self.s.hit(from, y, 3, Act::Button(p, i));
                let tw = (room * 4 / 10).min(34);
                self.s.text(at, y, tw.saturating_sub(2), &who.name, ink(Fg));
                self.s.text(at + tw, y, room.saturating_sub(tw + 14), &App::follow_last(who), ink(Dim));
                self.s.right(end, y, &a.follow_when(who), ink(Dim));
            }
            FollowRow::Choice(n) => {
                let Some(c) = a.artists.choice(n) else { return };
                let tw = (room * 6 / 10).min(54);
                self.s.text(from, y, tw + 2, &c.name, ink(Fg));
                self.s.text(at + tw, y, room - tw, if a.artists.all.get(&c.id).is_some() { "you follow them" } else { &c.about }, ink(Dim));
            }
        }
    }
}
