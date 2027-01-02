//! Turns the app's state into a screen of cells. Widths are fixed by the window, never by a label, so nothing shifts.
use crate::spatial::{KINDS, Kind, Motion, SPOTS, places};
use super::app::{MAP, PAGES, SurRow, Act, App, EqRow, From, Key, Mode, Page, Ready, Row, SetRow, Target, Typing};
use crate::explore::Item;
use crate::lyrics::Lyrics;
use crate::save::State;
use super::paint::{Left, Screen, cut, width};
use super::pic::{Icon, Pic};
use super::theme::{Color, HUES, Pen, Role::*, Theme};
use super::vis::{self, Scene};
use crate::dsp::{BandWidth, MAX_VOLUME};
use crate::energy;
use crate::model::{Service, Track, clock};
use crate::queue::Repeat;

mod buds;
mod focus;
mod podcast;
mod tube;
mod follow;

const TAB: [super::theme::Role; 3] = [H4, H2, H6];
const HZ: [&str; 10] = ["31 Hz", "62 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz", "16 kHz"];

/// Cells for the buttons, the time, shuffle and repeat in the middle of the player.
const MID: usize = 32;

struct Draw<'a> {
    a: &'a App,
    s: Screen,
    th: Theme,
}

pub fn draw(a: &App, pics: bool) -> Screen {
    let th = a.colours();
    let s = Screen::new(a.w, a.h, th.pen(Fg), pics && !th.own);
    let mut d = Draw { a, s, th };
    if a.small() { d.tiny() } else { d.all() }
    super::ambient::shine(a, &mut d.s, &d.th);
    d.s
}

