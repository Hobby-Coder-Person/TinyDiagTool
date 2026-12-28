//! Records and replays keyboard and mouse input. Hooks exist only while
//! recording, and hotkeys only while the user switched them on.

use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    Key {
        vk: u16,
        scan: u16,
        extended: bool,
        down: bool,
    },
    Move {
        x: i32,
        y: i32,
    },
    /// 0 left, 1 right, 2 middle, 3 and 4 side buttons.
    Button {
        button: u8,
        down: bool,
        x: i32,
        y: i32,
    },
    Wheel {
        delta: i32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Milliseconds since the start.
    pub at: u32,
    pub input: Input,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Macro {
    pub steps: Vec<Step>,
    /// Upper left corner of the window that was in front when recording began.
    pub origin: (i32, i32),
}

impl Macro {
    pub fn duration(&self) -> Duration {
        Duration::from_millis(self.steps.last().map(|s| s.at as u64).unwrap_or(0))
    }

    /// Plays backwards: time runs from the end, and presses become releases.
    /// `swap` exchanges keys, e.g. W and S to walk the same way back.
    pub fn reversed(&self, swap: &[(u16, u16)]) -> Macro {
        let end = self.steps.last().map(|s| s.at).unwrap_or(0);
        let map = |vk: u16| {
            swap.iter()
                .find_map(|&(a, b)| {
                    if vk == a {
                        Some(b)
                    } else if vk == b {
                        Some(a)
                    } else {
                        None
                    }
                })
                .unwrap_or(vk)
        };
        let steps = self
            .steps
            .iter()
            .rev()
            .map(|s| Step {
                at: end - s.at,
                input: match s.input.clone() {
                    Input::Key { vk, scan, extended, down } => {
                        let n = map(vk);
                        // The scan code belongs to the old key.
                        Input::Key { vk: n, scan: if n == vk { scan } else { 0 }, extended: extended && n == vk, down: !down }
                    }
                    Input::Button { button, down, x, y } => Input::Button { button, down: !down, x, y },
                    Input::Wheel { delta } => Input::Wheel { delta: -delta },
                    m => m,
                },
            })
            .collect();
        Macro { steps, origin: self.origin }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayOptions {
    pub speed: f32,
    /// 0 repeats until stopped.
    pub repeat: u32,
    /// Shift positions with the window in front.
    pub relative: bool,
}

#[derive(Default)]
struct State {
    recorded: Mutex<Option<Macro>>,
    monitor: Mutex<Vec<String>>,
    recording: AtomicBool,
    playing: AtomicBool,
    stop: AtomicBool,
    hook_thread: AtomicU32,
}

fn state() -> &'static State {
    static S: OnceLock<State> = OnceLock::new();
    S.get_or_init(Default::default)
}

struct Recorder {
    start: Instant,
    last_move: u32,
    steps: Vec<Step>,
}

thread_local! {
    static REC: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

pub const HOTKEYS: [(u32, VIRTUAL_KEY); 3] = [(1, VK_F8), (2, VK_F9), (3, VK_F10)];

pub fn recording() -> bool {
    state().recording.load(Ordering::Relaxed)
}

pub fn playing() -> bool {
    state().playing.load(Ordering::Relaxed)
}

/// The newest recording, once.
pub fn take_recording() -> Option<Macro> {
    state().recorded.lock().unwrap().take()
}

/// Last inputs as text, newest last.
pub fn monitor() -> Vec<String> {
    state().monitor.lock().unwrap().clone()
}

fn front_origin() -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(GetForegroundWindow(), &mut r);
    }
    (r.left, r.top)
}

pub fn key_name(vk: u16) -> String {
    unsafe {
        let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC_EX);
        let extended = scan & 0xE000 != 0 || matches!(vk, 0x21..=0x28 | 0x2D | 0x2E);
        let mut b = [0u16; 64];
        let n = GetKeyNameTextW(((scan & 0xFF) << 16 | (extended as u32) << 24) as i32, &mut b);
        if n > 0 { String::from_utf16_lossy(&b[..n as usize]) } else { format!("Key {vk:02X}") }
    }
}

