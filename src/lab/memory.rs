//! Value search and editing in another process, and loading of DLLs.

use crate::collect::inspect::{open, read_at, read_piece, regions};
use crate::sys::{Handle, err_text, wide};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::core::{PCSTR, s, w};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    I32,
    I64,
    F32,
    F64,
}

pub const KINDS: [(Kind, &str); 4] = [(Kind::I32, "32-bit integer"), (Kind::I64, "64-bit integer"), (Kind::F32, "Float"), (Kind::F64, "Double")];

impl Kind {
    pub fn size(self) -> usize {
        if matches!(self, Kind::I32 | Kind::F32) { 4 } else { 8 }
    }

    pub fn parse(self, s: &str) -> Option<Vec<u8>> {
        let s = s.trim().replace(',', ".");
        Some(match self {
            Kind::I32 => s.parse::<i32>().ok().or_else(|| s.parse::<u32>().ok().map(|v| v as i32))?.to_le_bytes().to_vec(),
            Kind::I64 => s.parse::<i64>().ok().or_else(|| s.parse::<u64>().ok().map(|v| v as i64))?.to_le_bytes().to_vec(),
            Kind::F32 => s.parse::<f32>().ok()?.to_le_bytes().to_vec(),
            Kind::F64 => s.parse::<f64>().ok()?.to_le_bytes().to_vec(),
        })
    }

    pub fn number(self, b: &[u8]) -> f64 {
        match self {
            Kind::I32 => i32::from_le_bytes(b[..4].try_into().unwrap()) as f64,
            Kind::I64 => i64::from_le_bytes(b[..8].try_into().unwrap()) as f64,
            Kind::F32 => f32::from_le_bytes(b[..4].try_into().unwrap()) as f64,
            Kind::F64 => f64::from_le_bytes(b[..8].try_into().unwrap()),
        }
    }

    pub fn show(self, b: &[u8]) -> String {
        if b.len() < self.size() {
            return "?".into();
        }
        match self {
            Kind::I64 => i64::from_le_bytes(b[..8].try_into().unwrap()).to_string(),
            Kind::F32 => f32::from_le_bytes(b[..4].try_into().unwrap()).to_string(),
            _ => self.number(b).to_string(),
        }
    }

