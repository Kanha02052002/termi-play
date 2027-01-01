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
    /// Dark text on a light ground.
    pub fn light(&self) -> bool {
        let sum = |r: Role| self.roles[r as usize].iter().map(|v| *v as u32).sum::<u32>();
        !self.own && sum(Bg) > sum(Fg)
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
    /// The colour of the progress line at a place this loud (see energy::LEVELS), for a played place its hue. Loud places stand out more; quiet ones can still be seen.
    pub fn loud(&self, played: Option<Color>, level: u8) -> Color {
        let k = level as f32 / crate::energy::LEVELS as f32;
        match played {
            _ if level == 0 => played.unwrap_or(self.get(Track)),
            Some(hue) => blend(self.get(Bg), hue, 0.85 + 0.15 * k),
            None => blend(self.get(Track), self.get(Dim), k),
        }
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
    /// The same theme in other colours.
    pub fn with(&self, roles: [Rgb; 16]) -> Theme {
        Theme { roles, ..self.clone() }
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
pub static THEMES: [Theme; 40] = [
    theme("Festival", "Bright and colourful", false, [0x10121c, 0x151827, 0xeef0fa, 0x9a9fbb, 0x484e69, 0x6e759c, 0xffc247, 0xff9d57, 0x4e5287, 0xffffff, 0xff7a6b, 0xffc247, 0xb5e04b, 0x45e0c0, 0x6db8ff, 0xd99bff]),
    theme("Mist", "Clean and quiet", true, [0x141517, 0x18191c, 0xe9e9eb, 0x9fa0a7, 0x3c3d43, 0x6d6e77, 0xa5cfbd, 0xe5b183, 0x494c56, 0xffffff, 0x8db3a3, 0x9ac0af, 0xa5cfbd, 0xb4d7c8, 0xc3dfd3, 0xd3e8df]),
    theme("Amber", "Warm charcoal", false, [0x16130f, 0x1c1814, 0xece3d4, 0xa3968a, 0x554c44, 0x837669, 0xffc35c, 0xf5a35a, 0x645645, 0xfff6e6, 0xff8f73, 0xffc35c, 0xc3cf6a, 0x7fcfae, 0x8fb8e0, 0xd6a0d6]),
    theme("Midnight", "Deep blue, dark room", false, [0x0b1220, 0x0f1829, 0xdbe5f5, 0x8b9bb8, 0x414f69, 0x6a80aa, 0x7cc7ff, 0xffc078, 0x405677, 0xffffff, 0xff8fa3, 0xffcf70, 0xb6e388, 0x66e0d0, 0x7cc7ff, 0xc3a6ff]),
    theme("Monsoon", "Green-grey, soft", false, [0x121a18, 0x16211e, 0xd6e2dc, 0x8fa39b, 0x44564e, 0x668075, 0xe3d26f, 0xf0aa6c, 0x446056, 0xf7fffb, 0xf29a86, 0xe3d26f, 0xa8d77a, 0x6fd6b8, 0x86bfe6, 0xc9a9e0]),
    theme("Paper", "Light, bright room", false, [0xf6f4ee, 0xeeebe2, 0x26241f, 0x656056, 0xa9a497, 0x7a7465, 0x7a3f00, 0x8a3d00, 0xac9970, 0x14120e, 0xa0200f, 0x7a4d00, 0x3a5f00, 0x005f55, 0x0b4f94, 0x762b9c]),
    theme("High contrast", "Strongest text", false, [0x000000, 0x000000, 0xffffff, 0xd0d0d0, 0x8c8c8c, 0x8c8c8c, 0xffe500, 0xffb84d, 0xffffff, 0x000000, 0xff9c8f, 0xffe500, 0xb8ff4d, 0x4dffe1, 0x8fcaff, 0xe9b3ff]),
    Theme { name: "Terminal", note: "Your own colours", roles: [[0; 3]; 16], quiet: false, own: true },
    // Its colours come from the cover, see ambient.rs. These are for songs without one.
    theme("Cover", "Colours of the cover", false, [0x10121c, 0x151827, 0xeef0fa, 0x9a9fbb, 0x484e69, 0x6e759c, 0xffc247, 0xff9d57, 0x4e5287, 0xffffff, 0xff7a6b, 0xffc247, 0xb5e04b, 0x45e0c0, 0x6db8ff, 0xd99bff]),
    // The colours of Omarchy's themes (MIT, see docs/third-party.md). Those too faint for text are lifted until they can be read.
    theme("Tokyo Night", "Neon blue and violet", false, [0x1a1b26, 0x1e202d, 0xa9b1d6, 0x858caa, 0x454c6b, 0x676d86, 0x7aa2f7, 0xeb927b, 0x414557, 0xffffff, 0xf7768e, 0xe0af68, 0x9ece6a, 0x449dab, 0x7aa2f7, 0xad8ee6]),
    theme("Catppuccin", "Soft pastels on dark", false, [0x1e1e2e, 0x252536, 0xcdd6f4, 0x8e91a2, 0x585b70, 0x6f7284, 0x89b4fa, 0xf6b6ab, 0x47495c, 0xffffff, 0xf38ba8, 0xf9e2af, 0xa6e3a1, 0x94e2d5, 0x89b4fa, 0xf5c2e7]),
    theme("Gruvbox", "Retro and warm", false, [0x282828, 0x2f2e2d, 0xd4be98, 0xa29991, 0x665c54, 0x807871, 0x7daea3, 0xe1875c, 0x57504c, 0xffffff, 0xeb726b, 0xd8a657, 0xa9b665, 0x89b482, 0x7daea3, 0xd3869b]),
    theme("Nord", "Cool arctic blue", false, [0x2e3440, 0x333946, 0xd8dee9, 0xa2a8b2, 0x5a6476, 0x7e8594, 0x89a7c5, 0xd5967a, 0x545c6c, 0xffffff, 0xd3949a, 0xebcb8b, 0xa3be8c, 0x88c0d0, 0x89a7c5, 0xbc99b5]),
    theme("Everforest", "Calm forest green", false, [0x2d353b, 0x2f383e, 0xd3c6aa, 0xa0a5a8, 0x586267, 0x7c8488, 0x7fbbb3, 0xe09d7f, 0x525c61, 0xffffff, 0xe88688, 0xdbbc7f, 0xa7c080, 0x83c092, 0x7fbbb3, 0xd699b6]),
    theme("Kanagawa", "Ink and old paper", false, [0x1f1f28, 0x202634, 0xdcd7ba, 0x92928c, 0x54546d, 0x717186, 0xdcd7ba, 0xc57b64, 0x4a4a58, 0xffffff, 0xd37274, 0xc0a36e, 0x79966d, 0x6d978b, 0x7e9cd8, 0x9a85bc]),
    theme("Ethereal", "Peach on deep night", false, [0x060b1e, 0x0b1028, 0xffcead, 0x7080b7, 0x6d7db6, 0x6d7db6, 0x7d82d9, 0xeb8b54, 0x323b60, 0xffffff, 0xed5b5a, 0xe9bb4f, 0x92a593, 0xa3bfd1, 0x7d82d9, 0xc89dc1]),
    theme("Hackerman", "Glowing green", false, [0x0b0c16, 0x0e101c, 0xddf7ff, 0x7a7ea1, 0x3c425c, 0x5d6378, 0x82fb9c, 0x50f7a3, 0x353b4e, 0xffffff, 0x50f872, 0x50f7d4, 0x4fe88f, 0x7cf8f7, 0x829dd4, 0x86a7df]),
    theme("Matte Black", "Black, amber and red", false, [0x121212, 0x161616, 0xbebebe, 0x858585, 0x474747, 0x666666, 0xe68e0d, 0xcf5c5c, 0x3f3f3f, 0xffffff, 0xd35f5f, 0xcd5e5e, 0xffc107, 0xbebebe, 0xe68e0d, 0xd35f5f]),
    theme("Ristretto", "Dark coffee", false, [0x2c2525, 0x322827, 0xe6d9db, 0x9b9495, 0x72696a, 0x7c7474, 0xde772d, 0xfb9a77, 0x4f4d50, 0xffffff, 0xfd6883, 0xf9cc6c, 0xadda78, 0x85dacc, 0xf38d70, 0xa8a9eb]),
    theme("Miasma", "Moss and earth", false, [0x222222, 0x262626, 0xc2c2b0, 0x929292, 0x666666, 0x717171, 0x8b9464, 0x988d7e, 0x4a4a4a, 0xffffff, 0x988d7e, 0xbd805b, 0x749774, 0xc9a554, 0x8b9464, 0xc08151]),
    theme("Lumon", "Office blue", false, [0x16242d, 0x182734, 0xd6e2ee, 0x6697bb, 0x3c536a, 0x627486, 0x8bc9eb, 0x6193b9, 0x364d64, 0xffffff, 0x6193b9, 0x6fa4c9, 0x5e95bc, 0xb4e4f6, 0x6fb8e3, 0x8bc9eb]),
    theme("Afterglow", "Sunset over the sea", false, [0x05182e, 0x071d34, 0xf6dcac, 0x499590, 0x2a6b78, 0x35727f, 0xfaa968, 0xf85525, 0x134e5a, 0xffffff, 0xf85525, 0xe97b3c, 0x23939f, 0x8cbfb8, 0x45928e, 0x45928e]),
    theme("Anduril Bluechip", "Black and bright blue", false, [0x0a0b0c, 0x101112, 0xd6d4cd, 0x818183, 0x4d4f52, 0x626467, 0x3d7bff, 0xd08a55, 0x2a3b5f, 0xffffff, 0xda4c5a, 0xba9f80, 0x8fa67a, 0x3fa9d6, 0x3d7bff, 0x8f8fc4]),
    theme("Giants", "Stone and sand", false, [0x27241f, 0x2f2c27, 0xe1d5c2, 0xa9a092, 0x8a857a, 0x8a857a, 0xa98f86, 0xb88b74, 0x564f48, 0xffffff, 0xb88b74, 0xfff2c8, 0xcac4a2, 0xd9dfb2, 0xa98f86, 0xc6a48e]),
    theme("Jade Horse", "Jade green", false, [0x142620, 0x182d26, 0xdfede5, 0x91ad9f, 0x64887b, 0x64887b, 0x8bcbb1, 0xd2ab8d, 0x2f544b, 0xffffff, 0xd88d91, 0xc5cc91, 0x8bcbb1, 0x86c7c5, 0x96b7d0, 0xb7a1c8]),
    theme("Last Horizon", "Dusty and dim", true, [0x0c0b0c, 0x0c0b0c, 0xfafcfb, 0x837c7e, 0x584e51, 0x675e61, 0xb59790, 0xc38b7b, 0x584e51, 0xffffff, 0xc38b7b, 0x837889, 0x87a9b0, 0xa5a0b6, 0xb59790, 0xc4d8e2]),
    theme("Starship", "Orange on graphite", false, [0x1c1c1e, 0x222224, 0xf5f5f7, 0x98989d, 0x8e8e93, 0x8e8e93, 0xff9f0a, 0xff6a3d, 0x48484a, 0xffffff, 0xff5f4a, 0xffc27a, 0xff9f0a, 0xa6dcef, 0x8fb8de, 0xff8fa3]),
    theme("Solitude", "Grey and still", true, [0x101315, 0x101315, 0xcacccc, 0x818388, 0x4b4e55, 0x616369, 0x798186, 0x7b8183, 0x363f43, 0xffffff, 0x7b8183, 0xd9dbdc, 0x9fa5a9, 0x808080, 0x798186, 0xaeaeae]),
    theme("Vantablack", "Black and white", true, [0x000000, 0x090909, 0xffffff, 0x7e7e7e, 0x7a7a7a, 0x7a7a7a, 0x8d8d8d, 0xb9b9b9, 0x3a3a3a, 0xffffff, 0xa4a4a4, 0xcecece, 0xb6b6b6, 0xb0b0b0, 0x8d8d8d, 0x9b9b9b]),
    theme("Bound", "Cut from dark ink", false, [0x002731, 0x042e38, 0xfff6e4, 0xb9cdc8, 0x7da3a3, 0x7da3a3, 0xffce00, 0xff9f43, 0x035659, 0xffffff, 0xff7a59, 0xffce00, 0xa5d65a, 0x00e8d4, 0x4fd0e0, 0xff9eb5]),
    theme("Omadore 64", "Home computer, 1982", false, [0x2d2173, 0x372b83, 0xffffff, 0xc9c3f5, 0x9a90ec, 0x9a90ec, 0xd5df7c, 0xe0a060, 0x5c50aa, 0xffffff, 0xdd9184, 0xd5df7c, 0x9ad284, 0x8cc8d8, 0xa79ff0, 0xd08fe0]),
    theme("Omiga Workbench", "Home computer, 1985", false, [0x0055aa, 0x095bb0, 0xffffff, 0xcbddf0, 0x88aacc, 0x96b4d2, 0xffce96, 0xffcabf, 0x000022, 0xffffff, 0xffcabf, 0xffd071, 0xa8f0a0, 0xa0f0f0, 0xb9d9ff, 0xf2caf2]),
    theme("Catppuccin Latte", "Pastels on light", false, [0xeff1f5, 0xe8e9ed, 0x4c4f69, 0x61636d, 0xa5a9b6, 0x7f828d, 0x1c5ee1, 0xb34124, 0xafb3bb, 0x000000, 0xce0f38, 0x915c13, 0x2f7620, 0x127379, 0x1c5ee1, 0x984d84]),
    theme("Rose Pine", "Light, rose and pine", false, [0xfaf4ed, 0xf2ece6, 0x575279, 0x696572, 0xafacae, 0x888587, 0x417079, 0x955c3f, 0xb9b5b4, 0x000000, 0x995468, 0x8f6020, 0x286983, 0x945a57, 0x417079, 0x736287]),
    theme("Flexoki Light", "Ink on warm paper", false, [0xfffcf0, 0xf7f4e9, 0x100f0f, 0x6c6a66, 0xb5b3aa, 0x8b8a83, 0x205ea6, 0xa25d22, 0xbebdb3, 0x000000, 0xbe463b, 0x87690e, 0x65742b, 0x2a7a72, 0x205ea6, 0xab4d7d]),
    theme("Lupine", "Light, blue and violet", false, [0xfafafa, 0xf2f2f2, 0x212121, 0x6a6a6a, 0x9e9e9e, 0x898989, 0x3162e6, 0x026bd5, 0xbbbbbb, 0x000000, 0xc300be, 0x026bd5, 0x4a2fd0, 0x0c67de, 0x3162e6, 0x8a4ad7]),
    theme("White", "White and black", true, [0xffffff, 0xf9f9f9, 0x000000, 0x6d6d6d, 0x808080, 0x808080, 0x6e6e6e, 0x2a2a2a, 0xc0c0c0, 0x000000, 0x2a2a2a, 0x4a4a4a, 0x3a3a3a, 0x3e3e3e, 0x1a1a1a, 0x2e2e2e]),
    theme("Omarchy 95", "Office PC, 1995", false, [0xffffff, 0xd9d9d9, 0x000000, 0x5b5b5b, 0x808080, 0x787878, 0x000080, 0x8a4b00, 0x8baaca, 0x000000, 0x800000, 0x616100, 0x006e00, 0x006868, 0x000080, 0x800080]),
    theme("Omac OS 9", "Classic desktop, 1999", false, [0xffffff, 0xebebeb, 0x000000, 0x555555, 0x888888, 0x848484, 0x333399, 0xa04a00, 0xb1b1de, 0x000000, 0xb01010, 0x7a5c00, 0x0a7010, 0x006a78, 0x333399, 0x7a2a8a]),
    theme("Omac OS X", "Shiny desktop, 2001", false, [0xffffff, 0xf6f6f6, 0x000000, 0x5c5c5c, 0x8a8a8a, 0x8a8a8a, 0x2563c4, 0xad4e00, 0xa3c0e6, 0x000000, 0xc0261c, 0x80600a, 0x1e7a1e, 0x0a6e80, 0x2563c4, 0x8a2fa0]),
];

/// So many themes are our own; the rest comes from Omarchy.
pub const OURS: usize = 9;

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
    fn names_are_different_and_fit() {
        for (i, t) in THEMES.iter().enumerate() {
            assert!(find(t.name) == i && t.name.len() <= 18, "{}", t.name);
        }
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
                for level in 0..=crate::energy::LEVELS {
                    for c in [None].into_iter().chain((0..=10).map(|i| Some(t.rainbow(i as f32 / 10.0).fg))) {
                        let c = contrast(t.loud(c, level), t.get(g));
                        assert!(c >= 3.0, "{} line, level {level}, on {g:?}: {c:.2}", t.name);
                    }
                }
            }
            assert!(contrast(t.get(SelFg), t.get(Sel)) >= 4.5, "{} selection", t.name);
        }
    }
}
