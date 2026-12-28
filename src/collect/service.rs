//! Windows services and their configuration.

use super::startup::split_command;
use crate::sys::{err_text, from_pwstr, wide};
use serde::Serialize;
use std::time::{Duration, Instant};
use windows::Win32::System::Services::*;
use windows::core::PCWSTR;

struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum State {
    Running,
    Starting,
    Stopping,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Start {
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
    Boot,
    System,
    Unknown,
}

impl Start {
    pub fn label(self) -> &'static str {
        match self {
            Start::Automatic => "Automatic",
            Start::AutomaticDelayed => "Automatic (delayed)",
            Start::Manual => "Manual",
            Start::Disabled => "Disabled",
            Start::Boot => "Boot",
            Start::System => "System",
            Start::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Service {
    pub name: String,
    pub display: String,
    pub description: String,
    pub state: State,
    pub start: Start,
    pub trigger: bool,
    pub pid: u32,
    pub exit_code: u32,
    pub account: String,
    pub command: String,
    pub binary: String,
    pub depends_on: Vec<String>,
    pub warnings: Vec<&'static str>,
}

impl Service {
    /// Set to start with Windows, not trigger-started, and yet not running.
    pub fn failed_to_start(&self) -> bool {
        matches!(self.start, Start::Automatic | Start::AutomaticDelayed)
            && !self.trigger
            && self.state == State::Stopped
            && self.exit_code != 0
            && self.exit_code != 1077 // never started since boot
    }
}

fn manager(access: u32) -> Result<Sc, String> {
    unsafe { OpenSCManagerW(None, None, access) }.map(Sc).map_err(|e| err_text(&e))
}

fn open(m: &Sc, name: &str, access: u32) -> Result<Sc, String> {
    let n = wide(name);
    unsafe { OpenServiceW(m.0, PCWSTR(n.as_ptr()), access) }.map(Sc).map_err(|e| err_text(&e))
}

unsafe fn config2(s: &Sc, level: SERVICE_CONFIG) -> Option<Vec<u64>> {
    unsafe {
        let mut n = 0;
        let _ = QueryServiceConfig2W(s.0, level, None, &mut n);
        if n == 0 {
            return None;
        }
        let mut buf = vec![0u64; (n as usize).div_ceil(8)];
        let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8);
        QueryServiceConfig2W(s.0, level, Some(bytes), &mut n).ok()?;
        Some(buf)
    }
}

pub fn list() -> Result<Vec<Service>, String> {
    let m = manager(SC_MANAGER_ENUMERATE_SERVICE)?;
    let mut buf: Vec<u64> = vec![0; 32 * 1024];
    let mut count = 0u32;
    unsafe {
        loop {
            let mut need = 0;
            let mut resume = 0;
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8);
            match EnumServicesStatusExW(
                m.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut need,
                &mut count,
                Some(&mut resume),
                None,
            ) {
                Ok(()) => break,
                Err(e) if e.code() == windows::Win32::Foundation::ERROR_MORE_DATA.to_hresult() => {
                    let len = buf.len() + (need as usize).div_ceil(8) + 1024;
                    buf.resize(len, 0);
                }
                Err(e) => return Err(err_text(&e)),
            }
        }
        let raw = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize);
        Ok(raw.iter().map(|r| read_one(&m, r)).collect())
    }
}

