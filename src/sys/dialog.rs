//! File dialogs. They block, so call them from a worker thread.

use super::{from_pwstr, wide};
use std::path::PathBuf;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::PCWSTR;

/// Runs `f` on its own thread, because dialogs need a single-threaded apartment.
fn sta<T: Send>(f: impl FnOnce() -> Option<T> + Send) -> Option<T> {
    std::thread::scope(|s| {
        s.spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
            let r = f();
            CoUninitialize();
            r
        })
        .join()
        .ok()
        .flatten()
    })
}

unsafe fn result(d: &IFileDialog, kinds: &[(&str, &str)], name: &str) -> Option<PathBuf> {
    let text: Vec<_> = kinds.iter().map(|(n, p)| (wide(n), wide(p))).collect();
    let specs: Vec<_> = text.iter().map(|(n, p)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(p.as_ptr()) }).collect();
    unsafe {
        d.SetFileTypes(&specs).ok()?;
        let n = wide(name);
        let _ = d.SetFileName(PCWSTR(n.as_ptr()));
        if let Some(e) = kinds.first().and_then(|k| k.1.strip_prefix("*.")) {
            let e = wide(e);
            // Keeps the extension in step with the chosen file type.
            let _ = d.SetDefaultExtension(PCWSTR(e.as_ptr()));
        }
        // Owned by our window, so that the dialog cannot get lost behind it.
        d.Show(Some(GetForegroundWindow())).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = from_pwstr(p);
        CoTaskMemFree(Some(p.0 as *const _));
        Some(PathBuf::from(s))
    }
}

/// `kinds`: description and pattern, e.g. `("Web page", "*.html")`.
pub fn save(name: &str, kinds: &[(&str, &str)]) -> Option<PathBuf> {
    sta(|| unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        result(&windows::core::Interface::cast(&d).ok()?, kinds, name)
    })
}

pub fn open(kinds: &[(&str, &str)]) -> Option<PathBuf> {
    sta(|| unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        result(&windows::core::Interface::cast(&d).ok()?, kinds, "")
    })
}
