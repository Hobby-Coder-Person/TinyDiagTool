//! Top-level windows and what can be done to them.

use crate::sys::{err_text, from_wide};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub class: String,
    pub pid: u32,
    /// x, y, width, height
    pub rect: [i32; 4],
    pub visible: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub topmost: bool,
    pub click_through: bool,
    pub framed: bool,
    pub opacity: u8,
    pub hung: bool,
    pub on_screen: bool,
}

fn h(w: isize) -> HWND {
    HWND(w as *mut _)
}

/// `all` includes hidden windows and those without a title.
pub fn list(all: bool) -> Vec<Win> {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> windows::core::BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(w) };
        true.into()
    }
    let mut v: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v.into_iter().filter_map(read).filter(|w| all || (w.visible && !w.title.is_empty() && w.class != "Progman")).collect()
}

fn read(w: HWND) -> Option<Win> {
    unsafe {
        let mut t = [0u16; 512];
        // Internal text; never sends a message, so hung programs cannot block it.
        let n = InternalGetWindowText(w, &mut t);
        let mut c = [0u16; 256];
        GetClassNameW(w, &mut c);
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        let mut cloaked = 0u32;
        // Suspended store apps and windows on other desktops are "visible" but cloaked.
        let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(w, GWL_EXSTYLE) as u32);
        let style = WINDOW_STYLE(GetWindowLongPtrW(w, GWL_STYLE) as u32);
        let mut alpha = 255;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        if ex.contains(WS_EX_LAYERED)
            && (GetLayeredWindowAttributes(w, None, Some(&mut alpha), Some(&mut flags)).is_err() || !flags.contains(LWA_ALPHA))
        {
            alpha = 255;
        }
        Some(Win {
            hwnd: w.0 as isize,
            title: String::from_utf16_lossy(&t[..n.max(0) as usize]),
            class: from_wide(&c),
            pid,
            rect: [r.left, r.top, r.right - r.left, r.bottom - r.top],
            visible: IsWindowVisible(w).as_bool() && cloaked == 0,
            minimized: IsIconic(w).as_bool(),
            maximized: IsZoomed(w).as_bool(),
            topmost: ex.contains(WS_EX_TOPMOST),
            click_through: ex.contains(WS_EX_TRANSPARENT),
            framed: style.contains(WS_CAPTION),
            opacity: alpha,
            hung: IsHungAppWindow(w).as_bool(),
            on_screen: !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid(),
        })
    }
}

/// Monitor areas as x, y, width, height.
pub fn monitors() -> Vec<[i32; 4]> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> windows::core::BOOL {
        unsafe {
            let r = *r;
            (*(l.0 as *mut Vec<[i32; 4]>)).push([r.left, r.top, r.right - r.left, r.bottom - r.top]);
        }
        true.into()
    }
    let mut v = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

pub enum Show {
    Minimize,
    Maximize,
    Restore,
    Hide,
    Unhide,
}

pub fn show(w: isize, s: Show) {
    let c = match s {
        Show::Minimize => SW_MINIMIZE,
        Show::Maximize => SW_MAXIMIZE,
        Show::Restore => SW_RESTORE,
        Show::Hide => SW_HIDE,
        Show::Unhide => SW_SHOW,
    };
    // Asynchronous: a hung window must not hang us.
    unsafe {
        let _ = ShowWindowAsync(h(w), c);
    }
}

pub fn focus(w: isize) {
    unsafe {
        if IsIconic(h(w)).as_bool() {
            let _ = ShowWindowAsync(h(w), SW_RESTORE);
        }
        let _ = SetForegroundWindow(h(w));
    }
}

pub fn close(w: isize) -> Result<(), String> {
    unsafe { PostMessageW(Some(h(w)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|e| err_text(&e))
}

fn set_pos(w: isize, after: Option<HWND>, r: [i32; 4], flags: SET_WINDOW_POS_FLAGS) -> Result<(), String> {
    unsafe { SetWindowPos(h(w), after, r[0], r[1], r[2], r[3], flags | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) }.map_err(|e| err_text(&e))
}

pub fn set_topmost(w: isize, on: bool) -> Result<(), String> {
    set_pos(w, Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }), [0; 4], SWP_NOMOVE | SWP_NOSIZE)
}

pub fn place(w: isize, r: [i32; 4]) -> Result<(), String> {
    set_pos(w, None, r, SWP_NOZORDER)
}

/// Brings a lost window to the middle of the main monitor.
pub fn center(x: &Win) -> Result<(), String> {
    if x.minimized || x.maximized {
        show(x.hwnd, Show::Restore);
    }
    let mut a = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut a as *mut _ as *mut _), Default::default()) }.map_err(|e| err_text(&e))?;
    let (aw, ah) = (a.right - a.left, a.bottom - a.top);
    let (w, hh) = (x.rect[2].clamp(200, aw), x.rect[3].clamp(120, ah));
    place(x.hwnd, [a.left + (aw - w) / 2, a.top + (ah - hh) / 2, w, hh])
}

fn style(w: isize, index: WINDOW_LONG_PTR_INDEX, set: u32, clear: u32) -> Result<(), String> {
    unsafe {
        let old = GetWindowLongPtrW(h(w), index) as u32;
        let new = (old | set) & !clear;
        if new != old {
            SetLastError(WIN32_ERROR(0));
            if SetWindowLongPtrW(h(w), index, new as isize) == 0 && GetLastError().0 != 0 {
                return Err(crate::sys::win_error(GetLastError().0));
            }
        }
    }
    Ok(())
}

pub fn set_opacity(w: isize, a: u8) -> Result<(), String> {
    style(w, GWL_EXSTYLE, WS_EX_LAYERED.0, 0)?;
    unsafe { SetLayeredWindowAttributes(h(w), COLORREF(0), a, LWA_ALPHA) }.map_err(|e| err_text(&e))
}

/// Mouse clicks pass through to whatever is below.
pub fn set_click_through(w: isize, on: bool) -> Result<(), String> {
    if on {
        let was_layered = unsafe { GetWindowLongPtrW(h(w), GWL_EXSTYLE) as u32 } & WS_EX_LAYERED.0 != 0;
        style(w, GWL_EXSTYLE, WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0, 0)?;
        // A freshly layered window is invisible until it gets an opacity.
        if !was_layered {
            set_opacity(w, 255)?;
        }
        Ok(())
    } else {
        style(w, GWL_EXSTYLE, 0, WS_EX_TRANSPARENT.0)
    }
}

pub fn set_frame(w: isize, on: bool) -> Result<(), String> {
    let bits = WS_CAPTION.0 | WS_THICKFRAME.0;
    if on {
        style(w, GWL_STYLE, bits, 0)?
    } else {
        style(w, GWL_STYLE, 0, bits)?
    }
    set_pos(w, None, [0; 4], SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED)
}
