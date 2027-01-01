//! The visualizers. Each draws into a canvas of small dots, 2 by 4 in every cell.
use super::paint::{Screen, cut, width};
use crate::dsp::{Parts, WAVE};
use super::theme::{Color, HUES, Pen, Role::*, Theme, blend};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

pub const BANDS: usize = 64;

/// What the music is doing right now.
pub struct Scene<'a> {
    /// Milliseconds of playing time.
    pub t: f32,
    pub band: &'a [f32; BANDS],
    pub peak: &'a [f32; BANDS],
    pub vu: [f32; 2],
    pub past: &'a VecDeque<[f32; BANDS]>,
    pub title: &'a str,
    pub artist: &'a str,
    /// How much of the song has played, 0 to 1.
    pub done: f32,
    /// Kick drum, snare, hi-hats and voice.
    pub parts: Parts,
    /// Hits of the last seconds: which drum, milliseconds ago, and how strong.
    pub hits: &'a [(u8, f32, f32)],
    pub wave: &'a [f32; WAVE],
    /// Like `t`, but it runs with the music: nearly still when it is quiet, fast when it is loud and on a beat.
    pub travel: f32,
}

pub fn sample(a: &[f32; BANDS], f: f32) -> f32 {
    let p = f.clamp(0.0, 0.9999) * (BANDS - 1) as f32;
    let i = p as usize;
    a[i] + (a[i + 1] - a[i]) * (p - i as f32)
}

impl Scene<'_> {
    fn lv(&self, i: f32, n: usize) -> f32 {
        sample(self.band, i / (n.max(2) - 1) as f32)
    }
    /// The levels of now, and then those of the last seconds.
    fn seen(&self, i: usize) -> Option<&[f32; BANDS]> {
        if i == 0 { Some(self.band) } else { self.past.get(i - 1) }
    }
    fn top(&self, i: f32, n: usize) -> f32 {
        sample(self.peak, i / (n.max(2) - 1) as f32)
    }
}

struct Canvas<'a> {
    w: usize,
    h: usize,
    dots: Vec<u8>,
    ink: Vec<Pen>,
    signs: Vec<char>,
    words: Vec<(usize, usize, String, Pen)>,
    /// How bright the drawing is, 0 to 1.
    light: f32,
    th: &'a Theme,
    bg: Color,
}

impl Canvas<'_> {
    fn dot(&mut self, x: f32, y: f32, p: Pen) {
        let (x, y) = (x.round(), y.round());
        if x < 0.0 || y < 0.0 || x >= (self.w * 2) as f32 || y >= (self.h * 4) as f32 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        let c = (y / 4) * self.w + x / 2;
        self.dots[c] |= [[1, 2, 4, 64], [8, 16, 32, 128]][x & 1][y & 3];
        self.ink[c] = p;
    }
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, p: Pen) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1.0).ceil().min(4000.0);
        for i in 0..=n as usize {
            let k = i as f32 / n;
            self.dot(x0 + (x1 - x0) * k, y0 + (y1 - y0) * k, p);
        }
    }
    fn arc(&mut self, x: f32, y: f32, r: f32, p: Pen, from: f32, to: f32) {
        let n = (r.abs() * 7.0).ceil().clamp(1.0, 4000.0);
        for i in 0..=n as usize {
            let a = from + (to - from) * i as f32 / n;
            self.dot(x + a.cos() * r, y + a.sin() * r, p);
        }
    }
    fn ring(&mut self, x: f32, y: f32, r: f32, p: Pen) {
        self.arc(x, y, r, p, 0.0, TAU);
    }
    fn sign(&mut self, x: i32, y: i32, c: char, p: Pen) {
        if x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32 {
            let i = y as usize * self.w + x as usize;
            self.signs[i] = c;
            self.ink[i] = p;
        }
    }
    fn words(&mut self, x: i32, y: i32, s: &str, p: Pen) {
        if x >= 0 && y >= 0 && (y as usize) < self.h && (x as usize) < self.w {
            let s = cut(s, self.w - x as usize);
            self.words.push((x as usize, y as usize, s, p));
        }
    }
    fn middle(&mut self, y: i32, s: &str, p: Pen) {
        let s = cut(s, self.w.saturating_sub(2));
        self.words(((self.w - width(&s)) / 2) as i32, y, &s, p);
    }
    fn hue(&self, i: usize) -> Pen {
        self.th.pen(HUES[i % 6])
    }
    fn soft(&self, i: usize) -> Pen {
        self.th.mix(Line, HUES[i % 6], 0.5)
    }
    fn show(self, s: &mut Screen, x: usize, y: usize) {
        let (k, blank) = (0.6f32.min(1.0 - self.light), self.th.pen(Fg).on(self.bg));
        for r in 0..self.h {
            for c in 0..self.w {
                let i = r * self.w + c;
                let ch = if self.signs[i] != '\0' { self.signs[i] } else if self.dots[i] > 0 { char::from_u32(0x2800 + self.dots[i] as u32).unwrap_or(' ') } else { ' ' };
                let mut p = self.ink[i].on(self.bg);
                if ch == ' ' {
                    p = blank;
                } else if k > 0.0 && p.fg.is_some() && self.bg.is_some() {
                    p.fg = blend(p.fg, self.bg, k);
                }
                s.fill(x + c, y + r, 1, ch, p);
            }
        }
        for (wx, wy, t, p) in &self.words {
            s.text(x + wx, y + wy, self.w - wx, t, p.on(self.bg));
        }
    }
}

/// A steady pseudo-random number from 0 to 1 for each i.
fn rnd(i: f32) -> f32 {
    let v = (i * 127.1).sin() * 43758.547;
    v - v.floor()
}

const EIGHTH: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const SHADE: [char; 4] = ['░', '▒', '▓', '█'];

pub const NAMES: [(&str, &str); 24] = [
    ("Bars", "Low to high notes, from the floor"),
    ("Scope", "The real shape of the sound"),
    ("Meters", "Two needle dials, left and right"),
    ("Cassette", "Tape that winds as the song plays"),
    ("Rain", "Rain on the hi-hats, splashes on the drums"),
    ("Mirror", "Bars from the middle, up and down"),
    ("Sunburst", "Rays around a turning circle"),
    ("Ripples", "A ring for every kick and snare"),
    ("Waterfall", "The last few seconds as a colour map"),
    ("Stars", "Flying through stars, faster on each beat"),
    ("Fire", "Flames that leap with the kick drum"),
    ("Vinyl", "A record that spins as the song plays"),
    ("Skyline", "A city that lights up"),
    ("Stage", "Kick, snare, voice and hi-hats, each on its own"),
    ("Ridges", "The last seconds as a row of hills"),
    ("Tunnel", "A tunnel you fly through, bent by the music"),
    ("Globe", "A turning globe that swells where the sound is"),
    ("Aurora", "Curtains of northern light over the hills"),
    ("Helix", "Two strands that wind around each other"),
    ("Fireworks", "A rocket for every kick and snare"),
    ("Sea", "A boat on waves that the low notes raise"),
    ("Galaxy", "Turning arms that light up, low notes inside"),
    ("Piano", "Keys that light up, with notes rising from them"),
    ("Sunset", "A road to the sun, rolling with the beat"),
];

/// Draw visualizer `which` into part of the screen.
#[allow(clippy::too_many_arguments)]
pub fn draw(which: usize, s: &mut Screen, x: usize, y: usize, w: usize, h: usize, th: &Theme, bg: Color, a: &Scene) {
    if w < 4 || h < 2 {
        return;
    }
    let n = w * h;
    let light = a.parts.light;
    let mut c = Canvas { w, h, dots: vec![0; n], ink: vec![th.pen(Fg); n], signs: vec!['\0'; n], words: Vec::new(), light, th, bg };
    [bars, scope, meters, cassette, rain, mirror, sunburst, ripples, waterfall, stars, fire, vinyl, skyline, stage, ridges, tunnel, globe, aurora, helix, fireworks, sea, galaxy, piano, sunset][which % NAMES.len()](&mut c, a);
    c.show(s, x, y);
}

