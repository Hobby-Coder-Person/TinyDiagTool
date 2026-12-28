//! Machine inventory and live CPU, memory and GPU load.

use super::process::NtQuerySystemInformation;
use crate::sys::reg::{HKLM, Key, read_str, read_u32};
use crate::sys::wmi::Wmi;
use crate::sys::{from_wide, wide};
use serde::Serialize;
use std::collections::HashMap;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::*;
use windows::core::PCWSTR;

#[derive(Clone, Debug, Default, Serialize)]
pub struct System {
    pub computer: String,
    pub domain: String,
    pub os: String,
    pub build: String,
    pub installed: i64,
    pub manufacturer: String,
    pub model: String,
    pub serial: String,
    pub board: String,
    pub bios: String,
    pub bios_date: String,
    pub cpu: String,
    pub cores: u32,
    pub threads: u32,
    pub base_mhz: u32,
    pub ram_total: u64,
    pub memory: Vec<MemoryModule>,
    pub memory_slots: u32,
    pub gpus: Vec<Gpu>,
    pub displays: Vec<Display>,
    pub battery: Option<Battery>,
    pub problem_devices: Vec<ProblemDevice>,
    pub virtual_machine: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MemoryModule {
    pub slot: String,
    pub size: u64,
    pub speed: u64,
    pub maker: String,
    pub part: String,
    pub kind: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Gpu {
    pub name: String,
    pub memory: u64,
    pub driver: String,
    pub driver_date: String,
    pub luid: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Display {
    pub name: String,
    pub device: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub primary: bool,
    pub made: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub on_ac: bool,
    pub minutes_left: Option<u32>,
    pub design_mwh: u64,
    pub full_mwh: u64,
    pub cycles: u64,
}

impl Battery {
    /// Remaining share of the original capacity.
    pub fn health(&self) -> Option<u32> {
        (self.design_mwh > 0 && self.full_mwh > 0).then(|| (self.full_mwh * 100 / self.design_mwh).min(100) as u32)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ProblemDevice {
    pub name: String,
    pub code: u64,
    pub meaning: &'static str,
    pub id: String,
}

const NT: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";

/// Name and build from the registry; reports Windows 11 correctly although
/// ProductName still says Windows 10.
pub fn os_version() -> (String, String) {
    let k = Key::open(HKLM, NT);
    let s = |n: &str| k.as_ref().and_then(|k| k.str(n)).unwrap_or_default();
    let build = s("CurrentBuild");
    let mut name = s("ProductName");
    if build.parse::<u32>().unwrap_or(0) >= 22000 && s("InstallationType") == "Client" {
        name = name.replace("Windows 10", "Windows 11");
    }
    let ubr = k.as_ref().and_then(|k| k.u32("UBR")).unwrap_or(0);
    (format!("{name} {}", s("DisplayVersion")).trim().to_owned(), format!("{build}.{ubr}"))
}

pub fn uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

pub fn system() -> System {
    let mut s = System::default();
    (s.os, s.build) = os_version();
    s.computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    s.installed = read_u32(HKLM, NT, "InstallDate").unwrap_or(0) as i64;
    const CPU: &str = "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0";
    s.cpu = read_str(HKLM, CPU, "ProcessorNameString").unwrap_or_default().trim().to_owned();
    s.base_mhz = read_u32(HKLM, CPU, "~MHz").unwrap_or(0);
    if let Some(b) = Key::open(HKLM, "HARDWARE\\DESCRIPTION\\System\\BIOS") {
        let g = |n: &str| b.str(n).unwrap_or_default();
        s.manufacturer = g("SystemManufacturer");
        s.model = g("SystemProductName");
        s.board = format!("{} {}", g("BaseBoardManufacturer"), g("BaseBoardProduct")).trim().to_owned();
        s.bios = format!("{} {}", g("BIOSVendor"), g("BIOSVersion")).trim().to_owned();
        s.bios_date = iso_date(&g("BIOSReleaseDate"));
    }
    let id = format!("{} {}", s.manufacturer, s.model).to_lowercase();
    s.virtual_machine = ["virtual", "vmware", "qemu", "kvm", "xen", "parallels"].iter().any(|v| id.contains(v));
    s.ram_total = memory().total;
    s.threads = std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1);
    s.gpus = gpus();

    if let Ok(w) = Wmi::connect("root\\cimv2") {
        if let Some(r) = w.query("SELECT Domain FROM Win32_ComputerSystem").first() {
            s.domain = r.str("Domain");
        }
        if let Some(r) = w.query("SELECT SerialNumber FROM Win32_BIOS").first() {
            s.serial = r.str("SerialNumber");
        }
        let cpus = w.query("SELECT NumberOfCores, NumberOfLogicalProcessors FROM Win32_Processor");
        s.cores = cpus.iter().map(|r| r.u64("NumberOfCores") as u32).sum();
        s.threads = s.threads.max(cpus.iter().map(|r| r.u64("NumberOfLogicalProcessors") as u32).sum());
        for r in w.query("SELECT * FROM Win32_PhysicalMemory") {
            s.memory.push(MemoryModule {
                slot: r.str("DeviceLocator"),
                size: r.u64("Capacity"),
                speed: r.u64("ConfiguredClockSpeed").max(if r.u64("ConfiguredClockSpeed") == 0 { r.u64("Speed") } else { 0 }),
                maker: r.str("Manufacturer"),
                part: r.str("PartNumber"),
                kind: match r.u64("SMBIOSMemoryType") {
                    20 => "DDR",
                    21 => "DDR2",
                    24 => "DDR3",
                    26 => "DDR4",
                    30 => "LPDDR4",
                    34 => "DDR5",
                    35 => "LPDDR5",
                    _ => "",
                },
            });
        }
        s.memory_slots = w.query("SELECT MemoryDevices FROM Win32_PhysicalMemoryArray").iter().map(|r| r.u64("MemoryDevices") as u32).sum();
        for r in w.query("SELECT Name, ConfigManagerErrorCode, DeviceID FROM Win32_PnPEntity WHERE ConfigManagerErrorCode <> 0") {
            let code = r.u64("ConfigManagerErrorCode");
            // 45: not connected at the moment, which is no fault.
            if code != 45 {
                s.problem_devices.push(ProblemDevice { name: r.str("Name"), code, meaning: device_problem(code), id: r.str("DeviceID") });
            }
        }
    }
    s.displays = displays();
    s.battery = battery();
    s
}

pub fn device_problem(code: u64) -> &'static str {
    match code {
        1 => "Not configured correctly",
        3 => "The driver is corrupt or memory is low",
        10 => "The device cannot start",
        12 => "Not enough free resources",
        14 => "Needs a restart",
        18 => "Drivers must be reinstalled",
        22 => "Disabled",
        24 => "Not present or not working",
        28 => "Drivers are not installed",
        31 => "Not working properly",
        32 => "The driver service is disabled",
        37 | 39 => "The driver could not be loaded",
        43 => "Stopped because it reported problems",
        47 => "Prepared for safe removal",
        48 => "Blocked because of known problems",
        52 => "The driver is not signed",
        _ => "Has a problem",
    }
}

fn gpus() -> Vec<Gpu> {
    let mut out: Vec<Gpu> = Vec::new();
    // Driver details live in the display class key, matched by name.
    const CLASS: &str = "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut drivers = HashMap::new();
    for sub in Key::open(HKLM, CLASS).map(|k| k.subkeys()).unwrap_or_default() {
        if let Some(k) = Key::open(HKLM, &format!("{CLASS}\\{sub}"))
            && let Some(name) = k.str("DriverDesc")
        {
            drivers.insert(name, (k.str("DriverVersion").unwrap_or_default(), k.str("DriverDate").unwrap_or_default()));
        }
    }
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for i in 0.. {
            let Ok(a) = f.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            let name = from_wide(&d.Description);
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || name.contains("Basic Render") {
                continue;
            }
            let (driver, driver_date) = drivers.remove(&name).unwrap_or_default();
            let driver_date = iso_date(&driver_date);
            out.push(Gpu {
                name,
                memory: d.DedicatedVideoMemory as u64,
                driver,
                driver_date,
                luid: format!("0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart, d.AdapterLuid.LowPart),
            });
        }
    }
    if out.is_empty() {
        // Virtual machines and servers may have a display driver but no DXGI hardware.
        out.extend(drivers.into_iter().map(|(name, (driver, driver_date))| Gpu {
            name,
            memory: 0,
            driver,
            driver_date: iso_date(&driver_date),
            luid: String::new(),
        }));
    }
    out
}

fn displays() -> Vec<Display> {
    // Maker names from EDID, keyed by the PnP instance.
    let mut edid = HashMap::new();
    if let Ok(w) = Wmi::connect("root\\wmi") {
        for r in w.query("SELECT * FROM WmiMonitorID") {
            let text = |n: &str| r.ints(n).iter().filter(|c| **c != 0).filter_map(|c| char::from_u32(*c)).collect::<String>();
            let (week, year) = (r.u64("WeekOfManufacture"), r.u64("YearOfManufacture"));
            let made = match (year, week) {
                (0, _) => String::new(),
                // 0 and 255 mean that the maker gave no week.
                (_, 0 | 255) => year.to_string(),
                _ => format!("{year}, week {week}"),
            };
            let id = r.str("InstanceName").to_uppercase();
            edid.insert(id.trim_end_matches("_0").replace('\\', "#"), (text("UserFriendlyName"), made));
        }
    }
    let mut out = Vec::new();
    unsafe {
        for i in 0.. {
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(None, i, &mut d, 0).as_bool() {
                break;
            }
            if d.StateFlags.0 & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP.0 == 0 {
                continue;
            }
            let dev = PCWSTR(d.DeviceName.as_ptr());
            let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
            let _ = EnumDisplaySettingsW(dev, ENUM_CURRENT_SETTINGS, &mut mode);
            let mut m = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;
            let _ = EnumDisplayDevicesW(dev, 0, &mut m, EDD_GET_DEVICE_INTERFACE_NAME);
            let path = from_wide(&m.DeviceID).to_uppercase();
            let known = edid.iter().find(|(k, _)| path.contains(k.as_str())).map(|(_, v)| v.clone()).unwrap_or_default();
            out.push(Display {
                name: if known.0.is_empty() { from_wide(&m.DeviceString) } else { known.0 },
                device: from_wide(&d.DeviceName).trim_start_matches("\\\\.\\").to_owned(),
                width: mode.dmPelsWidth,
                height: mode.dmPelsHeight,
                hz: mode.dmDisplayFrequency,
                primary: d.StateFlags.0 & DISPLAY_DEVICE_PRIMARY_DEVICE.0 != 0,
                made: known.1,
            });
        }
    }
    out
}

fn battery() -> Option<Battery> {
    let mut p = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut p).ok()? };
    // 128: no battery, 255: unknown.
    if p.BatteryFlag & 128 != 0 || p.BatteryFlag == 255 {
        return None;
    }
    let mut b = Battery {
        percent: p.BatteryLifePercent.min(100),
        charging: p.BatteryFlag & 8 != 0,
        on_ac: p.ACLineStatus == 1,
        minutes_left: (p.BatteryLifeTime != u32::MAX).then_some(p.BatteryLifeTime / 60),
        design_mwh: 0,
        full_mwh: 0,
        cycles: 0,
    };
    if let Ok(w) = Wmi::connect("root\\wmi") {
        let sum = |q: &str, f: &str| w.query(q).iter().map(|r| r.u64(f)).sum::<u64>();
        b.design_mwh = sum("SELECT * FROM BatteryStaticData", "DesignedCapacity");
        b.full_mwh = sum("SELECT * FROM BatteryFullChargedCapacity", "FullChargedCapacity");
        b.cycles = sum("SELECT * FROM BatteryCycleCount", "CycleCount");
    }
    Some(b)
}

// ---------------------------------------------------------------- live load

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub commit: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub paged_pool: u64,
    pub nonpaged_pool: u64,
}

