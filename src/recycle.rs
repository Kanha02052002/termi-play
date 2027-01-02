//! Puts a file into Windows' Recycle Bin. Where there is none, the file stays.
use crate::win;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use windows::Win32::Foundation::E_ABORT;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE};
use windows::core::{HRESULT, HSTRING, PCWSTR, Ref, Result};

pub const NO_BIN: &str = "That drive has no Recycle Bin.";
const ONLINE: &str = "A file is only online, such as with OneDrive, and not on this PC.";
const BINNED: u8 = 1;
const REFUSED: u8 = 2;
const FAILED: &str = "Windows couldn't move a file to the Recycle Bin. Another program may be using it.";

/// Windows asks this before it deletes something. Without a Recycle Bin it would delete for good, and that is refused here.
#[windows::core::implement(IFileOperationProgressSink)]
struct OnlyToTheBin(Arc<AtomicU8>);

impl IFileOperationProgressSink_Impl for OnlyToTheBin_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 != 0 {
            return Ok(());
        }
        self.0.store(REFUSED, Relaxed);
        Err(E_ABORT.into())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, r: HRESULT, there: Ref<IShellItem>) -> Result<()> {
        if r.is_ok() && !there.is_null() {
            self.0.store(BINNED, Relaxed);
        }
        Ok(())
    }
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Err(E_ABORT.into())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Takes a moment, so never on the screen's thread. Windows shows nothing and asks nothing.
pub fn recycle(p: &Path) -> std::result::Result<(), String> {
    if win::online_only(p) {
        return Err(ONLINE.into());
    }
    // No test may touch the Recycle Bin of whoever runs it.
    if cfg!(test) {
        return Err(FAILED.into());
    }
    if !win::fixed(p) {
        return Err(NO_BIN.into());
    }
    let how = Arc::new(AtomicU8::new(0));
    // SAFETY: this thread's own use of COM, given back at the end, after everything from it is gone.
    unsafe {
        let mine = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let _ = put(p, how.clone());
        if mine {
            CoUninitialize();
        }
    }
    match how.load(Relaxed) {
        BINNED => Ok(()),
        REFUSED => Err(NO_BIN.into()),
        _ => Err(FAILED.into()),
    }
}

/// # Safety
/// COM must be ready on this thread.
unsafe fn put(p: &Path, how: Arc<AtomicU8>) -> Result<()> {
    unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        op.SetOperationFlags(FILEOPERATION_FLAGS(FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0 | FOFX_RECYCLEONDELETE.0 | FOFX_EARLYFAILURE.0))?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None)?;
        let sink: IFileOperationProgressSink = OnlyToTheBin(how).into();
        op.DeleteItem(&item, &sink)?;
        op.PerformOperations()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_would_be_deleted_for_good_is_refused() {
        let sink: IFileOperationProgressSink = OnlyToTheBin(Arc::default()).into();
        // SAFETY: the answers don't look at the file.
        unsafe {
            assert_eq!(sink.PreDeleteItem(0, None).unwrap_err().code(), E_ABORT);
            assert!(sink.PreDeleteItem(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, None).is_ok());
        }
        // OneDrive marks a file that is only online like this.
        let p = std::env::temp_dir().join(format!("tp-online-{}.m4a", std::process::id()));
        std::fs::write(&p, "x").unwrap();
        let name: Vec<u16> = p.to_string_lossy().encode_utf16().chain([0]).collect();
        // SAFETY: the text ends with 0.
        assert_ne!(unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(name.as_ptr(), 0x1000) }, 0);
        let said = recycle(&p).unwrap_err();
        let _ = std::fs::remove_file(&p);
        assert!(said.contains("only online"), "{said}");
        assert!(recycle(&std::env::temp_dir().join("tp-no-such-file.m4a")).is_err(), "tests never reach the real one");
    }
}
