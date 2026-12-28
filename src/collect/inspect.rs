//! Deep inspection of, and actions on, a single process.

use super::process::{NtQueryInformationProcess, UnicodeStr, query_system, threads_of};
use crate::sys::{Handle, err_text, from_wide, wide};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Threading::*;
use windows::core::{PCWSTR, PWSTR};

type Res<T> = Result<T, String>;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryObject(h: HANDLE, class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
    fn NtSuspendProcess(h: HANDLE) -> i32;
    fn NtResumeProcess(h: HANDLE) -> i32;
    fn NtQueryInformationThread(h: HANDLE, class: u32, buf: *mut c_void, len: u32, ret: *mut u32) -> i32;
}

pub fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Res<Handle> {
    unsafe { OpenProcess(access, false, pid) }.map(Handle).map_err(|e| match e.code() {
        c if c == E_ACCESSDENIED => {
            if crate::sys::token::is_elevated() {
                "Access denied. The process is protected.".into()
            } else {
                "Access denied. Restart as administrator to inspect this process.".into()
            }
        }
        _ => format!("The process is no longer available ({}).", err_text(&e)),
    })
}

// ---------------------------------------------------------------- modules

#[derive(Clone, Debug, Serialize)]
pub struct Module {
    pub base: u64,
    pub size: u32,
    pub name: String,
    pub path: String,
}

pub fn modules(pid: u32) -> Res<Vec<Module>> {
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    modules_of(h.raw())
}

fn modules_of(h: HANDLE) -> Res<Vec<Module>> {
    unsafe {
        let mut mods = vec![HMODULE::default(); 512];
        loop {
            let mut need = 0;
            let bytes = (mods.len() * size_of::<HMODULE>()) as u32;
            EnumProcessModulesEx(h, mods.as_mut_ptr(), bytes, &mut need, LIST_MODULES_ALL).map_err(|e| err_text(&e))?;
            let n = need as usize / size_of::<HMODULE>();
            if n <= mods.len() {
                mods.truncate(n);
                break;
            }
            mods.resize(n + 64, HMODULE::default());
        }
        let mut buf = vec![0u16; 32_768];
        Ok(mods
            .into_iter()
            .map(|m| {
                let mut mi = MODULEINFO::default();
                let _ = GetModuleInformation(h, m, &mut mi, size_of::<MODULEINFO>() as u32);
                let n = GetModuleFileNameExW(Some(h), Some(m), &mut buf) as usize;
                let path = String::from_utf16_lossy(&buf[..n]);
                let name = path.rsplit('\\').next().unwrap_or("").to_owned();
                Module { base: m.0 as u64, size: mi.SizeOfImage, name, path }
            })
            .collect())
    }
}

// ---------------------------------------------------------------- threads

#[derive(Clone, Debug, Serialize)]
pub struct Thread {
    pub tid: u32,
    pub start: u64,
    /// `module.dll+0x1234`, or empty when the address is in no module.
    pub location: String,
    /// Start address lies in private executable memory: injected or JIT code.
    pub unbacked: bool,
    pub cpu_seconds: f64,
    pub started: i64,
    pub priority: i32,
    pub switches: u32,
    pub state: &'static str,
}

fn thread_state(state: u32, reason: u32) -> &'static str {
    match (state, reason) {
        (0, _) => "Initialized",
        (1, _) => "Ready",
        (2, _) => "Running",
        (3, _) => "Standby",
        (4, _) => "Terminated",
        (5, 5 | 12) => "Suspended",
        (5, 6 | 13) => "Waiting (user request)",
        (5, 15) => "Waiting (work queue)",
        (5, 14) => "Waiting (event pair)",
        (5, 16 | 17) => "Waiting (LPC)",
        (5, _) => "Waiting",
        (6, _) => "Transition",
        _ => "Unknown",
    }
}

