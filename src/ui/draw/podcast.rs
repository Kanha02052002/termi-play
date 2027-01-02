//! Episodes of podcasts have two lines: the title, and under it how far it was heard, its day and what it is about.
use super::*;

impl Draw<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pod_song(&mut self, p: usize, i: usize, t: &Track, f: From, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        let a = self.a;
        let th = self.th.clone();
        let (here, gone) = (a.now() == Some(t), a.has_failed(t));
        let ink = |r| if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(r).on(bg) };
        if here && !sel {
            self.icon(x + 1, y, Icon::Note, "on", th.pen(H3).on(bg).bold());
        }
        self.icon(x + 4, y, Icon::Plus, "add", ink(Dim));
        self.s.hit(x + 4, y, 3, Act::Button(p, i));
        let end = x + w - 1;
        let time = if gone { "gone".into() } else if t.secs > 0 { clock(t.secs) } else { String::new() };
        self.s.right(end, y, &time, ink(if gone { Warn } else { Dim }));
        let tone = if gone { Warn } else if here { H3 } else if a.pod_done(t) { Dim } else { Fg };
        self.s.text(x + 8, y, end.saturating_sub(x + 8 + 10), &t.title, ink(tone));
        self.pod_under(t, f, x, y + 1, w, bg, sel);
    }

    #[allow(clippy::too_many_arguments)]
    fn pod_under(&mut self, t: &Track, f: From, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        // The line under the last one of the pane belongs to the pane.
        if y >= 4 + self.a.lines(1) {
            return;
        }
        let (word, rest) = self.a.pod_line(t, f);
        let th = self.th.clone();
        let ink = |r| if sel { th.pen(SelFg).on(bg) } else { th.pen(r).on(bg) };
        self.s.fill(x, y, w, ' ', ink(Fg));
        let (mut at, end) = (x + 8, x + w - 1);
        if !word.is_empty() {
            at += self.s.text(at, y, end.saturating_sub(at).min(22), &word, ink(if self.a.pod_done(t) { Dim } else { H2 }).bold()) + 2;
        }
        self.s.text(at, y, end.saturating_sub(at), &rest, ink(Dim));
    }

    /// The second line alone, when the first has scrolled out above.
    pub(super) fn pod_below(&mut self, r: &Row, x: usize, y: usize, w: usize, bg: Color) {
        if let Row::Song(t, f @ (From::Episode(_) | From::Going(_))) = r {
            self.pod_under(t, *f, x, y, w, bg, false);
        }
    }
}
