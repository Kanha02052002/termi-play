//! Icons, service logos and song covers, drawn as small pictures (sixel) in the grid.
use super::theme::{Pen, Rgb};
use crate::energy::LEVELS;
use crate::model::Service;
use std::collections::HashMap;
use std::fmt::Write;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Previous,
    Plus,
    Cross,
    Up,
    Down,
    Left,
    Right,
    Shuffle,
    Repeat,
    RepeatOne,
    Volume,
    Muted,
    Search,
    Note,
    /// The kinds of output.
    Speakers,
    Wired,
    Usb,
    Screen,
    Wireless,
    Buds,
    Output,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Pic {
    Icon(Icon),
    Logo(Service),
    AppleMusic,
    /// TermiPlay's own mark.
    Mark,
    /// Cover number, the cover it replaces (0 for none), and how far the change is, 0 to 24.
    Cover(u32, u32, u8),
    /// One cell of the song's progress: how many dots are played, the colour of the rest, and how loud the song is there (0 when unknown).
    Line(u8, Rgb, u8),
    /// One cell of the volume wedge: which cell of how many, how many dots are on, and the colour of the rest.
    Wedge(u8, u8, u8, Rgb),
}

fn inside(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    let dx = (x0 + r - x).max(x - (x1 - r)).max(0.0);
    let dy = (y0 + r - y).max(y - (y1 - r)).max(0.0);
    dx.hypot(dy) <= r && x >= x0 && x <= x1 && y >= y0 && y <= y1
}

/// A thick line with round ends.
fn stroke(x: f32, y: f32, a: (f32, f32), b: (f32, f32), thick: f32) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy) <= thick
}

fn triangle(x: f32, y: f32, left: f32, right: f32, half: f32) -> bool {
    x >= left && x <= right && (y - 0.5).abs() <= half * (right - x) / (right - left)
}