fn bars(c: &mut Canvas, a: &Scene) {
    let n = (c.w - 1) / 3;
    let (top, half) = ((c.h - 1) as f32, n.div_ceil(2));
    for i in 0..n {
        let j = (i as f32 - (n as f32 - 1.0) / 2.0).abs();
        // The low notes are in the middle: the kick drum lifts them, the hi-hats lift the edges.
        let far = j / half.max(1) as f32;
        let push = 1.0 + a.parts.kick * 0.22 * (1.0 - far * 2.5).max(0.0) + a.parts.hat * 0.25 * (far * 2.0 - 1.0).max(0.0);
        let v = (a.lv(j, half) * push).min(1.0) * top;
        let peak = (a.top(j, half) * top).max(v);
        let pen = c.th.rainbow(i as f32 / (n.max(2) - 1) as f32);
        let (x, pen) = (1 + i as i32 * 3, if a.parts.snare > 0.45 { pen.bold() } else { pen });
        for y in 0..c.h - 1 {
            let fill = v - y as f32;
            if fill > 0.06 {
                let ch = EIGHTH[((fill * 8.0) as usize).min(7)];
                (0..2).for_each(|k| c.sign(x + k, (c.h - 1 - y) as i32, ch, pen));
            }
        }
        if peak > v + 0.7 {
            let (y, dim) = (c.h as i32 - 1 - peak as i32, c.th.pen(Dim));
            (0..2).for_each(|k| c.sign(x + k, y, '▁', dim));
        }
    }
}

fn scope(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32);
    let (mid, amp) = (h * 2.0, h * 1.85);
    // `wave` is as high for quiet sound as for loud sound.
    // The line may be 2 high, and `amp` is 1.85.
    let loud = (a.parts.level * 1.2).min(1.05);
    let wave = |x: f32, size: f32| {
        let p = (x / w).clamp(0.0, 1.0);
        let (i, k) = ((p * (WAVE - 1) as f32) as usize, (p * (WAVE - 1) as f32).fract());
        let v = a.wave[i] + (a.wave[(i + 1).min(WAVE - 1)] - a.wave[i]) * k;
        (PI * p).sin().sqrt() * v * loud * size * amp
    };
    let quiet = c.th.pen(Line);
    for x in (0..c.w * 2).step_by(4) {
        c.dot(x as f32, mid, quiet);
    }
    // Treble is too fine for the line: it is a spray around it.
    let (now, hiss) = ((a.travel / 45.0).floor(), a.parts.high + a.parts.hat * 0.5);
    for x in 0..c.w * 2 {
        let id = x as f32 + now * 0.37;
        if rnd(id) < hiss {
            let p = c.hue(4);
            c.dot(x as f32, mid - wave(x as f32, 1.0) + (rnd(id + 0.5) - 0.5) * hiss * h * 2.4, p);
        }
    }
    let echo = c.th.pen(Track);
    for (size, pen) in [(0.45 + a.parts.kick * 0.5, Some(echo)), (1.0, None)] {
        let mut y = mid - wave(0.0, size);
        for x in 1..c.w * 2 {
            let q = mid - wave(x as f32, size);
            let p = pen.unwrap_or_else(|| c.th.rainbow(x as f32 / w).bold());
            c.line(x as f32 - 1.0, y, x as f32, q, p);
            y = q;
        }
    }
}

fn meters(c: &mut Canvas, a: &Scene) {
    let (half, h) = (c.w as f32 / 2.0, c.h as f32);
    let r = (half * 1.08).min(h * 2.9);
    let base = (h * 4.0 - 10.0).min(h * 2.0 + r * 0.5);
    let (from, to) = (-PI * 0.8, -PI * 0.2);
    let (hot, needle) = (c.th.pen(Warn), c.th.pen(Accent));
    for k in 0..2 {
        let cx = half * (1 + 2 * k) as f32;
        let (pen, red) = (c.hue(3 + k), from + (to - from) * 0.78);
        let g = from + (to - from) * a.vu[k].clamp(0.0, 1.0);
        for q in [r, r - 1.0] {
            c.arc(cx, base, q, pen, from, red);
            c.arc(cx, base, q, hot, red, to);
        }
        for i in 0..=10 {
            let g = from + (to - from) * i as f32 / 10.0;
            let l = if i % 5 > 0 { 0.88 } else { 0.78 };
            c.line(cx + g.cos() * r * l, base + g.sin() * r * l, cx + g.cos() * r, base + g.sin() * r, if i > 7 { hot } else { pen });
        }
        // The dial fills up to the needle.
        for q in 2..5 {
            let p = if a.vu[k] > 0.78 { hot } else { c.soft(3 + k) };
            c.arc(cx, base, r * 0.74 - q as f32, p, from, g);
        }
        // Lamps: bass on the left dial, treble on the right one.
        let lamp = [a.parts.low, a.parts.high][k];
        let mut q = r * 0.16 * lamp;
        while q > 0.5 {
            c.ring(cx, base - r * 0.42, q, pen.bold());
            q -= 1.4;
        }
        for o in [0.0, 1.0] {
            c.line(cx + o, base, cx + o + g.cos() * r * 0.92, base + g.sin() * r * 0.92, needle);
        }
        (1..4 + (a.parts.kick * r * 0.16) as i32).for_each(|q| c.ring(cx, base, q as f32, needle));
        c.words((cx / 2.0) as i32 - 2, (c.h as i32 - 1).min((base / 4.0) as i32 + 2), ["left", "right"][k], pen.bold());
    }
}

fn cassette(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32, c.h as f32);
    let cw = (w * 2.0 - 4.0).min(h * 7.0);
    let ch = (h * 4.0 - 2.0).min(cw / 1.6);
    let (x0, y0) = (w - cw / 2.0, h * 2.0 - ch / 2.0);
    let (x1, y1, ry) = (x0 + cw - 1.0, y0 + ch - 1.0, y0 + ch * 0.56);
    let (hub, most, spin) = (ch * 0.085, ch * 0.27, a.travel / 420.0);
    let (shell, dim, white) = (c.hue(5), c.th.pen(Dim), c.th.pen(Fg).bold());
    for (p, q, r, s) in [(x0, y0, x1, y0), (x1, y0, x1, y1), (x1, y1, x0, y1), (x0, y1, x0, y0)] {
        c.line(p, q, r, s, shell);
    }
    let foot = y1 - ch * 0.11;
    c.line(x0 + cw * 0.22, y1, x0 + cw * 0.27, foot, dim);
    c.line(x0 + cw * 0.27, foot, x1 - cw * 0.27, foot, dim);
    c.line(x1 - cw * 0.27, foot, x1 - cw * 0.22, y1, dim);
    for (p, left, hue) in [(0.3, 1.0 - a.done, 0), (0.7, a.done, 4)] {
        let cx = x0 + cw * p;
        let least = hub * hub * 2.2;
        let r = (least + (most * most - least).max(0.0) * left).sqrt();
        let mut q = hub + 2.0;
        // The tape lights up from the hub outwards: bass on the left reel, the middle and treble on the right one.
        let lit = hub + 2.0 + (r - hub - 2.0) * if hue == 0 { a.parts.low + a.parts.kick * 0.3 } else { (a.parts.mid + a.parts.high) * 0.7 };
        while q < r {
            let p = if q < lit { c.hue(hue).bold() } else { c.th.pen(Line) };
            c.ring(cx, ry, q, p);
            q += 2.0;
        }
        let p = c.hue(hue);
        c.ring(cx, ry, r, p);
        c.ring(cx, ry, hub, white);
        for i in 0..3 {
            let g = spin + i as f32 * PI / 3.0;
            c.line(cx - g.cos() * hub, ry - g.sin() * hub, cx + g.cos() * hub, ry + g.sin() * hub, white);
        }
    }
    // Four lamps on the lower edge: kick, snare, voice, hi-hats.
    for (i, v) in [a.parts.kick, a.parts.snare, a.parts.voice, a.parts.hat].into_iter().enumerate() {
        let (x, p) = (x0 + cw * (0.38 + i as f32 * 0.08), if v > 0.15 { c.hue(i).bold() } else { c.th.pen(Line) });
        (0..(1.0 + v * 3.0) as i32).for_each(|q| c.ring(x, foot + (y1 - foot) * 0.5, q as f32, p));
    }
    let room = ((cw / 2.0) as usize).saturating_sub(4);
    let y = ((y0 + ch * 0.13) / 4.0) as i32;
    let p = c.hue(1).bold();
    c.middle(y, &cut(a.title, room), p);
    if c.h >= 14 {
        c.middle(y + 1, &cut(a.artist, room), dim);
    }
}

