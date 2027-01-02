//! The few things asked of Windows directly: memory limits and figures, hidden helper windows, stored logins.
use std::path::{Component, Path, Prefix};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};
use windows_sys::Win32::System::Memory::{QUOTA_LIMITS_HARDWS_MAX_ENABLE, QUOTA_LIMITS_HARDWS_MIN_DISABLE, SetProcessWorkingSetSizeEx};
use windows_sys::Win32::System::ProcessStatus::{K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, SetThreadPriority, THREAD_PRIORITY_LOWEST};

/// Start a helper without a flash of a console window.
pub fn no_window(c: &mut Command) {
    c.creation_flags(0x0800_0000);
}

fn limit(process: HANDLE, mb: usize) {
    unsafe { SetProcessWorkingSetSizeEx(process, 1 << 20, mb << 20, QUOTA_LIMITS_HARDWS_MAX_ENABLE | QUOTA_LIMITS_HARDWS_MIN_DISABLE) };
}

/// Let everything else go before this thread.
pub fn behind() {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// Whether a file is on another computer. May ask the disk, so not while drawing.
pub fn far(file: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const REMOTE: u32 = 4;
    let there = |p: &Path| match p.components().next() {
        Some(Component::Prefix(d)) => match d.kind() {
            Prefix::Disk(c) | Prefix::VerbatimDisk(c) => unsafe { GetDriveTypeW([c as u16, b':' as u16, b'\\' as u16, 0].as_ptr()) == REMOTE },
            _ => true,
        },
        _ => false,
    };
    // A link on this PC can lead away from it.
    there(file) || std::fs::canonicalize(file).is_ok_and(|p| there(&p))
}

/// Whether only the name of a file is here and its bytes are with OneDrive or the like.
pub fn online_only(file: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(file).is_ok_and(|m| m.file_attributes() & ONLINE_ONLY != 0)
}

const ONLINE_ONLY: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// Whether a file is really here, on a drive that is built in: not on a stick, and not only online. May ask the disk.
pub fn fixed(file: &Path) -> bool {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const FIXED: u32 = 3;
    if far(file) {
        return false;
    }
    // Behind a link there can be another drive.
    let Ok(real) = std::fs::canonicalize(file) else { return false };
    let root: Vec<u16> = real.components().next().into_iter().flat_map(|d| d.as_os_str().encode_wide()).skip_while(|c| *c == b'\\' as u16 || *c == b'?' as u16).chain([b'\\' as u16, 0]).collect();
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == FIXED && std::fs::metadata(&real).is_ok_and(|m| m.file_attributes() & ONLINE_ONLY == 0)
}

/// False while the PC runs on its battery.
pub fn mains() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        GetSystemPowerStatus(&mut s) == 0 || s.ACLineStatus != 0
    }
}

/// Whether Windows has a connection. It is asked on this PC; nothing is sent.
pub fn online() -> bool {
    use windows_sys::Win32::Networking::WinInet::InternetGetConnectedState;
    let mut how = 0;
    unsafe { InternetGetConnectedState(&mut how, 0) != 0 }
}

/// Give memory that is no longer used back to Windows.
pub fn trim() {
    unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
}

/// Let waits end on the millisecond while something moves on screen. Otherwise Windows rounds them to about 15 ms, and frames come unevenly.
pub fn fine(on: bool) {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(on, Relaxed) != on {
        unsafe { if on { timeBeginPeriod(1) } else { timeEndPeriod(1) } };
    }
}

/// The same for a helper.
pub fn trim_child(c: &Child) {
    unsafe { K32EmptyWorkingSet(c.as_raw_handle()) };
}

/// A helper program and everything it starts. Dropping this ends them all.
pub struct Job(HANDLE);

// SAFETY: a job handle belongs to the process, not to the thread that made it.
unsafe impl Send for Job {}

