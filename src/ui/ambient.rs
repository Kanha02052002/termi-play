//! Colours from the cover of the song: the theme "Cover", and the ambient light along the edges of the window.
//! The light is made of background colours only. It changes in few steps and seldom: that is calm to look at, and little to send.
use super::app::{App, Event};
use super::paint::{Glyph, Screen};
use super::pic::{Pic, Small};
use super::theme::{Pen, Rgb, Role::*, THEMES, Theme, blend};
use crate::dsp::Parts;
use crate::model::{Service, Track};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, LazyLock};

/// The place of "Cover" among the themes.
pub static COVER: LazyLock<usize> = LazyLock::new(|| super::theme::find("Cover"));

/// How long the colours of one song take to become those of the next, and in how many steps.
const FADE: f64 = 600.0;
const STEPS: f32 = 6.0;
/// A cover that takes longer than this is done without, until it comes.
const LATE: f64 = 2500.0;
/// Steps of brightness, and the shortest time between two, for full and calm effects.
const BREATHS: u8 = 4;
const APART: [f64; 2] = [450.0, 1200.0];
/// Any change of brightness, of the wide light or of the pulse: the shortest time to the one before, and to the third before it.
/// So there are never more than three in a second, and with calm effects one.
const QUICK: [(f64, f64); 2] = [(300.0, 1000.0), (1000.0, 3000.0)];
/// The shortest time from one pulse to the next that leaves room for this.
const PULSE: [f64; 2] = [720.0, 2160.0];
/// The outer columns on each side that pulse with the kick drum. They are few, so a pulse is little to send.
const EDGE: usize = 2;

// ---- colours as the eye sees them: lightness, colourfulness, hue ----

static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let v = i as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
});

/// OKLab: lightness, green to red, blue to yellow.
fn lab(c: Rgb) -> [f32; 3] {
    let [r, g, b] = c.map(|v| LINEAR[v as usize]);
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [0.21045426 * l + 0.7936178 * m - 0.004072047 * s, 1.9779985 * l - 2.4285922 * m + 0.4505937 * s, 0.025904037 * l + 0.78277177 * m - 0.80867577 * s]
}

