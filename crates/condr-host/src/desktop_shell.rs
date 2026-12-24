//! Windows' shell showing a folder in the file manager the person chose there (ADR 0110).
//! `explorer.exe` itself always is File Explorer.
#![allow(unsafe_code)] // The shell's API has no safe wrapper.

use std::io;
use std::path::Path;
use std::ptr::{null, null_mut};
use widestring::U16CString;
use windows_sys::Win32::Foundation::E_ABORT;
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::{
    ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Opens `folder` with its default verb, not `open`: a file manager may make a verb of its
/// own the default.
pub fn open_folder(folder: &Path) -> io::Result<()> {
    on_shell_thread(folder, |name| {
        // SAFETY: `name` is NUL-terminated and outlives the call; the rest may be null.
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                null(),
                name.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize > 32 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    })
}

/// Shows `path` selected in its folder, or only the folder where the default file manager
/// takes no selection.
pub fn select_item(path: &Path) -> io::Result<()> {
    on_shell_thread(path, |name| {
        let mut item = null_mut();
        // SAFETY: `name` is NUL-terminated and `item` receives a list this function frees.
        hresult(unsafe {
            SHParseDisplayName(name.as_ptr(), null_mut(), &raw mut item, 0, null_mut())
        })?;
        // SAFETY: `item` is the list just made; naming no children selects it in its parent.
        let shown = unsafe { SHOpenFolderAndSelectItems(item, 0, null(), 0) };
        // SAFETY: freed once, after its last use.
        unsafe { ILFree(item) };
        // The folder is open by then, in a file manager that takes no selection.
        if shown == E_ABORT {
            return Ok(());
        }
        hresult(shown)
    })
}

fn hresult(code: i32) -> io::Result<()> {
    if code < 0 {
        Err(io::Error::from_raw_os_error(code))
    } else {
        Ok(())
    }
}

/// Runs `show` on a thread of its own with the apartment shell extensions ask for, whatever
/// the caller's thread was set up with.
fn on_shell_thread(
    path: &Path,
    show: impl FnOnce(&U16CString) -> io::Result<()> + Send,
) -> io::Result<()> {
    let name = U16CString::from_os_str(path).map_err(io::Error::other)?;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let model = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
                // SAFETY: a new thread, whose successful call is paired with `CoUninitialize`.
                hresult(unsafe { CoInitializeEx(null(), model) })?;
                let shown = show(&name);
                // SAFETY: as above.
                unsafe { CoUninitialize() };
                shown
            })
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the shell thread panicked")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_item_is_an_error_and_opens_nothing() {
        let missing = std::env::temp_dir().join("condr-no-such-folder");
        assert!(open_folder(&missing).is_err());
        assert!(select_item(&missing).is_err());
    }
}