/// Is this point (0 to 1 across and down) part of the icon?
fn icon(i: Icon, x: f32, y: f32) -> bool {
    let ring = |cx: f32, cy: f32, r: f32, t: f32| ((x - cx).hypot(y - cy) - r).abs() <= t;
    match i {
        Icon::Play => triangle(x, y, 0.24, 0.84, 0.36),
        Icon::Pause => inside(x, y, 0.24, 0.16, 0.42, 0.84, 0.05) || inside(x, y, 0.58, 0.16, 0.76, 0.84, 0.05),
        Icon::Next => triangle(x, y, 0.18, 0.66, 0.32) || inside(x, y, 0.68, 0.18, 0.81, 0.82, 0.04),
        Icon::Previous => icon(Icon::Next, 1.0 - x, y),
        Icon::Plus => stroke(x, y, (0.5, 0.22), (0.5, 0.78), 0.06) || stroke(x, y, (0.22, 0.5), (0.78, 0.5), 0.06),
        Icon::Cross => stroke(x, y, (0.29, 0.29), (0.71, 0.71), 0.06) || stroke(x, y, (0.71, 0.29), (0.29, 0.71), 0.06),
        Icon::Up => stroke(x, y, (0.25, 0.62), (0.5, 0.36), 0.065) || stroke(x, y, (0.5, 0.36), (0.75, 0.62), 0.065),
        Icon::Down => icon(Icon::Up, x, 1.0 - y),
        Icon::Left => icon(Icon::Up, y, x),
        Icon::Right => icon(Icon::Up, y, 1.0 - x),
        Icon::Shuffle => {
            let way = |y: f32| stroke(x, y, (0.1, 0.3), (0.3, 0.3), 0.05) || stroke(x, y, (0.3, 0.3), (0.62, 0.7), 0.05) || stroke(x, y, (0.62, 0.7), (0.88, 0.7), 0.05) || stroke(x, y, (0.76, 0.57), (0.9, 0.7), 0.05) || stroke(x, y, (0.76, 0.83), (0.9, 0.7), 0.05);
            way(y) || way(1.0 - y)
        }
        Icon::Repeat | Icon::RepeatOne => {
            let half = |x: f32, y: f32| stroke(x, y, (0.14, 0.52), (0.14, 0.38), 0.05) || stroke(x, y, (0.14, 0.38), (0.24, 0.28), 0.05) || stroke(x, y, (0.24, 0.28), (0.84, 0.28), 0.05) || stroke(x, y, (0.72, 0.14), (0.86, 0.28), 0.05) || stroke(x, y, (0.72, 0.42), (0.86, 0.28), 0.05);
            half(x, y) || half(1.0 - x, 1.0 - y) || (i == Icon::RepeatOne && inside(x, y, 0.45, 0.4, 0.55, 0.6, 0.02))
        }
        Icon::Volume | Icon::Muted => {
            let body = inside(x, y, 0.08, 0.37, 0.3, 0.63, 0.03) || (x > 0.2 && x < 0.46 && (y - 0.5).abs() < 0.1 + (x - 0.2) * 0.9);
            let side = if i == Icon::Muted { stroke(x, y, (0.6, 0.38), (0.86, 0.62), 0.05) || stroke(x, y, (0.86, 0.38), (0.6, 0.62), 0.05) } else { x > 0.5 && (y - 0.5).abs() < (x - 0.36) * 1.1 && (ring(0.42, 0.5, 0.2, 0.045) || ring(0.42, 0.5, 0.38, 0.045)) };
            body || side
        }
        Icon::Speakers => inside(x, y, 0.24, 0.08, 0.76, 0.92, 0.08) && (x - 0.5).hypot(y - 0.27) > 0.09 && !ring(0.5, 0.63, 0.155, 0.045),
        // Cups and a bow over the head. Their cables meet below; without one, the sound comes through the air.
        Icon::Wired | Icon::Wireless => {
            let y = if i == Icon::Wired { y + 0.1 } else { y };
            let bow = ring(0.5, 0.5, 0.36, 0.05) && y < 0.52;
            let cups = inside(x, y, 0.1, 0.5, 0.3, 0.82, 0.07) || inside(x, y, 0.7, 0.5, 0.9, 0.82, 0.07);
            let more = if i == Icon::Wired { { let side = (x - 0.5).abs(); stroke(side, y, (0.3, 0.74), (0.0, 0.9), 0.04) || stroke(x, y, (0.5, 0.9), (0.5, 1.04), 0.045) } } else { y < 0.66 && (y - 0.7).abs() > (x - 0.5).abs() * 0.9 && (ring(0.5, 0.7, 0.14, 0.035) || ring(0.5, 0.7, 0.26, 0.035)) };
            bow || cups || more
        }
        Icon::Usb => {
            let stem = stroke(x, y, (0.5, 0.2), (0.5, 0.8), 0.045) || (y > 0.06 && y < 0.24 && (x - 0.5).abs() < (y - 0.06) * 0.62);
            let arms = stroke(x, y, (0.5, 0.66), (0.26, 0.52), 0.04) || stroke(x, y, (0.26, 0.52), (0.26, 0.4), 0.04) || stroke(x, y, (0.5, 0.56), (0.74, 0.42), 0.04) || stroke(x, y, (0.74, 0.42), (0.74, 0.34), 0.04);
            stem || arms || (x - 0.5).hypot(y - 0.84) < 0.1 || (x - 0.26).hypot(y - 0.37) < 0.085 || inside(x, y, 0.66, 0.24, 0.82, 0.4, 0.01)
        }
        Icon::Screen => (inside(x, y, 0.06, 0.16, 0.94, 0.74, 0.06) && !inside(x, y, 0.15, 0.25, 0.85, 0.65, 0.02)) || stroke(x, y, (0.32, 0.86), (0.68, 0.86), 0.045),
        // Two earbuds with their stems, one the mirror of the other.
        Icon::Buds => {
            let x = (x - 0.5).abs();
            (x - 0.24).hypot(y - 0.32) < 0.16 || inside(x, y, 0.26, 0.3, 0.4, 0.86, 0.07) || inside(x, y, 0.05, 0.25, 0.2, 0.39, 0.05)
        }
        // Sound in a ring: something plays, and nobody says what.
        Icon::Output => ring(0.5, 0.5, 0.4, 0.05) || inside(x, y, 0.28, 0.4, 0.37, 0.6, 0.03) || inside(x, y, 0.455, 0.28, 0.545, 0.72, 0.03) || inside(x, y, 0.63, 0.36, 0.72, 0.64, 0.03),
        Icon::Search => ring(0.43, 0.43, 0.26, 0.06) || stroke(x, y, (0.63, 0.63), (0.84, 0.84), 0.07),
        Icon::Note => ((x - 0.34) / 0.15).hypot((y - 0.76) / 0.11) < 1.0 || stroke(x, y, (0.45, 0.74), (0.45, 0.16), 0.045) || stroke(x, y, (0.45, 0.18), (0.74, 0.34), 0.06),
    }
}