fn rain(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32 * 4.0);
    let dim = c.th.pen(Dim);
    // A drizzle when it is quiet, a downpour when it is loud.
    let (many, long) = (0.08 + 0.4 * a.parts.level + 0.3 * a.parts.high, 0.4 + a.parts.level);
    for i in 0..(c.w as f32 * 1.8) as usize {
        let i = i as f32;
        if rnd(i + 0.9) > many {
            continue;
        }
        let (speed, span) = (0.035 + rnd(i) * 0.05, h + 20.0);
        let y = (a.travel * speed + rnd(i + 0.5) * span) % span;
        let lit = a.parts.hat > 0.3 && rnd(i + 0.4) < a.parts.hat * 0.7;
        let x = rnd(i + 0.25) * w;
        let p = if lit { c.th.pen(Fg).bold() } else if speed > 0.05 { c.th.rainbow(x / w) } else { dim };
        c.line(x, y - (3.0 + rnd(i + 0.75) * 6.0) * long, x, y.min(h - 7.0), p);
    }
    let n = c.w / 9;
    for i in 0..n {
        let v = a.lv(i as f32, n);
        let (cx, r) = (9.0 + i as f32 * 18.0, 1.0 + v * 8.0 + a.parts.kick * 3.0 * (1.0 - i as f32 / n as f32));
        let p = if v > 0.45 { c.th.rainbow(cx / w).bold() } else { c.soft(i) };
        for g in 0..24 {
            let g = g as f32 / 24.0 * TAU;
            c.dot(cx + g.cos() * r, h - 4.0 + g.sin() * r * 0.45, p);
        }
    }
    // Each drum hit lands somewhere else.
    for &(drum, ago, force) in a.hits.iter().filter(|x| x.0 < 2 && x.1 < 700.0) {
        let k = ago / 700.0;
        let x = rnd(((a.t - ago) / 40.0).round() + drum as f32 * 0.3) * w;
        let p = c.hue(if drum == 0 { 0 } else { 3 }).bold();
        let (wide, tall) = ((4.0 + 26.0 * k * force) * if drum == 0 { 1.0 } else { 0.6 }, h * 0.45 * force * (1.0 - k));
        c.arc(x, h - 3.0, wide, p, -PI, -PI * 0.86);
        c.arc(x, h - 3.0, wide, p, -PI * 0.14, 0.0);
        for q in -3..=3 {
            let q = q as f32;
            c.dot(x + q * wide * 0.25, h - 4.0 - tall * (1.0 - (q / 4.0).powi(2)) * (k * 3.2).min(1.0), p);
        }
    }
}

fn mirror(c: &mut Canvas, a: &Scene) {
    let (mid, n) = (c.h as f32 * 2.0, c.w / 2);
    for i in 0..n {
        let j = (i as f32 - (n as f32 - 1.0) / 2.0).abs();
        let push = 1.0 + a.parts.kick * 0.3 * (1.0 - j / (n as f32 * 0.22)).max(0.0);
        let v = (a.lv(j, n.div_ceil(2)) * push).min(1.0) * (mid - 2.0);
        let p = c.th.rainbow((i as f32 / (n.max(2) - 1) as f32 * 2.0 - 1.0).abs()).bold();
        for x in 0..3 {
            let x = (i * 4 + x) as f32;
            c.line(x, mid - 1.0 - v, x, mid - 1.0, p);
            c.line(x, mid, x, mid + v * 0.7, p);
        }
    }
}

fn sunburst(c: &mut Canvas, a: &Scene) {
    let (cx, cy) = (c.w as f32, c.h as f32 * 2.0);
    let r = cx.min(cy) - 1.0;
    let hub = r * (0.12 + 0.14 * a.parts.level + a.parts.kick * 0.13);
    let n = (r * 1.6).round().clamp(40.0, 120.0);
    for i in 0..n as usize {
        let f = i as f32 / n;
        let m = (f * 2.0 - 1.0).abs();
        let g = (f + a.travel / 9000.0) * TAU - PI / 2.0;
        let far = hub + 2.0 + (a.lv(m * 23.0, 24) * 1.5).min(1.0) * (r - hub - 2.0);
        // The snare sends its light out along every second ray.
        let p = if i % 2 == 0 && a.parts.snare > 0.35 { c.th.pen(Fg).bold() } else { c.th.rainbow(m).bold() };
        c.line(cx + g.cos() * (hub + 2.0), cy + g.sin() * (hub + 2.0), cx + g.cos() * far, cy + g.sin() * far, p);
    }
    let p = c.th.pen(Accent);
    c.ring(cx, cy, hub, p);
    // The voice fills the middle.
    let (voice, mut q) = (c.hue(3), hub * 0.8 * a.parts.voice);
    while q > 1.0 {
        c.ring(cx, cy, q, voice);
        q -= 2.5;
    }
}

fn ripples(c: &mut Canvas, a: &Scene) {
    let (cx, cy) = (c.w as f32, c.h as f32 * 2.0);
    let far = cx.hypot(cy);
    for &(drum, ago, force) in a.hits {
        let r = ago * far / 2600.0;
        // A soft hit doesn't get far.
        if r > far * (0.25 + 0.75 * force) {
            continue;
        }
        let p = c.th.rainbow(r / far);
        match drum {
            0 => (0..1 + ((1.0 - r / far) * force * 5.0) as i32).for_each(|q| c.ring(cx, cy, r + q as f32 * 0.8, p.bold())),
            1 => c.ring(cx, cy, r, c.th.pen(Fg)),
            _ => (0..10).for_each(|i| {
                let g = i as f32 * TAU / 10.0 + ago * 0.0004;
                c.dot(cx + g.cos() * r, cy + g.sin() * r, c.th.pen(Dim));
            }),
        }
    }
    let (core, voice) = (c.th.pen(Accent).bold(), c.hue(3));
    let mut q = 1.0 + cy * (0.1 * a.parts.level + 0.16 * a.parts.kick);
    while q > 0.5 {
        c.ring(cx, cy, q, core);
        q -= 1.5;
    }
    // The voice is a ring that every note bends: low ones below, high ones above.
    let mut last = None;
    for i in 0..=90 {
        let g = i as f32 / 90.0 * TAU;
        let r = 5.0 + cy * (0.3 * a.parts.voice + 0.35 * sample(a.band, 0.5 - g.sin() * -0.48));
        let (x, y) = (cx + g.cos() * r, cy + g.sin() * r);
        if let Some((u, v)) = last {
            c.line(u, v, x, y, voice);
        }
        last = Some((x, y));
    }
}

