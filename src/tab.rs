//! The terminal's own tab: its title, its colour, and a TermiPlay entry with its own icon in Windows Terminal.
use crate::model::Track;
use crate::ui::theme::Rgb;
use std::io::Write;
use std::path::PathBuf;

/// What the tab says now, so it is only sent when it changes.
#[derive(Default)]
pub struct Tab {
    title: String,
    colour: Option<Rgb>,
    /// Work or Break while the focus timer runs, otherwise empty.
    pub part: &'static str,
}

/// Windows Terminal keeps the colour of the frame, which the tab wears, at this place among the colours.
const FRAME: u16 = 262;

pub const RESET: &str = "\x1b]104;262\x07\x1b]0;\x07";

fn title(t: Option<&Track>, paused: bool) -> String {
    let Some(t) = t else { return "TermiPlay".into() };
    let mut s: String = format!("{} · {}", t.title, t.artist).chars().filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(70).collect();
    if t.artist.is_empty() {
        s.truncate(s.trim_end_matches([' ', '·']).len());
    }
    if paused { format!("Paused · {s}") } else { format!("♪ {s}") }
}

impl Tab {
    /// The codes that bring the tab up to date; empty when it already is.
    pub fn update(&mut self, playing: Option<&Track>, paused: bool, colour: Option<Rgb>) -> String {
        let mut o = String::new();
        let mut t = title(playing, paused);
        if !self.part.is_empty() {
            t = format!("{} · {t}", self.part);
        }
        if t != self.title {
            o += &format!("\x1b]0;{t}\x07");
            self.title = t;
        }
        if colour != self.colour {
            o += &match colour {
                Some([r, g, b]) => format!("\x1b]4;{FRAME};rgb:{r:02x}/{g:02x}/{b:02x}\x07"),
                None => format!("\x1b]104;{FRAME}\x07"),
            };
            self.colour = colour;
        }
        o
    }
}

// ---- icon and menu entry ----

fn png(side: usize) -> Vec<u8> {
    const N: usize = 6;
    let mut raw = Vec::with_capacity(side * (side * 4 + 1));
    for y in 0..side {
        raw.push(0);
        for x in 0..side {
            let (mut c, mut hit) = ([0f32; 3], 0f32);
            for s in 0..N * N {
                let at = |p: usize, q: usize| (p as f32 + (q as f32 + 0.5) / N as f32) / side as f32;
                if let Some(d) = crate::ui::pic::mark(at(x, s % N), at(y, s / N)) {
                    hit += 1.0;
                    (0..3).for_each(|m| c[m] += d[m] as f32);
                }
            }
            raw.extend(c.map(|v| (v / hit.max(1.0)).round() as u8));
            raw.push((hit / (N * N) as f32 * 255.0).round() as u8);
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let data = z.write_all(&raw).and_then(|_| z.finish()).unwrap_or_default();
    let mut o = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((side as u32).to_be_bytes());
    head.extend((side as u32).to_be_bytes());
    head.extend([8, 6, 0, 0, 0]);
    for (kind, body) in [(b"IHDR", head), (b"IDAT", data), (b"IEND", Vec::new())] {
        o.extend((body.len() as u32).to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(&body);
        o.extend(kind);
        o.extend(&body);
        o.extend(crc.sum().to_be_bytes());
    }
    o
}

/// An .ico file holding the mark in the sizes Windows uses.
fn ico() -> Vec<u8> {
    let all: Vec<(usize, Vec<u8>)> = [16, 24, 32, 48, 256].into_iter().map(|s| (s, png(s))).collect();
    let mut o = vec![0, 0, 1, 0, all.len() as u8, 0];
    let mut at = 6 + 16 * all.len();
    for (s, p) in &all {
        o.extend([(*s % 256) as u8, (*s % 256) as u8, 0, 0, 1, 0, 32, 0]);
        o.extend((p.len() as u32).to_le_bytes());
        o.extend((at as u32).to_le_bytes());
        at += p.len();
    }
    all.into_iter().for_each(|(_, p)| o.extend(p));
    o
}

/// Put the icon beside the program and add TermiPlay to Windows Terminal's list of tabs.
pub fn install() -> Result<(), String> {
    let save = |p: PathBuf, b: &[u8]| {
        p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&p, b)).map_err(|e| format!("Couldn't save {}: {e}", p.display()))
    };
    let dir = crate::store::tools_dir();
    let icon = dir.join("termi-play.ico");
    save(icon.clone(), &ico())?;
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return Ok(()) };
    let entry = serde_json::json!({"profiles": [{
        "name": "TermiPlay",
        "commandline": format!("\"{}\"", dir.join("termi-play.exe").display()),
        "icon": icon,
        "startingDirectory": "%USERPROFILE%",
        "suppressApplicationTitle": false,
        "closeOnExit": "graceful"
    }]});
    save(local.join("Microsoft/Windows Terminal/Fragments/TermiPlay/termi-play.json"), serde_json::to_string_pretty(&entry).unwrap_or_default().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Service;

    #[test]
    fn the_tab_follows_the_song_and_only_speaks_up_on_a_change() {
        let t = Track { service: Service::YouTube, id: "a".into(), title: "Come\x1b\x07 As You Are".into(), artist: "Nirvana".into(), secs: 1, cover: None };
        let mut tab = Tab::default();
        assert_eq!(tab.update(Some(&t), false, Some([1, 2, 255])), "\x1b]0;♪ Come As You Are · Nirvana\x07\x1b]4;262;rgb:01/02/ff\x07");
        assert_eq!(tab.update(Some(&t), false, Some([1, 2, 255])), "");
        assert_eq!(tab.update(Some(&t), true, Some([1, 2, 255])), "\x1b]0;Paused · Come As You Are · Nirvana\x07");
        assert_eq!(tab.update(None, true, None), "\x1b]0;TermiPlay\x07\x1b]104;262\x07");
        tab.part = "Break";
        assert_eq!(tab.update(Some(&t), true, None), "\x1b]0;Break · Paused · Come As You Are · Nirvana\x07");
        assert_eq!(tab.update(Some(&t), true, None), "");
    }

    /// cargo test -- --ignored the_icon_file
    #[test]
    #[ignore]
    fn the_icon_file() {
        let d = std::env::temp_dir();
        for s in [256, 48, 32, 20, 16] {
            std::fs::write(d.join(format!("termi-play-icon-{s}.png")), png(s)).unwrap();
        }
        std::fs::write(d.join("termi-play-icon.ico"), ico()).unwrap();
        println!("{}", d.display());
    }
}