fn record(input: Input) {
    let text = match &input {
        Input::Key { vk, scan, down, .. } if *vk == VK_PACKET.0 => {
            Some(format!("Character {:?} {}", char::from_u32(*scan as u32).unwrap_or('?'), if *down { "down" } else { "up" }))
        }
        Input::Key { vk, down, .. } => Some(format!("{} {} (0x{vk:02X})", key_name(*vk), if *down { "down" } else { "up" })),
        Input::Button { button, down, x, y } => Some(format!("Mouse {} {} at {x}, {y}", button + 1, if *down { "down" } else { "up" })),
        Input::Wheel { delta } => Some(format!("Wheel {delta}")),
        Input::Move { .. } => None,
    };
    if let Some(t) = text {
        let mut m = state().monitor.lock().unwrap();
        m.push(t);
        if m.len() > 200 {
            m.remove(0);
        }
    }
    REC.with_borrow_mut(|r| {
        let Some(r) = r else { return };
        let at = r.start.elapsed().as_millis() as u32;
        if let Input::Move { .. } = input {
            // 125 positions a second are smooth; gaming mice send 1000.
            if at < r.last_move + 8 {
                return;
            }
            r.last_move = at;
        }
        r.steps.push(Step { at, input });
    });
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        // Our own hotkeys are commands and not part of the recording.
        if !HOTKEYS.iter().any(|h| h.1.0 as u32 == k.vkCode) {
            let down = k.flags.0 & LLKHF_UP.0 == 0;
            record(Input::Key { vk: k.vkCode as u16, scan: k.scanCode as u16, extended: k.flags.0 & LLKHF_EXTENDED.0 != 0, down });
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let m = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) };
        let (x, y) = (m.pt.x, m.pt.y);
        let high = (m.mouseData >> 16) as u16;
        let b = |button, down| Some(Input::Button { button, down, x, y });
        let i = match w.0 as u32 {
            WM_MOUSEMOVE => Some(Input::Move { x, y }),
            WM_LBUTTONDOWN => b(0, true),
            WM_LBUTTONUP => b(0, false),
            WM_RBUTTONDOWN => b(1, true),
            WM_RBUTTONUP => b(1, false),
            WM_MBUTTONDOWN => b(2, true),
            WM_MBUTTONUP => b(2, false),
            WM_XBUTTONDOWN => b(if high == 1 { 3 } else { 4 }, true),
            WM_XBUTTONUP => b(if high == 1 { 3 } else { 4 }, false),
            WM_MOUSEWHEEL => Some(Input::Wheel { delta: high as i16 as i32 }),
            _ => None,
        };
        if let Some(i) = i {
            record(i);
        }
    }
    unsafe { CallNextHookEx(None, code, w, l) }
}

pub fn start_recording() -> Result<(), String> {
    let s = state();
    if playing() || s.recording.swap(true, Ordering::AcqRel) {
        return Err("Already recording or playing.".into());
    }
    s.monitor.lock().unwrap().clear();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let origin = front_origin();
        REC.set(Some(Recorder { start: Instant::now(), last_move: 0, steps: Vec::new() }));
        let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
        let m = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0);
        let ok = k.is_ok() && m.is_ok();
        // Creates the message queue, so that the stop message cannot get lost.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        state().hook_thread.store(GetCurrentThreadId(), Ordering::Release);
        let _ = tx.send(ok);
        if ok {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        }
        for h in [k, m].into_iter().flatten() {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Some(r) = REC.take()
            && ok
        {
            *state().recorded.lock().unwrap() = Some(Macro { steps: r.steps, origin });
        }
        state().recording.store(false, Ordering::Release);
        crate::sys::task::wake();
    });
    if rx.recv() == Ok(true) { Ok(()) } else { Err("Windows did not allow the input hooks.".into()) }
}

