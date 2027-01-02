//! Noise control of AirPods through PodPC (github.com/jallkay/PodPC), when the user has installed it himself. Windows gives
//! programs no way to the AirPods' own channel; PodPC has one. Nothing of it is installed, downloaded or started from here.
//!
//! What its command says is little: 0 means that the running PodPC got the wish, 1 that PodPC isn't running. Whether the AirPods
//! followed, which modes they accept and which one is on now it doesn't say, so this doesn't either.
//! Untried with a real PodPC and real AirPods; read from the source of version 0.14.3.
use super::{Control, What};
use crate::win;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const NAMES: [&str; 4] = ["Off", "Noise cancelling", "Transparency", "Adaptive"];
const WORDS: [&str; 4] = ["off", "anc", "transparency", "adaptive"];
const LIMIT: Duration = Duration::from_secs(5);

pub struct PodPc {
    exe: PathBuf,
}

/// PodPC, if its own setup installed it for this Windows user. Asks the registry and the disk, so not while drawing.
pub fn there() -> Option<PodPc> {
    from_entry(entry).map(|exe| PodPc { exe })
}

impl PodPc {
    /// Whether the part of PodPC that reaches the AirPods runs. It is optional in PodPC's setup. Quick, but not while drawing.
    pub fn ready(&self) -> bool {
        service()
    }

    /// Always all four: AirPods refuse silently what they can't do. What is on now is never known.
    pub fn control(&self) -> Control {
        Control { what: What::Noise, choices: NAMES.to_vec(), now: None }
    }

    /// Hand the wish to PodPC. Ok means handed over, not that the AirPods did it.
    /// Waits for PodPC's command, up to 5 seconds: never call this on the thread that draws.
    pub fn set(&self, choice: usize) -> Result<(), String> {
        let word = WORDS.get(choice).ok_or("There is no such choice.")?;
        if !self.ready() {
            return Err("PodPC is installed, but its Bluetooth service isn't running. It is the \"hand-over\" part of PodPC's setup.".into());
        }
        run(&self.exe, word, LIMIT)
    }
}

/// The full path from the uninstall entry. `get` reads one of its values.
fn from_entry(get: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let is = |value: &str, want: &str| get(value).is_some_and(|v| v == want);
    if !is("DisplayName", "PodPC") || !is("Publisher", "jallkay") {
        return None;
    }
    // Older ones were not read, and one that doesn't know these words would open its window instead.
    let version = get("DisplayVersion")?;
    let mut parts = version.split('.').map(|n| n.parse::<u32>().ok());
    if (parts.next()??, parts.next()??) < (0, 14) {
        return None;
    }
    let home = PathBuf::from(get("InstallLocation")?);
    // A whole path on a drive of this PC, without any "..".
    let drive = matches!(home.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    if !drive || !home.is_absolute() || home.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let exe = home.join("PodPC.exe");
    (exe.is_file() && !win::far(&exe)).then_some(exe)
}

fn entry(value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    text(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PodPC", value)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn text(root: windows_sys::Win32::System::Registry::HKEY, key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    let mut b = [0u16; 512];
    let mut size = size_of_val(&b) as u32;
    let r = unsafe { RegGetValueW(root, wide(key).as_ptr(), wide(value).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), b.as_mut_ptr().cast(), &mut size) };
    let end = b.iter().position(|c| *c == 0)?;
    (r == 0).then(|| String::from_utf16(&b[..end]).ok()).flatten()
}

fn service() -> bool {
    pipe(r"\\.\pipe\PodPCProxy")
}

/// Whether a program offers this pipe. It is not opened.
fn pipe(name: &str) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_SEM_TIMEOUT, GetLastError};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
    // "Timeout": it is there, and busy.
    unsafe { WaitNamedPipeW(wide(name).as_ptr(), 1) != 0 || GetLastError() == ERROR_SEM_TIMEOUT }
}