impl Memory {
    pub fn used_percent(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.total - self.available) as f32 / self.total as f32 * 100.0 }
    }
}

pub fn memory() -> Memory {
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let mut p = PERFORMANCE_INFORMATION::default();
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
        let _ = GetPerformanceInfo(&mut p, size_of::<PERFORMANCE_INFORMATION>() as u32);
    }
    let page = p.PageSize as u64;
    Memory {
        total: m.ullTotalPhys,
        available: m.ullAvailPhys,
        commit: p.CommitTotal as u64 * page,
        commit_limit: p.CommitLimit as u64 * page,
        cached: p.SystemCache as u64 * page,
        paged_pool: p.KernelPaged as u64 * page,
        nonpaged_pool: p.KernelNonpaged as u64 * page,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CoreTimes {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupts: u32,
}

/// Per-core load since the previous call.
#[derive(Default)]
pub struct CpuMeter {
    last: Vec<CoreTimes>,
}

impl CpuMeter {
    pub fn sample(&mut self) -> Vec<f32> {
        const PROCESSOR_PERFORMANCE: u32 = 8;
        let mut now = vec![CoreTimes::default(); 256];
        let mut n = 0;
        let bytes = (now.len() * size_of::<CoreTimes>()) as u32;
        if unsafe { NtQuerySystemInformation(PROCESSOR_PERFORMANCE, now.as_mut_ptr() as *mut _, bytes, &mut n) } < 0 {
            return Vec::new();
        }
        now.truncate(n as usize / size_of::<CoreTimes>());
        let out = if self.last.len() == now.len() {
            now.iter()
                .zip(&self.last)
                .map(|(a, b)| {
                    // Kernel time includes idle time.
                    let total = (a.kernel - b.kernel) + (a.user - b.user);
                    if total <= 0 { 0.0 } else { (100.0 - (a.idle - b.idle) as f32 / total as f32 * 100.0).clamp(0.0, 100.0) }
                })
                .collect()
        } else {
            vec![0.0; now.len()]
        };
        self.last = now;
        out
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PowerInfo {
    number: u32,
    max: u32,
    current: u32,
    limit: u32,
    max_idle: u32,
    idle: u32,
}

/// Highest current clock across cores, in MHz.
pub fn cpu_mhz(threads: usize) -> u32 {
    let mut v = vec![PowerInfo::default(); threads.max(1)];
    unsafe {
        let _ = CallNtPowerInformation(ProcessorInformation, None, 0, Some(v.as_mut_ptr() as *mut _), (v.len() * size_of::<PowerInfo>()) as u32);
    }
    v.iter().map(|p| p.current).max().unwrap_or(0)
}

/// GPU load per adapter LUID from performance counters.
pub struct GpuMeter {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
}

unsafe impl Send for GpuMeter {}

#[derive(Clone, Copy, Debug, Default)]
pub struct GpuLoad {
    pub percent: f32,
    pub memory: u64,
}

impl GpuMeter {
    pub fn new() -> Option<GpuMeter> {
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 {
                return None;
            }
            let add = |path: &str| {
                let p = wide(path);
                let mut c = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(q, PCWSTR(p.as_ptr()), 0, &mut c) == 0).then_some(c)
            };
            match (add("\\GPU Engine(*)\\Utilization Percentage"), add("\\GPU Adapter Memory(*)\\Dedicated Usage")) {
                (Some(engines), Some(memory)) => {
                    PdhCollectQueryData(q);
                    Some(GpuMeter { query: q, engines, memory })
                }
                _ => {
                    PdhCloseQuery(q);
                    None
                }
            }
        }
    }

    pub fn sample(&mut self) -> HashMap<String, GpuLoad> {
        let mut out: HashMap<String, GpuLoad> = HashMap::new();
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return out;
            }
            // Engines (3D, copy, video) work in parallel: add processes per engine, then take the busiest.
            let mut engines: HashMap<(String, String), f64> = HashMap::new();
            for (name, v) in values(self.engines) {
                if let Some((luid, engine)) = engine_key(&name) {
                    *engines.entry((luid, engine)).or_default() += v;
                }
            }
            for ((luid, _), v) in engines {
                let l = out.entry(luid).or_default();
                l.percent = l.percent.max(v.min(100.0) as f32);
            }
            for (name, v) in values(self.memory) {
                if let Some((luid, _)) = engine_key(&name) {
                    out.entry(luid).or_default().memory += v as u64;
                }
            }
        }
        out
    }
}

