//! Process list with rates, from one NtQuerySystemInformation call per sample.

use crate::sys::{Handle, filetime_to_unix, token};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Instant;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{PSID, TOKEN_QUERY};
use windows::Win32::System::Threading::*;
use windows::core::PWSTR;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct UnicodeStr {
    pub len: u16,
    pub max: u16,
    pub buf: *const u16,
}

impl UnicodeStr {
    pub(crate) unsafe fn text(&self) -> String {
        if self.buf.is_null() || self.len == 0 {
            return String::new();
        }
        unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(self.buf, self.len as usize / 2)) }
    }
}

#[repr(C)]
struct RawProcess {
    next: u32,
    threads: u32,
    private_ws: i64,
    hard_faults: u32,
    threads_peak: u32,
    cycles: u64,
    create: i64,
    user: i64,
    kernel: i64,
    name: UnicodeStr,
    base_priority: i32,
    pid: usize,
    ppid: usize,
    handles: u32,
    session: u32,
    key: usize,
    virt_peak: usize,
    virt: usize,
    faults: u32,
    ws_peak: usize,
    ws: usize,
    paged_peak: usize,
    paged: usize,
    nonpaged_peak: usize,
    nonpaged: usize,
    pagefile: usize,
    pagefile_peak: usize,
    private: usize,
    io_ops: [i64; 3],
    read_bytes: u64,
    write_bytes: u64,
    other_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawThread {
    kernel: i64,
    user: i64,
    create: i64,
    wait_time: u32,
    start: usize,
    pid: usize,
    tid: usize,
    priority: i32,
    base_priority: i32,
    switches: u32,
    state: u32,
    wait_reason: u32,
}

const _: () = assert!(size_of::<RawProcess>() == 256 && size_of::<RawThread>() == 80);

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub(crate) fn NtQuerySystemInformation(class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
    pub(crate) fn NtQueryInformationProcess(h: HANDLE, class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

pub(crate) const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC0000004u32 as i32;
const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const WAIT_SUSPENDED: u32 = 5;

/// Runs a variable-size system query with a growing, 8-byte aligned buffer.
pub(crate) fn query_system(class: u32, buf: &mut Vec<u64>) -> bool {
    if buf.is_empty() {
        buf.resize(64 * 1024, 0);
    }
    loop {
        let mut need = 0;
        let bytes = (buf.len() * 8) as u32;
        let st = unsafe { NtQuerySystemInformation(class, buf.as_mut_ptr() as *mut _, bytes, &mut need) };
        if st == STATUS_INFO_LENGTH_MISMATCH && buf.len() < 64 * 1024 * 1024 {
            let want = (need as usize / 8).max(buf.len()) * 5 / 4 + 1024;
            buf.resize(want, 0);
            continue;
        }
        return st >= 0;
    }
}

/// Facts that do not change while a process lives.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Static {
    pub path: String,
    pub command_line: String,
    pub user: String,
    pub elevated: bool,
    pub wow64: bool,
    pub company: String,
    pub description: String,
    /// Why this process deserves a closer look. Empty for most.
    pub flags: Vec<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Process {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub started: i64,
    pub session: u32,
    pub threads: u32,
    pub handles: u32,
    pub priority: i32,
    pub cpu: f32,
    pub working_set: u64,
    pub private_bytes: u64,
    pub read_rate: f64,
    pub write_rate: f64,
    pub suspended: bool,
    #[serde(flatten)]
    pub info: Arc<Static>,
}

pub struct Basic {
    pub pid: u32,
    pub ppid: u32,
    pub session: u32,
    pub name: String,
}

struct Visit<'a> {
    p: &'a RawProcess,
    threads: &'a [RawThread],
}

fn walk(buf: &[u64], mut f: impl FnMut(Visit)) {
    let base = buf.as_ptr() as *const u8;
    let mut off = 0usize;
    loop {
        let p = unsafe { &*(base.add(off) as *const RawProcess) };
        let threads = unsafe { std::slice::from_raw_parts(base.add(off + size_of::<RawProcess>()) as *const RawThread, p.threads as usize) };
        f(Visit { p, threads });
        if p.next == 0 {
            break;
        }
        off += p.next as usize;
    }
}

fn name_of(p: &RawProcess) -> String {
    match p.pid {
        0 => "System Idle Process".into(),
        4 => "System".into(),
        _ => unsafe { p.name.text() },
    }
}

pub fn list_basic() -> Vec<Basic> {
    let mut buf = Vec::new();
    let mut out = Vec::new();
    if query_system(SYSTEM_PROCESS_INFORMATION, &mut buf) {
        walk(&buf, |v| out.push(Basic { pid: v.p.pid as u32, ppid: v.p.ppid as u32, session: v.p.session, name: name_of(v.p) }));
    }
    out
}

pub struct RawThreadInfo {
    pub tid: u32,
    pub cpu_time: u64,
    pub started: i64,
    pub priority: i32,
    pub switches: u32,
    pub state: u32,
    pub wait_reason: u32,
}

pub fn threads_of(pid: u32) -> Vec<RawThreadInfo> {
    let mut buf = Vec::new();
    let mut out = Vec::new();
    if query_system(SYSTEM_PROCESS_INFORMATION, &mut buf) {
        walk(&buf, |v| {
            if v.p.pid as u32 == pid {
                out = v
                    .threads
                    .iter()
                    .map(|t| RawThreadInfo {
                        tid: t.tid as u32,
                        cpu_time: (t.kernel + t.user) as u64,
                        started: filetime_to_unix(t.create as u64),
                        priority: t.priority,
                        switches: t.switches,
                        state: t.state,
                        wait_reason: t.wait_reason,
                    })
                    .collect();
            }
        });
    }
    out
}

struct Tracked {
    cpu_time: u64,
    read: u64,
    write: u64,
    info: Arc<Static>,
    seen: u64,
}

pub struct Sampler {
    buf: Vec<u64>,
    tracked: HashMap<(u32, i64), Tracked>,
    users: HashMap<Vec<u8>, String>,
    last: Option<Instant>,
    round: u64,
    cores: f64,
}

impl Default for Sampler {
    fn default() -> Self {
        let cores = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1) as f64;
        Sampler { buf: Vec::new(), tracked: HashMap::new(), users: HashMap::new(), last: None, round: 0, cores }
    }
}

const ALL_PROCESSOR_GROUPS: u16 = 0xFFFF;

impl Sampler {
    pub fn sample(&mut self) -> Vec<Process> {
        if !query_system(SYSTEM_PROCESS_INFORMATION, &mut self.buf) {
            return Vec::new();
        }
        let now = Instant::now();
        let secs = self.last.map(|t| (now - t).as_secs_f64()).filter(|s| *s > 0.05);
        self.last = Some(now);
        self.round += 1;

        let mut names: HashMap<u32, (String, i64)> = HashMap::new();
        walk(&self.buf, |v| {
            names.insert(v.p.pid as u32, (name_of(v.p), v.p.create));
        });

        let mut out = Vec::with_capacity(names.len());
        let (tracked, users, round, cores) = (&mut self.tracked, &mut self.users, self.round, self.cores);
        walk(&self.buf, |v| {
            let p = v.p;
            let pid = p.pid as u32;
            if pid == 0 {
                return;
            }
            let name = name_of(p);
            let cpu_time = (p.kernel + p.user) as u64;
            // A PID is reused quickly on busy servers; the creation time tells instances apart.
            let key = (pid, p.create);
            let (mut cpu, mut rr, mut wr) = (0.0, 0.0, 0.0);
            let info = match tracked.get_mut(&key) {
                Some(t) => {
                    if let Some(s) = secs {
                        cpu = (cpu_time.saturating_sub(t.cpu_time) as f64 / 1e7 / s / cores * 100.0).min(100.0);
                        rr = p.read_bytes.saturating_sub(t.read) as f64 / s;
                        wr = p.write_bytes.saturating_sub(t.write) as f64 / s;
                    }
                    (t.cpu_time, t.read, t.write, t.seen) = (cpu_time, p.read_bytes, p.write_bytes, round);
                    t.info.clone()
                }
                None => {
                    // A parent that started later is an unrelated process with a recycled PID.
                    let parent = names.get(&(p.ppid as u32)).filter(|(_, c)| *c <= p.create).map(|(n, _)| n.as_str());
                    let info = Arc::new(read_static(pid, &name, parent, users));
                    tracked.insert(key, Tracked { cpu_time, read: p.read_bytes, write: p.write_bytes, info: info.clone(), seen: round });
                    info
                }
            };
            let suspended = !v.threads.is_empty() && v.threads.iter().all(|t| t.state == 5 && t.wait_reason == WAIT_SUSPENDED);
            let ppid_ok = names.get(&(p.ppid as u32)).is_some_and(|(_, c)| *c <= p.create);
            out.push(Process {
                pid,
                ppid: if ppid_ok { p.ppid as u32 } else { 0 },
                name,
                started: filetime_to_unix(p.create as u64),
                session: p.session,
                threads: p.threads,
                handles: p.handles,
                priority: p.base_priority,
                cpu: cpu as f32,
                working_set: p.ws as u64,
                private_bytes: p.private as u64,
                read_rate: rr,
                write_rate: wr,
                suspended,
                info,
            });
        });
        self.tracked.retain(|_, t| t.seen == round);
        out
    }
}

pub fn image_path(h: HANDLE) -> String {
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    unsafe {
        match QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) {
            Ok(()) => String::from_utf16_lossy(&buf[..len as usize]),
            Err(_) => String::new(),
        }
    }
}