/// TermiPlay's mark: three level bars that step down into a play button. It is set on 16 by 16 dots, so the smallest icon is sharp.
pub fn mark(x: f32, y: f32) -> Option<Rgb> {
    if !inside(x, y, 0.0, 0.0, 1.0, 1.0, 3.0 / 16.0) {
        return None;
    }
    let bar = |left: f32, half: f32| x * 16.0 >= left && x * 16.0 < left + 3.0 && (y * 16.0 - 8.0).abs() < half;
    Some(if bar(3.0, 6.0) || bar(7.0, 4.0) || bar(11.0, 2.0) { [16, 19, 28] } else { [255, 193, 69] })
}

/// Dots of the progress line from top to bottom, for the played part and for the rest, in a row `h` dots high. Level 0 is a place nobody knows yet.
fn weight(level: u8, h: usize) -> (usize, usize) {
    let Some(l) = level.checked_sub(1).map(|l| l.min(LEVELS - 1) as usize) else { return ((h / 5).max(3), (h / 14).max(1)) };
    // As even or odd as the row, so that all parts have the same middle.
    let dots = |part: usize| { let t = (h * part / 100).max(1); t + (h - t) % 2 };
    let rest = dots([10, 10, 20, 20, 30, 30, 40, 40][l]);
    // The played part is always the thicker one: in grey themes the colour alone wouldn't tell them apart.
    (dots([20, 20, 30, 30, 40, 40, 50, 60][l]).max(rest + 2), rest)
}

/// A drawn sign as n by n dots of red, green, blue and cover, for pictures outside the terminal.
#[cfg(test)]
pub fn sample(p: Pic, n: usize) -> Vec<[u8; 4]> {
    (0..n * n).map(|i| {
        let mut c = [0f32; 4];
        for s in 0..16 {
            let u = ((i % n) as f32 + ((s % 4) as f32 + 0.5) / 4.0) / n as f32;
            let v = ((i / n) as f32 + ((s / 4) as f32 + 0.5) / 4.0) / n as f32;
            if let Some(d) = if let Pic::Icon(k) = p { icon(k, u, v).then_some([255; 3]) } else { logo(p, u, v) } {
                (0..3).for_each(|m| c[m] += d[m] as f32);
                c[3] += 1.0;
            }
        }
        let k = c[3].max(1.0);
        [(c[0] / k) as u8, (c[1] / k) as u8, (c[2] / k) as u8, (c[3] * 255.0 / 16.0) as u8]
    }).collect()
}

fn logo(p: Pic, x: f32, y: f32) -> Option<Rgb> {
    if p == Pic::Mark {
        return mark(x, y);
    }
    // The mark keeps clear space around it.
    let (x, y) = ((x - 0.5) / 0.9 + 0.5, (y - 0.5) / 0.9 + 0.5);
    match p {
        Pic::Logo(Service::Spotify) => {
            let arc = |half: f32, top: f32, sag: f32, thick: f32| {
                let r = (half * half + sag * sag) / (2.0 * sag);
                ((x - 0.49).hypot(y - top - r) - r).abs() < thick && (x - 0.49).abs() <= half && y < top + sag + thick
            };
            if (x - 0.5).hypot(y - 0.5) > 0.49 {
                None
            } else if arc(0.29, 0.29, 0.085, 0.042) || arc(0.245, 0.455, 0.072, 0.036) || arc(0.2, 0.61, 0.058, 0.03) {
                Some([18, 18, 18])
            } else {
                Some([30, 215, 96])
            }
        }
        Pic::Logo(Service::YouTube) => {
            if !inside(x, y, 0.01, 0.15, 0.99, 0.85, 0.17) {
                None
            } else if x > 0.39 && x < 0.67 && (y - 0.5).abs() < (0.67 - x) * 0.6 {
                Some([255; 3])
            } else {
                Some([255, 0, 0])
            }
        }
        // A microphone.
        Pic::Logo(Service::Podcast) => {
            if !inside(x, y, 0.02, 0.02, 0.98, 0.98, 0.22) {
                return None;
            }
            let head = ((x - 0.5) / 0.12).hypot((y - y.clamp(0.29, 0.47)) / 0.12) < 1.0;
            let bow = ((x - 0.5).hypot(y - 0.45) - 0.22).abs() < 0.035 && y > 0.45;
            let foot = ((x - 0.5).abs() < 0.035 && y > 0.66 && y < 0.82) || ((y - 0.8).abs() < 0.035 && (x - 0.5).abs() < 0.14);
            Some(if head || bow || foot { [255; 3] } else { [150, 70, 210] })
        }
        _ => {
            if !inside(x, y, 0.02, 0.02, 0.98, 0.98, 0.22) {
                return None;
            }
            let slope = (0.72 - x) * 0.17;
            let top = y > 0.2 + slope && y < 0.33 + slope && x > 0.36 && x < 0.74;
            let stems = ((x - 0.39).abs() < 0.035 && y > 0.27 && y < 0.7) || ((x - 0.71).abs() < 0.035 && y > 0.22 && y < 0.63);
            let heads = ((x - 0.325) / 0.105).hypot((y - 0.71) / 0.085) < 1.0 || ((x - 0.645) / 0.105).hypot((y - 0.64) / 0.085) < 1.0;
            Some(if top || stems || heads { [255; 3] } else { [251, (92.0 - 56.0 * y) as u8, (116.0 - 50.0 * y) as u8] })
        }
    }
}