unsafe fn read_one(m: &Sc, r: &ENUM_SERVICE_STATUS_PROCESSW) -> Service {
    let st = &r.ServiceStatusProcess;
    let mut s = unsafe {
        Service {
            name: from_pwstr(r.lpServiceName),
            display: from_pwstr(r.lpDisplayName),
            description: String::new(),
            state: match st.dwCurrentState {
                SERVICE_RUNNING => State::Running,
                SERVICE_START_PENDING | SERVICE_CONTINUE_PENDING => State::Starting,
                SERVICE_STOP_PENDING | SERVICE_PAUSE_PENDING => State::Stopping,
                SERVICE_PAUSED => State::Paused,
                _ => State::Stopped,
            },
            start: Start::Unknown,
            trigger: false,
            pid: st.dwProcessId,
            exit_code: if st.dwWin32ExitCode == 1066 { st.dwServiceSpecificExitCode } else { st.dwWin32ExitCode },
            account: String::new(),
            command: String::new(),
            binary: String::new(),
            depends_on: Vec::new(),
            warnings: Vec::new(),
        }
    };
    let Ok(h) = open(m, &s.name, SERVICE_QUERY_CONFIG) else { return s };
    unsafe {
        let mut n = 0;
        let _ = QueryServiceConfigW(h.0, None, 0, &mut n);
        let mut buf = vec![0u64; (n as usize).div_ceil(8).max(1)];
        let c = buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
        if n > 0 && QueryServiceConfigW(h.0, Some(c), n, &mut n).is_ok() {
            let c = &*c;
            s.start = match c.dwStartType {
                SERVICE_AUTO_START => Start::Automatic,
                SERVICE_DEMAND_START => Start::Manual,
                SERVICE_DISABLED => Start::Disabled,
                SERVICE_BOOT_START => Start::Boot,
                SERVICE_SYSTEM_START => Start::System,
                _ => Start::Unknown,
            };
            s.command = from_pwstr(c.lpBinaryPathName);
            s.account = from_pwstr(c.lpServiceStartName);
            let mut d = c.lpDependencies.0;
            while !d.is_null() && *d != 0 {
                let dep = from_pwstr(windows::core::PWSTR(d));
                d = d.add(dep.encode_utf16().count() + 1);
                s.depends_on.push(dep);
            }
        }
        if let Some(b) = config2(&h, SERVICE_CONFIG_DESCRIPTION) {
            s.description = from_pwstr((*(b.as_ptr() as *const SERVICE_DESCRIPTIONW)).lpDescription);
        }
        if s.start == Start::Automatic
            && let Some(b) = config2(&h, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)
            && (*(b.as_ptr() as *const SERVICE_DELAYED_AUTO_START_INFO)).fDelayedAutostart.as_bool()
        {
            s.start = Start::AutomaticDelayed;
        }
        if let Some(b) = config2(&h, SERVICE_CONFIG_TRIGGER_INFO) {
            s.trigger = (*(b.as_ptr() as *const SERVICE_TRIGGER_INFO)).cTriggers > 0;
        }
    }
    s.binary = split_command(&s.command).0;
    s.warnings = assess(&s.command, &s.binary);
    s
}

/// Misconfigurations that allow privilege escalation, or hint at malware.
pub fn assess(command: &str, binary: &str) -> Vec<&'static str> {
    let mut w = Vec::new();
    // Only the program part matters: a space in the arguments is harmless.
    if !command.trim_start().starts_with('"') && binary.contains(' ') {
        w.push("Unquoted path with spaces");
    }
    if super::process::is_temp_path(binary) || binary.to_lowercase().contains("\\appdata\\") {
        w.push("Runs from a user-writable folder");
    }
    w
}