/// `pid_4_luid_0x00000000_0x0000AB12_phys_0_eng_3_engtype_3D` to (LUID, engine).
fn engine_key(name: &str) -> Option<(String, String)> {
    let l = name.to_lowercase();
    let rest = &l[l.find("luid_")? + 5..];
    let end = rest.find("_phys_")?;
    let engine = rest.find("_eng_").map(|i| rest[i + 5..].to_owned()).unwrap_or_default();
    Some((rest[..end].to_owned(), engine))
}

unsafe fn values(c: PDH_HCOUNTER) -> Vec<(String, f64)> {
    unsafe {
        let (mut size, mut n) = (0, 0);
        PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut n, None);
        if size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let p = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut n, Some(p)) != 0 {
            return Vec::new();
        }
        std::slice::from_raw_parts(p, n as usize)
            .iter()
            .filter(|i| i.FmtValue.CStatus == 0)
            .map(|i| (crate::sys::from_pwstr(i.szName), i.FmtValue.Anonymous.doubleValue))
            .collect()
    }
}

impl Drop for GpuMeter {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// "9-25-2025" or "09/25/2025", as firmware and drivers write it, to "2025-09-25".
fn iso_date(s: &str) -> String {
    let p: Vec<u32> = s.split(['/', '-']).filter_map(|x| x.trim().parse().ok()).collect();
    match p[..] {
        [m, d, y] if y > 1900 && (1..=12).contains(&m) => format!("{y}-{m:02}-{d:02}"),
        _ => s.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(
            [iso_date("9-25-2025"), iso_date("06/21/2006"), iso_date("2025-09-25"), iso_date("")],
            ["2025-09-25", "2006-06-21", "2025-09-25", ""]
        );
    }

    #[test]
    fn gpu_engine_names() {
        let k = engine_key("pid_4_luid_0x00000000_0x0000AB12_phys_0_eng_3_engtype_3D").unwrap();
        assert_eq!(k, ("0x00000000_0x0000ab12".into(), "3_engtype_3d".into()));
        assert!(engine_key("nonsense").is_none());
    }

    #[test]
    fn inventory() {
        let s = system();
        assert!(s.os.contains("Windows") && s.build.contains('.') && !s.cpu.is_empty() && !s.computer.is_empty());
        assert!(s.threads >= s.cores && s.cores > 0 && s.ram_total > 1 << 30);
        assert!(!s.gpus.is_empty());
    }

    #[test]
    fn cpu_load() {
        assert_eq!(size_of::<CoreTimes>(), 48);
        let mut m = CpuMeter::default();
        m.sample();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let v = m.sample();
        assert!(!v.is_empty() && v.iter().all(|x| (0.0..=100.0).contains(x)));
        let mem = memory();
        assert!(mem.available < mem.total && mem.commit < mem.commit_limit);
    }
}