pub fn threads(pid: u32) -> Res<Vec<Thread>> {
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let mods = modules_of(h.raw()).unwrap_or_default();
    Ok(threads_of(pid)
        .into_iter()
        .map(|t| {
            let mut start = 0usize;
            unsafe {
                if let Ok(th) = OpenThread(THREAD_QUERY_INFORMATION, false, t.tid) {
                    let th = Handle(th);
                    const WIN32_START_ADDRESS: u32 = 9;
                    NtQueryInformationThread(th.raw(), WIN32_START_ADDRESS, &mut start as *mut _ as *mut _, 8, std::ptr::null_mut());
                }
            }
            let a = start as u64;
            let location =
                mods.iter().find(|m| a >= m.base && a < m.base + m.size as u64).map(|m| format!("{}+0x{:X}", m.name, a - m.base)).unwrap_or_default();
            let mut unbacked = false;
            if location.is_empty() && a != 0 {
                let mut mbi = MEMORY_BASIC_INFORMATION::default();
                unsafe { VirtualQueryEx(h.raw(), Some(a as *const _), &mut mbi, size_of_val(&mbi)) };
                unbacked = mbi.Type == MEM_PRIVATE && is_exec(mbi.Protect);
            }
            Thread {
                tid: t.tid,
                start: a,
                location,
                unbacked,
                cpu_seconds: t.cpu_time as f64 / 1e7,
                started: t.started,
                priority: t.priority,
                switches: t.switches,
                state: thread_state(t.state, t.wait_reason),
            }
        })
        .collect())
}

// ---------------------------------------------------------------- memory

#[derive(Clone, Debug, Serialize)]
pub struct Region {
    pub base: u64,
    pub size: u64,
    pub protect: &'static str,
    pub kind: &'static str,
    pub detail: String,
    /// Private executable memory.
    pub suspicious: bool,
}

fn is_exec(p: PAGE_PROTECTION_FLAGS) -> bool {
    p.0 & (PAGE_EXECUTE.0 | PAGE_EXECUTE_READ.0 | PAGE_EXECUTE_READWRITE.0 | PAGE_EXECUTE_WRITECOPY.0) != 0
}

fn protect_name(p: PAGE_PROTECTION_FLAGS) -> &'static str {
    if p.0 & PAGE_GUARD.0 != 0 {
        return "Guard";
    }
    match PAGE_PROTECTION_FLAGS(p.0 & 0xFF) {
        PAGE_NOACCESS => "No access",
        PAGE_READONLY => "R",
        PAGE_READWRITE => "RW",
        PAGE_WRITECOPY => "R (copy on write)",
        PAGE_EXECUTE => "X",
        PAGE_EXECUTE_READ => "RX",
        PAGE_EXECUTE_READWRITE => "RWX",
        PAGE_EXECUTE_WRITECOPY => "RX (copy on write)",
        _ => "?",
    }
}

pub fn regions(pid: u32) -> Res<Vec<Region>> {
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let vols = volumes();
    let mut out = Vec::new();
    let mut addr = 0usize;
    let mut name = vec![0u16; 2048];
    unsafe {
        let mut mbi = MEMORY_BASIC_INFORMATION::default();
        while VirtualQueryEx(h.raw(), Some(addr as *const _), &mut mbi, size_of_val(&mbi)) != 0 {
            if mbi.State == MEM_COMMIT {
                let kind = match mbi.Type {
                    MEM_IMAGE => "Image",
                    MEM_MAPPED => "Mapped",
                    _ => "Private",
                };
                let detail = if mbi.Type == MEM_PRIVATE {
                    String::new()
                } else {
                    let n = GetMappedFileNameW(h.raw(), mbi.BaseAddress, &mut name) as usize;
                    dos_path(&String::from_utf16_lossy(&name[..n]), &vols)
                };
                out.push(Region {
                    base: mbi.BaseAddress as u64,
                    size: mbi.RegionSize as u64,
                    protect: protect_name(mbi.Protect),
                    kind,
                    detail,
                    suspicious: mbi.Type == MEM_PRIVATE && is_exec(mbi.Protect),
                });
            }
            let next = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
            if next <= addr {
                break;
            }
            addr = next;
        }
    }
    Ok(out)
}

pub fn read_memory(pid: u32, addr: u64, len: usize) -> Res<Vec<u8>> {
    let h = open(pid, PROCESS_VM_READ)?;
    Ok(read_at(h.raw(), addr, len))
}