impl Job {
    pub fn new(child: &Child, mb: usize) -> Job {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut i: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const i).cast(), size_of_val(&i) as u32);
            AssignProcessToJobObject(job, child.as_raw_handle());
            if mb > 0 {
                limit(child.as_raw_handle(), mb);
            }
            Job(job)
        }
    }
    pub fn unlimited(child: &Child) -> Job {
        Job::new(child, 0)
    }
    /// Limit the processes the helper has started since.
    pub fn limit_children(&self, child: &Child, mb: usize) {
        for id in family(child.id()).into_iter().skip(1) {
            unsafe {
                let h = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
                if !h.is_null() {
                    limit(h, mb);
                    CloseHandle(h);
                }
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Whether a process with this number is running. When Windows doesn't say, it is.
pub fn alive(id: u32) -> bool {
    let mut found = false;
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(s, &mut e);
        found |= ok == 0;
        while ok != 0 {
            found |= e.th32ProcessID == id;
            ok = Process32NextW(s, &mut e);
        }
        CloseHandle(s);
    }
    found
}

/// A process and everything below it.
fn family(root: u32) -> Vec<u32> {
    let mut all = Vec::new();
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(s, &mut e);
        while ok != 0 {
            all.push((e.th32ParentProcessID, e.th32ProcessID));
            ok = Process32NextW(s, &mut e);
        }
        CloseHandle(s);
    }
    let mut o = vec![root];
    let mut i = 0;
    while i < o.len() {
        let p = o[i];
        // Process numbers are used again, so a family could seem to go in circles.
        let more: Vec<u32> = all.iter().filter(|(pp, id)| *pp == p && !o.contains(id)).map(|(_, id)| *id).collect();
        o.extend(more);
        i += 1;
    }
    o
}

/// Physical memory in MB used by termi-play and its helpers.
pub fn memory_mb() -> u32 {
    let mut sum = 0;
    for id in family(unsafe { GetCurrentProcessId() }) {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
            if h.is_null() {
                continue;
            }
            let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            c.cb = size_of_val(&c) as u32;
            if K32GetProcessMemoryInfo(h, &mut c, c.cb) != 0 {
                sum += c.WorkingSetSize;
            }
            CloseHandle(h);
        }
    }
    (sum / (1 << 20)) as u32
}

/// The program that opens web pages.
pub fn default_browser() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    let (mut b, mut n) = ([0u16; 1024], 1024u32);
    let r = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, wide("https").as_ptr(), wide("open").as_ptr(), b.as_mut_ptr(), &mut n) };
    (r == 0 && n > 1).then(|| std::ffi::OsString::from_wide(&b[..n as usize - 1]).into())
}

/// Encrypt or decrypt with a key only this Windows user has.
fn protect(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
    let i = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
    let mut o = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    unsafe {
        let ok = if lock {
            CryptProtectData(&i, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut o)
        } else {
            CryptUnprotectData(&i, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut o)
        };
        if ok == 0 || o.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec();
        LocalFree(o.pbData.cast());
        Some(v)
    }
}

pub fn lock(data: &[u8]) -> Option<Vec<u8>> {
    protect(data, true)
}

pub fn unlock(data: &[u8]) -> Option<Vec<u8>> {
    protect(data, false)
}

/// Open a web page in the browser.
pub fn open_page(url: &str) {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

/// The text on the clipboard.
pub fn clipboard() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const TEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(TEXT);
        let p: *const u16 = if h.is_null() { std::ptr::null() } else { GlobalLock(h).cast() };
        let mut out = None;
        if !p.is_null() {
            let all = std::slice::from_raw_parts(p, (GlobalSize(h) / 2).min(500_000));
            out = Some(String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(all.len())]));
            GlobalUnlock(h);
        }
        CloseClipboard();
        out
    }
}

// ---- stored logins, in Windows Credential Manager ----

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn save_secret(name: &str, secret: &[u8]) -> Result<(), String> {
    let (mut target, mut user) = (wide(&format!("termi-play/{name}")), wide("termi-play"));
    let c = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        Comment: std::ptr::null_mut(),
        LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
        CredentialBlobSize: secret.len() as u32,
        CredentialBlob: secret.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: std::ptr::null_mut(),
        UserName: user.as_mut_ptr(),
    };
    if unsafe { CredWriteW(&c, 0) } != 0 { Ok(()) } else { Err("Windows couldn't store the login.".into()) }
}