fn command_line(h: HANDLE) -> String {
    const PROCESS_COMMAND_LINE: u32 = 60;
    unsafe {
        let mut need = 0;
        NtQueryInformationProcess(h, PROCESS_COMMAND_LINE, std::ptr::null_mut(), 0, &mut need);
        if need == 0 || need > 1 << 20 {
            return String::new();
        }
        let mut buf = vec![0u64; (need as usize).div_ceil(8)];
        if NtQueryInformationProcess(h, PROCESS_COMMAND_LINE, buf.as_mut_ptr() as *mut _, need, &mut need) < 0 {
            return String::new();
        }
        (*(buf.as_ptr() as *const UnicodeStr)).text()
    }
}

fn read_static(pid: u32, name: &str, parent: Option<&str>, users: &mut HashMap<Vec<u8>, String>) -> Static {
    let mut s = Static::default();
    if pid == 4 {
        s.user = "NT AUTHORITY\\SYSTEM".into();
        return s;
    }
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let h = Handle(h);
            s.path = image_path(h.raw());
            s.command_line = command_line(h.raw());
            let mut wow = windows::core::BOOL(0);
            let _ = IsWow64Process(h.raw(), &mut wow);
            s.wow64 = wow.as_bool();
            let mut t = HANDLE::default();
            if OpenProcessToken(h.raw(), TOKEN_QUERY, &mut t).is_ok() {
                let t = Handle(t);
                s.elevated = token::token_elevated(t.raw()).unwrap_or(false);
                if let Some(sid) = token::token_user_sid(t.raw()) {
                    // Lookups can reach a domain controller, so ask once per SID.
                    s.user = users.entry(sid).or_insert_with_key(|k| token::sid_name(PSID(k.as_ptr() as *mut _))).clone();
                }
            }
        }
    }
    if !s.path.is_empty() {
        let v = crate::sys::sign::file_version(&s.path);
        s.company = v.company;
        s.description = v.description;
    }
    s.flags = assess(name, &s.path, parent, &crate::sys::windows_dir());
    s
}

