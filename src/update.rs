//! Getting yt-dlp and new versions. Every download is checked against a known SHA-256 before it is used.
use crate::{net, store, youtube};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

const REPO: &str = "Kanha02052002/termi-play";
const ASSET: &str = "termi-play-windows-x64.exe";

/// Counts and sums what passes through.
struct Checked<'a, R> {
    from: R,
    sum: Sha256,
    n: u64,
    stop: &'a AtomicBool,
    seen: &'a mut dyn FnMut(u64),
}

impl<R: Read> Read for Checked<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if self.stop.load(Relaxed) {
            return Err(std::io::Error::other("stopped"));
        }
        let n = self.from.read(b)?;
        self.sum.update(&b[..n]);
        self.n += n as u64;
        (self.seen)(self.n);
        Ok(n)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write a download to `to`, straight to disk. A download that isn't exactly what was expected is thrown away.
fn keep(from: impl Read, sum: &str, to: &Path, stop: &AtomicBool, seen: &mut dyn FnMut(u64)) -> Result<(), String> {
    const BROKE: &str = "The download broke off. Try again.";
    std::fs::create_dir_all(to.parent().ok_or("no folder")?).map_err(|e| format!("Couldn't save: {e}"))?;
    let part = to.with_extension("part");
    let mut c = Checked { from, sum: Sha256::new(), n: 0, stop, seen };
    let r = (|| {
        let mut f = std::fs::File::create(&part).map_err(|e| format!("Couldn't save: {e}"))?;
        std::io::copy(&mut c, &mut f).map_err(|_| BROKE)?;
        f.flush().map_err(|_| BROKE)?;
        if hex(&c.sum.finalize()) != sum.to_lowercase() {
            return Err("The download wasn't what it should be, so it was thrown away.".to_string());
        }
        Ok(())
    })();
    let r = r.and_then(|_| std::fs::rename(&part, to).map_err(|e| format!("Couldn't save: {e}")));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

fn fetch(url: &str, sum: &str, to: &Path, stop: &AtomicBool, seen: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut r = net::agent().get(url).config().timeout_recv_body(Some(Duration::from_secs(1800))).build().call().map_err(|e| net::plain(&e))?;
    if !r.status().is_success() {
        return Err(format!("The server answered {}.", r.status().as_u16()));
    }
    keep(r.body_mut().as_reader(), sum, to, stop, seen)
}

/// The sum for one file in a list of "sum  name" lines.
fn sum_of<'a>(list: &'a str, name: &str) -> Option<&'a str> {
    list.lines().filter_map(|l| l.split_once(char::is_whitespace)).find(|(s, n)| n.trim().trim_start_matches('*') == name && s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).map(|(s, _)| s)
}

/// Is version `a` newer than `b`? Both look like v1.2.3.
fn newer(a: &str, b: &str) -> bool {
    let n = |s: &str| -> Option<Vec<u32>> {
        let v: Option<Vec<u32>> = s.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect();
        v.filter(|v| v.len() == 3)
    };
    matches!((n(a), n(b)), (Some(a), Some(b)) if a > b)
}

/// The newest release: its version and the address of its files. None when nothing has been released.
fn latest(repo: &str) -> Result<Option<(String, String)>, String> {
    let mut r = net::agent().get(format!("https://api.github.com/repos/{repo}/releases/latest")).header("accept", "application/vnd.github+json").call().map_err(|e| net::plain(&e))?;
    match r.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        403 | 429 => return Err("GitHub is busy with too many requests. Try again in an hour.".into()),
        n => return Err(format!("GitHub answered {n}.")),
    }
    let v: serde_json::Value = r.body_mut().read_json().map_err(|_| "GitHub sent something unexpected.")?;
    let tag = v["tag_name"].as_str().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))).ok_or("GitHub sent something unexpected.")?;
    Ok(Some((tag.into(), format!("https://github.com/{repo}/releases/download/{tag}"))))
}

fn percent(name: &str) -> impl FnMut(u64) {
    let (name, mut told) = (name.to_string(), 0);
    move |n| {
        if n / (1 << 20) != told {
            told = n / (1 << 20);
            print!("\r  {name}: {told} MB");
            let _ = std::io::stdout().flush();
        }
    }
}

