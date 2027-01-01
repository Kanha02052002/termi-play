//! A grid of cells, and a painter that sends only the cells that changed.
//! Written for this program because song covers and icons are pictures inside the grid.
use super::app::Act;
use super::pic::{Pic, Pictures};
use super::theme::{Pen, Rgb, blend};
use std::fmt::Write;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, PartialEq, Debug)]
pub enum Glyph {
    Ch(char),
    /// Several characters that join into one sign, or a sign two cells wide.
    Joined(Box<str>),
    /// The first cell of a picture's row: picture, width in cells, rows in all, this row.
    Pic(Pic, u8, u8, u8),
    /// Covered by the glyph to the left.
    Tail,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Cell {
    pub glyph: Glyph,
    pub pen: Pen,
}

/// Terminals disagree about the width of these, so they get extra care.
fn hard(c: char) -> bool {
    let n = c as u32;
    n >= 0x300 && (matches!(n, 0x300..=0x36f | 0x483..=0x1fff | 0x200b..=0x200f | 0x2e80..=0xd7ff | 0xf900..=0xfffd) || n > 0xffff || c.width() == Some(2))
}

fn cluster_width(g: &str) -> usize {
    if g.contains('\u{fe0f}') {
        return 2;
    }
    g.chars().map(|c| if c.is_control() { 0 } else { c.width().unwrap_or(0) }).sum::<usize>().min(2)
}

/// Each sign of a text with its width. Control characters are dropped, so no title can send commands to the terminal.
fn signs(s: &str) -> impl Iterator<Item = (&str, usize)> {
    s.graphemes(true).map(|g| (g, cluster_width(g))).filter(|(g, n)| *n > 0 && !g.chars().any(char::is_control))
}

pub fn width(s: &str) -> usize {
    if s.bytes().all(|b| (32..127).contains(&b)) { s.len() } else { signs(s).map(|(_, n)| n).sum() }
}

/// Shorten to `n` cells, ending in … when something was cut.
pub fn cut(s: &str, n: usize) -> String {
    if width(s) <= n {
        return s.to_string();
    }
    let (mut o, mut w) = (String::new(), 0);
    for (g, k) in signs(s) {
        if w + k + 1 > n {
            break;
        }
        o.push_str(g);
        w += k;
    }
    if n > 0 {
        o.push('…');
    }
    o
}

pub struct Hit {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub act: Act,
}

/// A row the selection has just left: its colour now, what it goes over to, and how much of the bar is still there.
pub struct Left {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub bg: Rgb,
    pub ground: Rgb,
    pub k: f32,
}

pub struct Screen {
    pub w: usize,
    pub h: usize,
    pub cells: Vec<Cell>,
    pub hits: Vec<Hit>,
    pub left: Vec<Left>,
    /// Pictures can be shown.
    pub pics: bool,
}

impl Screen {
    pub fn new(w: usize, h: usize, pen: Pen, pics: bool) -> Screen {
        Screen { w, h, cells: vec![Cell { glyph: Glyph::Ch(' '), pen }; w * h], hits: Vec::new(), left: Vec::new(), pics }
    }

    /// Write at most `max` cells. Returns how many were used.
    pub fn text(&mut self, x: usize, y: usize, max: usize, s: &str, pen: Pen) -> usize {
        let max = max.min(self.w.saturating_sub(x));
        if y >= self.h || max == 0 {
            return 0;
        }
        let short;
        let s = if width(s) > max {
            short = cut(s, max);
            &short
        } else {
            s
        };
        let mut at = x;
        for (g, n) in signs(s) {
            let mut cs = g.chars();
            let first = cs.next().unwrap_or(' ');
            let glyph = if n == 1 && cs.next().is_none() && !hard(first) { Glyph::Ch(first) } else { Glyph::Joined(g.into()) };
            self.cells[y * self.w + at] = Cell { glyph, pen };
            for i in 1..n {
                self.cells[y * self.w + at + i] = Cell { glyph: Glyph::Tail, pen };
            }
            at += n;
        }
        at - x
    }

    /// Write ending at column `end` (not included). Returns where it starts.
    pub fn right(&mut self, end: usize, y: usize, s: &str, pen: Pen) -> usize {
        let x = end.saturating_sub(width(s));
        self.text(x, y, end - x, s, pen);
        x
    }

    pub fn fill(&mut self, x: usize, y: usize, w: usize, c: char, pen: Pen) {
        if y < self.h {
            for i in x..(x + w).min(self.w) {
                self.cells[y * self.w + i] = Cell { glyph: Glyph::Ch(c), pen };
            }
        }
    }

    /// Empty these cells before something is laid over what is there: a picture or a wide sign cut in half would break the line.
    pub fn clear(&mut self, x: usize, y: usize, w: usize) {
        if y >= self.h {
            return;
        }
        let row = &mut self.cells[y * self.w..(y + 1) * self.w];
        let (mut from, mut to) = (x.min(row.len()), (x + w).min(row.len()));
        while from > 0 && from < row.len() && row[from].glyph == Glyph::Tail {
            from -= 1;
        }
        while to < row.len() && row[to].glyph == Glyph::Tail {
            to += 1;
        }
        row[from..to].iter_mut().for_each(|c| c.glyph = Glyph::Ch(' '));
    }