/// The colour with this lightness, colourfulness and hue. What no screen can show becomes paler.
fn lch(l: f32, mut c: f32, h: f32) -> Rgb {
    for _ in 0..40 {
        let (a, b) = (c * h.cos(), c * h.sin());
        let p = [l + 0.39633778 * a + 0.21580376 * b, l - 0.105561346 * a - 0.06385417 * b, l - 0.08948418 * a - 1.2914855 * b].map(|v| v * v * v);
        let o = [4.0767417 * p[0] - 3.3077116 * p[1] + 0.23096994 * p[2], -1.268438 * p[0] + 2.6097574 * p[1] - 0.34131938 * p[2], -0.0041960863 * p[0] - 0.7034186 * p[1] + 1.7076147 * p[2]];
        if c < 0.002 || o.iter().all(|v| (-0.002..=1.002).contains(v)) {
            return o.map(|v| {
                let v = v.clamp(0.0, 1.0);
                ((if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
            });
        }
        c *= 0.9;
    }
    [(l * 255.0) as u8; 3]
}

/// How well one colour is read on the other, 1 to 21.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let l = |c: Rgb| 0.2126 * LINEAR[c[0] as usize] + 0.7152 * LINEAR[c[1] as usize] + 0.0722 * LINEAR[c[2] as usize] + 0.05;
    let (a, b) = (l(a), l(b));
    a.max(b) / a.min(b)
}

// ---- what a cover looks like ----

/// The colours of a cover: how light it is, its overall tint, up to six hues with their colourfulness, the strongest first,
/// and the colour of its left and its right half.
#[derive(Clone, PartialEq, Debug)]
pub struct Tones {
    light: f32,
    tint: (f32, f32),
    hues: Vec<(f32, f32)>,
    sides: [Rgb; 2],
}

const BINS: usize = 30;

fn apart(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

/// The colours of a part of the picture, sorted by hue. Lively ones count more than large dull ones.
#[derive(Clone, Copy, Default)]
struct Hues {
    n: f32,
    sum: [f32; 3],
    /// Weight, and weighted a and b.
    bin: [[f32; 3]; BINS],
}

impl Hues {
    fn add(&mut self, c: [f32; 3]) {
        let [l, a, b] = c;
        self.n += 1.0;
        (0..3).for_each(|i| self.sum[i] += c[i]);
        let much = a.hypot(b);
        // Nearly grey, nearly black and nearly white have no hue that anybody sees.
        if much > 0.035 && (0.15..0.98).contains(&l) {
            let i = ((b.atan2(a) + PI) / TAU * BINS as f32) as usize % BINS;
            let w = much * much;
            (0..3).for_each(|m| self.bin[i][m] += w * [1.0, a, b][m]);
        }
    }
    /// The hues that stand out, each with its colourfulness. None for a picture without colour.
    fn peaks(&self) -> Vec<(f32, f32)> {
        let all: f32 = self.bin.iter().map(|b| b[0]).sum();
        if all < self.n * 1e-4 || self.n == 0.0 {
            return Vec::new();
        }
        let near = |i: usize| [0, 1, 2].map(|m| self.bin[(i + BINS - 1) % BINS][m] + self.bin[i][m] + self.bin[(i + 1) % BINS][m]);
        let mut order: Vec<[f32; 3]> = (0..BINS).map(near).collect();
        order.sort_by(|a, b| b[0].total_cmp(&a[0]));
        let (most, mut o) = (order[0][0], Vec::<(f32, f32)>::new());
        for [w, a, b] in order {
            let h = b.atan2(a);
            if o.len() < 6 && w > most * 0.06 && o.iter().all(|p| apart(p.0, h) > 0.5) {
                o.push((h, a.hypot(b) / w));
            }
        }
        o
    }
}

/// Find the colours of a cover. Takes well under a millisecond.
pub fn tones((dots, side): &Small) -> Tones {
    let mut half = [Hues::default(); 2];
    for (i, p) in dots.chunks_exact(3).enumerate().filter(|(i, _)| (i % side + i / side) % 2 == 0) {
        half[(i % side * 2 >= *side) as usize].add(lab([p[0], p[1], p[2]]));
    }
    let mut all = half[0];
    all.n += half[1].n;
    for (to, from) in all.bin.iter_mut().chain([&mut all.sum]).zip(half[1].bin.iter().chain([&half[1].sum])) {
        (0..3).for_each(|m| to[m] += from[m]);
    }
    let hues = all.peaks();
    let [l, a, b] = all.sum.map(|v| v / all.n.max(1.0));
    let sides = half.map(|h| {
        // A half without colour shines in a pale shade of the whole cover.
        let (hue, much) = h.peaks().first().copied().unwrap_or(hues.first().map_or((0.0, 0.0), |m| (m.0, m.1 * 0.4)));
        lch(0.65, much.min(0.16), hue)
    });
    // The average of red and green is a brown that isn't on the cover: the hue nearest to it is.
    let near = hues.iter().map(|m| m.0).min_by(|x, y| apart(*x, b.atan2(a)).total_cmp(&apart(*y, b.atan2(a))));
    let tint = near.map_or((0.0, 0.0), |h| if a.hypot(b) > 0.015 { (h, 0.024) } else { (hues[0].0, 0.016) });
    Tones { light: l, tint, hues, sides }
}

/// The theme for these colours: always dark, so songs never flash from black to white.
fn theme_of(t: &Tones) -> Theme {
    let (th, tc) = t.tint;
    let ground = 0.165 + 0.035 * t.light.clamp(0.0, 1.0);
    let (bg, pane) = (lch(ground, tc, th), lch(ground + 0.02, tc * 1.1, th));
    let fg = lch(0.95, tc * 0.5, th);
    // Every other row of a list has this ground, the lightest there is.
    let worst = blend(Some(pane), Some(fg), 0.05).unwrap_or(pane);
    let text = |l: f32, c: f32, h: f32, least: f32| {
        (0..40).map(|i| lch((l + i as f32 * 0.01).min(1.0), c, h)).find(|x| contrast(*x, worst) >= least).unwrap_or([255; 3])
    };
    let grey = t.hues.is_empty();
    let (main, much) = t.hues.first().copied().unwrap_or_default();
    let lively = |c: f32| if grey { 0.0 } else { (c * 1.1).clamp(0.08, 0.15) };
    // Six hues in the order of the colour circle; where the cover has fewer, each is spread a little.
    let mut found = t.hues.clone();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let six: [Rgb; 6] = std::array::from_fn(|i| {
        if grey {
            return text(0.70 + i as f32 * 0.04, 0.0, 0.0, 4.6);
        }
        let n = found.len();
        let at = i * n / 6;
        let mine = (0..6).filter(|j| j * n / 6 == at).collect::<Vec<_>>();
        let off = i as f32 - (mine[0] + mine[mine.len() - 1]) as f32 / 2.0;
        text(0.77 + off * 0.025, lively(found[at].1), found[at].0 + off * 0.24, 4.6)
    });
    // A warning is orange, or red where the cover itself is orange.
    let orange = 55f32.to_radians();
    let warn = text(0.77, 0.14, if !grey && apart(main, orange) < 0.6 { 22f32.to_radians() } else { orange }, 4.6);
    let accent = if grey { text(0.84, 0.0, 0.0, 4.6) } else { text(0.82, lively(much), main, 4.6) };
    THEMES[*COVER].with([
        bg, pane, fg,
        text(0.70, tc * 0.8, th, 4.6),
        lch(ground + 0.22, tc * 1.3, th),
        text(0.55, tc * 1.3, th, 3.1),
        accent, warn,
        lch(0.41, if grey { 0.0 } else { (much * 0.5).clamp(0.03, 0.07) }, if grey { 0.0 } else { main }),
        [255; 3],
        six[0], six[1], six[2], six[3], six[4], six[5],
    ])
}

// ---- over time ----

/// A theme, and the two colours of the light; None are the colours of the theme in use.
#[derive(Clone, PartialEq)]
struct Look {
    theme: Theme,
    sides: Option<[Rgb; 2]>,
}

/// What is shown now, and what it was before.
pub struct Ambient {
    from: Look,
    to: Look,
    since: f64,
    /// The song whose cover this is, and until when one is waited for.
    song: Option<Arc<str>>,
    wait: Option<f64>,
    /// No colours at all are wanted in this window.
    pub never: bool,
    /// Step of brightness of the wide light, when it was taken, and the loudness it follows.
    breath: u8,
    stepped: f64,
    loud: f32,
    /// The pulse at the edge: 0 none, 1 for a soft kick, 2 for a strong one. Then the kick drum as it was, and when it was hit.
    pulse: u8,
    kick: f32,
    beaten: f64,
    /// When the edge last lit up, the times between the hits of the last seconds, and how many of them belong to one pulse.
    pulsed: f64,
    gaps: VecDeque<f64>,
    each: f64,
    /// The last three changes of brightness, newest first.
    last: [f64; 3],
}

impl Default for Ambient {
    fn default() -> Ambient {
        let none = Look { theme: THEMES[*COVER].clone(), sides: None };
        Ambient { from: none.clone(), to: none, since: -9999.0, song: None, wait: None, never: false, breath: 0, stepped: -9999.0, loud: 0.0, pulse: 0, kick: 0.0, beaten: -9999.0, pulsed: -9999.0, gaps: VecDeque::new(), each: 0.0, last: [-9999.0; 3] }
    }
}

impl Ambient {
    /// A little later. The wide light follows the loudness, one step at a time; the edge lights up with the kick drum and goes out again.
    fn breathe(&mut self, p: Parts, ms: f64, t: f64, calm: bool, rest: bool) {
        let (ms, slow) = (ms.min(400.0) as f32, if calm { 2.5 } else { 1.0 });
        let goal = if rest { 0.0 } else { p.level.min(1.0) };
        self.loud += (goal - self.loud) * (1.0 - (-ms / (slow * if goal > self.loud { 150.0 } else { 600.0 })).exp());
        let hit = !rest && p.kick > self.kick + 0.04;
        self.kick = p.kick;
        let due = hit && self.counts(t, PULSE[calm as usize]);
        let (one, three) = QUICK[calm as usize];
        if t - self.last[0] < one || t - self.last[2] < three {
            return;
        }
        let pulse = if self.pulse == 0 && due { 1 + (p.kick > 0.4) as u8 } else { 0 };
        let (beat, d) = (pulse != self.pulse, self.loud * BREATHS as f32 - self.breath as f32);
        // Together with a pulse, or when the drum is silent, so that it never takes the place of a beat.
        let wide = d.abs() > 0.65 && t - self.stepped >= APART[calm as usize] && (beat || t - self.beaten > 1500.0);
        if wide {
            self.breath = self.breath.saturating_add_signed(d.signum() as i8).min(BREATHS);
            self.stepped = t;
        }
        if beat || wide {
            if pulse > 0 {
                self.pulsed = t;
            }
            self.pulse = pulse;
            self.last = [t, self.last[0], self.last[1]];
        }
    }
}

impl Ambient {
    /// A hit of the drum: does the edge light up with it? Where hits come faster than `least` ms, always the same number of them belongs to one pulse,
    /// so the light keeps time. Hits are only seen when a picture is made, so the time between them is an average of some seconds.
    fn counts(&mut self, t: f64, least: f64) -> bool {
        let gap = t - self.beaten;
        // Two strokes of one beat.
        if gap < 230.0 {
            return false;
        }
        self.beaten = t;
        if gap > 3000.0 {
            self.gaps.clear();
        } else if gap <= 1500.0 {
            self.gaps.push_back(gap);
            while self.gaps.iter().skip(1).sum::<f64>() >= 6000.0 {
                self.gaps.pop_front();
            }
        }
        let mut all = self.gaps.iter().copied().collect::<Vec<_>>();
        all.sort_by(f64::total_cmp);
        let Some(usual) = all.get(all.len() / 2).copied() else { return true };
        // A hit that wasn't heard, or one too many, is no other tempo.
        all.retain(|g| (g - usual).abs() <= usual * 0.3);
        let heard = all.iter().sum::<f64>();
        let beat = heard / all.len() as f64;
        // Once it is known for three seconds it stays, until it is clearly wrong: changing it would break the time.
        if heard < 3000.0 || self.each * beat < least * 0.97 || (self.each - 1.0) * beat > least * 1.11 {
            self.each = (least * 1.035 / beat).ceil();
        }
        t - self.pulsed >= (self.each - 0.4) * beat
    }
}

/// The two colours a theme lends to the light when there is no cover.
fn lent(th: &Theme) -> [Rgb; 2] {
    [Accent, H5].map(|r| th.get(r).unwrap_or([128; 3]))
}

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    blend(Some(a), Some(b), k).unwrap_or(b)
}

impl App {
    /// How strong the light is: off, soft or full. Until somebody chooses, it comes with the theme "Cover".
    pub fn ambient_set(&self) -> &'static str {
        match self.set.ambient.as_str() {
            "full" => "full",
            "soft" => "soft",
            "" if self.theme == *COVER => "soft",
            _ => "off",
        }
    }

    /// The light is on the screen.
    pub fn glowing(&self) -> bool {
        self.set.effects != "off" && self.ambient_set() != "off" && !self.ambient.never && !THEMES[self.theme].own && !self.small()
    }

    /// The colours of the cover are seen somewhere.
    pub fn wants_tones(&self) -> bool {
        !self.ambient.never && !THEMES[self.theme].own && (self.theme == *COVER || self.ambient_set() != "off")
    }

    /// The colours are on their way from one song to the next.
    pub fn tinting(&self) -> bool {
        self.wants_tones() && self.t - self.ambient.since < FADE
    }

    /// Something of the light still changes, although nothing else moves.
    pub fn breathing(&self) -> bool {
        self.glowing() && (self.sounding() || self.ambient.breath > 0 || self.ambient.pulse > 0)
    }

    fn tint(&self) -> f32 {
        (self.ease(self.ambient.since, FADE) * STEPS).round() / STEPS
    }

    /// A theme as it looks now: "Cover" has the colours of this song.
    pub fn look(&self, i: usize) -> Theme {
        if i == *COVER { self.ambient.from.theme.between(&self.ambient.to.theme, self.tint()) } else { THEMES[i].clone() }
    }

    fn sides(&self, th: &Theme) -> [Rgb; 2] {
        let (m, k, own) = (&self.ambient, self.tint(), lent(th));
        let (a, b) = (m.from.sides.unwrap_or(own), m.to.sides.unwrap_or(own));
        [0, 1].map(|i| mix(a[i], b[i], k))
    }

    fn aim(&mut self, t: Option<Tones>) {
        let to = t.map_or_else(|| Ambient::default().to, |t| Look { theme: theme_of(&t), sides: Some(t.sides) });
        // Songs of one album have one cover.
        if to != self.ambient.to {
            // From what is seen now, so quick switching doesn't jump.
            let sides = self.sides(&self.colours());
            self.ambient.from = Look { theme: self.look(*COVER), sides: Some(sides) };
            (self.ambient.to, self.ambient.since) = (to, self.t);
        }
    }

    /// Another song plays. The colours stay until its cover is here; without one they become TermiPlay's own.
    pub fn tint_song(&mut self, t: &Track) {
        if self.ambient.song.as_ref() != Some(&t.id) {
            self.ambient.song = None;
            self.ambient.wait = Some(self.t + if t.cover.is_none() && !matches!(t.service, Service::Local | Service::Podcast) { 0.0 } else { LATE });
        }
    }

    /// The cover of this song has these colours.
    pub fn tint_news(&mut self, t: &Track, c: Tones) {
        if self.now() == Some(t) {
            (self.ambient.song, self.ambient.wait) = (Some(t.id.clone()), None);
            self.aim(Some(c));
        }
    }

    /// The colours became wanted in the middle of a song: where no covers are shown, its cover hasn't been asked for.
    pub fn tint_wanted(&mut self) {
        if let Some(t) = self.now().filter(|t| self.wants_tones() && self.ambient.song.as_ref() != Some(&t.id)).cloned() {
            self.cmds.push(super::app::Cmd::Cover(t));
        }
    }

    pub fn tint_time(&mut self, parts: Parts, ms: f64) {
        if self.ambient.wait.is_some_and(|w| self.t >= w) {
            self.ambient.wait = None;
            self.aim(None);
        }
        if self.glowing() {
            let (t, calm, rest) = (self.t, self.set.effects == "calm", !self.sounding());
            self.ambient.breathe(parts, ms, t, calm, rest);
        } else {
            (self.ambient.breath, self.ambient.pulse, self.ambient.loud) = (0, 0, 0.0);
        }
    }

    /// off, soft, full, and round again.
    pub fn next_ambient(&mut self, d: i32) {
        const ALL: [&str; 3] = ["off", "soft", "full"];
        let at = ALL.iter().position(|a| *a == self.ambient_set()).unwrap_or(0) as i32;
        let to = ALL[(at + d.signum()).rem_euclid(3) as usize];
        self.set.ambient = to.into();
        self.tint_wanted();
        self.cmds.push(super::app::Cmd::Save);
        let but = if to == "off" { "" } else if self.set.effects == "off" { " It shows when effects are on." } else if THEMES[self.theme].own { " It needs another theme than Terminal." } else { "" };
        self.say(format!("Ambient light: {to}.{but}"));
    }
}

