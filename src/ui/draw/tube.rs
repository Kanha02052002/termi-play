//! Rows of the page with all of YouTube. A video has two lines, so that its title, channel, age and views fit into narrow windows too.
use super::*;
use crate::tube::{Entry, Mark, Video};
use crate::ui::app::tube::{TubeRow, video};

fn sign(m: Mark) -> &'static str {
    match m {
        Mark::None => "",
        Mark::Short => "Short",
        Mark::Live => "Live",
        Mark::Soon => "Not out yet",
        Mark::Members => "Members only",
    }
}

impl Draw<'_> {
    fn tube_video(&self, i: usize) -> Option<&Video> {
        self.a.tube.view().entries.get(i).and_then(video)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tube_song(&mut self, p: usize, i: usize, t: &Track, n: usize, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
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
        self.s.text(x + 8, y, end.saturating_sub(x + 8 + 10), &t.title, ink(if gone { Warn } else if here { H3 } else { Fg }));
        self.tube_under(n, x, y + 1, w, bg, sel);
    }

    pub(super) fn tube_row(&mut self, r: TubeRow, i: usize, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        let a = self.a;
        let th = self.th.clone();
        let ink = |r| if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(r).on(bg) };
        let (from, end) = (x + 4, x + w - 1);
        match r {
            TubeRow::Switch => {
                let mut at = from;
                for (name, d, on) in [(" Music ", -1, !a.set.tube.all), (" All of YouTube ", 1, a.set.tube.all)] {
                    let n = self.s.text(at, y, end.saturating_sub(at), name, if on { th.chip(Accent) } else { ink(Dim) });
                    self.s.hit(at, y, n, Act::Step(i, d));
                    at += n + 1;
                }
            }
            TubeRow::Video(n) => {
                let Some(v) = self.tube_video(n) else { return };
                let title = v.track.title.clone();
                self.s.text(x + 8, y, end.saturating_sub(x + 8), &title, ink(Dim));
                self.tube_under(n, x, y + 1, w, bg, sel);
            }
            TubeRow::Item(n) => {
                let (name, about) = match a.tube.view().entries.get(n) {
                    Some(Entry::Channel { name, about, .. }) => {
                        self.logo(from, y, Service::YouTube, bg);
                        (name.as_str(), about.as_str())
                    }
                    Some(Entry::List { name, about, .. }) => {
                        self.icon(from, y, Icon::Note, "all", ink(H4));
                        (name.as_str(), about.as_str())
                    }
                    Some(Entry::Tab { name, .. }) => {
                        self.s.text(from, y, end - from, name, ink(Accent));
                        return;
                    }
                    _ => return,
                };
                let room = end.saturating_sub(x + 8);
                let tw = (room * 6 / 10).min(54);
                self.s.text(x + 8, y, tw.saturating_sub(2), name, ink(Fg));
                self.s.text(x + 8 + tw, y, (room - tw).min(40), about, ink(Dim));
            }
        }
    }

    /// The second line of a video: what kind it is, its channel, age and views.
    fn tube_under(&mut self, n: usize, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        // The line under the last one of the pane belongs to the pane.
        if y >= 4 + self.a.lines(1) {
            return;
        }
        let Some(v) = self.tube_video(n) else { return };
        let (word, tone) = (sign(v.mark), if v.mark == Mark::Live { Warn } else { H2 });
        let about = [&*v.track.artist, &v.age, &v.views].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let th = self.th.clone();
        let ink = |r| if sel { th.pen(SelFg).on(bg) } else { th.pen(r).on(bg) };
        self.s.fill(x, y, w, ' ', ink(Fg));
        let mut at = x + 8;
        if !word.is_empty() {
            at += self.s.text(at, y, 12, word, ink(tone).bold()) + 2;
        }
        self.s.text(at, y, (x + w - 1).saturating_sub(at), &about, ink(Dim));
    }

    /// The second line alone, when the first has scrolled out above.
    pub(super) fn tube_below(&mut self, r: &Row, x: usize, y: usize, w: usize, bg: Color) {
        if let Row::Song(_, From::Tube(n)) | Row::Tube(TubeRow::Video(n)) = r {
            self.tube_under(*n, x, y, w, bg, false);
        }
    }
}