/// A square cover, kept small: 160 dots a side is more than any window shows.
struct Cover {
    id: u32,
    side: usize,
    dots: Vec<u8>,
}

const SIDE: usize = 160;
const KEEP: usize = 4;

/// What was asked for, its size in cells, which row, and the two colours it was mixed with.
type Key = (Pic, u8, u8, u8, Option<Rgb>, Rgb);

pub struct Pictures {
    /// Size of one cell in dots.
    pub cell: (usize, usize),
    /// How much taller than wide the terminal shows a dot. Square pictures are drawn flatter by as much.
    tall: f32,
    covers: Vec<Cover>,
    last: u32,
    ready: HashMap<Key, Rc<str>>,
    held: usize,
}

impl Pictures {
    pub fn new(cell: (usize, usize)) -> Pictures {
        Pictures { cell, tall: 1.0, covers: Vec::new(), last: 0, ready: HashMap::new(), held: 0 }
    }

    /// Keep a cover. Returns its number.
    pub fn add(&mut self, (dots, side): Small) -> u32 {
        self.last += 1;
        self.covers.push(Cover { id: self.last, side, dots });
        if self.covers.len() > KEEP {
            self.covers.remove(0);
        }
        self.last
    }

    /// Add one row of a picture to `o`.
    /// The size of a cell on the screen. Windows Terminal says 10 x 20 whatever it is, and stretches pictures to fit.
    pub fn real(&mut self, cell: Option<(f32, f32)>) {
        let tall = cell.map_or(1.0, |(w, h)| (h / self.cell.1 as f32) / (w / self.cell.0 as f32));
        // Anything else was measured wrong, as in a window that is split.
        let tall = if (0.9..1.2).contains(&tall) { tall } else { 1.0 };
        if (tall - self.tall).abs() > 0.005 {
            self.tall = tall;
            self.ready.clear();
            self.held = 0;
        }
    }

    pub fn row(&mut self, o: &mut String, p: Pic, w: usize, rows: usize, row: usize, pen: Pen) {
        let Some(bg) = pen.bg else { return };
        let key: Key = (p, w as u8, rows as u8, row as u8, if matches!(p, Pic::Icon(_) | Pic::Line(..) | Pic::Wedge(..)) { pen.fg } else { None }, bg);
        if let Some(s) = self.ready.get(&key) {
            o.push_str(s);
            return;
        }
        let s: Rc<str> = self.draw(p, w * self.cell.0, self.cell.1 * rows, row * self.cell.1, self.cell.1, pen.fg.unwrap_or([255; 3]), bg).into();
        o.push_str(&s);
        // Steps of a change are seen once; keeping them would only use memory.
        let passing = matches!(p, Pic::Cover(_, _, k) if k < 24) || matches!(p, Pic::Line(n, ..) | Pic::Wedge(_, _, n, _) if n > 0 && (n as usize) < self.cell.0);
        if !passing {
            self.held += s.len();
            if self.held > 400_000 {
                self.ready.clear();
                self.held = s.len();
            }
            self.ready.insert(key, s);
        }
    }