pub(crate) fn read_at(h: HANDLE, addr: u64, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    let mut n = 0;
    unsafe {
        let _ = ReadProcessMemory(h, addr as *const _, buf.as_mut_ptr() as *mut _, len, Some(&mut n));
    }
    buf.truncate(n);
    buf
}

/// Next piece of a region and how far to go on. A page that cannot be read ends
/// the piece, but only that page is skipped, not the rest of the megabyte.
pub(crate) fn read_piece(h: HANDLE, addr: u64, left: u64) -> (Vec<u8>, u64) {
    let want = left.min(1 << 20);
    let data = read_at(h, addr, want as usize);
    let step = if data.len() as u64 == want { want } else { (data.len() as u64 & !0xFFF).max(0x1000) };
    (data, step)
}

// ---------------------------------------------------------------- handles

#[derive(Clone, Debug, Serialize)]
pub struct OpenHandle {
    pub pid: u32,
    pub process: String,
    pub value: u64,
    pub kind: String,
    pub name: String,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawHandle {
    object: usize,
    pid: usize,
    value: usize,
    access: u32,
    creator: u16,
    type_index: u16,
    attributes: u32,
    reserved: u32,
}

unsafe fn object_text(h: HANDLE, class: u32) -> Option<String> {
    let mut buf = vec![0u64; 2048];
    let mut need = 0;
    unsafe {
        let mut st = NtQueryObject(h, class, buf.as_mut_ptr() as *mut _, (buf.len() * 8) as u32, &mut need);
        if st < 0 && need as usize > buf.len() * 8 && need < 1 << 20 {
            buf.resize((need as usize).div_ceil(8), 0);
            st = NtQueryObject(h, class, buf.as_mut_ptr() as *mut _, (buf.len() * 8) as u32, &mut need);
        }
        (st >= 0).then(|| (*(buf.as_ptr() as *const UnicodeStr)).text())
    }
}

/// Resolves object names on a helper thread. Asking for the name of a
/// synchronous pipe can block forever; the helper is then abandoned and replaced.
struct NameResolver {
    tx: mpsc::Sender<isize>,
    rx: mpsc::Receiver<Option<String>>,
}

impl NameResolver {
    fn new() -> Self {
        let (tx, jobs) = mpsc::channel::<isize>();
        let (results, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for h in jobs {
                let h = Handle(HANDLE(h as *mut _));
                let name = unsafe { object_text(h.raw(), 1) };
                if results.send(name).is_err() {
                    break;
                }
            }
        });
        NameResolver { tx, rx }
    }

    /// Takes ownership of `h`.
    fn resolve(&mut self, h: HANDLE) -> Option<String> {
        self.tx.send(h.0 as isize).ok()?;
        match self.rx.recv_timeout(Duration::from_millis(100)) {
            Ok(n) => n,
            Err(_) => {
                *self = NameResolver::new();
                None
            }
        }
    }
}

/// `\Device\HarddiskVolume3` to `C:`.
pub fn volumes() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if mask & (1 << i) != 0 {
            let d = format!("{}:", (b'A' + i) as char);
            let dw = wide(&d);
            let mut buf = [0u16; 512];
            if unsafe { QueryDosDeviceW(PCWSTR(dw.as_ptr()), Some(&mut buf)) } > 0 {
                out.push((from_wide(&buf), d));
            }
        }
    }
    out
}

pub fn dos_path(nt: &str, vols: &[(String, String)]) -> String {
    for (dev, letter) in vols {
        if let Some(rest) = nt.strip_prefix(dev.as_str())
            && (rest.is_empty() || rest.starts_with('\\'))
        {
            return format!("{letter}{rest}");
        }
    }
    for (nt_root, short) in [("\\REGISTRY\\MACHINE", "HKLM"), ("\\REGISTRY\\USER", "HKU"), ("\\Device\\Mup", "\\")] {
        if let Some(rest) = nt.strip_prefix(nt_root) {
            return format!("{short}{rest}");
        }
    }
    nt.to_owned()
}

