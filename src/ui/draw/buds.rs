//! The kind of output in the last line, with the batteries of wireless ones. Its place only depends on the window and on the device.
use super::*;
use crate::buds::output::Kind;
use crate::ui::app::buds::Level;

/// Cells for "L 100 R 100 case 100", and for a word in place of the picture.
const ROOM: usize = 20;
const WORD: usize = 8;
/// Narrower windows show only the picture.
const WIDE: usize = 100;

impl Draw<'_> {
    /// Ends before `end`. Returns where it starts, or `end` when nothing is known.
    pub(super) fn output(&mut self, end: usize, y: usize) -> usize {
        let Some(s) = self.a.buds_sign() else { return end };
        let icon = if self.s.pics { 2 } else { WORD };
        let text = s.wireless && self.a.w >= WIDE;
        let n = icon + if text { ROOM + 1 } else { 0 };
        let from = end.saturating_sub(n);
        let (i, word) = match s.kind {
            Kind::Speakers => (Icon::Speakers, "speakers"),
            Kind::Wired => (Icon::Wired, "wired"),
            Kind::Usb => (Icon::Usb, "USB"),
            Kind::Screen => (Icon::Screen, "screen"),
            Kind::Wireless => (Icon::Wireless, "wireless"),
            Kind::Buds => (Icon::Buds, "earbuds"),
            Kind::Other => (Icon::Output, "output"),
        };
        let levels: Vec<Level> = s.sides.map_or(s.whole.into_iter().collect(), |p| p[..2].iter().flatten().copied().collect());
        let low = levels.iter().any(|l| l.low && !l.old);
        self.icon(from, y, i, word, self.th.pen(if low { Warn } else { H4 }));
        if text {
            let mut x = from + icon + 1;
            if let Some(sides) = s.sides {
                for (name, l) in ["L", "R", "case"].into_iter().zip(sides) {
                    x += self.s.text(x, y, 4, name, self.th.pen(Dim)) + 4;
                    self.level(x, y, l, "");
                    x += 1;
                }
            } else if s.whole.is_some() {
                self.s.text(x, y, 7, "battery", self.th.pen(Dim));
                self.level(x + 12, y, s.whole, "%");
            } else {
                self.s.text(x, y, ROOM, &cut(&s.name, ROOM), self.th.pen(Dim));
            }
        }
        self.s.hit(from, y, n, Act::Key(Key::Char('U')));
        from.saturating_sub(2)
    }

    /// A number that ends at `end`. Old ones are dim, and unknown ones a line.
    fn level(&mut self, end: usize, y: usize, l: Option<Level>, sign: &str) {
        let (t, pen) = match l {
            None => ("-".to_string(), self.th.pen(Dim)),
            Some(l) => (format!("{}{sign}", l.percent), if l.old { self.th.pen(Dim) } else { self.th.pen(if l.low { Warn } else if l.charging { H3 } else { Fg }).bold() }),
        };
        self.s.right(end, y, &t, pen);
    }
}