    fn draw(&self, p: Pic, w: usize, full: usize, y0: usize, h: usize, fg: Rgb, bg: Rgb) -> String {
        let side = w.min((full as f32 * self.tall).round() as usize);
        let high = ((side as f32 / self.tall).round() as usize).clamp(1, full);
        let (left, top) = ((w - side) / 2, (full - high) / 2);
        let mut dots: Vec<Option<[f32; 3]>> = vec![None; w * h];
        if let Pic::Cover(id, old, k) = p {
            let at = |id: u32| self.covers.iter().find(|c| c.id == id).map(|c| resize(&c.dots, c.side, side, high));
            let Some(new) = at(id) else { return String::new() };
            let k = k as f32 / 24.0;
            let before = if k < 1.0 && old > 0 { at(old) } else { None };
            for y in 0..h {
                let Some(q) = (y + y0).checked_sub(top).filter(|q| *q < high) else { continue };
                for x in 0..side {
                    let i = (q * side + x) * 3;
                    dots[y * w + x + left] = Some([0, 1, 2].map(|m| new[i + m] * k + before.as_ref().map_or(bg[m] as f32, |b| b[i + m]) * (1.0 - k)));
                }
            }
            return encode(&dots, w, h, 48);
        }
        if let Pic::Line(n, rest, level) = p {
            let (thick, thin) = weight(level, h);
            for y in 0..h {
                let near = |t: usize| (h - t) / 2 <= y && y < (h - t) / 2 + t;
                for x in 0..w {
                    let (on, c) = if x < n as usize { (near(thick), fg) } else { (near(thin), rest) };
                    dots[y * w + x] = on.then(|| c.map(|v| v as f32));
                }
            }
            return encode(&dots, w, h, 4);
        }
        if let Pic::Wedge(i, n, on, rest) = p {
            let (all, base) = ((n as usize * w) as f32, h - (h / 6).max(1));
            for x in 0..w {
                let k = (i as usize * w + x) as f32 / all;
                // A small gap marks 100%, the sound as recorded.
                if (i as usize * w + x) * 2 + 2 >= all as usize && (i as usize * w + x) * 2 < all as usize {
                    continue;
                }
                let tall = ((0.12 + 0.88 * k) * h as f32 * 0.68).max(1.0);
                for y in 0..base {
                    let part = (y as f32 + 1.0 - (base as f32 - tall)).clamp(0.0, 1.0);
                    if part > 0.0 {
                        let c = if x < on as usize { fg } else { rest };
                        dots[y * w + x] = Some([0, 1, 2].map(|m| c[m] as f32 * part + bg[m] as f32 * (1.0 - part)));
                    }
                }
            }
            return encode(&dots, w, h, 8);
        }
        const N: usize = 4;
        for y in 0..h {
            for x in 0..w {
                let (mut c, mut hit) = ([0f32; 3], false);
                for s in 0..N * N {
                    let u = (x as f32 + ((s % N) as f32 + 0.5) / N as f32 - left as f32) / side as f32;
                    let v = ((y + y0) as f32 + ((s / N) as f32 + 0.5) / N as f32 - top as f32) / high as f32;
                    let d = match p {
                        Pic::Icon(i) => icon(i, u, v).then_some(fg),
                        _ => logo(p, u, v),
                    };
                    hit |= d.is_some();
                    (0..3).for_each(|m| c[m] += d.unwrap_or(bg)[m] as f32 / (N * N) as f32);
                }
                if hit {
                    dots[y * w + x] = Some(c);
                }
            }
        }
        encode(&dots, w, h, 16)
    }
}

/// Average the dots of a square picture down (or up) to `to` a side.
/// A small square picture: its dots, and how many a side has.
pub type Small = (Vec<u8>, usize);

/// Make a cover small, JPEG or PNG. None when it isn't a picture that can be read. A large one takes a moment, so not while drawing.
pub fn read(b: &[u8]) -> Option<Small> {
    if b.starts_with(b"\x89PNG") { png(b) } else { jpeg(b) }
}

/// The middle square of a picture that arrives row by row, made small on the way.
struct Shrink {
    w: usize,
    h: usize,
    side: usize,
    to: usize,
    sum: Vec<u32>,
    /// Dots added up in each column and each row of the small picture.
    wide: Vec<u32>,
    high: Vec<u32>,
}

impl Shrink {
    fn new(w: usize, h: usize) -> Option<Shrink> {
        Shrink::of(w, h, w.min(h))
    }