pub fn stop_recording() {
    if recording() {
        unsafe {
            let _ = PostThreadMessageW(state().hook_thread.load(Ordering::Acquire), WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

fn send(i: &[INPUT]) {
    unsafe {
        SendInput(i, size_of::<INPUT>() as i32);
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) {
    let mi = MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() };
    send(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }]);
}

fn key(vk: u16, scan: u16, extended: bool, down: bool) {
    let mut f = KEYBD_EVENT_FLAGS(0);
    // Remote control tools and touch keyboards send characters instead of keys.
    if vk == VK_PACKET.0 {
        let up = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
        let ki = KEYBDINPUT { wScan: scan, dwFlags: KEYEVENTF_UNICODE | up, ..Default::default() };
        send(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }]);
        return;
    }
    if extended {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        f |= KEYEVENTF_KEYUP;
    }
    let scan = if scan == 0 { unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 } } else { scan };
    let ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: f, ..Default::default() };
    send(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }]);
}

fn inject(i: &Input, offset: (i32, i32)) {
    let go = |x: i32, y: i32| unsafe {
        let _ = SetCursorPos(x + offset.0, y + offset.1);
    };
    match *i {
        Input::Key { vk, scan, extended, down } => key(vk, scan, extended, down),
        Input::Move { x, y } => {
            go(x, y);
            // Programs that read raw input need a real event as well.
            mouse(MOUSEEVENTF_MOVE, 0);
        }
        Input::Button { button, down, x, y } => {
            go(x, y);
            let (d, u, data) = match button {
                0 => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
                1 => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
                2 => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
                n => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, if n == 3 { 1 } else { 2 }),
            };
            mouse(if down { d } else { u }, data);
        }
        Input::Wheel { delta } => mouse(MOUSEEVENTF_WHEEL, delta),
    }
}

/// Waits in short slices, so that stopping is quick. False when stopped.
fn wait_until(t: Instant) -> bool {
    loop {
        if state().stop.load(Ordering::Relaxed) {
            return false;
        }
        match t.checked_duration_since(Instant::now()) {
            None => return true,
            Some(d) => std::thread::sleep(d.min(Duration::from_millis(15))),
        }
    }
}

/// Runs on its own thread; everything still pressed is released at the end.
fn run(f: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let s = state();
    if recording() || s.playing.swap(true, Ordering::AcqRel) {
        return Err("Already recording or playing.".into());
    }
    s.stop.store(false, Ordering::Relaxed);
    std::thread::spawn(move || {
        f();
        state().playing.store(false, Ordering::Release);
        crate::sys::task::wake();
    });
    Ok(())
}

pub fn play(m: Arc<Macro>, o: PlayOptions) -> Result<(), String> {
    if m.steps.is_empty() {
        return Err("There is nothing to play yet.".into());
    }
    run(move || {
        let speed = o.speed.clamp(0.1, 20.0) as f64;
        let mut round = 0;
        while o.repeat == 0 || round < o.repeat {
            round += 1;
            let front = front_origin();
            let offset = if o.relative { (front.0 - m.origin.0, front.1 - m.origin.1) } else { (0, 0) };
            let begin = Instant::now();
            let mut held: Vec<Input> = Vec::new();
            let mut done = true;
            for s in &m.steps {
                if !wait_until(begin + Duration::from_secs_f64(s.at as f64 / 1000.0 / speed)) {
                    done = false;
                    break;
                }
                inject(&s.input, offset);
                track(&mut held, &s.input);
            }
            for h in &held {
                inject(h, offset);
            }
            // At least a short pause, so that an empty loop cannot flood the system.
            if !done || !wait_until(Instant::now() + Duration::from_millis(20)) {
                break;
            }
        }
    })
}

/// Keeps the release event of everything that is pressed.
fn track(held: &mut Vec<Input>, i: &Input) {
    match i {
        Input::Key { vk, scan, extended, down } => {
            held.retain(|h| !matches!(h, Input::Key { vk: v, scan: c, .. } if v == vk && (*vk != VK_PACKET.0 || c == scan)));
            if *down {
                held.push(Input::Key { vk: *vk, scan: *scan, extended: *extended, down: false });
            }
        }
        Input::Button { button, down, x, y } => {
            held.retain(|h| !matches!(h, Input::Button { button: b, .. } if b == button));
            if *down {
                held.push(Input::Button { button: *button, down: false, x: *x, y: *y });
            }
        }
        _ => {}
    }
}