    /// Exact for integers. A float matches when it rounds to what was typed,
    /// because programs show 12.3 for 12.2998.
    fn equals(self, b: &[u8], want: &[u8], decimals: u32) -> bool {
        match self {
            Kind::I32 | Kind::I64 => b == want,
            _ => (self.number(b) - self.number(want)).abs() <= 0.5 / 10f64.powi(decimals as i32) + f64::EPSILON,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub addr: u64,
    pub bytes: [u8; 8],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Compare {
    Equal,
    Changed,
    Unchanged,
    Greater,
    Less,
}

pub const LIMIT: usize = 2_000_000;

fn decimals(s: &str) -> u32 {
    s.trim().replace(',', ".").split_once('.').map(|x| x.1.len() as u32).unwrap_or(0)
}

/// Every aligned place in writable memory that holds the value.
pub fn first_scan(pid: u32, kind: Kind, value: &str, cancel: &dyn Fn() -> bool) -> Result<Vec<Hit>, String> {
    let want = kind.parse(value).ok_or("This is not a number of the chosen type.")?;
    let dec = decimals(value);
    let h = open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let mut out = Vec::new();
    for r in regions(pid)?.iter().filter(|r| r.protect.contains('W')) {
        let mut off = 0;
        while off < r.size {
            if cancel() {
                return Ok(out);
            }
            let (data, step) = read_piece(h.raw(), r.base + off, r.size - off);
            for (i, c) in data.chunks_exact(kind.size()).enumerate() {
                if kind.equals(c, &want, dec) {
                    let mut bytes = [0; 8];
                    bytes[..c.len()].copy_from_slice(c);
                    out.push(Hit { addr: r.base + off + (i * kind.size()) as u64, bytes });
                    if out.len() >= LIMIT {
                        return Err("Too many matches. Search for a less common value.".into());
                    }
                }
            }
            off += step;
        }
    }
    Ok(out)
}

/// Keeps the hits that fit the comparison with their last value.
pub fn next_scan(pid: u32, kind: Kind, hits: &[Hit], how: Compare, value: &str) -> Result<Vec<Hit>, String> {
    let want = if how == Compare::Equal { kind.parse(value).ok_or("This is not a number of the chosen type.")? } else { Vec::new() };
    let dec = decimals(value);
    let h = open(pid, PROCESS_VM_READ)?;
    let mut out = Vec::new();
    // Hits come in address order, so one page read serves many of them.
    let (mut page, mut data) = (u64::MAX, Vec::new());
    for x in hits {
        if x.addr & !0xFFF != page {
            page = x.addr & !0xFFF;
            data = read_at(h.raw(), page, 0x1000);
        }
        let o = (x.addr - page) as usize;
        let Some(now) = data.get(o..o + kind.size()) else { continue };
        let old = &x.bytes[..kind.size()];
        let keep = match how {
            Compare::Equal => kind.equals(now, &want, dec),
            Compare::Changed => now != old,
            Compare::Unchanged => now == old,
            Compare::Greater => kind.number(now) > kind.number(old),
            Compare::Less => kind.number(now) < kind.number(old),
        };
        if keep {
            let mut bytes = [0; 8];
            bytes[..now.len()].copy_from_slice(now);
            out.push(Hit { addr: x.addr, bytes });
        }
    }
    Ok(out)
}

pub fn write(pid: u32, addr: u64, data: &[u8]) -> Result<(), String> {
    let h = open(pid, PROCESS_VM_WRITE | PROCESS_VM_OPERATION)?;
    let mut n = 0;
    unsafe {
        WriteProcessMemory(h.raw(), addr as *const c_void, data.as_ptr() as *const c_void, data.len(), Some(&mut n)).map_err(|e| err_text(&e))?;
    }
    if n == data.len() { Ok(()) } else { Err("Only a part was written.".into()) }
}

type Frozen = Mutex<HashMap<(u32, u64), Vec<u8>>>;

fn frozen() -> &'static Frozen {
    static F: OnceLock<Frozen> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// Writes the value again and again until `unfreeze`, or until the process ends.
pub fn freeze(pid: u32, addr: u64, data: Vec<u8>) {
    static STARTED: OnceLock<()> = OnceLock::new();
    frozen().lock().unwrap().insert((pid, addr), data);
    STARTED.get_or_init(|| {
        std::thread::spawn(|| {
            loop {
                let l: Vec<_> = frozen().lock().unwrap().iter().map(|(k, v)| (*k, v.clone())).collect();
                for ((pid, addr), v) in &l {
                    if write(*pid, *addr, v).is_err() {
                        frozen().lock().unwrap().remove(&(*pid, *addr));
                    }
                }
                std::thread::sleep(Duration::from_millis(if l.is_empty() { 300 } else { 50 }));
            }
        });
    });
}

pub fn unfreeze(pid: u32, addr: u64) {
    frozen().lock().unwrap().remove(&(pid, addr));
}

pub fn is_frozen(pid: u32, addr: u64) -> bool {
    frozen().lock().unwrap().contains_key(&(pid, addr))
}

/// Refuses processes whose kernel32 is at another address than ours.
fn same_architecture(h: HANDLE) -> Result<(), String> {
    let mut wow = windows::core::BOOL(0);
    unsafe { IsWow64Process(h, &mut wow) }.map_err(|e| err_text(&e))?;
    if wow.as_bool() { Err("This works only with 64-bit processes.".into()) } else { Ok(()) }
}

fn remote_call(h: HANDLE, function: PCSTR, arg: *const c_void) -> Result<u32, String> {
    unsafe {
        let k = GetModuleHandleW(w!("kernel32.dll")).map_err(|e| err_text(&e))?;
        let f = GetProcAddress(k, function).ok_or("kernel32 function not found")?;
        let start: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(f);
        let t = Handle(CreateRemoteThread(h, None, 0, Some(start), Some(arg), 0, None).map_err(|e| err_text(&e))?);
        if WaitForSingleObject(t.raw(), 10_000) != WAIT_OBJECT_0 {
            return Err("The process did not answer within 10 seconds.".into());
        }
        let mut code = 0;
        GetExitCodeThread(t.raw(), &mut code).map_err(|e| err_text(&e))?;
        Ok(code)
    }
}

const ACCESS: PROCESS_ACCESS_RIGHTS =
    PROCESS_ACCESS_RIGHTS(PROCESS_CREATE_THREAD.0 | PROCESS_QUERY_INFORMATION.0 | PROCESS_VM_OPERATION.0 | PROCESS_VM_WRITE.0 | PROCESS_VM_READ.0);

pub fn load_dll(pid: u32, path: &str) -> Result<(), String> {
    let h = open(pid, ACCESS)?;
    same_architecture(h.raw())?;
    let p = wide(path);
    let bytes: Vec<u8> = p.iter().flat_map(|u| u.to_le_bytes()).collect();
    unsafe {
        let mem = VirtualAllocEx(h.raw(), None, bytes.len(), MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if mem.is_null() {
            return Err("No memory could be reserved in the process.".into());
        }
        let r = write(pid, mem as u64, &bytes).and_then(|_| remote_call(h.raw(), s!("LoadLibraryW"), mem));
        // After a timeout the thread may still read the path, so it stays.
        if r.is_ok() {
            let _ = VirtualFreeEx(h.raw(), mem, 0, MEM_RELEASE);
        }
        match r? {
            0 => Err("The process refused the DLL. Check that it is 64-bit and that everything it needs is there.".into()),
            _ => Ok(()),
        }
    }
}

pub fn unload_dll(pid: u32, base: u64) -> Result<(), String> {
    let h = open(pid, ACCESS)?;
    same_architecture(h.raw())?;
    match remote_call(h.raw(), s!("FreeLibrary"), base as *const c_void)? {
        0 => Err("The module could not be unloaded.".into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(Kind::I32.show(&Kind::I32.parse("-5").unwrap()), "-5");
        assert_eq!(Kind::I32.parse("4294967295").unwrap(), [255; 4]);
        assert_eq!(Kind::I64.show(&Kind::I64.parse("9007199254740993").unwrap()), "9007199254740993");
        assert!(Kind::I32.parse("1.5").is_none() && Kind::F32.parse("1,5").is_some());
        let v = 12.297f32.to_le_bytes();
        assert!(Kind::F32.equals(&v, &Kind::F32.parse("12.3").unwrap(), 1) && !Kind::F32.equals(&v, &Kind::F32.parse("12.300").unwrap(), 3));
    }

    #[test]
    fn scan_write_and_freeze() {
        let me = std::process::id();
        let mut v = Box::new(1_987_654_321i32);
        let p = &mut *v as *mut i32;
        let set = |x: i32| unsafe { p.write_volatile(x) };
        let get = || unsafe { p.read_volatile() };
        let hits = first_scan(me, Kind::I32, "1987654321", &|| false).unwrap();
        assert!(hits.iter().any(|h| h.addr == p as u64));
        set(1_987_654_322);
        let hits = next_scan(me, Kind::I32, &hits, Compare::Greater, "").unwrap();
        assert!(hits.iter().any(|h| h.addr == p as u64));
        write(me, p as u64, &7i32.to_le_bytes()).unwrap();
        assert_eq!(get(), 7);
        freeze(me, p as u64, 9i32.to_le_bytes().to_vec());
        std::thread::sleep(Duration::from_millis(500));
        set(1);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(get(), 9);
        unfreeze(me, p as u64);
        std::thread::sleep(Duration::from_millis(100));
        set(1);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(get(), 1);
        drop(v);
    }

    #[test]
    fn loads_and_unloads_a_dll() {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let find = || crate::collect::inspect::modules(c.id()).unwrap().into_iter().find(|m| m.name.eq_ignore_ascii_case("winmm.dll"));
        assert!(find().is_none());
        let dll = format!("{}\\System32\\winmm.dll", crate::sys::windows_dir());
        load_dll(c.id(), &dll).unwrap();
        let m = find().expect("loaded");
        unload_dll(c.id(), m.base).unwrap();
        assert!(find().is_none());
        assert!(load_dll(c.id(), "C:\\nope.dll").is_err());
        let _ = c.kill();
        let _ = c.wait();
    }
}