    /// The square in the middle with this side.
    fn of(w: usize, h: usize, side: usize) -> Option<Shrink> {
        let to = side.min(SIDE);
        if side == 0 {
            return None;
        }
        let mut wide = vec![0; to];
        (0..side).for_each(|x| wide[x * to / side] += 1);
        Some(Shrink { w, h, side, to, sum: vec![0; to * to * 3], wide, high: vec![0; to] })
    }

    fn row(&mut self, y: usize, dot: impl Fn(usize) -> [u8; 3]) {
        let (left, top) = ((self.w - self.side) / 2, (self.h - self.side) / 2);
        if y < top || y >= top + self.side {
            return;
        }
        let to = (y - top) * self.to / self.side;
        self.high[to] += 1;
        for x in 0..self.side {
            let i = x * self.to / self.side;
            for (m, v) in dot(left + x).into_iter().enumerate() {
                self.sum[(to * self.to + i) * 3 + m] += v as u32;
            }
        }
    }

    fn done(self) -> Small {
        let dots = self.sum.iter().enumerate().map(|(i, v)| (v / (self.wide[i / 3 % self.to] * self.high[i / 3 / self.to]).max(1)) as u8).collect();
        (dots, self.to)
    }
}

/// Whether this JPEG has more than 1800 dots on a side, and is written row by row.
fn large(b: &[u8]) -> bool {
    let mut i = 2;
    while let Some(&[0xff, kind, h, l, ..]) = b.get(i..).filter(|b| b.len() > 3) {
        if matches!(kind, 0xc0..=0xc2) {
            let side = |at: usize| b.get(i + at..i + at + 2).map_or(0, |n| u16::from_be_bytes([n[0], n[1]]));
            return kind != 0xc2 && side(5).max(side(7)) > 1800;
        }
        i += 2 + u16::from_be_bytes([h, l]).max(2) as usize;
    }
    false
}

fn jpeg(b: &[u8]) -> Option<Small> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    // The whole picture is in memory for a moment, so it can't be of any size. Large ones come one at a time, and only those that are written row by row: the woven kind takes three times as much.
    static LARGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let (most, _one) = if large(b) { (3000, Some(LARGE.lock().unwrap_or_else(|e| e.into_inner()))) } else { (1800, None) };
    let o = DecoderOptions::default().set_max_width(most).set_max_height(most).jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = JpegDecoder::new_with_options(ZCursor::new(b), o);
    let p = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    if p.len() < w * h * 3 {
        return None;
    }
    // YouTube's 4:3 pictures are often wide ones between two black bars.
    let dark = |y: usize| p[y * w * 3..][..w * 3].iter().all(|v| *v < 40);
    let bars = w * 3 == h * 4 && [h / 50, h / 12, h - 1 - h / 12, h - 1 - h / 50].into_iter().all(dark);
    let mut s = Shrink::of(w, h, if bars { w * 9 / 16 } else { w.min(h) })?;
    for y in 0..h {
        s.row(y, |x| p[(y * w + x) * 3..][..3].try_into().unwrap());
    }
    Some(s.done())
}

/// Read line by line, so even a large one takes hardly any memory.
fn png(b: &[u8]) -> Option<Small> {
    let mut d = png::Decoder::new_with_limits(std::io::Cursor::new(b), png::Limits { bytes: 4 << 20 });
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().ok()?;
    let (w, h, woven) = (r.info().width as usize, r.info().height as usize, r.info().interlaced);
    if woven || w > 6000 || h > 6000 {
        return None;
    }
    let n = r.output_color_type().0.samples();
    let mut s = Shrink::new(w, h)?;
    for y in 0..h {
        let row = r.next_row().ok()??;
        let row = row.data();
        if row.len() < w * n {
            return None;
        }
        s.row(y, |x| {
            let p = &row[x * n..][..n];
            let c = if n < 3 { [p[0]; 3] } else { [p[0], p[1], p[2]] };
            // See-through parts are white, as on most covers' pages.
            let a = if n == 2 || n == 4 { p[n - 1] as u32 } else { 255 };
            c.map(|v| ((v as u32 * a + 255 * (255 - a)) / 255) as u8)
        });
    }
    Some(s.done())
}