/// What the program tells the app about a cover that was read.
pub fn news(t: &Track, b: &Small) -> Event {
    Event::Tones(t.clone(), tones(b))
}

// ---- on the screen ----

/// How much light falls on a cell, 0 to 1: the part that breathes, and the part that stays.
fn falls(x: usize, y: usize, w: usize, h: usize, full: bool) -> (f32, f32) {
    let (side, up, down) = (x.min(w - 1 - x), y, h - 1 - y);
    let step = |d: usize, one: usize, all: &[f32]| all.get(d / one.max(1)).copied().unwrap_or(0.0);
    if full {
        let s = step(side, w.div_ceil(42), &[1.0, 0.87, 0.74, 0.61, 0.48, 0.36, 0.25, 0.16]);
        (s.max(step(up, 1, &[0.7, 0.4])).max(step(down, 1, &[0.8, 0.6, 0.4, 0.2])), 0.16)
    } else {
        (step(side, (w / 80).max(1), &[1.0, 0.82, 0.64, 0.46, 0.29, 0.14]).max(step(up, 1, &[0.5])).max(step(down, 1, &[0.55, 0.25])), 0.0)
    }
}

/// Lay the light over the finished picture. Only colours change, and text stays as readable as it was.
pub fn shine(a: &App, s: &mut Screen, th: &Theme) {
    let (true, Some(bg), Some(pane)) = (a.glowing(), th.get(Bg), th.get(Pane)) else { return };
    let fg = th.get(Fg);
    let tinted = |c| blend(Some(c), fg, 0.05).unwrap_or(c);
    let grounds = [bg, pane, tinted(bg), tinted(pane)];
    let (full, light) = (a.ambient_set() == "full", th.light());
    let most = if full { 0.42 } else { 0.30 };
    // From the left colour to the right one in few steps: every step is a colour code more in each line.
    let sides = a.sides(th).map(|c| {
        let [_, a, b] = lab(c);
        lch(if light { 0.72 } else { 0.62 }, a.hypot(b).min(0.16), b.atan2(a))
    });
    const ACROSS: usize = 8;
    let across: [Rgb; ACROSS] = std::array::from_fn(|i| mix(sides[0], sides[1], i as f32 / (ACROSS - 1) as f32));
    let breath = |b: u8| 0.45 + 0.55 * b as f32 / BREATHS as f32;
    let (now, middle) = (breath(a.ambient.breath), breath(BREATHS / 2));
    let beat_of = |n: u8| n as f32 * if a.set.effects == "calm" { 0.1 } else { 0.2 };
    let (pulse, strongest) = (beat_of(a.ambient.pulse), beat_of(2));
    let sel = th.get(Sel);
    let (w, h) = (s.w, s.h);
    let mut last: Option<((Pen, u32, u32, usize), Pen)> = None;
    for y in 0..h {
        let row = &mut s.cells[y * w..(y + 1) * w];
        let left = s.left.iter().filter(|l| l.y == y).collect::<Vec<_>>();
        let mut x = 0;
        while x < w {
            // A picture, and a run of letters that join, keep one colour over all their cells.
            let pen = row[x].pen;
            let from = x;
            let mut n = 1;
            let mut beat = now;
            match &row[x].glyph {
                Glyph::Pic(p, wide, ..) => {
                    n = (*wide as usize).min(w - x);
                    // The cover hides its ground but for a hair; sending it again for that would be a waste.
                    if matches!(p, Pic::Cover(..)) {
                        beat = middle;
                    }
                }
                Glyph::Joined(_) | Glyph::Tail => {
                    while x + n < w && matches!(row[x + n].glyph, Glyph::Joined(_) | Glyph::Tail) && row[x + n].pen == pen {
                        n += 1;
                    }
                }
                Glyph::Ch(_) => {}
            }
            // The ground itself, a row the selection has just left, or the bar of the selected one.
            let trail = left.iter().find(|l| (l.x..l.x + l.w).contains(&x) && pen.bg == Some(l.bg));
            if let Some(g) = pen.bg.filter(|g| trail.is_some() || pen.bg == sel || grounds.contains(g)) {
                let middle = (x + n / 2).min(w - 1);
                let (moves, stays) = falls(middle, y, w, h, full);
                let edge = if middle.min(w - 1 - middle) < EDGE { pulse } else { 0.0 };
                let k = (((moves * beat).max(stays) + edge) * most * 256.0).round();
                let at = middle * ACROSS / w;
                // The bar of the selected row is made for the brightest light it can meet, so it doesn't change with every beat.
                let out = if x < w - x - n { x } else { x + n - 1 };
                let (moves, stays) = falls(out, y, w, h, full);
                let top = ((moves.max(stays) + if out.min(w - 1 - out) < EDGE { strongest } else { 0.0 }) * most * 256.0).round();
                if k > 0.0 || top > 0.0 {
                    let key = (pen, k as u32, top as u32, at);
                    let mut new = match last {
                        Some((was, new)) if was == key => new,
                        _ => {
                            let light = |c: Rgb| mix(c, across[at], k / 256.0);
                            let bar = |c: Rgb| stand(c, bg, &grounds.map(|g| mix(g, across[at], top / 256.0)));
                            lit(pen, g, match (trail, sel) {
                                // From the bar to the ground, both as they are in this light, so neither end jumps.
                                (Some(l), Some(sel)) => mix(light(l.ground), bar(sel), l.k),
                                (_, Some(sel)) if sel == g => bar(g),
                                _ => light(g),
                            })
                        }
                    };
                    last = Some((key, new));
                    // An empty cell shows no colour of text, so none is sent.
                    if row[from].glyph == Glyph::Ch(' ') {
                        (new.fg, new.bold) = (None, false);
                    }
                    row[x..x + n].iter_mut().for_each(|c| c.pen = new);
                    // The part that isn't played, and the volume that isn't on, have a colour of their own.
                    if let (Glyph::Pic(Pic::Line(_, rest, _) | Pic::Wedge(_, _, _, rest), ..), Some(new)) = (&mut row[from].glyph, new.bg) {
                        *rest = ink(*rest, g, new);
                    }
                }
            }
            x += n;
        }
    }
}