/// Types text into the window in front, independent of the keyboard layout.
pub fn type_text(text: String, delay_ms: u64) -> Result<(), String> {
    run(move || {
        // Time to click into the target.
        if !wait_until(Instant::now() + Duration::from_secs(3)) {
            return;
        }
        for u in text.replace("\r\n", "\n").encode_utf16() {
            if u == 10 {
                key(VK_RETURN.0, 0, false, true);
                key(VK_RETURN.0, 0, false, false);
            } else {
                let k = |f| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: u, dwFlags: KEYEVENTF_UNICODE | f, ..Default::default() } },
                };
                send(&[k(KEYBD_EVENT_FLAGS(0)), k(KEYEVENTF_KEYUP)]);
            }
            if !wait_until(Instant::now() + Duration::from_millis(delay_ms)) {
                return;
            }
        }
    })
}

pub fn stop_playing() {
    state().stop.store(true, Ordering::Relaxed);
}

/// Global F8, F9 and F10 while it exists.
pub struct Hotkeys {
    thread: u32,
    pressed: Arc<Mutex<Vec<u32>>>,
    pub missing: Vec<&'static str>,
}

impl Hotkeys {
    pub fn new() -> Hotkeys {
        let pressed: Arc<Mutex<Vec<u32>>> = Default::default();
        let p = pressed.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let names = ["F8", "F9", "F10"];
            let mut missing = Vec::new();
            for (i, (id, k)) in HOTKEYS.iter().enumerate() {
                if RegisterHotKey(None, *id as i32, MOD_NOREPEAT, k.0 as u32).is_err() {
                    missing.push(names[i]);
                }
            }
            let _ = tx.send((GetCurrentThreadId(), missing));
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.message == WM_HOTKEY {
                    p.lock().unwrap().push(m.wParam.0 as u32);
                    crate::sys::task::wake();
                }
            }
            for (id, _) in HOTKEYS {
                let _ = UnregisterHotKey(None, id as i32);
            }
        });
        let (thread, missing) = rx.recv().unwrap_or_default();
        Hotkeys { thread, pressed, missing }
    }

    pub fn take(&self) -> Vec<u32> {
        std::mem::take(&mut self.pressed.lock().unwrap())
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(at: u32, vk: u16, down: bool) -> Step {
        Step { at, input: Input::Key { vk, scan: 5, extended: false, down } }
    }

    #[test]
    fn reverse_swaps_time_direction_and_keys() {
        // W held from 100 to 600, then a click at 800.
        let m = Macro { steps: vec![k(100, 0x57, true), k(600, 0x57, false), Step { at: 800, input: Input::Wheel { delta: 120 } }], origin: (1, 2) };
        let r = m.reversed(&[(0x57, 0x53)]);
        assert_eq!(r.steps[0], Step { at: 0, input: Input::Wheel { delta: -120 } });
        assert_eq!(r.steps[1], Step { at: 200, input: Input::Key { vk: 0x53, scan: 0, extended: false, down: true } });
        assert_eq!(r.steps[2].at, 700);
        assert_eq!(m.reversed(&[]).reversed(&[]).steps.len(), 3);
    }

    #[test]
    fn releases_what_is_held() {
        let mut h = Vec::new();
        for s in [k(0, 1, true), k(1, 2, true), k(2, 1, false), k(3, 2, true)] {
            track(&mut h, &s.input);
        }
        assert_eq!(h, [Input::Key { vk: 2, scan: 5, extended: false, down: false }]);
    }

    #[test]
    fn saves_and_loads() {
        let m = Macro { steps: vec![k(1, 2, true)], origin: (-5, 6) };
        assert_eq!(serde_json::from_str::<Macro>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
    }
}