fn resize(dots: &[u8], from: usize, to: usize, high: usize) -> Vec<f32> {
    let mut o = Vec::with_capacity(to * high * 3);
    for y in 0..high {
        let (y0, y1) = (y * from / high, ((y + 1) * from / high).max(y * from / high + 1));
        for x in 0..to {
            let (x0, x1) = (x * from / to, ((x + 1) * from / to).max(x * from / to + 1));
            for m in 0..3 {
                let s: u32 = (y0..y1).flat_map(|j| (x0..x1).map(move |i| (j, i))).map(|(j, i)| dots[(j * from + i) * 3 + m] as u32).sum();
                o.push(s as f32 / ((x1 - x0) * (y1 - y0)) as f32);
            }
        }
    }
    o
}

/// Sixel text with at most `most` colours: the widest group of colours is split in half until there are enough.
fn encode(dots: &[Option<[f32; 3]>], w: usize, h: usize, most: usize) -> String {
    let pts: Vec<usize> = (0..dots.len()).filter(|&i| dots[i].is_some()).collect();
    let at = |i: usize| dots[i].unwrap_or_default();
    let span = |g: &[usize]| {
        (0..3).map(|m| {
            let (lo, hi) = g.iter().fold((255f32, 0f32), |(a, b), &i| (a.min(at(i)[m]), b.max(at(i)[m])));
            (hi - lo, m)
        }).fold((0.0, 0), |a, b| if b.0 > a.0 { b } else { a })
    };
    let mut sets = vec![(span(&pts), pts)];
    while sets.len() < most {
        let Some(i) = (0..sets.len()).max_by(|&a, &b| sets[a].0.0.total_cmp(&sets[b].0.0)) else { break };
        if sets[i].0.0 < 4.0 {
            break;
        }
        let ((_, axis), mut g) = sets.swap_remove(i);
        g.sort_by(|&a, &b| at(a)[axis].total_cmp(&at(b)[axis]));
        let tail = g.split_off(g.len() / 2);
        sets.push((span(&g), g));
        sets.push((span(&tail), tail));
    }
    let mut pix = vec![u8::MAX; w * h];
    let mut o = format!("\x1bP0;1;0q\"1;1;{w};{h}");
    for (n, (_, g)) in sets.iter().enumerate() {
        let c = [0, 1, 2].map(|m| (g.iter().map(|&i| at(i)[m]).sum::<f32>() / g.len().max(1) as f32 / 2.55).round() as u32);
        let _ = write!(o, "#{n};2;{};{};{}", c[0], c[1], c[2]);
        g.iter().for_each(|&i| pix[i] = n as u8);
    }
    for y in (0..h).step_by(6) {
        if y > 0 {
            o.push('-');
        }
        let mut first = true;
        for n in 0..sets.len() {
            let bits = |x: usize| (0..6.min(h - y)).filter(|j| pix[(y + j) * w + x] == n as u8).fold(0u8, |b, j| b | 1 << j);
            if (0..w).all(|x| bits(x) == 0) {
                continue;
            }
            if !std::mem::take(&mut first) {
                o.push('$');
            }
            let _ = write!(o, "#{n}");
            let mut x = 0;
            while x < w {
                let b = bits(x);
                let mut e = x + 1;
                while e < w && bits(e) == b {
                    e += 1;
                }
                let c = (63 + b) as char;
                if e - x > 3 {
                    let _ = write!(o, "!{}{c}", e - x);
                } else {
                    (x..e).for_each(|_| o.push(c));
                }
                x = e;
            }
        }
    }
    o.push_str("\x1b\\");
    o
}

#[cfg(test)]
mod cover_tests {
    use super::*;