/// The bar of the selected row, moved away from its ground until it stands out from everything around it.
fn stand(bar: Rgb, ground: Rgb, around: &[Rgb]) -> Rgb {
    let end = if contrast(ground, [0; 3]) < contrast(bar, [0; 3]) { [255; 3] } else { [0; 3] };
    (0..=40).map(|i| mix(bar, end, i as f32 / 40.0)).find(|c| around.iter().all(|g| contrast(*c, *g) >= 1.5)).unwrap_or(end)
}

/// The same pen on a lit ground.
fn lit(p: Pen, old: Rgb, new: Rgb) -> Pen {
    let fg = p.fg.map(|f| ink(f, old, new));
    p.on(Some(new)).fg(fg)
}

/// A colour that was seen on the old ground, for the new one: as easy to see as before, or at least 4.5 where it was more.
fn ink(f: Rgb, old: Rgb, new: Rgb) -> Rgb {
    let was = contrast(f, old);
    // Text that is just fading in is all but its ground, and goes with it.
    let with = ((3.0 - was) / 2.0).clamp(0.0, 1.0);
    let f: Rgb = std::array::from_fn(|i| (f[i] as f32 + (new[i] as f32 - old[i] as f32) * with).round().clamp(0.0, 255.0) as u8);
    let end = if contrast([255; 3], new) > contrast([0; 3], new) { [255; 3] } else { [0; 3] };
    (0..=16).map(|i| mix(f, end, i as f32 / 16.0)).find(|c| contrast(*c, new) >= was.min(4.5)).unwrap_or(end)
}

#[cfg(test)]
#[path = "ambient_tests.rs"]
mod tests;