/// Handles of one process, or of all when `pid` is `None`. `filter` matches
/// the name, case-insensitive.
pub fn handles(pid: Option<u32>, filter: &str, cancel: &(dyn Fn() -> bool + Sync)) -> Res<Vec<OpenHandle>> {
    const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
    if let Some(p) = pid {
        open(p, PROCESS_DUP_HANDLE)?;
    }
    let mut buf = vec![0u64; 1 << 19];
    if !query_system(SYSTEM_EXTENDED_HANDLE_INFORMATION, &mut buf) {
        return Err("The system handle table could not be read.".into());
    }
    let count = buf[0] as usize;
    let raw = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(2) as *const RawHandle, count) };

    let names: HashMap<u32, String> = super::process::list_basic().into_iter().map(|p| (p.pid, p.name)).collect();
    let vols = volumes();
    let filter = filter.to_lowercase();
    let own = std::process::id();
    let wanted: Vec<(usize, &RawHandle)> =
        raw.iter().enumerate().filter(|(_, e)| pid.map_or(e.pid as u32 != own && e.pid != 4, |want| want as usize == e.pid)).collect();
    // A busy computer has hundreds of pipes that do not answer. Several threads share the waiting.
    let next = AtomicUsize::new(0);
    let threads = if wanted.len() < 512 { 1 } else { 12 };
    let mut out: Vec<(usize, OpenHandle)> = std::thread::scope(|s| {
        let work = || resolve_handles(&wanted, &next, &names, &vols, &filter, cancel);
        let all: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    out.sort_unstable_by_key(|x| x.0);
    Ok(out.into_iter().map(|x| x.1).collect())
}

fn resolve_handles(
    wanted: &[(usize, &RawHandle)],
    next: &AtomicUsize,
    names: &HashMap<u32, String>,
    vols: &[(String, String)],
    filter: &str,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Vec<(usize, OpenHandle)> {
    const BATCH: usize = 64;
    let me = unsafe { GetCurrentProcess() };
    let mut resolver = NameResolver::new();
    let mut types: HashMap<u16, String> = HashMap::new();
    let mut open_procs: HashMap<u32, Option<Handle>> = HashMap::new();
    let mut out = Vec::new();

    let batches = std::iter::from_fn(|| {
        let at = next.fetch_add(BATCH, Ordering::Relaxed);
        (at < wanted.len() && !cancel()).then(|| &wanted[at..wanted.len().min(at + BATCH)])
    });
    for &(i, e) in batches.flatten() {
        let p = e.pid as u32;
        let Some(proc) = open_procs.entry(p).or_insert_with(|| open(p, PROCESS_DUP_HANDLE).ok()) else { continue };
        let mut dup = HANDLE::default();
        let ok = unsafe { DuplicateHandle(proc.raw(), HANDLE(e.value as *mut _), me, &mut dup, 0, false, DUPLICATE_SAME_ACCESS) };
        if ok.is_err() {
            continue;
        }
        let kind = types
            .entry(e.type_index)
            .or_insert_with(|| {
                // ObjectTypeInformation starts with the type name.
                unsafe { object_text(dup, 2) }.unwrap_or_default()
            })
            .clone();
        let name = if kind == "Process" {
            let target = unsafe { GetProcessId(dup) };
            drop(Handle(dup));
            names.get(&target).map(|n| format!("{n} ({target})")).unwrap_or_default()
        } else {
            resolver.resolve(dup).map(|n| dos_path(&n, vols)).unwrap_or_default()
        };
        if !filter.is_empty() && !name.to_lowercase().contains(filter) {
            continue;
        }
        out.push((i, OpenHandle { pid: p, process: names.get(&p).cloned().unwrap_or_default(), value: e.value as u64, kind, name }));
    }
    out
}

pub fn close_handle(pid: u32, value: u64) -> Res<()> {
    let p = open(pid, PROCESS_DUP_HANDLE)?;
    let mut dup = HANDLE::default();
    unsafe {
        DuplicateHandle(p.raw(), HANDLE(value as *mut _), GetCurrentProcess(), &mut dup, 0, false, DUPLICATE_CLOSE_SOURCE)
            .map_err(|e| err_text(&e))?;
    }
    drop(Handle(dup));
    Ok(())
}

// ---------------------------------------------------------------- token, environment

pub fn privileges(pid: u32) -> Res<Vec<(String, bool)>> {
    let p = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(p.raw(), TOKEN_QUERY, &mut t).map_err(|e| err_text(&e))?;
        let t = Handle(t);
        let mut n = 0;
        let _ = GetTokenInformation(t.raw(), TokenPrivileges, None, 0, &mut n);
        let mut buf = vec![0u64; (n as usize).div_ceil(8).max(1)];
        GetTokenInformation(t.raw(), TokenPrivileges, Some(buf.as_mut_ptr() as *mut _), n, &mut n).map_err(|e| err_text(&e))?;
        let tp = &*(buf.as_ptr() as *const TOKEN_PRIVILEGES);
        let list = std::slice::from_raw_parts(tp.Privileges.as_ptr(), tp.PrivilegeCount as usize);
        Ok(list
            .iter()
            .map(|l| {
                let mut name = [0u16; 128];
                let mut len = 128;
                let _ = LookupPrivilegeNameW(None, &l.Luid, Some(PWSTR(name.as_mut_ptr())), &mut len);
                (from_wide(&name), l.Attributes.0 & SE_PRIVILEGE_ENABLED.0 != 0)
            })
            .collect())
    }
}

pub fn environment(pid: u32) -> Res<Vec<(String, String)>> {
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let ptr = |addr: u64| -> Res<u64> {
        let b = read_at(h.raw(), addr, 8);
        b.try_into().map(u64::from_le_bytes).map_err(|_| "The process memory could not be read.".to_string())
    };
    // PROCESS_BASIC_INFORMATION: the PEB address is the second pointer.
    let mut pbi = [0u64; 6];
    unsafe {
        if NtQueryInformationProcess(h.raw(), 0, pbi.as_mut_ptr() as *mut _, 48, std::ptr::null_mut()) < 0 || pbi[1] == 0 {
            return Err("The process has no environment.".into());
        }
    }
    let params = ptr(pbi[1] + 0x20)?;
    let env = ptr(params + 0x80)?;
    let size = ptr(params + 0x3F0)?.clamp(2, 1 << 20) as usize;
    let raw = read_at(h.raw(), env, size);
    let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Ok(parse_environment(&units))
}

fn parse_environment(units: &[u16]) -> Vec<(String, String)> {
    units
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        // Names of hidden per-drive entries start with '='.
        .filter(|l| !l.starts_with('='))
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
        .collect()
}

// ---------------------------------------------------------------- actions

/// Ending one of these stops Windows immediately.
pub fn is_critical(pid: u32) -> bool {
    if pid <= 4 {
        return true;
    }
    let Ok(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let mut c = windows::core::BOOL(0);
    unsafe { IsProcessCritical(h.raw(), &mut c).is_ok() && c.as_bool() }
}

pub fn kill(pid: u32) -> Res<()> {
    if is_critical(pid) {
        return Err("Windows would crash without this process, so it was not ended.".into());
    }
    let h = open(pid, PROCESS_TERMINATE)?;
    unsafe { TerminateProcess(h.raw(), 1) }.map_err(|e| err_text(&e))
}

/// Ends a process and everything it started. Returns how many ended.
pub fn kill_tree(pid: u32) -> Res<usize> {
    let all = super::process::list_basic();
    let mut order = vec![pid];
    let mut i = 0;
    while i < order.len() {
        let parent = order[i];
        for p in &all {
            if p.ppid == parent && !order.contains(&p.pid) && p.pid != std::process::id() {
                order.push(p.pid);
            }
        }
        i += 1;
    }
    kill(pid)?;
    Ok(1 + order[1..].iter().filter(|&&p| kill(p).is_ok()).count())
}

pub fn suspend(pid: u32, freeze: bool) -> Res<()> {
    if pid == std::process::id() || is_critical(pid) {
        return Err("This process cannot be suspended safely.".into());
    }
    let h = open(pid, PROCESS_SUSPEND_RESUME)?;
    let st = unsafe { if freeze { NtSuspendProcess(h.raw()) } else { NtResumeProcess(h.raw()) } };
    if st >= 0 { Ok(()) } else { Err(format!("Failed with status 0x{st:08X}.")) }
}

pub const PRIORITIES: [(&str, PROCESS_CREATION_FLAGS); 6] = [
    ("Realtime", REALTIME_PRIORITY_CLASS),
    ("High", HIGH_PRIORITY_CLASS),
    ("Above normal", ABOVE_NORMAL_PRIORITY_CLASS),
    ("Normal", NORMAL_PRIORITY_CLASS),
    ("Below normal", BELOW_NORMAL_PRIORITY_CLASS),
    ("Low", IDLE_PRIORITY_CLASS),
];

pub fn set_priority(pid: u32, class: PROCESS_CREATION_FLAGS) -> Res<()> {
    let h = open(pid, PROCESS_SET_INFORMATION)?;
    unsafe { SetPriorityClass(h.raw(), class) }.map_err(|e| err_text(&e))
}

/// Current and system-wide processor masks.
pub fn affinity(pid: u32) -> Res<(usize, usize)> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let (mut p, mut s) = (0, 0);
    unsafe { GetProcessAffinityMask(h.raw(), &mut p, &mut s) }.map_err(|e| err_text(&e))?;
    Ok((p, s))
}

pub fn set_affinity(pid: u32, mask: usize) -> Res<()> {
    let h = open(pid, PROCESS_SET_INFORMATION)?;
    unsafe { SetProcessAffinityMask(h.raw(), mask) }.map_err(|e| err_text(&e))
}

/// Writes a crash dump for offline analysis.
pub fn dump(pid: u32, path: &str, full: bool) -> Res<u64> {
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_DUP_HANDLE)?;
    let p = wide(path);
    let kind = if full {
        MiniDumpWithFullMemory | MiniDumpWithHandleData | MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules
    } else {
        MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules | MiniDumpWithDataSegs
    };
    let result = unsafe {
        let f = CreateFileW(PCWSTR(p.as_ptr()), FILE_GENERIC_WRITE.0, FILE_SHARE_NONE, None, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, None)
            .map_err(|e| err_text(&e))?;
        let f = Handle(f);
        MiniDumpWriteDump(h.raw(), pid, f.raw(), kind, None, None, None).map_err(|e| err_text(&e))
    };
    match result {
        Ok(()) => Ok(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)),
        Err(e) => {
            // Do not leave a truncated dump that looks usable.
            let _ = std::fs::remove_file(path);
            Err(e)
        }
    }
}

