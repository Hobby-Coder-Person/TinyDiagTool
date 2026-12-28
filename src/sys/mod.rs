//! Thin, safe-to-use wrappers over the Windows API shared by all collectors.

pub mod dialog;
pub mod exec;
pub mod reg;
pub mod sign;
pub mod task;
pub mod token;
pub mod wmi;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::PWSTR;

/// UTF-16, NUL-terminated.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Converts up to the first NUL (or the whole slice).
pub fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

/// # Safety
/// `p` must be null or point to a NUL-terminated string.
pub unsafe fn from_pwstr(p: PWSTR) -> String {
    if p.is_null() { String::new() } else { unsafe { String::from_utf16_lossy(p.as_wide()) } }
}

/// Owned kernel handle, closed on drop.
pub struct Handle(pub HANDLE);

impl Handle {
    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

/// COM apartment for the current thread. Balances only its own successful init.
pub struct Com(bool);

impl Com {
    pub fn init() -> Self {
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

pub fn filetime(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// FILETIME ticks (100 ns since 1601) to Unix seconds.
pub fn filetime_to_unix(ft: u64) -> i64 {
    (ft / 10_000_000) as i64 - 11_644_473_600
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `YYYY-MM-DD HH:MM:SS` in the machine's local time.
pub fn local_time(unix: i64) -> String {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    if unix <= 0 {
        return String::new();
    }
    let ticks = (unix + 11_644_473_600) as u64 * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            return String::new();
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond)
}

/// Expands `%VARIABLES%` in a path or command line.
pub fn expand_env(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.to_owned();
    }
    let src = wide(s);
    let src = windows::core::PCWSTR(src.as_ptr());
    unsafe {
        let n = ExpandEnvironmentStringsW(src, None);
        if n == 0 {
            return s.to_owned();
        }
        let mut buf = vec![0u16; n as usize];
        ExpandEnvironmentStringsW(src, Some(&mut buf));
        from_wide(&buf)
    }
}

/// Asks Windows itself: a program that starts TDT may leave out environment variables.
pub fn computer_name() -> String {
    use windows::Win32::System::SystemInformation::{ComputerNameNetBIOS, GetComputerNameExW};
    let mut b = [0u16; 64];
    let mut n = b.len() as u32;
    let ok = unsafe { GetComputerNameExW(ComputerNameNetBIOS, Some(windows::core::PWSTR(b.as_mut_ptr())), &mut n) }.is_ok();
    if ok { from_wide(&b) } else { String::new() }
}

pub fn windows_dir() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())
}

/// Opens a file, folder, URL or control panel item with its default handler.
pub fn shell_open(target: &str, args: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};
    let (t, a) = (wide(target), wide(args));
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR(a.as_ptr()), None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err(format!("Could not open {target}")) }
}

/// Shows a file selected in Explorer.
pub fn reveal(path: &str) -> Result<(), String> {
    shell_open("explorer.exe", &format!("/select,\"{path}\""))
}

/// Human text for a Win32 error code.
pub fn win_error(code: u32) -> String {
    let e = windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code));
    let m = e.message();
    if m.is_empty() { format!("error {code}") } else { format!("{} ({code})", m.trim()) }
}

/// Human text for an error, without the HRESULT noise.
pub fn err_text(e: &windows::core::Error) -> String {
    let m = e.message();
    let m = m.trim();
    if m.is_empty() { format!("error 0x{:08X}", e.code().0) } else { m.to_owned() }
}