fn waterfall(c: &mut Canvas, a: &Scene) {
    let n = c.w / 2;
    // Every line keeps the brightness of its own moment.
    c.light = 1.0;
    for y in 0..c.h {
        let Some(b) = a.seen(c.h - 1 - y) else { continue };
        for i in 0..n {
            let v = b[i * BANDS / n];
            let k = ((v * 7.0) as usize).min(4);
            if k > 0 {
                let p = c.th.rainbow(1.0 - (v * 1.25).min(1.0));
                (0..2).for_each(|o| c.sign((i * 2 + o) as i32, y as i32, SHADE[k - 1], p));
            }
        }
    }
    // The kick drum pushes in from the left while it sounds.
    let push = c.th.pen(Accent).bold();
    (0..(a.parts.kick * c.w as f32 / 8.0) as i32).for_each(|x| c.sign(x, c.h as i32 - 1, '█', push));
    // Kicks are marked on the left edge, where the low notes are, and snares on the right.
    for &(drum, ago, force) in a.hits.iter().filter(|h| h.0 < 2) {
        let y = c.h as i32 - 1 - (ago / 60.0) as i32;
        let (x, p) = if drum == 0 { (0, c.th.mix(Line, Accent, force).bold()) } else { (c.w as i32 - 2, c.th.mix(Line, Fg, force).bold()) };
        (0..2).for_each(|o| c.sign(x + o, y, '█', p));
    }
}

fn stars(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32, c.h as f32);
    let push = a.parts.kick * 2.0 + a.parts.level * 0.8;
    for i in 0..(c.w * c.h / 14).min(260) {
        let i = i as f32;
        let z = 1.0 - (a.travel / 4200.0 + rnd(i)).fract();
        let (g, d) = (rnd(i + 0.3) * TAU, (0.08 + rnd(i + 0.6) * 0.5) * w);
        let at = |q: f32| (w + g.cos() * d / q, h * 2.0 + g.sin() * d * 0.6 / q);
        let ((x, y), (u, v)) = (at(z + 0.05), at(z + 0.07 + push * 0.06));
        if x < 0.0 || y < 0.0 || x >= w * 2.0 || y >= h * 4.0 {
            continue;
        }
        // Every star has its note, and only some are seen when it is quiet.
        let note = sample(a.band, rnd(i + 0.8));
        if rnd(i + 0.45) > 0.25 + 0.5 * a.parts.level + note {
            continue;
        }
        let p = if z > 0.7 { c.th.pen(Track) } else if z > 0.45 { c.th.pen(Dim) } else { c.th.rainbow(rnd(i + 0.8)) };
        let p = if a.parts.hat > 0.35 && rnd(i + 0.1) < 0.3 { c.th.pen(Fg).bold() } else { p };
        c.line(u, v, x, y, if z < 0.25 || note > 0.4 { p.bold() } else { p });
    }
}

fn fire(c: &mut Canvas, a: &Scene) {
    let t = (a.travel / 50.0).floor();
    let n = (c.w / 6).max(2);
    let wave = |x: f32, y: f32| 0.5 + 0.5 * (x * 0.55 + (y * 0.5 + t * 0.31).sin() * 1.6).sin() * (x * 0.23 - t * 0.17 + y * 0.35).cos();
    let (hot, warm, cool) = (c.hue(1), c.th.mix(H1, H2, 0.5), c.hue(0));
    for x in 0..c.w {
        let f = x as f32 / c.w as f32 * (n - 1) as f32;
        let v = a.lv(f, n);
        // The kick drum throws up single tongues. All of the fire at once would flash.
        let tongue = (x as f32 * 0.35 + t * 0.07).sin().max(0.0).powi(2);
        let tall = c.h as f32 * (0.05 + v * 0.75 + a.parts.kick * 0.5 * tongue * v.max(0.3));
        for y in 0..c.h {
            let heat = (1.0 - y as f32 / tall) * (0.55 + 0.75 * wave(x as f32, y as f32 + t * 0.6));
            if heat >= 0.12 && v >= 0.02 {
                c.sign(x as i32, (c.h - 1 - y) as i32, SHADE[((heat * 4.4) as usize).min(3)], if heat > 0.7 { hot } else if heat > 0.4 { warm } else { cool });
            }
        }
    }
    // Hi-hats throw sparks.
    for &(_, ago, force) in a.hits.iter().filter(|h| h.0 == 2 && h.1 < 900.0) {
        for i in 0..(force * 9.0) as usize {
            let seed = ((a.t - ago) / 40.0).round() + i as f32 * 0.17;
            let x = rnd(seed) * c.w as f32 * 2.0 + (ago / 120.0 + i as f32).sin() * 3.0;
            c.dot(x, c.h as f32 * 4.0 * (0.75 - ago / 900.0 * (0.5 + rnd(seed + 0.5) * 0.4)), hot);
        }
    }
}

fn vinyl(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32, c.h as f32);
    let r = (h * 2.0 - 2.0).min(w * 0.62);
    let (cx, cy, spin, label) = (w - r * 0.18, h * 2.0, a.travel / 900.0, r * 0.34);
    let n = ((r / 6.0) as usize).max(2);
    let label = label * (0.75 + 0.2 * a.parts.level + a.parts.kick * 0.25);
    let (quiet, dim, white, arm) = (c.th.pen(Line), c.th.pen(Dim), c.th.pen(Fg).bold(), c.th.pen(Accent));
    let (mut q, mut k) = (r - 3.0, 0);
    while q > label + 2.0 {
        // Each groove is a note, low ones outside: it lights up and widens.
        let v = a.lv(k as f32, n);
        let p = if v > 0.2 { c.th.rainbow((q - label) / (r - label)) } else { quiet };
        (0..1 + (v * 4.0) as i32).for_each(|o| c.ring(cx, cy, q - o as f32, if v > 0.5 { p.bold() } else { p }));
        q -= 4.0;
        k += 1;
    }
    let edge = c.hue(5);
    c.ring(cx, cy, r, edge);
    c.ring(cx, cy, r - 1.0, edge);
    for o in [0.0, PI] {
        for q in -3..=3 {
            let g = spin + o + q as f32 * 0.035;
            c.line(cx + g.cos() * (label + 3.0), cy + g.sin() * (label + 3.0), cx + g.cos() * (r - 3.0), cy + g.sin() * (r - 3.0), dim);
        }
    }
    let (one, two) = (c.hue(0), c.hue(1));
    let mut q = label;
    while q > 2.0 {
        c.arc(cx, cy, q, one, spin, spin + PI);
        c.arc(cx, cy, q, two, spin + PI, spin + TAU);
        q -= 2.0;
    }
    c.ring(cx, cy, 1.0, white);
    let (px, py) = (cx + r * 1.22, cy - r * 0.8);
    let (reach, g) = (r - 4.0 - (r - label - 8.0) * a.done, 0.15 + a.done * 0.2);
    for o in [0.0, 1.0] {
        c.line(px + o, py, px + o, cy - r * 0.1, white);
        c.line(px + o, cy - r * 0.1, cx + g.cos() * reach + o, cy + g.sin() * reach, white);
    }
    (2..5).for_each(|q| c.ring(px, py, q as f32, arm));
}

fn skyline(c: &mut Canvas, a: &Scene) {
    const WIDE: usize = 7;
    let n = c.w / WIDE;
    let side = (c.w - n * WIDE) / 2;
    let (near, far, off, lamp) = (c.th.pen(Fg), c.th.pen(Track), c.th.pen(Line), c.hue(1).bold());
    for i in 0..c.w / 5 {
        let blink = a.parts.hat > 0.3 && rnd(i as f32 + 0.7) < 0.5;
        c.dot(rnd(i as f32 + 0.1) * c.w as f32 * 2.0, rnd(i as f32 + 0.2) * c.h as f32 * 1.6, if blink { near } else { far });
    }
    for i in 0..n {
        let v = a.lv(i as f32, n);
        let tall = ((c.h as f32 * (0.1 + rnd(i as f32) * 0.14 + v * 0.66 + a.parts.kick * 0.1)).round() as usize).clamp(2, c.h);
        let (x, p) = ((side + i * WIDE) as i32, c.th.rainbow(i as f32 / (n.max(2) - 1) as f32));
        let lit = ((v * 0.9 + a.parts.voice * 0.5) * tall as f32).round() as usize;
        let top = (c.h - tall) as i32;
        (0..WIDE as i32 - 1).for_each(|k| c.sign(x + k, top, '▄', p));
        for y in 1..tall {
            let row = (c.h - y) as i32;
            c.sign(x, row, '▌', p);
            c.sign(x + WIDE as i32 - 2, row, '▐', p);
            for o in [1, 3] {
                let on = y <= lit && rnd((i * 31 + y * 7) as f32 + o as f32) > 0.25;
                c.sign(x + o, row, '▖', if on { lamp } else { off });
            }
        }
    }
}