// ---------------------------------------------------------------- string search

#[derive(Clone, Debug, Serialize)]
pub struct FoundString {
    pub addr: u64,
    pub text: String,
    pub wide: bool,
}

/// ASCII and UTF-16 strings in committed, readable memory.
pub fn strings(pid: u32, filter: &str, min: usize, cancel: &dyn Fn() -> bool) -> Res<Vec<FoundString>> {
    const LIMIT: usize = 200_000;
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let filter = filter.to_lowercase();
    let mut out = Vec::new();
    for r in regions(pid)?.iter().filter(|r| r.protect != "No access" && r.protect != "Guard") {
        let mut off = 0u64;
        while off < r.size && out.len() < LIMIT {
            if cancel() {
                return Ok(out);
            }
            let (data, step) = read_piece(h.raw(), r.base + off, r.size - off);
            scan_strings(&data, min, &mut |pos, text, wide| {
                if (filter.is_empty() || text.to_lowercase().contains(&filter)) && out.len() < LIMIT {
                    out.push(FoundString { addr: r.base + off + pos as u64, text, wide });
                }
            });
            off += step;
        }
    }
    Ok(out)
}

pub fn scan_strings(b: &[u8], min: usize, found: &mut dyn FnMut(usize, String, bool)) {
    let printable = |c: u8| (0x20..0x7F).contains(&c);
    let min = min.max(3);
    let mut i = 0;
    while i < b.len() {
        if !printable(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        if i + 1 < b.len() && b[i + 1] == 0 {
            while i + 1 < b.len() && printable(b[i]) && b[i + 1] == 0 {
                i += 2;
            }
            let n = (i - start) / 2;
            if n >= min {
                found(start, b[start..i].iter().step_by(2).map(|&c| c as char).collect(), true);
            }
            // "x\0" may also end an ASCII string; continue after it.
            continue;
        }
        while i < b.len() && printable(b[i]) {
            i += 1;
        }
        if i - start >= min {
            found(start, String::from_utf8_lossy(&b[start..i]).into_owned(), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ascii_and_wide_strings() {
        let mut b = b"\x01hello\0\x02".to_vec();
        b.extend("wide text".encode_utf16().flat_map(u16::to_le_bytes));
        b.extend([0, 0, b'a', b'b', 0xFF]);
        let mut got = Vec::new();
        scan_strings(&b, 4, &mut |p, s, w| got.push((p, s, w)));
        assert_eq!(got, [(1, "hello".to_string(), false), (8, "wide text".to_string(), true)]);
    }

    #[test]
    fn environment_parsing() {
        let u: Vec<u16> = "=C:=C:\\x\0PATH=a;b=c\0X=\0\0junk=1\0".encode_utf16().collect();
        assert_eq!(parse_environment(&u), [("PATH".into(), "a;b=c".into()), ("X".into(), "".to_string())]);
    }

    #[test]
    fn nt_paths() {
        let v = [("\\Device\\HarddiskVolume1".to_string(), "C:".to_string())];
        assert_eq!(dos_path("\\Device\\HarddiskVolume1\\a", &v), "C:\\a");
        assert_eq!(dos_path("\\Device\\HarddiskVolume12\\a", &v), "\\Device\\HarddiskVolume12\\a");
        assert_eq!(dos_path("\\REGISTRY\\MACHINE\\SOFTWARE", &v), "HKLM\\SOFTWARE");
    }

    #[test]
    fn inspects_itself() {
        let me = std::process::id();
        assert!(modules(me).unwrap().iter().any(|m| m.name.eq_ignore_ascii_case("ntdll.dll")));
        let t = threads(me).unwrap();
        assert!(t.iter().any(|t| !t.location.is_empty()) && t.iter().all(|t| !t.unbacked));
        assert!(regions(me).unwrap().iter().any(|r| r.kind == "Image" && r.detail.contains(":\\")));
        assert!(environment(me).unwrap().iter().any(|(k, _)| k.eq_ignore_ascii_case("PATH")));
        assert!(!privileges(me).unwrap().is_empty());
    }

    #[test]
    fn finds_and_closes_a_file_handle() {
        let path = std::env::temp_dir().join("tdt-handle-test.txt");
        let f = std::fs::File::create(&path).unwrap();
        let me = std::process::id();
        let l = handles(Some(me), "tdt-handle-test", &|| false).unwrap();
        assert_eq!(l.len(), 1, "{l:?}");
        assert_eq!((l[0].kind.as_str(), l[0].name.contains(":\\")), ("File", true));
        close_handle(me, l[0].value).unwrap();
        std::mem::forget(f);
        assert!(handles(Some(me), "tdt-handle-test", &|| false).unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn suspend_resume_and_kill() {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let pid = c.id();
        std::thread::sleep(Duration::from_millis(300));
        // A busy computer needs a moment until every thread has stopped.
        let becomes = |want: bool| {
            (0..30).any(|_| {
                std::thread::sleep(Duration::from_millis(100));
                super::super::process::Sampler::default().sample().iter().any(|p| p.pid == pid && p.suspended == want)
            })
        };
        let stopped = suspend(pid, true).is_ok() && becomes(true);
        let resumed = suspend(pid, false).is_ok() && becomes(false);
        kill(pid).unwrap();
        assert!(!c.wait().unwrap().success());
        assert!(stopped && resumed, "stopped {stopped}, resumed {resumed}");
        assert!(kill(4).is_err());
    }

    #[test]
    fn dump_is_valid() {
        let mut c = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let path = std::env::temp_dir().join("tdt-test.dmp");
        let size = dump(c.id(), path.to_str().unwrap(), false);
        let _ = c.kill();
        let _ = c.wait();
        assert!(size.unwrap() > 1000);
        assert_eq!(&std::fs::read(&path).unwrap()[..4], b"MDMP");
        let _ = std::fs::remove_file(path);
    }
}
