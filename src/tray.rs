//! Notification area icon. Lives on its own thread with a hidden window.

use crate::shell::UserEvent;
use egui_winit::winit::event_loop::EventLoopProxy;
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const MSG_TRAY: u32 = WM_APP + 1;
const CMD_SHOW: usize = 1;
const CMD_QUIT: usize = 2;

thread_local! {
    static STATE: RefCell<Option<(EventLoopProxy<UserEvent>, u32)>> = const { RefCell::new(None) };
}

pub struct Tray {
    hwnd: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: MSG_TRAY,
        ..Default::default()
    };
    for (a, b) in d.szTip.iter_mut().zip("TDT - Tiny Diag Tool".encode_utf16()) {
        *a = b;
    }
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        d.hIcon = LoadIconW(Some(module.into()), PCWSTR(std::ptr::without_provenance(1))).unwrap_or_default();
    }
    d
}

fn send(e: UserEvent) {
    STATE.with_borrow(|s| {
        if let Some((p, _)) = s {
            let _ = p.send_event(e);
        }
    });
}

unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            MSG_TRAY => match lp.0 as u32 {
                WM_LBUTTONUP => send(UserEvent::Show),
                WM_RBUTTONUP => {
                    if let Ok(menu) = CreatePopupMenu() {
                        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, w!("Open TDT"));
                        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Exit"));
                        let mut p = POINT::default();
                        let _ = GetCursorPos(&mut p);
                        // Without this the menu does not close on a click elsewhere.
                        let _ = SetForegroundWindow(h);
                        match TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, None, h, None).0 as usize {
                            CMD_SHOW => send(UserEvent::Show),
                            CMD_QUIT => send(UserEvent::Quit),
                            _ => {}
                        }
                        let _ = DestroyMenu(menu);
                    }
                }
                _ => {}
            },
            WM_CLOSE => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(h));
                let _ = DestroyWindow(h);
            }
            WM_DESTROY => PostQuitMessage(0),
            // Explorer was restarted and forgot all icons.
            _ if STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.1 == m)) => {
                let _ = Shell_NotifyIconW(NIM_ADD, &icon_data(h));
            }
            _ => return DefWindowProcW(h, m, wp, lp),
        }
    }
    LRESULT(0)
}

impl Tray {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Option<Tray> {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            STATE.set(Some((proxy, RegisterWindowMessageW(w!("TaskbarCreated")))));
            let module = GetModuleHandleW(None).unwrap_or_default();
            let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: w!("TdtTray"), ..Default::default() };
            RegisterClassW(&class);
            // A message-only window would not hear about Explorer restarts.
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("TdtTray"), w!("TDT tray"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None);
            let Ok(h) = h else {
                let _ = tx.send(0);
                return;
            };
            let ok = Shell_NotifyIconW(NIM_ADD, &icon_data(h)).as_bool();
            let _ = tx.send(if ok { h.0 as isize } else { 0 });
            if !ok {
                let _ = DestroyWindow(h);
            }
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        });
        match rx.recv() {
            Ok(hwnd) if hwnd != 0 => Some(Tray { hwnd, thread: Some(thread) }),
            _ => None,
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