/// Every part of the music in its own place: kick in the middle, snare at the sides, voice across, hi-hats on top.
fn stage(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32 * 4.0);
    let floor = h - 5.0;
    let (cx, cy) = (w / 2.0, floor - h * 0.26);
    let (kick, snare, voice, hat) = (c.hue(0), c.hue(1), c.hue(3), c.hue(4));
    // Hi-hats: sparks along the top, new ones on each hit.
    for &(_, ago, force) in a.hits.iter().filter(|x| x.0 == 2 && x.1 < 420.0) {
        for i in 0..((c.w / 6).max(6) as f32 * force).ceil() as usize {
            let seed = ((a.t - ago) / 40.0).round() * 0.37 + i as f32;
            let (x, y) = (rnd(seed) * w, 2.0 + rnd(seed + 0.5) * h * 0.2);
            let size = 2.0 * (1.0 - ago / 420.0);
            c.line(x - size, y, x + size, y, hat.bold());
            c.line(x, y - size, x, y + size, hat.bold());
        }
    }
    // Snare: arcs that leave both edges.
    for &(_, ago, force) in a.hits.iter().filter(|x| x.0 == 1 && x.1 < 600.0) {
        let r = 4.0 + ago / 600.0 * w * 0.24 * force;
        for q in 0..if ago < 250.0 { 3 } else { 1 } {
            c.arc(0.0, cy, r + q as f32, snare.bold(), -PI * 0.33, PI * 0.33);
            c.arc(w - 1.0, cy, r + q as f32, snare.bold(), PI * 0.67, PI * 1.33);
        }
    }
    // Kick: a drum that swells.
    let size = h * (0.05 + 0.06 * a.parts.level + 0.13 * a.parts.kick);
    let mut q = size;
    while q > 0.5 {
        c.ring(cx, cy, q, if q > size - 2.0 { kick.bold() } else if a.parts.kick > 0.25 { kick } else { c.soft(0) });
        q -= if a.parts.kick > 0.25 { 1.4 } else { 4.0 };
    }
    // Voice: the sound's own line, as high as the voice is loud.
    let y0 = h * 0.38;
    let mut last = y0;
    for x in 0..c.w * 2 {
        let p = x as f32 / w;
        let y = y0 - a.wave[(p * (WAVE - 1) as f32) as usize] * (PI * p).sin() * h * 0.26 * a.parts.voice;
        c.line(x as f32 - 1.0, last, x as f32, y, voice.bold());
        last = y;
    }
    // The notes along the floor, low ones in the middle.
    for x in 0..c.w * 2 {
        let v = a.lv((x as f32 - cx).abs() / cx * 58.0, 64) * h * 0.14;
        if x % 3 < 2 {
            c.line(x as f32, floor - v, x as f32, floor, c.th.rainbow(x as f32 / w));
        }
    }
    let wide = c.w / 4;
    for (i, (name, v, p)) in [("kick", a.parts.kick, kick), ("snare", a.parts.snare, snare), ("voice", a.parts.voice, voice), ("hi-hats", a.parts.hat, hat)].into_iter().enumerate() {
        let (x, y) = ((i * wide + 1) as i32, c.h as i32 - 1);
        c.words(x, y, name, if v > 0.2 { p.bold() } else { c.th.pen(Dim) });
        let room = (wide as i32 - 11).max(0);
        (0..room).for_each(|k| c.sign(x + 8 + k, y, if (k as f32) < v * room as f32 { '━' } else { ' ' }, p));
    }
}

fn ridges(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32 * 4.0);
    let n = (c.h * 3 / 4).clamp(3, 18);
    // The nearest hill is drawn first, and hides what is behind it.
    let mut sky = vec![h; c.w * 2];
    for k in 0..n {
        let Some(b) = a.seen(k * 3) else { break };
        let far = k as f32 / n as f32;
        let (base, half) = (h - 3.0 - far * h * 0.66, w / 2.0 * (1.0 - far * 0.35));
        let p = c.th.rainbow(far);
        let p = if k == 0 || a.parts.kick > 0.5 && k < 3 { p.bold() } else { p };
        let mut last = None;
        for x in 0..c.w * 2 {
            let u = (x as f32 - w / 2.0) / half;
            if u.abs() > 1.0 {
                continue;
            }
            let y = base - sample(b, u.abs() * 0.95) * (1.0 - u.powi(4)) * h * 0.42 * (1.0 - far * 0.4);
            let from: f32 = last.unwrap_or(y);
            let (top, low) = (from.min(y).round(), from.max(y).round().min(sky[x] - 1.0));
            let mut q = top;
            while q <= low {
                c.dot(x as f32, q, p);
                q += 1.0;
            }
            sky[x] = sky[x].min(top);
            last = Some(y);
        }
    }
}

fn tunnel(c: &mut Canvas, a: &Scene) {
    const SIDES: usize = 10;
    let (cx, cy) = (c.w as f32, c.h as f32 * 2.0);
    let (far, n) = (cx.hypot(cy), 11);
    let corner = |z: f32, i: usize| {
        // Near rings are large. The far end sways, and every corner is pushed out by its own notes.
        let g = i as f32 / SIDES as f32 * TAU + z * 1.1 + a.travel / 7000.0;
        let m = (i as f32 / SIDES as f32 * 2.0 - 1.0).abs();
        let r = far * 0.11 / (z + 0.09) * (0.62 + 0.15 * a.parts.level + 0.55 * sample(a.band, m * 0.95) + 0.16 * a.parts.kick);
        let sway = z * cy * 0.45;
        (cx + (a.travel / 2300.0).sin() * sway + g.cos() * r, cy + (a.travel / 3100.0).cos() * sway * 0.7 + g.sin() * r)
    };
    let quiet = c.th.pen(Line);
    for i in 0..SIDES {
        for q in 0..14 {
            let ((x, y), (u, v)) = (corner(q as f32 / 14.0, i), corner((q + 1) as f32 / 14.0, i));
            c.line(x, y, u, v, quiet);
        }
    }
    for k in 0..n {
        let z = 1.0 - (k as f32 / n as f32 + a.travel / 5200.0).fract();
        let p = c.th.rainbow((k as f32 / (n - 1) as f32 * 2.0 - 1.0).abs());
        let p = if z < 0.4 || a.parts.snare > 0.4 { p.bold() } else { p };
        for i in 0..SIDES {
            let ((x, y), (u, v)) = (corner(z, i), corner(z, (i + 1) % SIDES));
            c.line(x, y, u, v, p);
        }
    }
}