    fn made(w: u32, h: u32, color: png::ColorType, dot: impl Fn(u32, u32) -> Vec<u8>) -> Vec<u8> {
        let mut o = Vec::new();
        let mut e = png::Encoder::new(&mut o, w, h);
        e.set_color(color);
        e.set_depth(png::BitDepth::Eight);
        let all: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| dot(x, y)).collect();
        e.write_header().unwrap().write_image_data(&all).unwrap();
        o
    }

    #[test]
    fn png_covers_are_read() {
        let mut p = Pictures::new((10, 20));
        // Left half red, right half blue, with sides that are cut off.
        let b = made(1000, 700, png::ColorType::Rgb, |x, _| if x < 500 { vec![200, 0, 0] } else { vec![0, 0, 90] });
        let id = p.add(read(&b).unwrap());
        let c = p.covers.iter().find(|c| c.id == id).unwrap();
        assert_eq!((c.side, c.dots.len()), (SIDE, SIDE * SIDE * 3));
        assert_eq!((&c.dots[..3], &c.dots[SIDE * 3 - 3..SIDE * 3]), (&[200, 0, 0][..], &[0, 0, 90][..]));
        // Small, grey and see-through ones.
        assert_eq!(&read(&made(3, 5, png::ColorType::Grayscale, |_, _| vec![70])).unwrap().0[..3], [70, 70, 70]);
        assert_eq!(&read(&made(9, 9, png::ColorType::Rgba, |_, _| vec![0, 0, 0, 0])).unwrap().0[..3], [255, 255, 255]);
        assert!(read(&b[..300]).is_none() && read(b"\x89PNG").is_none() && read(b"").is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_grows_with_loudness_and_shows_what_was_played() {
        for h in 8..=64 {
            let all: Vec<_> = (1..=LEVELS).map(|l| weight(l, h)).collect();
            assert!(all.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1), "{h}: {all:?}");
            assert!(all.iter().all(|(a, b)| a > b && *a <= h && (h - a) % 2 == 0 && (h - b) % 2 == 0), "{h}: {all:?}");
        }
        assert_eq!((weight(0, 20), weight(1, 20), weight(LEVELS, 20)), ((4, 1), (4, 2), (12, 8)));
    }

    #[test]
    fn a_cover_is_square_on_the_screen() {
        // Windows Terminal says 10 x 20, and shows 9 x 19.
        let mut p = Pictures::new((10, 20));
        p.covers.push(Cover { id: 1, dots: vec![200; 8 * 8 * 3], side: 8 });
        let lines = |p: &Pictures| (0..3).map(|r| p.draw(Pic::Cover(1, 0, 24), 60, 60, r * 20, 20, [255; 3], [0; 3])).collect::<Vec<_>>();
        let plain = lines(&p);
        p.real(Some((9.0, 19.0)));
        assert!((p.tall - 19.0 / 20.0 / 0.9).abs() < 0.001);
        // 60 dots wide are 54 on the screen, and so are 57 dots of height.
        let side = (60.0 / p.tall).round();
        assert!((side * 0.95 - 54.0).abs() < 1.0);
        assert_ne!(lines(&p), plain);
        // A size that can't be right changes nothing.
        p.real(Some((3.0, 40.0)));
        assert_eq!(p.tall, 1.0);
        assert_eq!(lines(&p), plain);
    }

    #[test]
    fn black_bars_are_cut_off() {
        // 480 x 360 with a bright picture of 480 x 270 in the middle.
        let mut s = Shrink::of(480, 360, 270).unwrap();
        (0..360).for_each(|y| s.row(y, |_| if (45..315).contains(&y) { [200; 3] } else { [0; 3] }));
        assert!(s.done().0.iter().all(|v| *v == 200));
        let mut s = Shrink::new(300, 200).unwrap();
        (0..200).for_each(|y| s.row(y, |_| [90; 3]));
        assert!(s.done().0.iter().all(|v| *v == 90));
    }

    /// A grey picture in colour: each block is two signs of one bit, "no change" and "nothing more".
    fn plain(side: u16, woven: bool) -> Vec<u8> {
        let [h, l] = side.to_be_bytes();
        let mut b = vec![0xff, 0xd8, 0xff, 0xdb, 0, 67, 0];
        b.extend([1; 64]);
        b.extend([0xff, if woven { 0xc2 } else { 0xc0 }, 0, 17, 8, h, l, h, l, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
        for table in [0x00, 0x10] {
            b.extend([0xff, 0xc4, 0, 20, table, 1]);
            b.extend([0; 16]);
        }
        b.extend([0xff, 0xda, 0, 12, 3, 1, 0, 2, 0, 3, 0, 0, if woven { 0 } else { 63 }, 0]);
        let blocks = (side as usize).div_ceil(8).pow(2) * 3;
        b.extend(vec![0; blocks * 2 / 8 + 16]);
        b.extend([0xff, 0xd9]);
        b
    }

    /// Covers of podcasts are often 3000 dots wide. Woven ones would take three times the memory.
    #[test]
    fn a_large_cover_is_made_small_within_bounds() {
        for (side, woven, fine) in [(1000, false, true), (1000, true, true), (3000, false, true), (3000, true, false), (3200, false, false)] {
            let b = plain(side, woven);
            let (r, most) = crate::playlist::tests::peak(|| read(&b));
            assert_eq!(r.is_some(), fine, "{side} {woven}");
            assert!(most < 36 << 20, "{side}: {} MB", most >> 20);
        }
    }
}