    pub fn pic(&mut self, x: usize, y: usize, w: usize, rows: usize, pic: Pic, pen: Pen) {
        for r in 0..rows {
            if y + r < self.h && x + w <= self.w {
                let at = (y + r) * self.w + x;
                self.cells[at] = Cell { glyph: Glyph::Pic(pic, w as u8, rows as u8, r as u8), pen };
                for i in 1..w {
                    self.cells[at + i] = Cell { glyph: Glyph::Tail, pen };
                }
            }
        }
    }

    /// Show a part only `k` of the way: its text comes out of the background.
    pub fn fade(&mut self, x: usize, y: usize, w: usize, k: f32) {
        if k < 1.0 && y < self.h {
            for i in x..(x + w).min(self.w) {
                let p = &mut self.cells[y * self.w + i].pen;
                p.fg = blend(p.bg, p.fg, (k * 24.0).round() / 24.0);
            }
        }
    }

    pub fn hit(&mut self, x: usize, y: usize, w: usize, act: Act) {
        if w > 0 {
            self.hits.push(Hit { x, y, w, act });
        }
    }

    pub fn act_at(&self, x: usize, y: usize) -> Option<(Act, usize, usize)> {
        self.hits.iter().rev().find(|h| h.y == y && x >= h.x && x < h.x + h.w).map(|h| (h.act, x - h.x, h.w))
    }

    #[cfg(test)]
    pub fn row(&self, y: usize) -> String {
        self.cells[y * self.w..(y + 1) * self.w].iter().map(|c| match &c.glyph {
            Glyph::Ch(c) => c.to_string(),
            Glyph::Joined(s) => s.to_string(),
            Glyph::Pic(..) => "#".into(),
            Glyph::Tail => String::new(),
        }).collect()
    }
}

#[derive(Default)]
pub struct Painter {
    old: Vec<Cell>,
    w: usize,
    out: String,
}

fn joined(c: &Cell) -> bool {
    matches!(c.glyph, Glyph::Joined(_) | Glyph::Tail)
}

impl Painter {
    /// Forget what is on screen, so that everything is sent again.
    pub fn reset(&mut self) {
        self.old.clear();
    }

    /// The bytes that turn the last frame into this one. Empty when nothing changed.
    pub fn paint(&mut self, s: &Screen, pictures: &mut Pictures) -> &str {
        self.out.clear();
        let whole = self.old.len() != s.cells.len() || self.w != s.w;
        for y in 0..s.h {
            let row = &s.cells[y * s.w..(y + 1) * s.w];
            let was = if whole { None } else { Some(&self.old[y * s.w..(y + 1) * s.w]) };
            let same = |i: usize| was.is_some_and(|w| w[i] == row[i]);
            let mut i = 0;
            while i < s.w {
                if same(i) {
                    i += 1;
                    continue;
                }
                // Complex scripts are redrawn a whole run at a time, so their letters can join.
                let mut from = i;
                while from > 0 && (row[from].glyph == Glyph::Tail || (joined(&row[from]) && joined(&row[from - 1]))) {
                    from -= 1;
                }
                let mut end = i;
                for j in i + 1..s.w.min(i + 400) {
                    if j - end > 6 {
                        break;
                    }
                    if !same(j) {
                        end = j;
                    }
                }
                while end + 1 < s.w && (row[end + 1].glyph == Glyph::Tail || (joined(&row[end]) && joined(&row[end + 1]))) {
                    end += 1;
                }
                run(&mut self.out, row, y, from, end, pictures);
                i = end + 1;
            }
        }
        if !self.out.is_empty() {
            self.out.push_str("\x1b[0m");
        }
        self.old.clone_from(&s.cells);
        self.w = s.w;
        &self.out
    }
}

fn run(o: &mut String, row: &[Cell], y: usize, from: usize, end: usize, pictures: &mut Pictures) {
    let _ = write!(o, "\x1b[{};{}H", y + 1, from + 1);
    let mut pen = None;
    let mut i = from;
    while i <= end {
        let c = &row[i];
        if pen != Some(c.pen) {
            colours(o, c.pen);
            pen = Some(c.pen);
        }
        match &c.glyph {
            Glyph::Ch(ch) => {
                o.push(*ch);
                i += 1;
            }
            Glyph::Tail => i += 1,
            Glyph::Pic(p, w, rows, r) => {
                let w = *w as usize;
                for _ in 0..w {
                    o.push(' ');
                }
                let _ = write!(o, "\x1b[{}G", i + 1);
                pictures.row(o, *p, w, *rows as usize, *r as usize, c.pen);
                i += w;
                let _ = write!(o, "\x1b[{};{}H", y + 1, i + 1);
            }
            Glyph::Joined(_) => {
                let mut j = i;
                while j <= end && joined(&row[j]) && row[j].pen == c.pen {
                    j += 1;
                }
                for _ in i..j {
                    o.push(' ');
                }
                let _ = write!(o, "\x1b[{}G", i + 1);
                for c in &row[i..j] {
                    if let Glyph::Joined(t) = &c.glyph {
                        o.push_str(t);
                    }
                }
                let _ = write!(o, "\x1b[{}G", j + 1);
                i = j;
            }
        }
    }
}

fn colours(o: &mut String, p: Pen) {
    o.push_str("\x1b[0");
    if p.bold {
        o.push_str(";1");
    }
    if p.reverse {
        o.push_str(";7");
    }
    if let Some([r, g, b]) = p.fg {
        let _ = write!(o, ";38;2;{r};{g};{b}");
    }
    if let Some([r, g, b]) = p.bg {
        let _ = write!(o, ";48;2;{r};{g};{b}");
    }
    o.push('m');
}