fn run(exe: &Path, word: &str, limit: Duration) -> Result<(), String> {
    let mut c = Command::new(exe);
    // All three closed: PodPC writes into the console of the program that started it, which is our screen.
    c.arg(word).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    win::no_window(&mut c);
    let mut child = c.spawn().map_err(|e| format!("PodPC couldn't be started: {e}"))?;
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                return match s.code() {
                    Some(0) => Ok(()),
                    Some(1) => Err("PodPC isn't running. Start it, then try again.".into()),
                    n => Err(format!("PodPC's command failed ({}).", n.unwrap_or(-1))),
                };
            }
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                // Only the command that was started here, not the PodPC that runs.
                let _ = child.kill();
                let _ = child.wait();
                return Err("PodPC didn't answer in time.".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Starting a program takes seconds when the whole suite runs on a busy PC.
    const LONG: Duration = Duration::from_secs(60);

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("termi-play-podpc-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        /// A program that stands in for PodPC.
        fn fake(&self, body: &str) -> PathBuf {
            let p = self.0.join("fake.cmd");
            std::fs::write(&p, format!("@echo off\r\n{body}\r\n")).unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn podpc_is_found_by_its_entry_only() {
        let d = Dir::new("find");
        let home = d.0.to_str().unwrap().to_string();
        let find = |change: &str, to: Option<&str>| {
            from_entry(|v| {
                if v == change {
                    return to.map(String::from);
                }
                Some(match v {
                    "DisplayName" => "PodPC".into(),
                    "Publisher" => "jallkay".into(),
                    "DisplayVersion" => "0.14.3".into(),
                    "InstallLocation" => home.clone(),
                    _ => return None,
                })
            })
        };
        assert_eq!(find("", None), None, "the file is not there");
        std::fs::write(d.0.join("PodPC.exe"), b"").unwrap();
        assert_eq!(find("", None), Some(d.0.join("PodPC.exe")));
        assert!(find("DisplayVersion", Some("1.0")).is_some());
        for (value, to) in [("DisplayName", "PodPC 2"), ("Publisher", "someone"), ("DisplayVersion", "0.13.1"), ("DisplayVersion", "new"), ("InstallLocation", ""), ("InstallLocation", "."), ("InstallLocation", r"\\server\share"), ("InstallLocation", r"C:app"), ("InstallLocation", r"\app")] {
            assert_eq!(find(value, Some(to)), None, "{value} {to}");
        }
        assert_eq!(find("InstallLocation", Some(&format!(r"{home}\..\{}", d.0.file_name().unwrap().to_str().unwrap()))), None);
        for value in ["DisplayName", "Publisher", "DisplayVersion", "InstallLocation"] {
            assert_eq!(find(value, None), None, "{value}");
        }
    }

    #[test]
    fn podpc_gets_the_right_word() {
        let d = Dir::new("word");
        let exe = d.fake(r#"echo said %* > "%~dp0got.txt""#);
        for w in WORDS {
            assert_eq!(run(&exe, w, LONG), Ok(()));
            assert_eq!(std::fs::read_to_string(d.0.join("got.txt")).unwrap().trim(), format!("said {w}"));
        }
        assert_eq!((NAMES[1], WORDS[1]), ("Noise cancelling", "anc"));
    }

    #[test]
    fn podpc_failures_are_told() {
        let d = Dir::new("fail");
        assert!(run(&d.fake("exit /b 1"), "anc", LONG).unwrap_err().contains("isn't running"));
        assert!(run(&d.fake("exit /b 7"), "anc", LONG).unwrap_err().contains('7'));
        assert!(run(&d.0.join("none.exe"), "anc", LONG).is_err());
        // Never ends by itself, and needs no other program that could fail on its own.
        let slow = d.fake(":again\r\ngoto again");
        let start = Instant::now();
        assert_eq!(run(&slow, "anc", Duration::from_millis(300)), Err("PodPC didn't answer in time.".into()));
        assert!(start.elapsed() < Duration::from_secs(15));
        // Its words don't fill anything up.
        assert_eq!(run(&d.fake("for /l %%i in (1,1,3000) do echo Noise control: anc, and some more words to fill a pipe"), "anc", LONG), Ok(()));
    }

    #[test]
    fn podpc_never_claims_a_mode() {
        let p = PodPc { exe: PathBuf::from(r"C:\none\PodPC.exe") };
        let c = p.control();
        assert_eq!((c.what, c.choices.len(), c.now), (What::Noise, 4, None));
        assert!(p.set(4).is_err());
    }

    #[test]
    fn podpc_pipe_of_a_service() {
        assert!(!pipe(r"\\.\pipe\termi-play-no-such-pipe"));
        // Windows' own, always there.
        assert!(pipe(r"\\.\pipe\lsass"));
    }

    #[test]
    fn podpc_reads_an_entry() {
        use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        assert!(text(HKEY_LOCAL_MACHINE, key, "ProductName").is_some_and(|s| s.starts_with("Windows") && !s.contains('\0')));
        assert_eq!(text(HKEY_LOCAL_MACHINE, key, "termi-play has no such value"), None);
    }
}
