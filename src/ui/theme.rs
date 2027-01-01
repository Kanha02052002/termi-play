//! Colours. Every colour on screen comes from a theme's roles, so themes can fade into each other.
pub type Rgb = [u8; 3];

/// None is the terminal's own colour.
pub type Color = Option<Rgb>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    Bg,
    Pane,
    Fg,
    Dim,
    Line,
    Track,
    Accent,
    Warn,
    Sel,
    SelFg,
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
}
use Role::*;

pub const HUES: [Role; 6] = [H1, H2, H3, H4, H5, H6];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Pen {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub reverse: bool,
}

impl Pen {
    pub fn bold(self) -> Pen {
        Pen { bold: true, ..self }
    }
    pub fn on(self, bg: Color) -> Pen {
        Pen { bg, ..self }
    }
    pub fn fg(self, fg: Color) -> Pen {
        Pen { fg, ..self }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Theme {
    pub name: &'static str,
    pub note: &'static str,
    roles: [Rgb; 16],
    /// Labels are coloured words, without a filled box behind them.
    pub quiet: bool,
    /// The terminal's own colours.
    pub own: bool,
}

pub fn blend(a: Color, b: Color, k: f32) -> Color {
    let (a, b) = (a?, b?);
    Some([0, 1, 2].map(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * k.clamp(0.0, 1.0)).round() as u8))
}

impl Theme {
    pub fn get(&self, r: Role) -> Color {
        (!self.own).then(|| self.roles[r as usize])
    }
    pub fn pen(&self, r: Role) -> Pen {
        Pen { fg: self.get(r), bg: self.get(Bg), bold: matches!(r, SelFg) && self.own, reverse: matches!(r, SelFg) && self.own }
    }
    pub fn mix(&self, a: Role, b: Role, k: f32) -> Pen {
        self.pen(Fg).fg(blend(self.get(a), self.get(b), k))
    }
    /// A filled label.
    pub fn chip(&self, r: Role) -> Pen {
        if self.own {
            return Pen { bold: true, reverse: true, ..Pen::default() };
        }
        if self.quiet { self.pen(r).bold() } else { Pen { fg: self.get(Bg), bg: self.get(r), bold: true, reverse: false } }
    }
    /// A colour along the six hues, for f from 0 to 1.
    pub fn rainbow(&self, f: f32) -> Pen {
        let p = f.clamp(0.0, 1.0) * 5.0;
        let i = (p as usize).min(4);
        self.mix(HUES[i], HUES[i + 1], p - i as f32)
    }
    pub fn between(&self, to: &Theme, k: f32) -> Theme {
        if self.own || to.own {
            return to.clone();
        }
        let mut t = to.clone();
        for (i, r) in t.roles.iter_mut().enumerate() {
            *r = blend(Some(self.roles[i]), Some(to.roles[i]), k).unwrap_or(*r);
        }
        t
    }
    pub fn hues(&self) -> Option<[Color; 6]> {
        (!self.own).then(|| HUES.map(|h| self.get(h)))
    }
}

const fn hex(c: u32) -> Rgb {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

const fn theme(name: &'static str, note: &'static str, quiet: bool, c: [u32; 16]) -> Theme {
    let mut roles = [[0; 3]; 16];
    let mut i = 0;
    while i < 16 {
        roles[i] = hex(c[i]);
        i += 1;
    }
    Theme { name, note, roles, quiet, own: false }
}

/// bg, pane, fg, dim, line, track, accent, warn, sel, selfg, then six hues
pub static THEMES: [Theme; 8] = [
    theme("Festival", "Bright and colourful", false, [0x10121c, 0x151827, 0xeef0fa, 0x9a9fbb, 0x484e69, 0x6e759c, 0xffc247, 0xff9d57, 0x4e5287, 0xffffff, 0xff7a6b, 0xffc247, 0xb5e04b, 0x45e0c0, 0x6db8ff, 0xd99bff]),
    theme("Mist", "Clean and quiet", true, [0x141517, 0x18191c, 0xe9e9eb, 0x9fa0a7, 0x3c3d43, 0x6d6e77, 0xa5cfbd, 0xe5b183, 0x494c56, 0xffffff, 0x8db3a3, 0x9ac0af, 0xa5cfbd, 0xb4d7c8, 0xc3dfd3, 0xd3e8df]),
    theme("Amber", "Warm charcoal", false, [0x16130f, 0x1c1814, 0xece3d4, 0xa3968a, 0x554c44, 0x837669, 0xffc35c, 0xf5a35a, 0x645645, 0xfff6e6, 0xff8f73, 0xffc35c, 0xc3cf6a, 0x7fcfae, 0x8fb8e0, 0xd6a0d6]),
    theme("Midnight", "Deep blue, dark room", false, [0x0b1220, 0x0f1829, 0xdbe5f5, 0x8b9bb8, 0x414f69, 0x6a80aa, 0x7cc7ff, 0xffc078, 0x405677, 0xffffff, 0xff8fa3, 0xffcf70, 0xb6e388, 0x66e0d0, 0x7cc7ff, 0xc3a6ff]),
    theme("Monsoon", "Green-grey, soft", false, [0x121a18, 0x16211e, 0xd6e2dc, 0x8fa39b, 0x44564e, 0x668075, 0xe3d26f, 0xf0aa6c, 0x446056, 0xf7fffb, 0xf29a86, 0xe3d26f, 0xa8d77a, 0x6fd6b8, 0x86bfe6, 0xc9a9e0]),
    theme("Paper", "Light, bright room", false, [0xf6f4ee, 0xeeebe2, 0x26241f, 0x656056, 0xa9a497, 0x7a7465, 0x7a3f00, 0x8a3d00, 0xac9970, 0x14120e, 0xa0200f, 0x7a4d00, 0x3a5f00, 0x005f55, 0x0b4f94, 0x762b9c]),
    theme("High contrast", "Strongest text", false, [0x000000, 0x000000, 0xffffff, 0xd0d0d0, 0x8c8c8c, 0x8c8c8c, 0xffe500, 0xffb84d, 0xffffff, 0x000000, 0xff9c8f, 0xffe500, 0xb8ff4d, 0x4dffe1, 0x8fcaff, 0xe9b3ff]),
    Theme { name: "Terminal", note: "Your own colours", roles: [[0; 3]; 16], quiet: false, own: true },
];

pub fn find(name: &str) -> usize {
    THEMES.iter().position(|t| t.name == name).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let l = |c: Color| {
            let v = c.unwrap().map(|v| {
                let v = v as f32 / 255.0;
                if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2] + 0.05
        };
        let (a, b) = (l(a), l(b));
        if a > b { a / b } else { b / a }
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        for t in THEMES.iter().filter(|t| !t.own) {
            for g in [Bg, Pane] {
                for r in [Fg, Dim, Accent, Warn, H1, H2, H3, H4, H5, H6] {
                    let c = contrast(t.get(r), t.get(g));
                    assert!(c >= 4.5, "{} {r:?} on {g:?}: {c:.2}", t.name);
                }
                assert!(contrast(t.get(Track), t.get(g)) >= 3.0, "{} track", t.name);
            }
            assert!(contrast(t.get(SelFg), t.get(Sel)) >= 4.5, "{} selection", t.name);
        }
    }
}