fn globe(c: &mut Canvas, a: &Scene) {
    let (cx, cy) = (c.w as f32, c.h as f32 * 2.0);
    let (size, spin, lean) = (cx.min(cy) * (0.5 + 0.2 * a.parts.level + 0.1 * a.parts.kick), a.travel / 2600.0, 0.42f32);
    // A point on the globe: where it is on screen, and whether it is on the near side.
    let at = |lat: f32, lon: f32| {
        let v = sample(a.band, (lat / PI + 0.5) * 0.97);
        let r = size * (1.0 + 0.34 * v * (0.6 + 0.4 * (lon * 3.0).cos()));
        let (x, y, z) = (lat.cos() * (lon + spin).sin(), lat.sin(), lat.cos() * (lon + spin).cos());
        (cx + x * r, cy - (y * lean.cos() + z * lean.sin()) * r, z * lean.cos() - y * lean.sin() > 0.0)
    };
    let back = c.th.pen(Line);
    for near in [false, true] {
        for k in 1..10 {
            let lat = (k as f32 / 10.0 - 0.5) * PI;
            let n = ((size * lat.cos() * 3.0) as usize).clamp(12, 400);
            let p = if near { c.th.rainbow((k - 1) as f32 / 8.0).bold() } else { back };
            for i in 0..n {
                let (x, y, front) = at(lat, i as f32 / n as f32 * TAU);
                if front == near {
                    c.dot(x, y, p);
                }
            }
        }
        for k in 0..12 {
            let n = ((size * 1.5) as usize).clamp(8, 200);
            for i in 0..=n {
                let f = i as f32 / n as f32;
                let (x, y, front) = at((f - 0.5) * PI * 0.96, k as f32 / 12.0 * TAU);
                if front == near {
                    c.dot(x, y, if near { c.th.rainbow(f) } else { back });
                }
            }
        }
    }
    // The voice is a ring around it, and hi-hats are satellites.
    let (voice, white) = (c.hue(3), c.th.pen(Fg).bold());
    let (rx, ry) = (size * (1.35 + 0.2 * a.parts.voice), size * 0.3);
    for i in 0..(rx * 4.0) as usize {
        let g = i as f32 / (rx * 4.0) * TAU;
        let (x, y) = (g.cos() * rx, g.sin() * ry);
        if (y > 0.0 || x.hypot(y) > size * 1.1) && (i % 3 == 0 || a.parts.voice > 0.3) {
            c.dot(cx + x, cy + y - x * 0.18, voice);
        }
    }
    for &(_, ago, _) in a.hits.iter().filter(|x| x.0 == 2 && x.1 < 900.0) {
        let g = ((a.t - ago) / 40.0).round() * 2.4 + ago / 700.0;
        let (x, y) = (cx + g.cos() * rx, cy + g.sin() * ry - g.cos() * rx * 0.18);
        c.line(x - 1.0, y, x + 1.0, y, white);
        c.line(x, y - 1.0, x, y + 1.0, white);
    }
}

fn aurora(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32, c.h as f32);
    let (far, near, ground) = (c.th.pen(Track), c.th.pen(Fg), c.th.pen(Line));
    for i in 0..c.w * c.h / 24 {
        let i = i as f32;
        let blink = a.parts.hat > 0.3 && rnd(i + 0.7) < 0.4;
        c.dot(rnd(i + 0.1) * w * 2.0, rnd(i + 0.2) * h * 3.4, if blink { near } else { far });
    }
    for k in 0..3 {
        let kf = k as f32;
        for x in 0..c.w {
            let u = x as f32 / w;
            let fold = (u * (5.0 + kf * 2.0) + a.travel / (2600.0 + kf * 900.0) + kf * 2.0).sin() + 0.5 * (u * 11.0 - a.travel / 1900.0 + kf).sin();
            let foot = h * (0.5 + kf * 0.13) + fold * h * 0.09;
            let v = a.lv((u * 2.0 - 1.0).abs() * 20.0 + kf * 14.0, 64);
            let tall = h * (0.04 + 0.62 * v + 0.1 * a.parts.voice + 0.08 * a.parts.kick);
            let glow = 0.55 + 0.45 * (u * 34.0 + fold * 4.0 + a.travel / 700.0).sin();
            for q in 0..=tall as usize {
                let up = q as f32 / tall.max(1.0);
                let light = (1.0 - up) * (0.35 + 0.65 * glow) * (0.6 + v) + if q == 0 { a.parts.kick * 0.5 } else { 0.0 };
                if light > 0.16 {
                    // Green at the foot, then blue and violet higher up.
                    let p = c.th.mix([H3, H4, H5][k], [H5, H6, H1][k], up);
                    c.sign(x as i32, (foot - q as f32) as i32, SHADE[((light * 3.6) as usize).min(3)], if q == 0 { p.bold() } else { p });
                }
            }
        }
    }
    for x in 0..c.w * 2 {
        let u = x as f32 / (w * 2.0);
        let y = h * 4.0 * (0.93 - 0.05 * (u * 9.0).sin() - 0.03 * (u * 23.0 + 1.0).sin());
        c.line(x as f32, y, x as f32, h * 4.0, ground);
    }
}

fn helix(c: &mut Canvas, a: &Scene) {
    let (w, mid) = (c.w as f32 * 2.0, c.h as f32 * 2.0);
    let turns = (w / (mid * 3.2)).clamp(1.0, 4.0);
    let at = |x: f32| {
        let (u, g) = (x / w, x / w * TAU * turns - a.travel / 620.0);
        let r = mid * (0.1 + 0.2 * a.parts.level + 0.55 * sample(a.band, (u * 2.0 - 1.0).abs() * 0.95) + 0.16 * a.parts.kick).min(0.94);
        (g.sin() * r, g.cos())
    };
    for x in (2..c.w * 2).step_by(5) {
        let (y, _) = at(x as f32);
        let v = sample(a.band, (x as f32 / w * 2.0 - 1.0).abs() * 0.95);
        let p = if a.parts.snare > 0.4 { c.th.pen(Fg) } else if v > 0.3 { c.th.rainbow(x as f32 / w) } else { c.th.pen(Line) };
        c.line(x as f32, mid - y, x as f32, mid + y, p);
    }
    // The strand behind goes first.
    for near in [false, true] {
        for side in [1.0, -1.0] {
            for x in 1..c.w * 2 {
                let (((y0, _), (y1, z)), xf) = ((at(x as f32 - 1.0), at(x as f32)), x as f32);
                if (z * side > 0.0) != near {
                    continue;
                }
                let p = if near { c.th.rainbow(xf / w).bold() } else { c.th.pen(Dim) };
                for o in 0..if near { 3 } else { 1 } {
                    c.line(xf - 1.0, mid + y0 * side + o as f32, xf, mid + y1 * side + o as f32, p);
                }
            }
        }
    }
}