impl Draw<'_> {
    fn tiny(&mut self) {
        let a = self.a;
        let p = self.th.pen(Fg);
        let w = a.w.saturating_sub(1);
        let now = a.now().map_or(String::new(), |t| format!("{}  {} / {}", if a.paused { "paused" } else { "playing" }, clock(a.at as u32), clock(t.secs)));
        let lines = ["Make this window larger (64 by 18 or more).".to_string(), a.now().map_or(String::new(), |t| t.title.to_string()), now, "space, n, p, m and q still work.".into()];
        for (i, l) in lines.iter().enumerate() {
            self.s.text(1, i, w, l, p);
        }
    }

    /// An icon two cells wide, or a word where pictures can't be shown.
    fn icon(&mut self, x: usize, y: usize, i: Icon, word: &str, pen: Pen) -> usize {
        if self.s.pics {
            self.s.pic(x, y, 2, 1, Pic::Icon(i), pen);
            2
        } else {
            self.s.text(x, y, word.len(), word, pen)
        }
    }

    fn logo(&mut self, x: usize, y: usize, s: Service, bg: Color) {
        if self.s.pics {
            self.s.pic(x, y, 2, 1, Pic::Logo(s), self.th.pen(Fg).on(bg));
        } else {
            let (t, r) = match s {
                Service::Spotify => ("SP", H3),
                Service::YouTube => ("YT", H1),
                Service::Local => ("PC", H5),
                Service::Apple => ("AM", H2),
                Service::Podcast => ("PO", H4),
            };
            self.s.text(x, y, 2, t, self.th.pen(r).on(bg).bold());
        }
    }

    fn all(&mut self) {
        let a = self.a;
        self.top_line();
        let slots = a.slots();
        self.rule(1, &slots);
        let (top, body) = (2, a.body());
        if a.wide {
            self.wide(top, body);
        } else {
            let mut x = 0;
            for (i, &(p, w)) in slots.iter().enumerate() {
                let bg = self.th.get(if p == 1 { Bg } else { Pane });
                for y in top..top + body {
                    self.s.fill(x, y, w, ' ', self.th.pen(Fg).on(bg));
                }
                let mut y = top;
                let mut left = body;
                if p == 2 && a.stage_rows() > 0 {
                    self.stage(x, y, w, a.stage_rows(), bg);
                    y += a.stage_rows();
                    left -= a.stage_rows();
                }
                self.pane_title(p, x, y, w, &slots, bg);
                self.pane(p, x, y + 1, w, left - 1, bg);
                if p == 1 {
                    for r in 0..body {
                        // All rows together and quickly, already half there: a page must never be waited for.
                        self.s.fade(x, top + r, w, 0.5 + 0.5 * a.ease(a.view, 120.0));
                    }
                }
                x += w;
                if i + 1 < slots.len() {
                    let c = if self.th.quiet { ' ' } else { '│' };
                    (top..top + body).for_each(|y| self.s.fill(x, y, 1, c, self.th.pen(Line)));
                    x += 1;
                }
            }
        }
        self.player();
        self.bottom();
        self.carried();
    }

    fn top_line(&mut self) {
        let a = self.a;
        let (w, th) = (a.w, self.th.clone());
        let mut x = 1;
        if w >= 84 {
            if self.s.pics {
                self.s.pic(x, 0, 2, 1, Pic::Mark, th.pen(Fg).on(th.get(Bg)));
                x += 3;
            }
            self.s.text(x, 0, 5, "Termi", th.pen(Fg).bold());
            self.s.text(x + 5, 0, 4, "Play", th.pen(Accent).bold());
            x += 12;
        }
        let tools: &[(&str, char, usize)] = if w >= 132 { &[("Equalizer", 'E', 1), ("Surround", 'S', 4), ("Visualizer", 'v', 2), ("Themes", 't', 5), ("Accounts", 'i', 3)] } else if w >= 84 { &[("Themes", 't', 5), ("Accounts", 'i', 3)] } else { &[] };
        let mut at = w - tools.iter().map(|t| t.0.len() + 5).sum::<usize>();
        let box_w = at - x - 1 - (tools.is_empty() as usize);
        for &(name, k, hue) in tools {
            let act = Act::Key(Key::Char(k));
            self.s.text(at + 1, 0, 1, &k.to_string(), th.pen(HUES[hue]).bold());
            self.s.text(at + 3, 0, name.len(), name, th.pen(Fg));
            self.s.hit(at, 0, name.len() + 4, act);
            at += name.len() + 5;
        }
        // The search box.
        let typing = a.typing != Typing::No;
        let ground = th.get(if typing { Sel } else { Pane });
        let pen = th.pen(if typing { SelFg } else { Fg }).on(ground);
        let dim = if typing { pen } else { th.pen(Dim).on(ground) };
        self.s.fill(x, 0, box_w, ' ', pen);
        self.s.hit(x, 0, box_w, Act::Search);
        let from = x + 1 + self.icon(x + 1, 0, Icon::Search, "find", if typing { pen } else { th.pen(H2).on(ground) }) + 1;
        let mut room = (x + box_w).saturating_sub(from + 1);
        // Stays as long as others can come in, whatever else is on the screen.
        if let Some(sign) = a.room_sign() {
            let at = self.s.right(x + box_w - 1, 0, sign, pen.bold());
            self.s.hit(at, 0, sign.len(), Act::Key(Key::Char('C')));
            room = at.saturating_sub(from + 1);
        }
        // A secret is only shown as dots.
        let hidden = "•".repeat(if a.hides() { a.path.chars().count() } else { 0 });
        let text = match a.typing {
            Typing::Line(_) if a.hides() => &hidden,
            Typing::Line(_) => &a.path,
            _ => &a.text,
        };
        let shown = a.typing != Typing::No || (a.mode == Mode::Search && !text.is_empty());
        if shown {
            // The end of a long text matters most while typing.
            let mut t = text.as_str();
            while width(t) + 2 > room {
                let mut c = t.chars();
                c.next();
                t = c.as_str();
            }
            let fresh = a.fresh && typing && !t.is_empty();
            let n = self.s.text(from, 0, room, t, if fresh { th.chip(Accent) } else { pen.bold() });
            if typing && !fresh {
                self.s.fill(from + n, 0, 1, '▏', pen);
            }
            if text.is_empty() {
                self.s.text(from + 2, 0, room - 2, if let Typing::Line(k) = a.typing { k.hint() } else { "Song, artist or playlist link" }, pen);
            }
        } else {
            self.s.text(from, 0, room, if w >= 100 { "Search songs and artists, or paste a link" } else { "Search" }, dim);
        }
    }

    /// The line above the panes lights up over the active one, from its middle outwards.
    fn rule(&mut self, y: usize, slots: &[(usize, usize)]) {
        self.s.fill(0, y, self.a.w, '─', self.th.pen(Line));
        let mut x = 0;
        for &(p, w) in slots {
            if p == self.a.focus && !self.a.wide {
                let on = (w as f32 * self.a.ease(self.a.line_at, 300.0)).round() as usize;
                self.s.fill(x + (w - on) / 2, y, on, '─', self.th.pen(TAB[p]).bold());
            }
            x += w + 1;
        }
        // The sides fold away and open here, always at the same place.
        if self.a.w < 84 || self.a.wide {
            return;
        }
        for p in [0, 2] {
            let shut = self.a.set.folded[p / 2];
            let name = if shut { ["Queue", "", "Lyrics"][p] } else { "" };
            let pen = self.th.pen(if shut { TAB[p] } else { Dim });
            let (icon, word) = if (p == 0) == shut { (Icon::Right, ">") } else { (Icon::Left, "<") };
            let n = 4 + if shut { name.len() + 1 } else { 0 };
            let x = if p == 0 { 0 } else { self.a.w - n };
            self.s.clear(x, y, n);
            self.icon(if p == 0 { 1 } else { self.a.w - 3 }, y, icon, word, pen.bold());
            self.s.text(if p == 0 { 4 } else { x + 1 }, y, name.len(), name, pen);
            self.s.hit(x, y, n, Act::Key(Key::Char(if p == 0 { '{' } else { '}' })));
        }
    }

    fn name_of(&self, p: usize) -> String {
        match (p, self.a.mode) {
            (0, _) => "Up next".into(),
            (2, _) => "Lyrics".into(),
            (_, Mode::Page(p)) => PAGES[p as usize].1.into(),
            (_, Mode::Search) => "Results".into(),
            _ => self.a.list.name.clone(),
        }
    }

    fn pane_title(&mut self, p: usize, x: usize, y: usize, w: usize, slots: &[(usize, usize)], bg: Color) {
        let a = self.a;
        let th = self.th.clone();
        let over = match a.mode {
            Mode::Help => "Keys and mouse",
            Mode::Themes => "Themes",
            Mode::Accounts => "Accounts",
            Mode::Equalizer => "Equalizer",
            Mode::Surround => "Surround sound",
            Mode::Hearing => "Hearing profile",
            Mode::AddTo => "Add to a playlist",
            Mode::Reuse => "Copy a playlist",
            Mode::Manage => "This playlist",
            Mode::Link(_) => "Link an account",
            Mode::Together => "Listen together",
            Mode::Broken => "Songs that no longer play",
            Mode::Best => "Best version",
            Mode::Practice => "Practice",
            Mode::Visualizers => "Visualizers",
            Mode::Lyrics if a.set.karaoke.on => "Karaoke",
            Mode::Lyrics => "Lyrics",
            Mode::Focus => "Focus",
            Mode::Describe => "Describe it",
            Mode::Artists => "Artists you follow",
            Mode::Which => "Which artist",
            Mode::Offline => "Offline",
            Mode::OfflineTitles => "Titles",
            Mode::Scrobble => "Send what you play",
            Mode::Smart(_) => "Smart playlist",
            Mode::Buds => "Headphones and speakers",
            _ => "",
        };
        // The pages side by side, where there is room for their names.
        if let (1, Mode::Page(open), true) = (p, a.mode, a.w >= 84) {
            // In less room the services show their logos, and then the longest names get shorter.
            let wide = |name: &str, short: &str, k: usize| 2 + if k == 2 || (k == 1 && short.len() == 2) { short.len() } else { name.len() };
            let k = (0..2).find(|k| PAGES.iter().map(|q| wide(q.1, q.2, *k)).sum::<usize>() + 1 < w).unwrap_or(2);
            let mut at = x + 1;
            for (q, name, short) in PAGES {
                let t = format!(" {} ", if wide(name, short, k) == short.len() + 2 { short } else { name });
                let on = q == open;
                let pen = if !on { th.pen(Dim).on(bg) } else if a.focus != 1 { th.pen(H2).on(bg).bold() } else if th.quiet { th.pen(Accent).on(bg).bold() } else { th.chip(H2) };
                let room = (x + w).saturating_sub(at);
                let n = self.s.text(at, y, room, if t.len() > room { t.trim_end() } else { &t }, pen);
                if let (true, Some(s), true) = (k > 0, q.service(), self.s.pics) {
                    self.s.pic(at + 1, y, 2, 1, Pic::Logo(s), pen);
                }
                self.s.hit(at, y, n, Act::Page(q));
                at += n;
            }
            return;
        }
        let close = p == 1 && (!over.is_empty() || matches!(a.mode, Mode::Search | Mode::List));
        if close {
            let e = x + w - 1;
            let s = self.s.right(e, y, if a.mode == Mode::List { "back" } else { "close" }, th.pen(Dim).on(bg));
            let s = self.s.right(s - 1, y, "esc", th.pen(Accent).on(bg).bold());
            self.s.hit(s - 1, y, e - s + 1, Act::Key(Key::Esc));
        }
        if p == 1 && a.mode == Mode::List && a.w >= 84 {
            let n = a.list.tracks.len();
            let s = self.s.right(x + w - 12, y, &format!("{n} song{}", if n == 1 { "" } else { "s" }), th.pen(Dim).on(bg));
            if let Some(t) = a.offline_title(w) {
                let from = self.s.right(s - 2, y, &t, th.pen(Accent).on(bg));
                self.s.hit(from, y, width(&t), Act::Offline);
            }
        }
        if p == 1 && !over.is_empty() {
            let t = if th.quiet { over.to_string() } else { format!(" {over} ") };
            self.s.text(x + 1, y, w - 14, &t, if th.quiet { th.chip(H2).on(bg) } else { th.chip(H2) });
            return;
        }
        // Where panes share a place, their names sit side by side.
        let tabs: &[usize] = match slots.len() {
            _ if a.w >= 120 => &[0, 1, 2][p..=p],
            1 if a.w >= 84 => &[1],
            2 if p == 1 => &[1],
            2 => &[0, 2],
            _ => &[0, 1, 2],
        };
        let mut at = x + 1;
        for &t in tabs {
            let room = if tabs.len() == 1 { w - if p == 1 { 26 + a.offline_title(w).map_or(0, |t| width(&t)) } else { 2 } } else if t == 1 { 18 } else { 11 };
            let label = format!(" {} {} ", t + 1, cut(&self.name_of(t), room - 4));
            let pen = if t == a.focus { th.chip(TAB[t]) } else { th.pen(TAB[t]).bold().on(bg) };
            let n = self.s.text(at, y, room, &label, if th.quiet { pen.on(bg).fg(th.get(if t == a.focus { Accent } else { Dim })) } else { pen });
            self.s.hit(at, y, n, Act::Focus(t));
            at += n + 1;
        }
    }

    fn stage(&mut self, x: usize, y: usize, w: usize, h: usize, bg: Color) {
        let a = self.a;
        let th = self.th.clone();
        if a.set.effects == "off" {
            self.s.text(x + 1, y + 1, w - 2, "Effects are off. Press e for the visualizer.", th.pen(Dim).on(bg));
            return;
        }
        let name = vis::NAMES[a.vis].0;
        self.s.text(x + 1, y, 12, name, th.pen(H3).on(bg).bold());
        self.s.text(x + 12, y, 6, &format!("{:>2}/{}", a.vis + 1, vis::NAMES.len()), th.pen(Dim).on(bg));
        self.s.hit(x, y, 18, Act::Key(Key::Char('v')));
        let e = self.s.right(x + w - 1, y, "full screen", th.pen(Dim).on(bg));
        self.s.text(e - 2, y, 1, "z", th.pen(Accent).on(bg).bold());
        self.s.hit(e - 3, y, 14, Act::Key(Key::Char('z')));
        self.scene(x, y + 1, w, h - 2, bg);
        for r in 1..h - 1 {
            self.s.fade(x, y + r, w, a.ease(a.vis_at, 350.0));
            self.s.hit(x, y + r, w, Act::Key(Key::Char('z')));
        }
    }

    fn scene(&mut self, x: usize, y: usize, w: usize, h: usize, bg: Color) {
        let a = self.a;
        let now = a.now();
        let hits: Vec<(u8, f32, f32)> = a.hits.iter().map(|h| (h.0, (a.vt - h.1) as f32, h.2)).collect();
        let scene = Scene {
            parts: a.parts,
            hits: &hits,
            wave: &a.wave,
            travel: (a.travel % 42e5) as f32,
            t: (a.vt % 36e5) as f32,
            band: &a.band,
            peak: &a.peak,
            vu: a.vu,
            past: &a.past,
            title: now.map_or("TermiPlay", |t| &t.title),
            artist: now.map_or("", |t| &t.artist),
            done: now.filter(|t| t.secs > 0).map_or(0.0, |t| (a.shown / t.secs as f64).clamp(0.0, 1.0) as f32),
        };
        vis::draw(a.vis, &mut self.s, x, y, w, h, &self.th, bg, &scene);
    }

    fn wide(&mut self, top: usize, h: usize) {
        let a = self.a;
        let th = self.th.clone();
        self.s.text(1, top, 20, vis::NAMES[a.vis].0, th.pen(H3).bold());
        let e = self.s.right(a.w - 1, top, "close", th.pen(Dim));
        self.s.right(e - 1, top, "esc", th.pen(Accent).bold());
        self.s.hit(e - 5, top, 11, Act::Key(Key::Esc));
        self.scene(0, top + 1, a.w, h - 1, th.get(Bg));
        for y in top + 1..top + h {
            self.s.fade(0, y, a.w, (0.5 + 0.5 * a.ease(a.view, 120.0)).min(a.ease(a.vis_at, 350.0)));
            self.s.hit(0, y, a.w, Act::Key(Key::Char('V')));
        }
    }

    // ---- rows ----

    fn pane(&mut self, p: usize, x: usize, y: usize, w: usize, h: usize, bg: Color) {
        let a = self.a;
        if p == 2 || (p == 1 && a.mode == Mode::Lyrics) {
            return self.lyrics(p, x, y, w, h, bg);
        }
        let rows = a.rows(p);
        let (at, total) = a.offsets(&rows);
        let v = h - 2;
        let off = (a.glide[p].round().max(0.0) as usize).min(total.saturating_sub(v));
        let dim = self.th.pen(Dim).on(bg);
        let songs = |f: &dyn Fn(usize) -> bool| {
            let n = (0..rows.len()).filter(|&i| rows[i].can() && f(at[i])).count();
            if n == 0 && !rows.iter().any(Row::can) { (0..rows.len()).filter(|&i| f(at[i])).count() } else { n }
        };
        for (line, n, word) in [(y, songs(&|l| l < off), "above"), (y + h - 1, songs(&|l| l >= off + v), "below")] {
            if n > 0 {
                self.s.text(x + 4, line, w - 5, &format!("{n} more {word}"), dim);
            }
        }
        for (i, r) in rows.iter().enumerate() {
            let Some(l) = at[i].checked_sub(off).filter(|l| *l < v) else {
                // The empty line under a song that has scrolled out still belongs to it.
                if at[i] + 1 == off {
                    self.tube_below(r, x, y + 1, w, bg);
                    self.pod_below(r, x, y + 1, w, bg);
                }
                continue;
            };
            let line = y + 1 + l;
            if r.can() {
                let tall = at.get(i + 1).copied().unwrap_or(total) - at[i];
                (0..tall.min(v - l)).for_each(|k| self.s.hit(x, line + k, w, Act::Pick(p, i)));
            }
            self.row(p, i, r, x, line, w, bg);
        }
        // Where the held song would go.
        if let (0, Some(Target::Queue(n))) = (p, a.carry.as_ref().and_then(|c| c.over)) {
            let first = rows.iter().position(|r| matches!(r, Row::Song(_, From::Added(_))));
            let l = first.map_or(1, |f| at.get(f + n).copied().unwrap_or(total));
            if let Some(l) = l.checked_sub(off).filter(|l| *l < v) {
                self.s.clear(x + 1, y + 1 + l, w - 2);
                self.s.fill(x + 1, y + 1 + l, w - 2, '━', self.th.pen(Accent).on(bg).bold());
            }
        }
    }

    /// The words of the song, with the line that is sung now lit.
    fn lyrics(&mut self, p: usize, x: usize, y: usize, w: usize, h: usize, bg: Color) {
        let a = self.a;
        let th = self.th.clone();
        let dim = th.pen(Dim).on(bg);
        let say = match (&a.lyrics, a.now()) {
            _ if !a.set.lyrics => "Lyrics are off. They are turned on in Settings.",
            (_, None) => "The words of the song show up here.",
            (_, Some(t)) if t.service == Service::Podcast => "An episode has no lyrics.",
            (None, _) if !a.means_to_play() => "The words show up when the song plays.",
            (None, _) => "Looking for the lyrics...",
            (Some(Lyrics::Instrumental), _) => "This song has no words.",
            (Some(Lyrics::None), _) if a.no_answer => "The lyrics couldn't be fetched.",
            (Some(Lyrics::None), _) => "No lyrics were found for this song.",
            _ => "",
        };
        if !say.is_empty() {
            for (i, l) in super::app::lines(say, w.saturating_sub(5)).iter().enumerate().take(h.saturating_sub(1)) {
                self.s.text(x + 3, y + 1 + i, w - 4, l, dim);
            }
            return;
        }
        let rows = a.lyric_rows(p);
        let (v, lit) = (h.saturating_sub(2), a.lit());
        let off = (a.glide[p].round().max(0.0) as usize).min(rows.len().saturating_sub(v));
        for (k, (i, t)) in rows.iter().enumerate().skip(off).take(v) {
            let pen = match lit {
                Some(l) if l == *i => th.pen(Accent).on(bg).bold(),
                Some(l) if *i < l => dim,
                _ => th.mix(Dim, Fg, 0.6).on(bg),
            };
            let line = y + 1 + k - off;
            self.s.text(x + 3, line, w.saturating_sub(4), t, pen);
            if lit.is_some() || matches!(a.lyrics, Some(Lyrics::Timed(_))) {
                self.s.hit(x, line, w, Act::Line(*i));
            }
        }
    }

    /// The song that the mouse holds, beside the pointer.
    fn carried(&mut self) {
        let a = self.a;
        let Some(c) = a.carry.as_ref().filter(|c| c.moved) else { return };
        let pen = self.th.chip(if c.over.is_some() { Accent } else { Dim });
        let t = format!(" {} ", cut(&c.track.title, 26));
        let n = width(&t);
        let x = (c.x + 2).min(a.w.saturating_sub(n + 1));
        let y = c.y.min(a.h - 1);
        self.s.clear(x, y, n);
        self.s.text(x, y, n, &t, pen);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, p: usize, i: usize, r: &Row, x: usize, y: usize, w: usize, bg: Color) {
        let a = self.a;
        let th = self.th.clone();
        let sel = r.can() && a.focus == p && a.sel[p] == i && (a.typing == Typing::No || p == 1);
        let trail = a.trails.iter().rev().find(|t| t.0 == p && t.1 == i).filter(|_| !sel && a.set.effects != "off").map(|t| 1.0 - a.ease(t.2, 280.0)).unwrap_or(0.0);
        // Close rows are told apart by a faint tint on every other one, not by empty lines.
        let tint = matches!(r, Row::Song(..)) && !a.set.roomy && i % 2 == 1;
        let ground = bg;
        let bg = if tint { super::theme::blend(bg, th.get(Fg), 0.05) } else { bg };
        let under = bg;
        let bg = if sel { th.get(Sel) } else if trail > 0.0 { super::theme::blend(bg, th.get(Sel), trail) } else { bg };
        let ink = |role| if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(role).on(bg) };
        // The map is tall, so a bar over its first line would look broken. Its rings show the choice.
        let map = matches!(r, Row::Sur(SurRow::Map));
        let bg = if map { ground } else { bg };
        let ink = |role| if sel && !map { ink(role) } else { th.pen(role).on(bg) };
        if let (true, Some(bg), Some(ground)) = (!map && trail > 0.0, bg, under) {
            self.s.left.push(Left { x, y, w, bg, ground, k: trail });
        }
        if !map && (sel || tint || trail > 0.0) {
            self.s.fill(x, y, w, ' ', ink(Fg));
        }
        // A playlist on the left has its own play sign, always there for the mouse.
        let plays = p == 0 && matches!(r, Row::Shelf(_));
        if plays {
            self.icon(x + 4, y, Icon::Play, "\u{25b6}", ink(if sel { Fg } else { Dim }));
            self.s.hit(x + 3, y, 4, Act::Start(p, i));
        } else if sel {
            if self.s.pics && !matches!(r, Row::Fold(_)) {
                self.s.pic(x + 1, y, 2, 1, Pic::Icon(Icon::Play), ink(Fg));
            }
            self.s.hit(x, y, 4, Act::Start(p, i));
        }
        // On the left, playlists stand a step in under their group.
        let from = x + if p == 0 && matches!(r, Row::Shelf(_) | Row::Do(super::app::Job::NewList | super::app::Job::SignIn(_), ..)) { 7 } else { 4 };
        let end = x + w - 1;
        let room = end.saturating_sub(from);
        match r {
            Row::Blank => {}
            Row::Head(t, n) => {
                self.s.text(x + 1, y, w - 2, t, th.pen(if th.quiet { Dim } else { TAB[p] }).on(bg).bold());
                if n == "tools" {
                    let s = self.s.right(end, y, "clear", th.pen(Accent).on(bg));
                    self.s.hit(s, y, 5, Act::Key(Key::Char('c')));
                    let (d, u) = if self.s.pics { (s - 4, s - 7) } else { (s - 6, s - 9) };
                    self.icon(d, y, Icon::Down, "down", th.pen(Accent).on(bg));
                    self.icon(u, y, Icon::Up, "up", th.pen(Accent).on(bg));
                    self.s.hit(d, y, s - d - 1, Act::Move(1));
                    self.s.hit(u, y, d - u - 1, Act::Move(-1));
                } else if n == "refresh" {
                    let s = self.s.right(end, y, n, th.pen(Accent).on(bg));
                    let s = self.s.right(s - 1, y, "R", th.pen(Accent).on(bg).bold());
                    self.s.hit(s, y, end - s, Act::Key(Key::Char('R')));
                } else {
                    self.s.right(end, y, n, th.pen(Dim).on(bg));
                }
            }
            Row::Service(s, t) => {
                self.logo(x + 1, y, *s, bg);
                self.s.text(x + 4, y, room, t, th.pen(Fg).on(bg).bold());
            }
            Row::Account(s, name, state) => {
                match s {
                    Some(s) => self.logo(x + 1, y, *s, bg),
                    None if self.s.pics => self.s.pic(x + 1, y, 2, 1, Pic::AppleMusic, th.pen(Fg).on(bg)),
                    None => {}
                }
                self.s.text(from, y, 14, name, th.pen(Fg).on(bg).bold());
                self.s.text(from + 14, y, room.saturating_sub(14), state, th.pen(Dim).on(bg));
            }
            Row::Note(t) => {
                self.s.text(from, y, room, t.trim_start(), th.pen(Dim).on(bg));
            }
            Row::Warn(t) => {
                self.s.text(from, y, room, t.trim_start(), th.pen(Warn).on(bg));
            }
            Row::Keys(k) => {
                let col = if k[1].1.is_empty() && k[1].0.is_empty() && w < 96 { w - 2 } else { (w - 2) / 2 };
                for (n, (key, what)) in k.iter().enumerate() {
                    let at = x + 2 + n * col;
                    if what.is_empty() {
                        self.s.text(at, y, col, key, th.pen(H2).on(bg).bold());
                    } else {
                        self.s.text(at, y, 15, key, th.pen(Accent).on(bg));
                        self.s.text(at + 16, y, col.saturating_sub(18), what, th.pen(Fg).on(bg));
                    }
                }
            }
            Row::Shelf(n) => {
                let f = &a.shelves[*n];
                let playing = a.queue.context.as_ref().is_some_and(|c| c.list.from == f.id.key());
                let open = a.carry.as_ref().is_some_and(|c| matches!((c.over, &f.id), (Some(Target::Own(id)), super::app::ListId::Own(own)) if id == *own)) || playing;
                let mark = a.offline_mark(&f.id);
                if let Some(m) = &mark {
                    self.s.right(end - 3, y, m, ink(Dim));
                }
                self.s.text(from, y, room.saturating_sub(mark.map_or(if p == 1 && matches!(f.id, super::app::ListId::Smart(_)) { 7 } else { 3 }, |m| width(&m) + 4)), &f.name, if open && !sel { ink(Fg).bold() } else { ink(if open { Fg } else { Dim }) });
                if playing {
                    self.icon(end - 2, y, Icon::Note, "on", ink(H3));
                } else if p == 1 && matches!(f.id, super::app::ListId::Smart(_)) {
                    self.s.right(end, y, "smart", ink(Dim));
                }
            }
            Row::Fold(g) => {
                let open = !a.is_closed(*g);
                if self.s.pics {
                    self.s.pic(x + 1, y, 2, 1, Pic::Icon(if open { Icon::Down } else { Icon::Right }), ink(Accent));
                } else {
                    self.s.text(x + 1, y, 1, if open { "▾" } else { "▸" }, ink(Accent));
                }
                let name = match [None, Some(Service::Spotify), Some(Service::YouTube), Some(Service::Apple)][*g] {
                    Some(s) => {
                        self.logo(from, y, s, bg);
                        s.name()
                    }
                    None => {
                        self.icon(from, y, Icon::Note, "", ink(Accent));
                        "On this PC"
                    }
                };
                self.s.text(from + 3, y, room.saturating_sub(8), name, ink(Fg).bold());
                let n = a.group(*g).count();
                if n > 0 {
                    self.s.right(end, y, &n.to_string(), ink(Dim));
                }
            }
            Row::Do(_, t, s) => {
                let mut at = from;
                if let Some(s) = s {
                    self.logo(at, y, *s, bg);
                    at += 4;
                }
                self.s.text(at, y, end.saturating_sub(at), t, ink(Accent));
            }
            Row::Theme(n) => {
                let t = &a.look(*n);
                self.s.text(from, y, 18, t.name, ink(Fg));
                let dots = if w >= 60 { 14 } else { 0 };
                self.s.text(from + 19, y, room.saturating_sub(20 + dots), t.note, ink(Dim));
                if let Some(h) = t.hues().filter(|_| dots > 0) {
                    h.iter().enumerate().for_each(|(k, c)| self.s.fill(end - 12 + k * 2, y, 2, '█', th.pen(Fg).on(bg).fg(*c)));
                }
            }
            Row::Vis(n) => {
                let (name, about) = vis::NAMES[*n];
                self.s.text(from, y, 15, name, ink(Fg));
                self.s.text(from + 16, y, room.saturating_sub(16), about, ink(Dim));
            }
            Row::Logo => {
                let tall = a.height(r) >= 4;
                let (mark, rows) = if tall { (6, 3) } else { (2, 1) };
                let (left, line) = (x + 4, if tall { y + 1 } else { y });
                let mut at = left;
                if self.s.pics {
                    self.s.pic(left, y, mark, rows, Pic::Mark, th.pen(Fg).on(bg));
                    at += mark + 2;
                }
                self.s.text(at, line, 5, "Termi", th.pen(Fg).on(bg).bold());
                self.s.text(at + 5, line, 4, "Play", th.pen(Accent).on(bg).bold());
                if tall {
                    self.s.text(at, line + 1, (x + w).saturating_sub(at + 1), "Spotify, YouTube and your own music", th.pen(Dim).on(bg));
                }
            }
            Row::Find => {
                let n = room.min(60);
                let ground = if sel { bg } else { th.get(Sel) };
                let pen = if sel { ink(Fg) } else { th.pen(SelFg).on(ground) };
                self.s.fill(from, y, n, ' ', pen);
                let k = self.icon(from + 1, y, Icon::Search, "find", pen);
                self.s.text(from + k + 2, y, n.saturating_sub(k + 3), if n >= 48 { "Search songs and artists, or paste a link" } else { "Search, or paste a link" }, pen);
            }
            Row::Open(s, n) => {
                if let Some(Item::List { name, by, .. }) = a.front().get(*s).and_then(|f| f.items.get(*n)) {
                    self.icon(from, y, Icon::Note, "all", ink(H4));
                    let (tw, all) = ((room.saturating_sub(4) * 6 / 10).min(54), room.saturating_sub(4));
                    self.s.text(from + 4, y, tw.saturating_sub(2), name, ink(Fg));
                    self.s.text(from + 4 + tw, y, all.saturating_sub(tw).min(34), by, ink(Dim));
                }
            }
            Row::Set(e) => {
                let (name, value, about) = a.setting(*e);
                self.s.text(from, y, 14, name, ink(Fg));
                // A rule can be taken out with the mouse.
                let room = if matches!(e, SetRow::Smart(r) if r.rule().is_some()) {
                    let n = if self.s.pics { 2 } else { 3 };
                    self.icon(end - n, y, Icon::Cross, "cut", ink(Dim));
                    self.s.hit(end - n - 1, y, n + 1, Act::Button(p, i));
                    room.saturating_sub(5)
                } else { room };
                let at = from + 16;
                // Words take more room than pictures, and here one more stands at the end.
                let wide = if matches!(e, SetRow::Smart(_)) && !self.s.pics { 13 } else { 15 };
                if App::steps(*e) {
                    let n = if self.s.pics { 2 } else { 4 };
                    self.icon(at, y, Icon::Left, "less", ink(Accent));
                    self.s.hit(at, y, n, Act::Step(i, -1));
                    let on = value != "off";
                    self.s.text(at + n + 1, y, wide - 2, &value, if sel { ink(Fg) } else { th.pen(if on { H3 } else { Dim }).on(bg).bold() });
                    self.icon(at + n + wide, y, Icon::Right, "more", ink(Accent));
                    self.s.hit(at + n + wide, y, n, Act::Step(i, 1));
                    let left = room.saturating_sub(2 * n + 33);
                    if width(about) <= left {
                        self.s.text(at + 2 * n + 17, y, left, about, ink(Dim));
                    }
                } else {
                    // The end of a path says more than its beginning.
                    let room = room.saturating_sub(16);
                    let skip = value.chars().count().saturating_sub(room);
                    let end: String = if *e == SetRow::Dir { value.chars().skip(skip).collect() } else { value };
                    self.s.text(at, y, room, &end, ink(Accent));
                }
            }
            Row::Save(n) => {
                let Some(q) = a.items.get(*n) else { return };
                let (state, tone) = match &q.state {
                    State::Waiting => ("waiting".to_string(), Dim),
                    State::Running { done, all } if *all > 0 => (format!("{}%", done.saturating_mul(100) / all), H2),
                    State::Running { .. } => ("starting".into(), H2),
                    State::Done(_) => ("saved".into(), H3),
                    State::Here(_) => ("was there".into(), Dim),
                    State::Failed(_) => ("failed".into(), Warn),
                    State::Stopped => ("stopped".into(), Dim),
                };
                self.icon(from, y, Icon::Cross, "cut", ink(Dim));
                self.s.hit(from, y, 3, Act::Button(p, i));
                let bar = if room >= 60 { 16 } else { 0 };
                self.s.text(from + 4, y, room.saturating_sub(16 + bar), &q.track.title, ink(Fg));
                if let (State::Running { done, all: all @ 1.. }, true) = (&q.state, bar > 0) {
                    let full = (*done as f64 / *all as f64 * 14.0).round() as usize;
                    self.s.fill(end - 25, y, 14, '─', th.pen(Track).on(bg));
                    self.s.fill(end - 25, y, full.min(14), '━', ink(H2));
                }
                self.s.right(end, y, &state, ink(tone));
            }
            Row::Eq(e) => self.eq_row(*e, i, from, y, room, bg, sel),
            Row::Sur(e) => self.surround_row(*e, i, from, y, room, bg, sel),
            Row::Song(t, f @ (From::Episode(_) | From::Going(_))) => self.pod_song(p, i, t, *f, x, y, w, bg, sel),
            Row::Song(t, From::Tube(n)) => self.tube_song(p, i, t, *n, x, y, w, bg, sel),
            Row::Tube(e) => self.tube_row(*e, i, x, y, w, bg, sel),
            Row::Song(t, From::News(n)) => self.follow_song(p, i, t, *n, x, y, w, bg, sel),
            Row::Follow(f) => self.follow_row(*f, p, i, x, y, w, bg, sel),
            Row::Song(t, f) => self.song(p, i, t, *f, x, y, w, bg, sel),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn song(&mut self, p: usize, i: usize, t: &Track, f: From, x: usize, y: usize, w: usize, bg: Color, sel: bool) {
        let a = self.a;
        let th = self.th.clone();
        let here = a.now() == Some(t) && p == 1;
        let gone = a.has_failed(t);
        if here && !sel {
            let pen = th.pen(H3).on(bg).bold();
            if a.sounding() && a.stage_seen() && a.set.effects != "off" {
                for (k, f) in [0.12, 0.5].into_iter().enumerate() {
                    let v = (vis::sample(&a.band, f) * 8.0) as usize;
                    self.s.fill(x + 1 + k, y, 1, ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][v.min(7)], pen);
                }
            } else {
                self.icon(x + 1, y, Icon::Note, "on", pen);
            }
        }
        let quiet = if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(Dim).on(bg) };
        let mut at = x + 4;
        if p == 1 {
            self.icon(at, y, Icon::Plus, "add", quiet);
            self.s.hit(at, y, 3, Act::Button(p, i));
            at += 4;
        }
        // Columns stop growing once titles fit, so the eye never crosses a wide gap. The queue is narrow: every cell counts.
        let (gap, wide) = if p == 1 { (4, 8) } else { (3, 7) };
        self.logo(at, y, t.service, bg);
        at += gap;
        let room = (x + w - 1).saturating_sub(at + wide);
        let (tw, aw) = if room >= 34 { ((room * 6 / 10).min(50), (room - (room * 6 / 10).min(50)).min(34)) } else { (room, 0) };
        let flash = match (f, a.flash) {
            (From::Added(u), Some((v, from))) if u == v && a.set.effects != "off" => 1.0 - a.ease(from, 900.0),
            _ => 0.0,
        };
        let one = |r| if sel { quiet } else { th.pen(r).on(bg) };
        let title = if gone { one(Warn) } else if here { one(H3).bold() } else if flash > 0.0 && !sel { th.mix(Fg, Accent, flash).on(bg) } else { one(Fg) };
        self.s.text(at, y, tw.saturating_sub(if aw > 0 { 2 } else { 0 }), &t.title, title);
        if aw > 0 {
            self.s.text(at + tw, y, aw - 1, &t.artist, if here { one(H3) } else if sel { quiet } else { th.mix(Dim, H4, 0.5).on(bg) });
        }
        let time = if gone { "gone".into() } else if t.secs > 0 { clock(t.secs) } else { String::new() };
        let end = at + tw + aw + wide;
        if sel && matches!(f, From::Added(_)) {
            // The selected song can be taken out with the mouse, where its length was.
            let n = if self.s.pics { 2 } else { 3 };
            self.icon(end - n, y, Icon::Cross, "cut", quiet);
            self.s.hit(end - n - 1, y, n + 1, Act::Button(p, i));
        } else {
            self.s.right(end, y, &time, if gone { title } else { quiet });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eq_row(&mut self, e: EqRow, i: usize, x: usize, y: usize, room: usize, bg: Color, sel: bool) {
        let a = self.a;
        let th = self.th.clone();
        let q = &a.set.equalizer;
        let ink = |r| if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(r).on(bg) };
        let name = match e {
            EqRow::On => "Equalizer",
            EqRow::Preset => "Preset",
            EqRow::Band(b) => HZ[b],
            EqRow::Preamp => "Preamp",
            EqRow::Headroom => "Auto headroom",
            EqRow::BandWidth => "Band width",
            EqRow::Width => "Stereo width",
            EqRow::Balance => "Balance",
            EqRow::Limiter => "Limiter",
        };
        let freq = matches!(e, EqRow::Band(_));
        if freq { self.s.right(x + 7, y, name, ink(Fg)); } else { self.s.text(x, y, 14, name, ink(Fg)); }
        let at = x + 16;
        let note = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
        let about = match e {
            EqRow::Headroom => note(q.headroom, "lowers the level a little so boosts don't distort", "boosts keep their full level"),
            EqRow::Limiter => note(q.limiter, "keeps loud parts clean", "louder, but loud parts break up"),
            _ => "",
        };
        match e {
            EqRow::On | EqRow::Headroom | EqRow::Limiter => {
                let on = match e {
                    EqRow::On => q.on,
                    EqRow::Headroom => q.headroom,
                    _ => q.limiter,
                };
                self.s.text(at, y, 3, if on { "on" } else { "off" }, if sel { ink(Fg) } else if on { th.pen(H3).on(bg).bold() } else { ink(Dim) });
                self.s.text(at + 6, y, room.saturating_sub(23), about, ink(Dim));
                self.s.hit(at - 1, y, 6, Act::Step(i, 1));
            }
            EqRow::Preset | EqRow::BandWidth => {
                let v = if e == EqRow::Preset { q.preset.as_str() } else {
                    match q.bandwidth {
                        BandWidth::Narrow => "Narrow",
                        BandWidth::Normal => "Normal",
                        BandWidth::Wide => "Wide",
                    }
                };
                let n = if self.s.pics { 2 } else { 4 };
                self.icon(at, y, Icon::Left, "less", ink(Accent));
                self.s.hit(at, y, n, Act::Step(i, -1));
                self.s.text(at + n + 1, y, 13, v, ink(Fg).bold());
                self.icon(at + n + 15, y, Icon::Right, "more", ink(Accent));
                self.s.hit(at + n + 15, y, n, Act::Step(i, 1));
            }
            _ => {
                // A line with the normal value in its middle. Click anywhere on it.
                let half = (room.saturating_sub(28) / 2).clamp(5, 24);
                let n = half * 2 + 1;
                let (f, label) = match e {
                    EqRow::Band(b) => (a.eq_shown[b] / 12.0, format!("{:+} dB", q.gain[b] as i32)),
                    EqRow::Preamp => (q.preamp / 12.0, format!("{:+} dB", q.preamp as i32)),
                    EqRow::Width => (q.width as f32 / 100.0 - 1.0, format!("{}%", q.width)),
                    _ => (q.balance as f32 / 100.0, match q.balance {
                        0 => "centre".into(),
                        b if b < 0 => format!("{}% left", -b),
                        b => format!("{b}% right"),
                    }),
                };
                let label = label.replace("+0 dB", "0 dB");
                let knob = (half as f32 + f.clamp(-1.0, 1.0) * half as f32).round() as usize;
                let tone = if !q.on { ink(Dim) } else if let EqRow::Band(b) = e { th.rainbow(b as f32 / 9.0).on(bg).bold() } else { th.pen(Accent).on(bg).bold() };
                let tone = if sel { ink(Fg) } else { tone };
                self.s.fill(at, y, n, '─', if sel { ink(Fg) } else { th.pen(Track).on(bg) });
                self.s.fill(at + half, y, 1, '┼', if sel { ink(Fg) } else { th.pen(Track).on(bg) });
                let (lo, hi) = (knob.min(half), knob.max(half));
                if lo != hi {
                    self.s.fill(at + lo, y, hi - lo + 1, '━', tone);
                }
                self.s.fill(at + knob, y, 1, '┃', tone);
                self.s.hit(at, y, n, Act::Slide(i));
                self.s.right(at + n + 11, y, &label, ink(if q.on { Fg } else { Dim }));
            }
        }
    }

    /// One line of the surround settings, or the map with its lines.
    #[allow(clippy::too_many_arguments)]
    fn surround_row(&mut self, e: SurRow, i: usize, x: usize, y: usize, room: usize, bg: Color, sel: bool) {
        let a = self.a;
        let th = self.th.clone();
        let q = &a.set.surround;
        let ink = |r| if sel { th.pen(SelFg).on(bg).bold() } else { th.pen(r).on(bg) };
        let at = x + 16;
        let choice = |d: &mut Self, name: &str, v: &str| {
            let n = if d.s.pics { 2 } else { 4 };
            d.s.text(x, y, 14, name, ink(Fg));
            d.icon(at, y, Icon::Left, "less", ink(Accent));
            d.s.hit(at, y, n, Act::Step(i, -1));
            d.s.text(at + n + 1, y, 13, v, ink(Fg).bold());
            d.icon(at + n + 15, y, Icon::Right, "more", ink(Accent));
            d.s.hit(at + n + 15, y, n, Act::Step(i, 1));
        };
        let line = |d: &mut Self, name: &str, f: f32, label: String| {
            let n = room.saturating_sub(28).clamp(10, 48);
            d.s.text(x, y, 14, name, ink(Fg));
            d.s.fill(at, y, n, '─', if sel { ink(Fg) } else { th.pen(Track).on(bg) });
            let knob = (f.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
            let tone = if sel { ink(Fg) } else if q.kind == Kind::Off { ink(Dim) } else { th.pen(H5).on(bg).bold() };
            d.s.fill(at, y, knob, '━', tone);
            d.s.fill(at + knob, y, 1, '┃', tone);
            d.s.hit(at, y, n, Act::Slide(i));
            d.s.right(at + n + 11, y, &label, ink(Fg));
        };
        match e {
            SurRow::Kind(k) => {
                let on = q.kind == KINDS[k].0;
                self.s.text(x, y, 12, KINDS[k].1, if on && !sel { th.pen(H3).on(bg).bold() } else { ink(Fg) });
                if on {
                    self.s.text(x + 13, y, 2, "on", if sel { ink(Fg) } else { th.pen(H3).on(bg).bold() });
                }
                self.s.text(at, y, room.saturating_sub(16), KINDS[k].2, ink(Dim));
            }
            SurRow::Map => {
                let bottom = a.player_top();
                let (w, h) = (room.min(64), MAP.min(bottom.saturating_sub(y)));
                let at = places(q, a.room_clock);
                let dots: Vec<(f32, f32, &str, bool, bool)> = (0..SPOTS.len()).map(|n| (at[n].0, at[n].1, SPOTS[n], n == a.spot, q.kind == Kind::Room && q.spots[n].motion != Motion::Still)).collect();
                vis::room(&mut self.s, x, y, w, h, &th, bg, &dots, a.placing, q.kind != Kind::Off);
                for l in 0..h {
                    self.s.hit(x, y + l, w, Act::Map(l as u8, MAP as u8));
                }
            }
            SurRow::Spot => choice(self, "Sound", SPOTS[a.spot]),
            SurRow::Motion => choice(self, "It moves", match q.spots[a.spot].motion {
                Motion::Still => "not at all",
                Motion::Circle => "in a circle",
                Motion::Swing => "left to right",
            }),
            SurRow::Amount => line(self, "Strength", q.amount as f32 / 100.0, format!("{}%", q.amount)),
            SurRow::Turn => line(self, "One circle", (q.turn - 3.0) / 27.0, format!("{} s", q.turn.round() as u32)),
            SurRow::Distance => line(self, "Distance", q.distance as f32 / 100.0, format!("{}%", q.distance)),
            SurRow::Tone => line(self, "Echo tone", q.tone as f32 / 100.0, match q.tone {
                0..40 => "dark".into(),
                40..=60 => "normal".into(),
                _ => "bright".into(),
            }),
            SurRow::Bass => line(self, "Bass centred", q.bass as f32 / 100.0, format!("{}%", q.bass)),
            SurRow::Echo => line(self, "Room echo", q.echo as f32 / 100.0, format!("{}%", q.echo)),
            SurRow::Speakers => {
                self.s.text(x, y, 14, "Listening on", ink(Fg));
                self.s.text(at, y, 11, if q.speakers { "speakers" } else { "headphones" }, ink(Fg).bold());
                self.s.text(at + 12, y, room.saturating_sub(28), if q.speakers { "wider sound without the headphone effects" } else { "the full effect needs headphones" }, ink(Dim));
                self.s.hit(at - 1, y, 12, Act::Step(i, 1));
            }
        }
    }

    // ---- player ----

    /// One block: the line that fills as the song plays, then cover, song and controls side by side.
    fn player(&mut self) {
        let a = self.a;
        let th = self.th.clone();
        let (w, p) = (a.w, a.player_rows());
        let y = a.player_top();
        let secs = a.now().map_or(0, |t| t.secs);
        let f = if secs > 0 { (a.shown / secs as f64).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let full = f * w as f32;
        let whole = full as usize;
        self.s.fill(0, y, w, '─', th.pen(Track));
        let level = |x: usize| if secs > 0 { energy::at(&a.energy, x, w) } else { 0 };
        if self.s.pics && !th.own {
            // Drawn in dots, so the line grows evenly instead of cell by cell.
            let played = (full * a.dots as f32).round() as usize;
            for x in 0..w {
                let n = played.saturating_sub(x * a.dots).min(a.dots);
                let (l, hue) = (level(x), th.rainbow(x as f32 / w as f32));
                let pen = if n > 0 { hue.fg(th.loud(Some(hue.fg), l)) } else { th.pen(Track) };
                self.s.pic(x, y, 1, 1, Pic::Line(n as u8, th.loud(None, l).unwrap_or_default(), l), pen);
            }
        } else {
            // Quiet, middle and loud, in light signs for the rest and heavy ones for what was played.
            let sign = |x: usize, signs: [char; 3]| match level(x) {
                0 => signs[1],
                l => signs[(l as usize - 1) * 3 / energy::LEVELS as usize],
            };
            for x in whole..w {
                self.s.fill(x, y, 1, sign(x, ['╌', '─', '═']), th.pen(Track));
            }
            for x in 0..whole.min(w) {
                self.s.fill(x, y, 1, sign(x, ['╍', '━', '■']), th.rainbow(x as f32 / w as f32).bold());
            }
            if whole < w && full - whole as f32 >= 0.5 {
                self.s.fill(whole, y, 1, '╸', th.rainbow(f).bold());
            }
        }
        a.draw_part(&mut self.s, y, &th);
        self.s.hit(0, y, w, Act::Seek);

        let top = y + 1;
        let (rows, cw) = if p == 5 { (4, 8) } else { (3, 6) };
        let w = if a.trio() { self.zones().0 } else { w };
        let find = Act::Key(Key::Char('w'));
        let seen = a.trio() || self.controls(cw + 4, top + if p == 5 { 3 } else { 2 }, secs);
        // Without the place of surround, karaoke stands at the end of the artist's line.
        let sings = a.set.karaoke.on && !seen;
        match a.now() {
            Some(t) => {
                let w = w - self.focus_room();
                if self.s.pics {
                    let (id, old, from) = a.cover;
                    let pic = if id > 0 { Pic::Cover(id, old, (a.ease(from, 500.0) * 24.0).round() as u8) } else { Pic::Logo(t.service) };
                    self.s.pic(2, top, cw, rows, pic, th.pen(Fg));
                } else {
                    self.logo(4, top, t.service, th.get(Bg));
                }
                (0..rows).for_each(|r| self.s.hit(2, top + r, cw, find));
                let x = cw + 4;
                let k = a.ease(a.changed, 450.0);
                let n = self.s.text(x, top, w - x - 2, &t.title, th.mix(Accent, Fg, a.ease(a.changed, 600.0)).bold());
                self.s.hit(x, top, n, find);
                let note = a.practice_note(w.saturating_sub(x + 28 + if sings { 9 } else { 0 }));
                let more = if note.is_empty() { 0 } else { note.len() + 2 };
                let n = self.s.text(x, top + 1, (w - x - if sings { 25 } else { 16 }).saturating_sub(more), &t.artist, th.pen(H3));
                let gap = if n > 0 { 2 } else { 0 };
                if self.s.pics {
                    if let Some(from) = a.heard_from(t) {
                        self.logo(x + n + gap, top + 1, from, th.get(Bg));
                        self.s.text(x + n + gap + 3, top + 1, 8, from.name(), th.pen(Dim));
                    }
                } else if let Some(from) = a.heard_from(t) {
                    self.s.text(x + n + gap, top + 1, 10, &format!("on {}", from.name()), th.pen(Dim));
                }
                let end = x + n + gap + 3 + if a.borrowed { Service::YouTube } else { t.service }.name().len();
                if more > 0 && end + more + if sings { 9 } else { 0 } < w {
                    let n = self.s.text(end + 2, top + 1, more, &note, th.pen(Accent).bold());
                    self.s.hit(end + 2, top + 1, n, Act::Key(Key::Char('Y')));
                }
                self.s.fade(x, top, w - x, k);
                self.s.fade(x, top + 1, w - x, k);
            }
            None => {
                self.s.text(cw + 4, top, w - cw - 6, "Nothing playing yet", th.pen(Fg).bold());
                self.s.text(cw + 4, top + 1, w - cw - 6, "Press / to find a song.", th.pen(Dim));
            }
        }
        if a.trio() {
            let (_, mid, side) = self.zones();
            self.upcoming(cw + 4, top + 2, w);
            let n = self.buttons(0, top, true) - 1;
            self.buttons(mid + (MID - n) / 2, top, false);
            self.time(mid + (MID - n) / 2, top + 1, n, secs);
            self.modes(mid, top + 2, MID, 4);
            self.sound(side, top, a.w - 2);
        }
        if sings {
            let from = self.s.right(w - 1, top + 1, "karaoke", th.pen(H5).bold());
            self.s.hit(from, top + 1, 7, Act::Key(Key::Char('y')));
        }
        self.focus_time(top);
    }

    /// Where the song ends, the buttons start, and the sound starts.
    fn zones(&self) -> (usize, usize, usize) {
        let w = self.a.w;
        let side = w - 2 - if w >= 180 { 38 } else { 28 };
        // In the middle of the screen, unless the song needs the room.
        let mid = (w.saturating_sub(MID) / 2).max(56).min(side - 3 - MID);
        (mid - 3, mid, side)
    }

    /// Previous, play, next. Returns where they end; `dry` only measures.
    fn buttons(&mut self, mut x: usize, y: usize, dry: bool) -> usize {
        let a = self.a;
        let playing = !a.paused && a.now().is_some();
        for (i, word, act, role) in [(Icon::Previous, "prev", 'p', H5), if playing { (Icon::Pause, "pause", ' ', H3) } else { (Icon::Play, "play", ' ', H2) }, (Icon::Next, "next", 'n', H5)] {
            let pen = self.th.chip(role);
            let n = if self.s.pics { 4 } else { 7 };
            if !dry {
                self.s.fill(x, y, n, ' ', pen);
                self.icon(x + 1, y, i, word, pen);
                self.s.hit(x, y, n, Act::Key(Key::Char(act)));
            }
            x += n + 1;
        }
        x
    }

    /// Minutes only, in a space that fits the longest mixes, so nothing beside it ever moves.
    /// With a width, the time played is at its left edge and the length at its right edge.
    fn time(&mut self, x: usize, y: usize, w: usize, secs: u32) {
        let time = |s: u32| format!("{}:{:02}", s / 60, s % 60);
        let total = time(secs);
        let at = time(self.a.at as u32);
        if at.len() + total.len() < w {
            self.s.text(x, y, w, &at, self.th.pen(Fg).bold());
            self.s.right(x + w, y, &total, self.th.pen(Dim));
            return;
        }
        let t = format!("{at:>n$} / {total}", n = total.len());
        self.s.text(x, y, (self.a.w - 1).saturating_sub(x), &t, self.th.pen(Fg));
    }

    /// Shuffle and repeat. Returns where they end.
    fn modes(&mut self, mut x: usize, y: usize, room: usize, gap: usize) -> usize {
        let a = self.a;
        let end = x + room;
        let shuffle = a.queue.shuffle;
        let (rep, icon) = match a.queue.repeat {
            Repeat::Off => ("repeat off ", Icon::Repeat),
            Repeat::Song => ("repeat song", Icon::RepeatOne),
            Repeat::List => ("repeat list", Icon::Repeat),
        };
        if a.trio() && !self.s.pics {
            x += 3;
        }
        for (on, icon, text, k) in [(shuffle, Icon::Shuffle, if shuffle { "shuffle on " } else { "shuffle off" }, 's'), (rep != "repeat off ", icon, rep, 'r')] {
            let pen = if on { self.th.pen(Accent).bold() } else { self.th.pen(Dim) };
            let from = x;
            if self.s.pics {
                self.s.pic(x, y, 2, 1, Pic::Icon(icon), pen);
                x += 3;
            }
            x += self.s.text(x, y, end.saturating_sub(x), text, pen);
            self.s.hit(from, y, x - from, Act::Key(Key::Char(k)));
            x += gap;
        }
        x
    }

    /// The speaker, a slider of so many cells, and the number. Returns where it ends.
    fn volume(&mut self, mut x: usize, y: usize, word: usize, cells: usize) -> usize {
        let a = self.a;
        let th = self.th.clone();
        let loud = a.muted || a.set.volume > 100;
        let pen = th.pen(if loud { Warn } else { H4 });
        self.icon(x, y, if a.muted { Icon::Muted } else { Icon::Volume }, "vol", pen);
        self.s.hit(x, y, word, Act::Key(Key::Char('m')));
        x += word;
        if cells > 0 {
            let share = (a.vol / MAX_VOLUME as f32).clamp(0.0, 1.0);
            let full = (share * cells as f32).round() as usize;
            let dots = (share * (cells * a.dots) as f32).round() as usize;
            let rest = th.pen(Track).fg;
            for c in 0..cells {
                let hot = c >= cells / 2;
                if let (true, Some(rest)) = (self.s.pics, rest) {
                    // Green up to the sound as recorded, then warmer and warmer, like VLC's.
                    let k = (c as f32 + 0.5) / cells as f32;
                    let pen = if k < 0.5 { th.mix(H4, H3, k * 2.0) } else { th.mix(H3, Warn, k * 2.0 - 1.0) };
                    let on = dots.saturating_sub(c * a.dots).min(a.dots);
                    self.s.pic(x + c, y, 1, 1, Pic::Wedge(c as u8, cells as u8, on as u8, rest), pen.on(th.get(Bg)));
                    continue;
                }
                let pen = if c < full { th.pen(if hot { Warn } else { H4 }).bold() } else { th.pen(Track) };
                self.s.fill(x + c, y, 1, if c < full { '━' } else if hot { '╌' } else { '─' }, pen);
            }
            self.s.hit(x, y, cells, Act::Volume);
            x += cells + 1;
        }
        let pct = if a.muted { "mute".into() } else { format!("{}%", a.set.volume) };
        self.s.right(x + 4, y, &pct, th.pen(if loud { Warn } else { Fg }));
        x + 4
    }

    /// What stands in the place of surround: its name, its value, whether it is on, and its key. Karaoke takes the place while it is on.
    fn around(&self) -> (&'static str, &'static str, bool, char) {
        let k = self.a.set.surround.kind;
        if self.a.set.karaoke.on {
            ("karaoke", "on", true, 'y')
        } else if k == Kind::Off {
            ("surround", "off", false, 'S')
        } else {
            ("surround", KINDS.iter().find(|q| q.0 == k).map_or("", |q| q.1), true, 'S')
        }
    }

    /// Volume, equalizer and surround under each other, from `x` to `end`.
    fn sound(&mut self, x: usize, y: usize, end: usize) {
        let a = self.a;
        let word = if self.s.pics { 3 } else { 4 };
        self.volume(x, y, word, end - x - word - 5);
        let on = a.set.equalizer.on;
        let (name, value, lit, key) = self.around();
        for (i, (what, value, on, role, key)) in [("equalizer", if on { a.set.equalizer.preset.as_str() } else { "off" }, on, H2, 'E'), (name, value, lit, H5, key)].into_iter().enumerate() {
            let y = y + 1 + i;
            self.s.text(x, y, 9, what, self.th.pen(Dim));
            self.s.right(end, y, &cut(value, end - x - 11), if on { self.th.pen(role).bold() } else { self.th.pen(Dim) });
            self.s.hit(x, y, end - x, Act::Key(Key::Char(key)));
        }
    }

    /// The line of buttons. Says whether there was room for surround, or karaoke in its place.
    fn controls(&mut self, x: usize, y: usize, secs: u32) -> bool {
        let a = self.a;
        let th = self.th.clone();
        let w = a.w - 1;
        let gap = if w >= 150 { 4 } else { 2 };
        let mut x = self.buttons(x, y, false) + gap - 1;
        self.time(x, y, 0, secs);
        x = self.modes(x + 13 + gap, y, w.saturating_sub(x + 13 + gap), gap);

        // Volume: with a slider when there is room for it.
        let word = if self.s.pics { 3 } else { 4 };
        let cells = if w >= 150 { 20 } else { 10 };
        let long = x + word + cells + 6 <= w;
        if x + word + 5 > w {
            return false;
        }
        x = self.volume(x, y, word, if long { cells } else { 0 });
        x += gap;
        if x + 23 <= w {
            let on = a.set.equalizer.on;
            self.s.text(x, y, 9, "equalizer", th.pen(Dim));
            self.s.text(x + 10, y, 13, if on { &a.set.equalizer.preset } else { "off" }, if on { th.pen(H2).bold() } else { th.pen(Dim) });
            self.s.hit(x, y, 23, Act::Key(Key::Char('E')));
            x += 25;
            if x + 22 <= w {
                let (name, value, on, key) = self.around();
                self.s.text(x, y, 8, name, th.pen(Dim));
                self.s.text(x + 9, y, 12, value, if on { th.pen(H5).bold() } else { th.pen(Dim) });
                self.s.hit(x, y, 21, Act::Key(Key::Char(key)));
                return true;
            }
        }
        false
    }

    // ---- the last lines ----

    fn bottom(&mut self) {
        let a = self.a;
        let th = self.th.clone();
        let w = a.w;
        let y = a.h - 2;
        if !a.trio() {
            self.upcoming(2, y - 1, w - 2);
        }
        if let (true, Some(t)) = (a.msg.is_empty(), &a.work) {
            self.s.text(2, y, w - 14, t, th.pen(H4).bold());
            let e = self.s.right(w - 2, y, "to stop", th.pen(Dim));
            self.s.text(e - 2, y, 1, "O", th.pen(Accent).bold());
            self.s.hit(e - 3, y, 11, Act::Key(Key::Char('O')));
        } else if let (true, 1, Some(Row::Set(r))) = (a.msg.is_empty(), a.focus, a.rows(1).get(a.sel[1])) {
            let (name, _, about) = a.setting(*r);
            self.s.text(2, y, w - 4, &if about.is_empty() { name.to_string() } else { format!("{name}: {about}") }, th.pen(Dim));
        } else if a.msg.is_empty() {
            self.s.fill(0, y, w, '─', th.pen(Line));
        } else {
            self.s.text(2, y, w - 4, &a.msg, th.pen(if a.bad { Warn } else { Fg }).bold());
            let out = if a.bad { 1.0 } else { 1.0 - a.ease(a.msg_at + 5650.0, 350.0) };
            self.s.fade(0, y, w, a.ease(a.msg_at, 250.0).min(out));
        }
        self.hints(y + 1);
    }

    /// The song that is being started, or the one that comes next.
    fn upcoming(&mut self, x: usize, y: usize, end: usize) {
        let a = self.a;
        let th = self.th.clone();
        let trio = a.trio();
        let song = |d: &mut Self, t: &Track, word: &str, pen: Pen, room: usize| {
            d.s.text(x, y, 9, word, pen);
            let x = x + if trio { word.len() + 1 } else { 10 };
            d.logo(x, y, t.service, th.get(Bg));
            let (x, gap) = (x + if trio { 3 } else { 4 }, 2);
            let room = room.saturating_sub(x);
            let n = d.s.text(x, y, if trio { room } else { room * 2 / 3 }, &t.title, th.pen(Fg));
            d.s.text(x + n + gap, y, room.saturating_sub(n + gap), &t.artist, th.pen(Dim));
        };
        if let Some(p) = &a.pending {
            let s = self.s.right(end, y, "cancel", th.pen(Accent).bold());
            self.s.hit(s - 1, y, 8, Act::Cancel);
            let secs = ((a.t - p.since) / 1000.0) as u32;
            let what = if p.hold { "will start paused" } else if p.track.service == Service::YouTube || !a.spotify_in() { "finding the audio" } else { "loading" };
            let s = self.s.right(s - 2, y, &if trio && end < x + 60 { format!("{secs:>2} s") } else { format!("{what} {secs:>2} s") }, th.pen(Dim));
            song(self, &p.track, "Starting", th.pen(Accent), s - 2);
        } else if a.queue.repeat == Repeat::Song && a.now().is_some() {
            song(self, a.now().unwrap(), "Again", th.pen(Dim), end);
        } else if let Some(n) = a.next_up() {
            let state = match &a.prep {
                Some((t, Ready::Yes)) if *t == n.track => "ready",
                Some((t, Ready::Working)) if *t == n.track => "getting ready",
                _ => "",
            };
            self.s.right(end, y, state, th.pen(if state == "ready" { H3 } else { Dim }));
            song(self, &n.track, "Next", th.pen(Dim), end - if trio && state.is_empty() { 0 } else { 15 });
        } else {
            self.s.text(x, y, end - x, "Nothing is queued after this.", th.pen(Dim));
        }
    }

    fn hints(&mut self, y: usize) {
        use Key::*;
        let a = self.a;
        let th = self.th.clone();
        let rows = a.rows(a.focus);
        let r = rows.get(a.sel[a.focus]);
        let (song, mine) = match r {
            Some(Row::Song(_, From::Added(_))) => (true, true),
            Some(Row::Song(..)) => (true, false),
            _ => (false, false),
        };
        let esc = ("esc", "close", Some(Esc), true);
        let tab = ("tab", "next pane", Some(Tab), true);
        let list: Vec<(&str, &str, Option<Key>, bool)> = if a.wide {
            vec![("V", "next", Some(Char('V')), true), ("b", "back", Some(Char('b')), true), ("v", "choose", Some(Char('v')), true), esc]
        } else if matches!(a.typing, Typing::Line(_)) {
            vec![("enter", "done", Some(Enter), true), esc]
        } else if a.typing == Typing::Search {
            vec![("enter", "play", Some(Enter), true), ("up/down", "choose", None, true), ("ctrl+U", "clear", Some(Ctrl('u')), !a.text.is_empty()), esc]
        } else {
            match (a.focus, a.mode) {
                (0, _) if matches!(r, Some(Row::Shelf(_))) => vec![("enter", "open", Some(Enter), true), ("P", "play all", Some(Char('P')), true), tab],
                (0, _) if matches!(r, Some(Row::Fold(_))) => vec![("enter", "fold or unfold", Some(Enter), true), tab],
                (0, _) => vec![("enter", "play", Some(Enter), song), ("x", "remove", Some(Char('x')), mine), ("J/K or drag", "move", None, mine && a.queue.added.len() > 1), tab],
                (2, _) => vec![("up/down", "scroll", None, true), ("L", "larger", Some(Char('L')), true), ("click a line", "go there", None, a.lit().is_some()), tab],
                (_, Mode::Lyrics) => vec![("up/down", "scroll", None, true), ("click a line", "go there", None, a.lit().is_some()), ("y", if a.set.karaoke.on { "karaoke off" } else { "karaoke" }, Some(Char('y')), true), esc],
                (_, Mode::Artists | Mode::Which) if !song => {
                    use crate::ui::app::follow::FollowRow;
                    let enter = match r {
                        Some(Row::Follow(FollowRow::News(_))) => "open",
                        Some(Row::Follow(FollowRow::Artist(_))) => "open their newest",
                        Some(Row::Follow(FollowRow::Choice(n))) => if a.artists.follows(*n) { "stop following" } else { "follow" },
                        _ => "choose",
                    };
                    let mut v = vec![("enter", enter, Some(Enter), r.is_some_and(Row::can))];
                    if matches!(r, Some(Row::Follow(FollowRow::Artist(_)))) {
                        v.push(("x", "stop following", Some(Char('x')), true));
                    }
                    v.extend([("up/down", "move", None, true), esc]);
                    v
                }
                (_, Mode::Page(q)) if !song => {
                    let what = match r {
                        Some(Row::Set(s)) if App::steps(*s) => ("left/right", "change", None, true),
                        Some(Row::Save(_)) => ("x", "stop or remove", Some(Char('x')), true),
                        _ => ("enter", "open", Some(Enter), true),
                    };
                    vec![what, ("[ ]", "other pages", Some(Char(']')), true), ("/", "search", Some(Char('/')), true), if q == Page::Home { tab } else { ("esc", if a.tube_deep() || a.pod_deep() { "back" } else { "Home" }, Some(Esc), true) }]
                }
                (_, Mode::Page(Page::Podcasts)) => vec![("enter", "play", Some(Enter), true), ("a", "add", Some(Char('a')), true), ("A", "play next", Some(Char('A')), true), ("x", if matches!(r, Some(Row::Song(t, _)) if a.pod_done(t)) { "not finished" } else { "finished" }, Some(Char('x')), true), ("/", "find a podcast", Some(Char('/')), true), ("esc", if a.pod_deep() { "back" } else { "Home" }, Some(Esc), true)],
                (_, Mode::Themes | Mode::Visualizers) => vec![("up/down", "try", None, true), ("enter", "keep", Some(Enter), true), esc],
                (_, Mode::Help) => vec![("up/down", "scroll", None, true), esc],
                (_, Mode::Equalizer) => vec![("left/right", "change", None, true), ("enter", "back to normal", Some(Enter), true), ("up/down", "next line", None, true), esc],
                (_, Mode::Surround) => vec![("enter", "choose", Some(Enter), true), ("left/right", "change", None, true), ("drag", "place a sound", None, true), esc],
                (_, Mode::Broken | Mode::Best) => vec![("enter", if song { "play" } else { "choose" }, Some(Enter), true), ("a", "add", Some(Char('a')), song), ("x", "leave out", Some(Char('x')), song && a.mode == Mode::Broken), esc],
                (_, Mode::AddTo | Mode::Reuse | Mode::Manage | Mode::Link(_) | Mode::Together) => vec![("enter", "choose", Some(Enter), true), ("up/down", "move", None, true), esc],
                (_, Mode::Hearing) if a.testing() => vec![("space", "I hear it", Some(Char(' ')), true), ("any other key", "stop", Some(Esc), true)],
                (_, Mode::Hearing) => vec![("enter", "choose", Some(Enter), true), ("up/down", "move", None, true), esc],
                (_, Mode::Focus) => vec![("enter", "choose", Some(Enter), true), ("left/right", "change", None, true), ("up/down", "move", None, true), esc],
                (_, Mode::OfflineTitles) => vec![("up/down", "move", None, true), esc],
                (_, Mode::Offline) => vec![("enter", "choose", Some(Enter), true), ("left/right", "change", None, matches!(r, Some(Row::Set(_)))), ("up/down", "move", None, true), esc],
                (_, Mode::Accounts | Mode::Scrobble | Mode::Buds) => vec![("enter", "choose", Some(Enter), true), esc],
                (_, Mode::Practice) if matches!(r, Some(Row::Set(SetRow::Loop))) => {
                    let what = match a.practice.part {
                        None => "mark the start",
                        Some((_, None)) => "mark the end",
                        _ => "stop repeating",
                    };
                    vec![("enter", what, Some(Enter), true), ("up/down", "move", None, true), esc]
                }
                (_, Mode::Practice) => vec![("left/right", "change", None, true), ("enter", "back to normal", Some(Enter), true), ("X", "repeat a part", Some(Char('X')), true), esc],
                (_, Mode::Smart(_)) => a.smart_hints(r),
                (_, Mode::Describe) if !song => vec![("enter", "choose", Some(Enter), true), ("W", "describe anew", Some(Char('W')), true), esc],
                (_, m) => vec![("enter", "play", Some(Enter), song), ("a", "add", Some(Char('a')), song), ("A", "play next", Some(Char('A')), song), ("f", "keep", Some(Char('f')), song), ("d", "save", Some(Char('d')), song), ("o", "to playlist", Some(Char('o')), song), ("O", if m == Mode::List && a.smart_open().is_some() { "change rules" } else { "copy, export" }, Some(Char('O')), m == Mode::List), if matches!(m, Mode::Search | Mode::Describe) { esc } else { tab }],
            }
        };
        // It stays while somebody types, at the same place.
        let output = self.output(a.w - 14, y);
        let end = if a.typing == Typing::No {
            let s = self.s.right(a.w - 2, y, "all keys", th.pen(Dim));
            self.s.text(s - 2, y, 1, "?", th.pen(Accent).bold());
            self.s.hit(s - 3, y, 12, Act::Key(Char('?')));
            // What came while Home is open waits. This stays for as long as it does.
            let mut end = output;
            if a.mode == Mode::Page(Page::Home) && a.artists.held() {
                let s = self.s.right(end, y, "new music", th.pen(Dim));
                self.s.text(s - 2, y, 1, "H", th.pen(Accent).bold());
                self.s.hit(s - 2, y, 11, Act::Key(Char('H')));
                end = s - 4;
            }
            end
        } else if output < a.w - 14 {
            output
        } else {
            a.w - 1
        };
        let mut x = 2;
        for (k, label, key, works) in list {
            let n = k.len() + label.len() + 1;
            if x + n > end {
                break;
            }
            self.s.text(x, y, k.len(), k, if works { th.pen(Accent).bold() } else { th.pen(Track) });
            self.s.text(x + k.len() + 1, y, label.len(), label, th.pen(if works { Dim } else { Track }));
            if let Some(key) = key.filter(|_| works) {
                self.s.hit(x, y, n, Act::Key(key));
            }
            x += n + 3;
        }
    }
}