pub fn read_secret(name: &str) -> Option<Vec<u8>> {
    let mut p: *mut CREDENTIALW = std::ptr::null_mut();
    unsafe {
        if CredReadW(wide(&format!("termi-play/{name}")).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
            return None;
        }
        let v = std::slice::from_raw_parts((*p).CredentialBlob, (*p).CredentialBlobSize as usize).to_vec();
        CredFree(p.cast());
        Some(v)
    }
}

pub fn forget_secret(name: &str) {
    unsafe { CredDeleteW(wide(&format!("termi-play/{name}")).as_ptr(), CRED_TYPE_GENERIC, 0) };
}

/// Whether Windows says that this connection costs by the amount, has a limit, or is abroad. False when it can't say.
pub fn metered() -> bool {
    use windows::Win32::Networking::NetworkListManager::{INetworkCostManager, NLM_CONNECTION_COST_FIXED, NLM_CONNECTION_COST_OVERDATALIMIT, NLM_CONNECTION_COST_ROAMING, NLM_CONNECTION_COST_VARIABLE, NetworkListManager};
    use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
    let costs = [NLM_CONNECTION_COST_FIXED, NLM_CONNECTION_COST_OVERDATALIMIT, NLM_CONNECTION_COST_ROAMING, NLM_CONNECTION_COST_VARIABLE].iter().fold(0, |all, c| all | c.0 as u32);
    unsafe {
        let mine = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut cost = 0;
        if let Ok(m) = CoCreateInstance::<_, INetworkCostManager>(&NetworkListManager, None, CLSCTX_ALL) {
            let _ = m.GetCost(&mut cost, std::ptr::null());
        }
        if mine {
            CoUninitialize();
        }
        cost & costs != 0
    }
}

/// Seconds from world time to the time of this PC, now.
pub fn zone() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    unsafe {
        let mut z: TIME_ZONE_INFORMATION = std::mem::zeroed();
        // 1 is winter time, 2 is summer time.
        let more = match GetTimeZoneInformation(&mut z) { 1 => z.StandardBias, 2 => z.DaylightBias, u32::MAX => return 0, _ => 0 };
        -60 * (z.Bias + more) as i64
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_time_zone_is_told() {
        let z = super::zone();
        println!("{z} seconds from world time");
        assert!(z % 900 == 0 && z.abs() <= 14 * 3600);
    }

    use super::*;

    #[test]
    fn only_files_on_drives_that_are_built_in_are_read_ahead() {
        let p = std::env::temp_dir().join(format!("tp-fixed-{}", std::process::id()));
        assert!(!fixed(&p), "it isn't there");
        std::fs::write(&p, "a").unwrap();
        assert!(fixed(&p));
        let _ = std::fs::remove_file(&p);
        assert!(!fixed(Path::new("\\\\server\\music\\a.mp3")) && !fixed(Path::new("")));
        // What they say depends on the PC; they only have to answer.
        let _ = (mains(), online());
    }

    #[test]
    fn secrets_round_trip() {
        let name = format!("test-{}", std::process::id());
        save_secret(&name, b"abc").unwrap();
        assert_eq!(read_secret(&name).as_deref(), Some(&b"abc"[..]));
        forget_secret(&name);
        assert!(read_secret(&name).is_none());
    }

    #[test]
    fn a_locked_login_opens_again() {
        let l = lock(b"secret").unwrap();
        assert!(!l.windows(6).any(|w| w == b"secret"));
        assert_eq!(unlock(&l).unwrap(), b"secret");
        assert!(unlock(b"rubbish").is_none());
    }

    #[test]
    fn a_dropped_job_ends_its_program() {
        let mut c = Command::new("ping");
        c.args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null());
        let mut child = c.spawn().unwrap();
        assert!(memory_mb() > 0);
        drop(Job::new(&child, 20));
        for _ in 0..50 {
            if child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = child.kill();
        panic!("still running");
    }
}