fn fireworks(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32 * 4.0);
    for &(drum, ago, force) in a.hits.iter().filter(|x| x.0 < 2 && x.1 < 1700.0) {
        let seed = ((a.t - ago) / 40.0).round() * 0.61 + drum as f32 * 0.3;
        let (x, y) = (w * (0.12 + 0.76 * rnd(seed)), h * (0.18 + 0.34 * rnd(seed + 0.5)));
        let (k, hue) = (ago / 1700.0, (rnd(seed + 0.2) * 6.0) as usize);
        let size = h * if drum == 0 { 0.48 } else { 0.3 } * (0.2 + 0.8 * force);
        let n = (if drum == 0 { 54.0 } else { 33.0 } * (0.2 + 0.8 * force)) as usize;
        let reach = |k: f32| size * (1.0 - (1.0 - k).powi(4));
        let (p, tip) = (c.hue(hue), c.hue(hue + 1).bold());
        for i in 0..n {
            let id = seed + i as f32 * 1.7;
            // They go out one by one.
            if k > 0.35 + rnd(id) * 0.65 {
                continue;
            }
            // Every third spark flies less far, which fills the middle.
            let (g, far) = (i as f32 / n as f32 * TAU, if i % 3 == 0 { 0.35 } else { 0.72 } + 0.28 * rnd(id + 0.4));
            let at = |k: f32| (x + g.cos() * reach(k) * far, y + g.sin() * reach(k) * far + k * k * h * 0.2);
            let ((u, v), (s, t)) = (at((k - 0.2).max(k * 0.25)), at(k));
            c.line(u, v, s, t, if k < 0.5 { p.bold() } else { p });
            c.dot(s, t, tip);
        }
        if ago < 110.0 {
            let flash = c.th.pen(Fg).bold();
            (0..2 + (force * 6.0) as i32).for_each(|q| c.ring(x, y, q as f32, flash));
        }
        // The smoke of the climb.
        if k < 0.5 {
            let smoke = c.th.pen(Line);
            let mut q = y + 6.0;
            while q < h {
                c.dot(x + (q * 0.15).sin(), q, smoke);
                q += 4.0;
            }
        }
    }
    // Stars come out with the treble.
    for i in 0..c.w * c.h / 16 {
        let i = i as f32;
        if rnd(i + 0.7) < 0.05 + a.parts.high {
            let p = c.th.pen(if rnd(i + 0.7) < a.parts.hat { Fg } else { Dim });
            c.dot(rnd(i + 0.1) * w, rnd(i + 0.2) * h * 0.8, p);
        }
    }
    // Hi-hats crackle.
    for &(_, ago, force) in a.hits.iter().filter(|x| x.0 == 2 && x.1 < 260.0) {
        for i in 0..(force * 12.0) as usize {
            let seed = ((a.t - ago) / 40.0).round() * 0.43 + i as f32;
            let p = c.hue(1).bold();
            c.dot(rnd(seed) * w, h * 0.6 * rnd(seed + 0.5), p);
        }
    }
    // The town below is as tall as the notes.
    for x in 0..c.w {
        let v = a.lv((x / 2) as f32, c.w.div_ceil(2));
        let (p, tall) = (if v > 0.5 { c.soft(1) } else { c.th.pen(Line) }, v * (1.0 + c.h as f32 / 8.0) + a.parts.kick * (1.0 - x as f32 / c.w as f32));
        for y in 0..=tall as usize {
            c.sign(x as i32, c.h as i32 - 1 - y as i32, EIGHTH[(((tall - y as f32) * 8.0) as usize).min(7)], p);
        }
    }
}

fn sea(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32 * 4.0);
    let (mx, my, mr) = (w * 0.76, h * 0.22, h * (0.08 + 0.05 * a.parts.voice));
    let (moon, white) = (c.hue(1), c.th.pen(Fg).bold());
    let mut q = mr;
    while q > 0.0 {
        c.ring(mx, my, q, moon);
        q -= 0.8;
    }
    for i in 0..c.w / 4 {
        let i = i as f32;
        let (x, y) = (rnd(i + 0.1) * w, rnd(i + 0.2) * h * 0.38);
        if (x - mx).hypot(y - my) > mr + 4.0 {
            let p = if a.parts.hat > 0.3 && rnd(i + 0.6) < 0.5 { white } else { c.th.pen(Track) };
            c.dot(x, y, p);
        }
    }
    const N: usize = 6;
    let wave = |k: usize, x: f32| {
        let kf = k as f32;
        let low = a.lv((N - 1 - k) as f32 * 7.0, 64);
        let high = h * (0.006 + 0.014 * kf * a.parts.level + 0.07 * low + 0.045 * a.parts.kick * kf / N as f32);
        let g = x / w * (17.0 - kf * 1.9) + a.travel / (900.0 - kf * 60.0) * if k % 2 == 0 { 1.0 } else { -0.7 } + kf * 1.7;
        h * (0.47 + 0.1 * kf) + (g.sin() + 0.35 * (g * 2.3 + kf).sin()) * high
    };
    for k in 0..N {
        let p = c.th.mix(H5, H4, k as f32 / (N - 1) as f32);
        let soft = c.th.pen(Line);
        // A wave is hidden where one nearer to the front is higher.
        let front = |x: f32| (k + 1..N).map(|j| wave(j, x)).fold(h, f32::min);
        let mut last = wave(k, 0.0);
        for x in 0..c.w * 2 {
            let (xf, y) = (x as f32, wave(k, x as f32));
            let front = front(xf);
            if y >= front {
                last = y;
                continue;
            }
            c.line(xf - 1.0, last, xf, y, p.bold());
            // The louder, the more the water glitters below the crests.
            for q in 1..4 {
                let (at, id) = (y + 3.0 * q as f32 + 1.0, (x * 5 + k * 31 + q) as f32);
                if (x + k * 3 + q) % 2 == 0 && at < front && rnd(id) < a.parts.level * 1.1 - 0.15 * q as f32 {
                    c.dot(xf, at, soft);
                }
            }
            // Treble is foam on the waves.
            if rnd(xf + k as f32 * 0.13 + (a.travel / 90.0).floor() * 0.37) < a.parts.high * 0.6 {
                c.dot(xf, y - 2.0, white);
                c.dot(xf, y - 3.0, white);
            }
            // The moon on the water.
            if (xf - mx).abs() < mr * (0.5 + k as f32 * 0.16) && (x + k) % 3 < 2 && y + 2.0 < front {
                c.dot(xf, y + 2.0, moon);
            }
            last = y;
        }
        if k == 2 {
            // The boat leans with the wave it is on.
            let (x, l) = (w * (0.3 + 0.06 * (a.travel / 5200.0).sin()), (h * 0.11).max(3.0));
            let (y, lean) = (wave(k, x) - 1.0, (wave(k, x + l) - wave(k, x - l)) / (l * 2.0));
            let at = |u: f32, v: f32| (x + u * l + v * l * lean, y + u * l * lean - v * l);
            let sail = c.hue(0).bold();
            let mut join = |p: (f32, f32), q: (f32, f32), pen: Pen| {
                let (p, q) = (at(p.0, p.1), at(q.0, q.1));
                c.line(p.0, p.1, q.0, q.1, pen);
            };
            for o in 0..4 {
                let o = o as f32 * 0.12;
                join((-1.0 + o, 0.35 - o), (1.0 - o, 0.35 - o), white);
            }
            join((0.0, 0.35), (0.0, 2.3), white);
            for i in 0..=8 {
                let f = i as f32 / 8.0;
                join((0.12, 0.6 + 1.6 * f), (0.12 + 0.9 * (1.0 - f), 0.6 + 1.6 * f), sail);
            }
        }
    }
}

fn galaxy(c: &mut Canvas, a: &Scene) {
    let (cx, cy) = (c.w as f32, c.h as f32 * 2.0);
    let (rx, ry) = (cx.min(cy * 1.9) * 0.97, cy.min(cx) * 0.9);
    let n = (c.w * c.h).clamp(120, 1500);
    let (dim, white) = (c.th.pen(Track), c.th.pen(Fg).bold());
    for near in [false, true] {
        for i in 0..n {
            let id = i as f32;
            let f = rnd(id + 0.1).sqrt();
            let v = sample(a.band, f * 0.9);
            let on = rnd(id + 0.7) < 0.04 + v * 1.5;
            if on != near {
                continue;
            }
            // Three arms: most stars stay near one, more loosely further out.
            let off = (rnd(id + 0.3) + rnd(id + 0.5) - 1.0) * (0.35 + 0.4 * f);
            let g = (i % 3) as f32 * TAU / 3.0 + f * 4.6 + off - a.travel / 3800.0;
            let r = f * (0.72 + 0.24 * a.parts.level + 0.12 * a.parts.kick);
            let (x, y) = (cx + g.cos() * rx * r, cy + g.sin() * ry * r);
            let p = if !on { dim } else if a.parts.hat > 0.35 && rnd(id + 0.9) < 0.1 { white } else { c.th.rainbow(f) };
            c.dot(x, y, p);
            if on && v > 0.45 {
                c.dot(x + 1.0, y, p.bold());
            }
        }
    }
    let core = c.hue(1).bold();
    let mut q = ry * (0.03 + 0.08 * a.parts.level + 0.13 * a.parts.kick);
    while q > 0.0 {
        c.ring(cx, cy, q, core);
        q -= 0.9;
    }
    // A snare sends a wave of light through the arms.
    for &(_, ago, force) in a.hits.iter().filter(|x| x.0 == 1 && x.1 < 900.0) {
        let k = ago / 900.0;
        for i in 0..(90.0 * force * (1.0 - k)) as usize {
            let g = rnd(i as f32 + 0.35) * TAU;
            c.dot(cx + g.cos() * rx * k, cy + g.sin() * ry * k, white);
        }
    }
}