/// Cheap checks for masquerading and unusual launch locations.
pub fn assess(name: &str, path: &str, parent: Option<&str>, windir: &str) -> Vec<&'static str> {
    const CORE: [&str; 9] =
        ["svchost.exe", "lsass.exe", "services.exe", "csrss.exe", "smss.exe", "wininit.exe", "winlogon.exe", "spoolsv.exe", "taskhostw.exe"];
    let mut f = Vec::new();
    let (n, p) = (name.to_lowercase(), path.to_lowercase());
    let sys = format!("{}\\", windir.to_lowercase());
    if CORE.contains(&n.as_str()) && !p.is_empty() {
        let ok = ["system32\\", "syswow64\\"].iter().any(|d| p == format!("{sys}{d}{n}"));
        if !ok {
            f.push("System process name outside System32");
        }
    }
    if let Some(parent) = parent.map(str::to_lowercase) {
        let expected = match n.as_str() {
            "svchost.exe" => Some("services.exe"),
            "lsass.exe" | "services.exe" => Some("wininit.exe"),
            _ => None,
        };
        if expected.is_some_and(|e| e != parent) {
            f.push("Unexpected parent process");
        }
    }
    if is_temp_path(&p) {
        f.push("Runs from a temporary folder");
    }
    f
}

/// Folders any user can write to and that legitimate software rarely starts from.
pub fn is_temp_path(path: &str) -> bool {
    let p = path.to_lowercase();
    ["\\appdata\\local\\temp\\", "\\windows\\temp\\", "\\users\\public\\", "\\$recycle.bin\\", "\\perflogs\\"].iter().any(|d| p.contains(d))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assess_flags_masquerading() {
        let w = "C:\\Windows";
        assert!(assess("svchost.exe", "C:\\Windows\\System32\\svchost.exe", Some("services.exe"), w).is_empty());
        assert!(assess("svchost.exe", "C:\\WINDOWS\\SysWOW64\\svchost.exe", None, w).is_empty());
        assert_eq!(assess("svchost.exe", "C:\\Users\\a\\svchost.exe", None, w).len(), 1);
        assert_eq!(assess("lsass.exe", "C:\\Windows\\System32\\lsass.exe", Some("cmd.exe"), w), ["Unexpected parent process"]);
        assert_eq!(assess("a.exe", "C:\\Users\\b\\AppData\\Local\\Temp\\a.exe", None, w), ["Runs from a temporary folder"]);
    }

    #[test]
    fn sampler_sees_this_process() {
        let mut s = Sampler::default();
        s.sample();
        let t = Instant::now();
        while t.elapsed().as_millis() < 300 {
            std::hint::black_box((0..1000).sum::<u64>());
        }
        let me = std::process::id();
        let l = s.sample();
        let p = l.iter().find(|p| p.pid == me).unwrap();
        assert!(p.cpu > 0.5 && p.cpu <= 100.0, "cpu {}", p.cpu);
        assert!(p.info.path.to_lowercase().contains("tdt"));
        assert!(!p.info.command_line.is_empty() && !p.info.user.is_empty());
        assert!(p.working_set > 1 << 20 && !p.suspended);
        assert!((unix() - p.started).abs() < 600);
    }

    fn unix() -> i64 {
        crate::sys::unix_now()
    }
}