/// Get yt-dlp, or its newest version.
fn yt_dlp() -> Result<String, String> {
    let (tag, at) = latest("yt-dlp/yt-dlp")?.ok_or("yt-dlp has no release right now.")?;
    // The small edition needs Python and uses far less memory.
    let (theirs, ours) = if youtube::has_python() { ("yt-dlp", "yt-dlp.pyz") } else { ("yt-dlp.exe", "yt-dlp.exe") };
    let to = store::tools_dir().join(ours);
    let list = net::bytes(&format!("{at}/SHA2-256SUMS"), 100_000)?;
    let list = String::from_utf8_lossy(&list).into_owned();
    let sum = sum_of(&list, theirs).ok_or("yt-dlp's list of checksums is missing this file.")?;
    if std::fs::read(&to).is_ok_and(|b| hex(&Sha256::digest(&b)) == sum) {
        return Ok(format!("yt-dlp is up to date ({tag})."));
    }
    fetch(&format!("{at}/{theirs}"), sum, &to, &AtomicBool::new(false), &mut percent("yt-dlp"))?;
    Ok(format!("\ryt-dlp is now {tag}."))
}

fn old(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

/// Put the new program where the running one is. Windows lets a running program be renamed, not replaced.
fn swap(new: &Path, exe: &Path) -> Result<(), String> {
    let old = old(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| format!("The old version couldn't be moved: {e}"))?;
    std::fs::rename(new, exe).map_err(|e| {
        let _ = std::fs::rename(&old, exe);
        format!("The new version couldn't be put in place: {e}")
    })
}

/// Remove what an update left behind.
pub fn sweep() {
    if let Ok(e) = std::env::current_exe() {
        let _ = std::fs::remove_file(old(&e));
    }
}

fn program() -> Result<String, String> {
    let now = env!("CARGO_PKG_VERSION");
    let Some((tag, at)) = latest(REPO)? else { return Ok(format!("TermiPlay {now}: nothing newer has been released.")) };
    if !newer(&tag, now) {
        return Ok(format!("TermiPlay is up to date ({now})."));
    }
    let list = net::bytes(&format!("{at}/SHA256SUMS"), 100_000)?;
    let list = String::from_utf8_lossy(&list).into_owned();
    let sum = sum_of(&list, ASSET).ok_or("This release has no checksum, so it wasn't installed.")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new = exe.with_extension("next");
    fetch(&format!("{at}/{ASSET}"), sum, &new, &AtomicBool::new(false), &mut percent("TermiPlay"))?;
    swap(&new, &exe)?;
    Ok(format!("\rTermiPlay is now {tag}. Open it again to use it."))
}

/// `termi-play update`
pub fn update() -> Result<(), String> {
    let (a, b) = (program(), yt_dlp());
    let mut bad = Vec::new();
    for (name, r) in [("TermiPlay", a), ("yt-dlp", b)] {
        match r {
            Ok(s) => println!("{s}"),
            Err(e) => bad.push(format!("{name} wasn't updated. {e}")),
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(bad.join("\n")) }
}

/// `termi-play setup`: what the installer runs.
pub fn setup() -> Result<(), String> {
    crate::tab::install()?;
    println!("{}", yt_dlp()?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("termi-play-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn versions() {
        assert!(newer("v0.2.0", "0.1.9") && newer("0.10.0", "0.9.0") && newer("v1.0.0", "0.99.99"));
        assert!(!newer("v0.1.0", "0.1.0") && !newer("v0.0.9", "0.1.0") && !newer("nightly", "0.1.0") && !newer("v1", "0.1.0"));
    }

    #[test]
    fn checksums_are_found_by_exact_name() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let l = format!("{a}  yt-dlp.exe\n{b} *yt-dlp\nzz  yt-dlp_x\n");
        assert_eq!((sum_of(&l, "yt-dlp"), sum_of(&l, "yt-dlp.exe"), sum_of(&l, "yt-dlp_x")), (Some(&*b), Some(&*a), None));
    }

    #[test]
    fn only_the_expected_bytes_are_kept() {
        let d = dir("keep");
        let (to, go) = (d.join("x.bin"), AtomicBool::new(false));
        let sum = hex(&Sha256::digest(b"hello"));
        keep(&b"hello"[..], &sum, &to, &go, &mut |_| {}).unwrap();
        assert!(keep(&b"hellO"[..], &sum, &to, &go, &mut |_| {}).is_err());
        assert!(keep(&b"hello"[..], &sum, &to, &AtomicBool::new(true), &mut |_| {}).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"hello");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_swap_leaves_the_old_program() {
        let d = dir("swap");
        let (exe, new) = (d.join("p.exe"), d.join("p.next"));
        std::fs::write(&exe, b"1").unwrap();
        assert!(swap(&new, &exe).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"1");
        std::fs::write(&new, b"2").unwrap();
        swap(&new, &exe).unwrap();
        assert_eq!((std::fs::read(&exe).unwrap(), std::fs::read(old(&exe)).unwrap()), (b"2".to_vec(), b"1".to_vec()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