fn wait_state(h: &Sc, want: SERVICE_STATUS_CURRENT_STATE) -> Result<(), String> {
    let t = Instant::now();
    loop {
        let mut st = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(h.0, &mut st) }.map_err(|e| err_text(&e))?;
        if st.dwCurrentState == want {
            return Ok(());
        }
        if want == SERVICE_RUNNING && st.dwCurrentState == SERVICE_STOPPED && t.elapsed() > Duration::from_millis(300) {
            return Err(format!("The service stopped right away: {}", crate::sys::win_error(st.dwWin32ExitCode)));
        }
        if t.elapsed() > Duration::from_secs(30) {
            return Err("The service did not respond within 30 seconds.".into());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// Blocks until the service runs. Call from a worker thread.
pub fn start(name: &str) -> Result<(), String> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let h = open(&m, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    unsafe { StartServiceW(h.0, None) }.map_err(|e| err_text(&e))?;
    wait_state(&h, SERVICE_RUNNING)
}

/// Stops running dependents first, as services.msc does.
pub fn stop(name: &str) -> Result<(), String> {
    let m = manager(SC_MANAGER_CONNECT)?;
    for d in dependents(name)? {
        let h = open(&m, &d, SERVICE_STOP | SERVICE_QUERY_STATUS).map_err(|e| format!("{d}: {e}"))?;
        control_stop(&h).map_err(|e| format!("{d}: {e}"))?;
    }
    control_stop(&open(&m, name, SERVICE_STOP | SERVICE_QUERY_STATUS)?)
}

fn control_stop(h: &Sc) -> Result<(), String> {
    let mut st = SERVICE_STATUS::default();
    unsafe { ControlService(h.0, SERVICE_CONTROL_STOP, &mut st) }.map_err(|e| err_text(&e))?;
    wait_state(h, SERVICE_STOPPED)
}

/// Restarts the service together with the dependents that were running.
pub fn restart(name: &str) -> Result<(), String> {
    let deps = dependents(name)?;
    stop(name)?;
    start(name)?;
    // The API lists the last to stop first, which is the wrong order for starting.
    for d in deps.iter().rev() {
        start(d).map_err(|e| format!("{d}: {e}"))?;
    }
    Ok(())
}

/// Running services that depend on this one, in stop order.
pub fn dependents(name: &str) -> Result<Vec<String>, String> {
    let m = manager(SC_MANAGER_CONNECT)?;
    let h = open(&m, name, SERVICE_ENUMERATE_DEPENDENTS)?;
    unsafe {
        let (mut need, mut count) = (0, 0);
        let _ = EnumDependentServicesW(h.0, SERVICE_ACTIVE, None, 0, &mut need, &mut count);
        if need == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u64; (need as usize).div_ceil(8)];
        let p = buf.as_mut_ptr() as *mut ENUM_SERVICE_STATUSW;
        EnumDependentServicesW(h.0, SERVICE_ACTIVE, Some(p), need, &mut need, &mut count).map_err(|e| err_text(&e))?;
        Ok(std::slice::from_raw_parts(p, count as usize).iter().map(|s| from_pwstr(s.lpServiceName)).collect())
    }
}

pub fn set_start(name: &str, start: Start) -> Result<(), String> {
    let kind = match start {
        Start::Automatic | Start::AutomaticDelayed => SERVICE_AUTO_START,
        Start::Manual => SERVICE_DEMAND_START,
        Start::Disabled => SERVICE_DISABLED,
        _ => return Err("Not supported.".into()),
    };
    let m = manager(SC_MANAGER_CONNECT)?;
    let h = open(&m, name, SERVICE_CHANGE_CONFIG)?;
    unsafe {
        ChangeServiceConfigW(
            h.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            kind,
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .map_err(|e| err_text(&e))?;
        if kind == SERVICE_AUTO_START {
            let info = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: (start == Start::AutomaticDelayed).into() };
            ChangeServiceConfig2W(h.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&info as *const _ as *const _)).map_err(|e| {
                if e.code() == windows::Win32::Foundation::ERROR_INVALID_PARAMETER.to_hresult() {
                    "Windows cannot delay this service, because it belongs to a load order group.".into()
                } else {
                    err_text(&e)
                }
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquoted_paths() {
        let a = |c: &str| assess(c, &split_command(c).0);
        assert!(a("C:\\Windows\\system32\\svchost.exe -k netsvcs -p").is_empty());
        assert!(a("\"C:\\Program Files\\App\\a.exe\" -x").is_empty());
        assert_eq!(a("C:\\Program Files\\App\\a.exe -x"), ["Unquoted path with spaces"]);
    }

    #[test]
    fn lists_services() {
        let l = list().unwrap();
        assert!(l.len() > 50);
        let e = l.iter().find(|s| s.name.eq_ignore_ascii_case("EventLog")).unwrap();
        assert_eq!((e.state, e.start), (State::Running, Start::Automatic));
        assert!(e.pid > 4 && e.binary.to_lowercase().ends_with("svchost.exe") && !e.description.is_empty());
    }
}