fn piano(c: &mut Canvas, a: &Scene) {
    let keys = (c.w / 3).max(1);
    let tall = (c.h / 4).clamp(1, 4);
    let roll = c.h - tall;
    let side = (c.w - (keys * 3).min(c.w)) / 2;
    // A key sounds when its notes are louder than the ones beside it.
    c.light = 1.0;
    let heard = |b: &[f32; BANDS], i: usize| {
        let at = |i: usize| sample(b, i as f32 / keys as f32 * 0.95);
        let v = at(i);
        if v > 0.12 && v >= at(i.saturating_sub(1)) && v >= at((i + 1).min(keys - 1)) { v } else { 0.0 }
    };
    let (ivory, gap) = (c.th.mix(Line, Dim, 0.1 + a.parts.level), c.th.pen(Line));
    for i in 0..keys {
        let (x, pen) = ((side + i * 3) as i32, c.th.rainbow(i as f32 / (keys.max(2) - 1) as f32));
        for y in 0..roll {
            let Some(b) = a.seen(y) else { break };
            let (v, row) = (heard(b, i), (roll - 1 - y) as i32);
            if v > 0.0 {
                // Notes fade as they rise, and soft ones are faint from the start.
                let ink = if y * 2 < roll { pen.bold() } else { pen };
                let sign = SHADE[((v * 6.0) as usize).min(3).saturating_sub(y * 3 / roll)];
                (0..2).for_each(|k| c.sign(x + k, row, sign, ink));
            } else if y % 4 == 3 {
                c.sign(x, row, '·', gap);
            }
        }
        let v = heard(a.band, i);
        let down = v > 0.0;
        if down {
            // A key that is struck lights up the air above it, more on a drum hit in its part of the keyboard.
            let hit = [a.parts.kick, a.parts.snare, a.parts.hat][(i * 3 / keys).min(2)];
            for y in 0..((v * 0.4 + hit * 0.3) * roll as f32) as usize {
                (0..2).for_each(|k| c.sign(x + k, (roll - 1 - y) as i32, '█', pen.bold()));
            }
        }
        for y in 0..tall {
            (0..2).for_each(|k| c.sign(x + k, (roll + y) as i32, '█', if down { pen.bold() } else { ivory }));
            // Black keys: in groups of two and three.
            if y * 2 < tall && ![2, 6].contains(&(i % 7)) && i + 1 < keys {
                c.sign(x + 1, (roll + y) as i32, '▌', if down { pen.bold() } else { ivory });
            }
        }
    }
}

fn sunset(c: &mut Canvas, a: &Scene) {
    let (w, h) = (c.w as f32 * 2.0, c.h as f32 * 4.0);
    let (cx, far) = (w / 2.0, (h * 0.56).round());
    let r = (h * 0.4).min(w * 0.3) * (0.6 + 0.32 * a.parts.level + 0.12 * a.parts.kick);
    for i in 0..c.w / 3 {
        let i = i as f32;
        let p = if a.parts.hat > 0.3 && rnd(i + 0.7) < 0.5 { c.th.pen(Fg) } else { c.th.pen(Track) };
        c.dot(rnd(i + 0.1) * w, rnd(i + 0.2) * far * 0.8, p);
    }
    // The sun, with gaps that widen towards the road.
    for y in 0..r as usize {
        let (y, down) = (y as f32, 1.0 - y as f32 / r);
        if down > 0.45 && (y / (r * 0.13)).fract() < (down - 0.35) * 0.7 {
            continue;
        }
        let half = (r * r - y * y).sqrt();
        let p = c.th.mix(H1, H2, y / r).bold();
        c.line(cx - half, far - y, cx + half, far - y, p);
    }
    // Hills on both sides are the notes: low ones at the edges, high ones beside the sun.
    let hill = c.hue(5);
    let mut last = far;
    for x in 0..c.w * 2 {
        let u = (x as f32 - cx).abs() / cx;
        let y = far - sample(a.band, (1.0 - u) * 1.25) * h * 0.4 * ((u - 0.22) * 4.0).clamp(0.0, 1.0);
        c.line(x as f32 - 1.0, last, x as f32, y, hill);
        last = y;
    }
    let (road, edge) = (c.hue(4), c.hue(3).bold());
    c.line(0.0, far, w, far, edge);
    for i in -12..=12 {
        let i = i as f32;
        c.line(cx + i * w * 0.035, far, cx + i * w * 0.24, h, if a.parts.snare > 0.4 { edge } else { road });
    }
    for k in 0..9 {
        let z = (k as f32 + (a.travel / 420.0).fract()) / 9.0;
        let y = far + (h - far) * z.powi(3);
        c.line(0.0, y, w, y, if z > 0.6 { road.bold() } else { road });
    }
}

/// The room from above: the listener in the middle looking up, and where each sound is now.
/// A sound is (right, forward, name, chosen, moves by itself).
#[allow(clippy::too_many_arguments)]
pub fn room(s: &mut Screen, x: usize, y: usize, w: usize, h: usize, th: &Theme, bg: Color, sounds: &[(f32, f32, &str, bool, bool)], placing: bool, on: bool) {
    if w < 12 || h < 4 {
        return;
    }
    let n = w * h;
    let mut c = Canvas { w, h, dots: vec![0; n], ink: vec![th.pen(Fg); n], signs: vec!['\0'; n], words: Vec::new(), light: 1.0, th, bg };
    let (rx, ry) = (w as f32 - 1.0, h as f32 * 2.0 - 1.0);
    let oval = |c: &mut Canvas, k: f32, p: Pen, gap: usize| {
        let n = ((rx + ry) * k * 4.0) as usize;
        for i in (0..n).filter(|i| i % gap == 0) {
            let g = i as f32 / n as f32 * TAU;
            c.dot(rx + g.cos() * rx * k, ry + g.sin() * ry * k, p);
        }
    };
    oval(&mut c, 1.0, th.pen(Track), 2);
    oval(&mut c, 0.5, th.pen(Line), 5);
    // The head, with its nose to the front and two ears.
    let head = th.pen(if on { Fg } else { Dim });
    c.ring(rx, ry, 4.0, head);
    c.line(rx - 1.5, ry - 4.0, rx, ry - 6.5, head);
    c.line(rx + 1.5, ry - 4.0, rx, ry - 6.5, head);
    c.line(rx - 5.5, ry - 1.0, rx - 5.5, ry + 1.0, head);
    c.line(rx + 5.5, ry - 1.0, rx + 5.5, ry + 1.0, head);
    for (i, &(px, py, name, chosen, moves)) in sounds.iter().enumerate() {
        let (cx, cy) = (rx + px.clamp(-1.0, 1.0) * (rx - 3.0), ry - py.clamp(-1.0, 1.0) * (ry - 3.0));
        let p = if on { c.hue([3, 4, 1, 0][i % 4]) } else { th.pen(Dim) };
        let p = if chosen { p.bold() } else { p };
        (0..3).for_each(|r| c.ring(cx, cy, r as f32, p));
        if chosen {
            c.ring(cx, cy, if placing { 5.5 } else { 4.5 }, p);
        }
        // The name goes to the side that has room.
        let (col, row) = ((cx / 2.0) as i32, (cy / 4.0) as i32);
        let label = if moves { format!("{name} moves") } else { name.to_string() };
        let at = if col + 4 + label.len() as i32 > w as i32 { col - 3 - label.len() as i32 } else { col + 4 };
        c.words(at, row, &label, p);
    }
    c.show(s, x, y);
}

#[cfg(test)]
#[path = "vis_tests.rs"]
mod tests;
