//! Volumes, physical disks and their SMART / NVMe health.

use crate::sys::{Handle, from_wide, wide};
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows::core::PCWSTR;

#[derive(Clone, Debug, Serialize)]
pub struct Volume {
    pub root: String,
    pub label: String,
    pub file_system: String,
    pub kind: &'static str,
    pub total: u64,
    pub free: u64,
}

impl Volume {
    pub fn used_percent(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.total - self.free) as f32 / self.total as f32 * 100.0 }
    }
}

pub fn volumes() -> Vec<Volume> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let root = format!("{}:\\", (b'A' + i) as char);
            let r = wide(&root);
            let r = PCWSTR(r.as_ptr());
            let kind = match unsafe { GetDriveTypeW(r) } {
                2 => "Removable",
                3 => "Fixed",
                4 => "Network",
                5 => "Optical",
                6 => "RAM disk",
                _ => return None,
            };
            let (mut label, mut fs) = ([0u16; 64], [0u16; 64]);
            let (mut free, mut total) = (0, 0);
            unsafe {
                // An empty card reader or DVD drive has no volume; leave it out.
                GetDiskFreeSpaceExW(r, None, Some(&mut total), Some(&mut free)).ok()?;
                let _ = GetVolumeInformationW(r, Some(&mut label), None, None, None, Some(&mut fs));
            }
            Some(Volume { root, label: from_wide(&label), file_system: from_wide(&fs), kind, total, free })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Health {
    Good,
    Warning,
    Critical,
    Unknown,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Attribute {
    pub id: u8,
    pub name: String,
    pub value: String,
    pub normalized: Option<u8>,
    pub threshold: Option<u8>,
    pub health: Health,
}

#[derive(Clone, Debug, Serialize)]
pub struct Disk {
    pub number: u32,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub bus: &'static str,
    pub ssd: Option<bool>,
    pub size: u64,
    pub health: Health,
    pub reasons: Vec<String>,
    pub temperature: Option<i32>,
    pub hours: Option<u64>,
    /// Percent of rated endurance used (SSD).
    pub wear: Option<u32>,
    pub written: Option<u64>,
    pub attributes: Vec<Attribute>,
    /// Why there is no SMART data, if there is none.
    pub note: String,
}

fn open(n: u32, access: u32) -> windows::core::Result<Handle> {
    let p = wide(&format!("\\\\.\\PhysicalDrive{n}"));
    unsafe {
        CreateFileW(PCWSTR(p.as_ptr()), access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
            .map(Handle)
    }
}

unsafe fn ioctl(h: &Handle, code: u32, input: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut n = 0;
    unsafe {
        DeviceIoControl(
            h.raw(),
            code,
            Some(input.as_ptr() as *const c_void),
            input.len() as u32,
            Some(out.as_mut_ptr() as *mut c_void),
            out.len() as u32,
            Some(&mut n),
            None,
        )
        .ok()?;
    }
    Some(n as usize)
}

fn query_property(h: &Handle, property: i32, out: &mut [u8]) -> Option<usize> {
    let mut q = [0u8; 12];
    q[..4].copy_from_slice(&property.to_le_bytes());
    unsafe { ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, &q, out) }
}

pub fn disk_numbers() -> Vec<u32> {
    // Numbers can have gaps after a disk was removed.
    (0..64).filter(|n| open(*n, 0).is_ok()).collect()
}

pub fn disks() -> Vec<Disk> {
    disk_numbers().into_iter().filter_map(read_disk).collect()
}

fn le32(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).unwrap_or(0)
}

fn read_disk(n: u32) -> Option<Disk> {
    let h = open(n, 0).ok()?;
    let mut buf = vec![0u8; 4096];
    let len = query_property(&h, StorageDeviceProperty.0, &mut buf)?;
    let text = |field: usize| -> String {
        let o = le32(&buf, field) as usize;
        if o == 0 || o >= len {
            return String::new();
        }
        buf[o..len].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect::<String>().trim().to_owned()
    };
    // STORAGE_DEVICE_DESCRIPTOR: vendor 12, product 16, revision 20, serial 24, bus 28.
    let bus_id = le32(&buf, 28);
    let mut d = Disk {
        number: n,
        model: format!("{} {}", text(12), text(16)).trim().to_owned(),
        serial: text(24).trim_end_matches('.').to_owned(),
        firmware: text(20),
        bus: match bus_id {
            1 => "SCSI",
            3 => "ATA",
            7 => "USB",
            8 => "RAID",
            9 => "iSCSI",
            10 => "SAS",
            11 => "SATA",
            12 => "SD",
            13 => "MMC",
            14 | 15 => "Virtual",
            16 => "Storage Spaces",
            17 => "NVMe",
            _ => "Other",
        },
        ssd: None,
        size: 0,
        health: Health::Unknown,
        reasons: Vec::new(),
        temperature: None,
        hours: None,
        wear: None,
        written: None,
        attributes: Vec::new(),
        note: String::new(),
    };
    let mut geo = [0u8; 256];
    if unsafe { ioctl(&h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut geo) }.is_some() {
        d.size = u64::from_le_bytes(geo[24..32].try_into().unwrap());
    }
    let mut seek = [0u8; 16];
    if query_property(&h, StorageDeviceSeekPenaltyProperty.0, &mut seek).is_some_and(|n| n >= 9) {
        d.ssd = Some(seek[8] == 0);
    }
    if bus_id == 17 {
        d.ssd = Some(true);
    }

    match open(n, (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0) {
        Err(_) => d.note = "Restart as administrator to read health data.".into(),
        Ok(rw) => {
            // Many USB and RAID bridges answer neither; that is normal.
            if let Some(log) = nvme_log(&rw) {
                apply_nvme(&mut d, &log);
            } else if let Some((data, thresholds)) = ata_smart(&rw) {
                apply_ata(&mut d, &data, &thresholds);
            } else {
                d.note = if matches!(d.bus, "Virtual" | "SCSI" | "SAS" | "iSCSI") {
                    "Virtual and server controllers do not pass SMART data on.".into()
                } else {
                    "The disk or its controller does not report SMART data.".into()
                };
            }
        }
    }
    Some(d)
}

// ---------------------------------------------------------------- NVMe

fn nvme_log(h: &Handle) -> Option<Vec<u8>> {
    // STORAGE_PROPERTY_QUERY header (8) + STORAGE_PROTOCOL_SPECIFIC_DATA (40) + log page.
    const LOG: usize = 512;
    let mut b = vec![0u8; 8 + 40 + LOG];
    let mut put = |o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put(0, StorageDeviceProtocolSpecificProperty.0 as u32);
    put(8, 3); // ProtocolTypeNvme
    put(12, 2); // NVMeDataTypeLogPage
    put(16, 2); // SMART / health information
    put(24, 40); // data offset
    put(28, LOG as u32);
    let mut out = b.clone();
    let n = unsafe { ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, &b, &mut out) }?;
    let off = 8 + le32(&out, 24) as usize;
    let len = le32(&out, 28) as usize;
    if len < LOG || n < off + LOG {
        return None;
    }
    let log = out[off..off + LOG].to_vec();
    // An all-zero page means the driver ignored the request.
    log[1..200].iter().any(|&x| x != 0).then_some(log)
}

fn apply_nvme(d: &mut Disk, log: &[u8]) {
    let u128_at = |o: usize| u128::from_le_bytes(log[o..o + 16].try_into().unwrap());
    let warn = log[0];
    let temp = u16::from_le_bytes([log[1], log[2]]) as i32 - 273;
    let (spare, spare_min, used) = (log[3], log[4], log[5] as u32);
    let media = u128_at(160);
    d.temperature = Some(temp);
    d.wear = Some(used);
    d.hours = Some(u128_at(128) as u64);
    d.written = Some((u128_at(48) as u64).saturating_mul(512_000));
    d.health = Health::Good;

    let bad = |d: &mut Disk, h: Health, why: String| {
        if d.health != Health::Critical {
            d.health = h;
        }
        d.reasons.push(why);
    };
    for (bit, text) in [
        (0, "Spare capacity is below the limit"),
        (2, "Reliability is degraded by media errors"),
        (3, "The drive switched to read-only"),
        (4, "The volatile memory backup failed"),
    ] {
        if warn & (1 << bit) != 0 {
            bad(d, Health::Critical, text.into());
        }
    }
    if warn & 2 != 0 {
        bad(d, Health::Warning, format!("Temperature is outside the allowed range ({temp} °C)"));
    }
    if used >= 100 {
        bad(d, Health::Warning, format!("Rated endurance is used up ({used}%)"));
    } else if used >= 90 {
        bad(d, Health::Warning, format!("{used}% of the rated endurance is used"));
    }
    if media > 0 {
        bad(d, Health::Warning, format!("{media} media errors"));
    }

    let mut row = |id: u8, name: &str, value: String, health: Health| {
        d.attributes.push(Attribute { id, name: name.into(), value, normalized: None, threshold: None, health })
    };
    let ok = |c: bool| if c { Health::Good } else { Health::Warning };
    row(1, "Critical warning flags", format!("0x{warn:02X}"), if warn == 0 { Health::Good } else { Health::Critical });
    row(2, "Temperature", format!("{temp} °C"), ok(warn & 2 == 0));
    row(3, "Available spare", format!("{spare}%"), ok(spare > spare_min));
    row(4, "Spare threshold", format!("{spare_min}%"), Health::Good);
    row(5, "Endurance used", format!("{used}%"), ok(used < 90));
    row(6, "Data read", crate::fmt::bytes((u128_at(32) as u64).saturating_mul(512_000)), Health::Good);
    row(7, "Data written", crate::fmt::bytes((u128_at(48) as u64).saturating_mul(512_000)), Health::Good);
    row(8, "Power cycles", u128_at(112).to_string(), Health::Good);
    row(9, "Power-on hours", u128_at(128).to_string(), Health::Good);
    row(10, "Unsafe shutdowns", u128_at(144).to_string(), Health::Good);
    row(11, "Media errors", media.to_string(), ok(media == 0));
    row(12, "Error log entries", u128_at(176).to_string(), Health::Good);
}

// ---------------------------------------------------------------- ATA

fn ata_smart(h: &Handle) -> Option<(Vec<u8>, Vec<u8>)> {
    let read = |feature: u8| -> Option<Vec<u8>> {
        smart_ioctl(h, feature).or_else(|| ata_pass_through(h, feature)).filter(|b| {
            // The 512-byte sector ends with a checksum that makes the sum zero.
            b.iter().any(|&x| x != 0) && b.iter().fold(0u8, |a, &x| a.wrapping_add(x)) == 0
        })
    };
    Some((read(0xD0)?, read(0xD1).unwrap_or_default()))
}

fn smart_ioctl(h: &Handle, feature: u8) -> Option<Vec<u8>> {
    // SENDCMDINPARAMS: buffer size, IDEREGS (features, count, number, cyl low, cyl high, head, command).
    let mut i = [0u8; 33];
    i[..4].copy_from_slice(&512u32.to_le_bytes());
    i[4..11].copy_from_slice(&[feature, 1, 1, 0x4F, 0xC2, 0xA0, 0xB0]);
    let mut out = vec![0u8; 16 + 512];
    let n = unsafe { ioctl(h, SMART_RCV_DRIVE_DATA, &i, &mut out) }?;
    (n >= 16 + 512).then(|| out[16..].to_vec())
}

fn ata_pass_through(h: &Handle, feature: u8) -> Option<Vec<u8>> {
    const IOCTL_ATA_PASS_THROUGH: u32 = 0x0004_D02C;
    // ATA_PASS_THROUGH_EX (48 bytes on x64) followed by the data buffer.
    let mut b = vec![0u8; 48 + 512];
    b[0..2].copy_from_slice(&48u16.to_le_bytes());
    b[2..4].copy_from_slice(&3u16.to_le_bytes()); // DRDY | DATA_IN
    b[8..12].copy_from_slice(&512u32.to_le_bytes());
    b[12..16].copy_from_slice(&5u32.to_le_bytes()); // seconds
    b[24..32].copy_from_slice(&48u64.to_le_bytes());
    b[40..47].copy_from_slice(&[feature, 1, 1, 0x4F, 0xC2, 0xA0, 0xB0]);
    let mut out = b.clone();
    let n = unsafe { ioctl(h, IOCTL_ATA_PASS_THROUGH, &b, &mut out) }?;
    // Bit 0 of the returned status register is the error flag.
    (n >= 48 + 512 && out[46] & 1 == 0).then(|| out[48..].to_vec())
}

fn attribute_name(id: u8) -> &'static str {
    match id {
        1 => "Read error rate",
        2 => "Throughput performance",
        3 => "Spin-up time",
        4 => "Start/stop count",
        5 => "Reallocated sectors",
        7 => "Seek error rate",
        8 => "Seek time performance",
        9 => "Power-on hours",
        10 => "Spin retry count",
        11 => "Calibration retries",
        12 => "Power cycles",
        170 => "Available reserved space",
        171 => "Program failures",
        172 => "Erase failures",
        173 => "Wear levelling",
        174 => "Unexpected power losses",
        175 => "Power loss protection",
        176 => "Erase failures (chip)",
        177 => "Wear levelling count",
        179 => "Used reserved blocks",
        180 => "Unused reserved blocks",
        181 => "Program failures (total)",
        182 => "Erase failures (total)",
        183 => "Runtime bad blocks",
        184 => "End-to-end errors",
        187 => "Uncorrectable errors reported",
        188 => "Command timeouts",
        189 => "High fly writes",
        190 => "Airflow temperature",
        191 => "Shock events",
        192 => "Emergency head parks",
        193 => "Load/unload cycles",
        194 => "Temperature",
        195 => "Hardware ECC recovered",
        196 => "Reallocation events",
        197 => "Pending sectors",
        198 => "Offline uncorrectable sectors",
        199 => "Interface CRC errors",
        200 => "Write error rate",
        202 => "Data address mark errors / life used",
        231 => "SSD life left",
        232 => "Endurance remaining",
        233 => "Media wearout indicator",
        234 => "Average erase count",
        235 => "Good block count",
        240 => "Head flying hours",
        241 => "Total host writes",
        242 => "Total host reads",
        246 => "Total host sector writes",
        249 => "NAND writes",
        _ => "Vendor specific",
    }
}

fn apply_ata(d: &mut Disk, data: &[u8], thresholds: &[u8]) {
    let limit = |id: u8| (0..30).map(|i| 2 + i * 12).find(|&o| thresholds.get(o) == Some(&id)).and_then(|o| thresholds.get(o + 1)).copied();
    d.health = Health::Good;
    for i in 0..30 {
        let o = 2 + i * 12;
        let Some(a) = data.get(o..o + 12) else { break };
        let id = a[0];
        if id == 0 {
            continue;
        }
        let flags = u16::from_le_bytes([a[1], a[2]]);
        let norm = a[3];
        let raw = a[5..11].iter().rev().fold(0u64, |v, &b| v << 8 | b as u64);
        let low = raw & 0xFFFF_FFFF;
        let thr = limit(id);
        let mut health = Health::Good;
        let mut value = raw.to_string();
        match id {
            5 | 197 | 198 | 187 | 184 if low > 0 => {
                health = Health::Warning;
                d.reasons.push(format!("{}: {low}", attribute_name(id)));
            }
            // A bad cable, not a failing disk.
            199 if low > 100 => {
                health = Health::Warning;
                d.reasons.push(format!("{low} interface CRC errors, check the cable"));
            }
            9 => {
                // Some vendors keep minutes or milliseconds in the upper bytes.
                d.hours = Some(low);
                value = low.to_string();
            }
            190 | 194 => {
                let t = (raw & 0xFF) as i32;
                if t > 0 && (id == 194 || d.temperature.is_none()) {
                    d.temperature = Some(t);
                }
                value = format!("{t} °C");
                if t >= 60 {
                    health = Health::Warning;
                    d.reasons.push(format!("Hot: {t} °C"));
                }
            }
            177 | 231 | 233 if d.ssd != Some(false) && (1..=100).contains(&norm) => {
                let used = 100 - norm as u32;
                d.wear = Some(d.wear.unwrap_or(0).max(used));
                if used >= 90 {
                    health = Health::Warning;
                    d.reasons.push(format!("{used}% of the rated endurance is used"));
                }
            }
            _ => {}
        }
        if let Some(t) = thr
            && t > 0
            && norm <= t
            && norm > 0
        {
            // Bit 0: pre-failure attribute, as opposed to ageing.
            health = if flags & 1 != 0 { Health::Critical } else { Health::Warning };
            d.reasons.push(format!("{} is below the maker's limit ({norm} of {t})", attribute_name(id)));
        }
        if health == Health::Critical || (health == Health::Warning && d.health == Health::Good) {
            d.health = health;
        }
        d.attributes.push(Attribute { id, name: attribute_name(id).into(), value, normalized: Some(norm), threshold: thr, health });
    }
}

// ---------------------------------------------------------------- activity

#[derive(Clone, Copy, Default, Debug)]
pub struct Activity {
    pub read: u64,
    pub written: u64,
    pub idle: i64,
    pub at: i64,
}

/// Cumulative counters; two samples give rates and active time.
pub fn activity(n: u32) -> Option<Activity> {
    let h = open(n, 0).ok()?;
    let mut o = [0u8; 88];
    unsafe { ioctl(&h, IOCTL_DISK_PERFORMANCE, &[], &mut o) }?;
    let q = |i: usize| i64::from_le_bytes(o[i..i + 8].try_into().unwrap());
    // DISK_PERFORMANCE: read, written, read time, write time, idle time, ..., query time.
    Some(Activity { read: q(0) as u64, written: q(8) as u64, idle: q(32), at: q(56) })
}

// ---------------------------------------------------------------- space usage

#[derive(Clone, Debug, Default, Serialize)]
pub struct Usage {
    pub path: PathBuf,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
}

/// Space on disk of the direct children of `root`, largest first. Links and mount
/// points are not followed, and a file with several names (hard links) counts once.
/// `fresh` reads the drive again even if it was read a moment ago.
pub fn usage(root: &Path, fresh: bool, cancel: &(dyn Fn() -> bool + Sync)) -> Vec<Usage> {
    let mut v = match super::mft::children(root, fresh, cancel) {
        Some(l) => l.into_iter().map(|c| Usage { path: root.join(c.name), size: c.size, files: c.files, is_dir: c.is_dir }).collect(),
        None => walk(root, cancel),
    };
    v.sort_by_key(|u: &Usage| std::cmp::Reverse(u.size));
    v
}

/// Goes through every folder. For other file systems, network drives and users without administrator rights.
fn walk(root: &Path, cancel: &(dyn Fn() -> bool + Sync)) -> Vec<Usage> {
    // Administrators may read every folder this way, e.g. System Volume Information.
    let _ = crate::sys::token::enable_privilege("SeBackupPrivilege");
    let seen = Mutex::new(HashSet::new());
    let size_of = |l: &[Item], dir: &Path| -> Vec<u64> {
        let first: Vec<bool> = {
            let mut seen = seen.lock().unwrap();
            l.iter().map(|e| !e.is_dir() && (e.id == 0 || seen.insert(e.id))).collect()
        };
        l.iter().zip(first).map(|(e, first)| if first { e.on_disk(dir) } else { 0 }).collect()
    };
    let mut top = list(root);
    top.retain(|e| !e.is_link());
    let sizes = size_of(&top, root);
    let total: Vec<(AtomicU64, AtomicU64)> = top.iter().zip(sizes).map(|(e, s)| (s.into(), (!e.is_dir() as u64).into())).collect();

    // Folders still to read, with the row they count for, and how many are waiting or being read.
    // All threads share them, so one large folder does not leave the others idle.
    let mut queue: Vec<_> = top.iter().enumerate().filter(|(_, e)| e.is_dir()).map(|(i, e)| (root.join(&e.name), i)).collect();
    // The last one is read first. The component store comes at the end, so that files it shares
    // with System32 count there, as in the file table.
    let store = |p: &Path| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("WinSxS"));
    queue.sort_by_key(|(p, _)| !store(p));
    let state = Mutex::new((queue.len(), queue));
    let more = Condvar::new();
    let threads = std::thread::available_parallelism().map_or(8, |c| c.get() * 2).clamp(4, 16);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let mut g = more.wait_while(state.lock().unwrap(), |(open, q)| *open > 0 && q.is_empty()).unwrap();
                    let Some((dir, row)) = g.1.pop() else { return };
                    drop(g);
                    let mut below = Vec::new();
                    if !cancel() {
                        let mut l = list(&dir);
                        l.retain(|e| !e.is_link());
                        total[row].0.fetch_add(size_of(&l, &dir).iter().sum(), Ordering::Relaxed);
                        total[row].1.fetch_add(l.iter().filter(|e| !e.is_dir()).count() as u64, Ordering::Relaxed);
                        below.extend(l.iter().filter(|e| e.is_dir()).map(|e| (dir.join(&e.name), row)));
                    }
                    let mut g = state.lock().unwrap();
                    g.0 = g.0 + below.len() - 1;
                    let wake = g.0 == 0 || !below.is_empty();
                    for f in below {
                        if store(&f.0) {
                            g.1.insert(0, f);
                        } else {
                            g.1.push(f);
                        }
                    }
                    drop(g);
                    if wake {
                        more.notify_all();
                    }
                }
            });
        }
    });
    let row = |(e, (size, files)): (&Item, (AtomicU64, AtomicU64))| Usage {
        path: root.join(&e.name),
        size: size.into_inner(),
        files: files.into_inner(),
        is_dir: e.is_dir(),
    };
    top.iter().zip(total).map(row).collect()
}
struct Item {
    name: std::ffi::OsString,
    size: u64,
    length: u64,
    id: u64,
    attributes: u32,
    tag: u32,
}

impl Item {
    /// Files that Windows compressed (CompactOS, compact /exe) are listed with 0 bytes.
    fn on_disk(&self, dir: &Path) -> u64 {
        let online_only = (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS).0;
        if self.size > 0 || self.length == 0 || self.attributes & online_only != 0 {
            return self.size;
        }
        let p = long_path(&dir.join(&self.name));
        let mut high = 0u32;
        let low = unsafe { GetCompressedFileSizeW(PCWSTR(p.as_ptr()), Some(&mut high)) };
        if low == u32::MAX && std::io::Error::last_os_error().raw_os_error() != Some(0) {
            return 0;
        }
        (high as u64) << 32 | low as u64
    }

    fn is_dir(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0
    }

    /// OneDrive placeholders are reparse points as well, but only links have the name surrogate bit.
    fn is_link(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && self.tag & 0x2000_0000 != 0
    }
}

/// The prefix allows paths longer than 260 characters.
fn long_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let long = p.is_absolute() && !p.as_os_str().to_string_lossy().starts_with("\\\\");
    (if long { "\\\\?\\" } else { "" }).encode_utf16().chain(p.as_os_str().encode_wide()).chain([0]).collect()
}

/// Folder contents with size on disk and file id, without opening each file.
fn list(dir: &Path) -> Vec<Item> {
    use std::os::windows::ffi::OsStringExt;
    let mut out = Vec::new();
    let path = long_path(dir);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    let h = unsafe { CreateFileW(PCWSTR(path.as_ptr()), FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) };
    let Ok(h) = h.map(Handle) else { return out };
    let mut buf = vec![0u64; 8192];
    while unsafe { GetFileInformationByHandleEx(h.0, FileIdBothDirectoryInfo, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32) }.is_ok() {
        let mut at = 0usize;
        loop {
            // Entries are 8-byte aligned and stay inside the buffer, which Windows guarantees.
            let (e, name) = unsafe {
                let p = buf.as_ptr().cast::<u8>().add(at).cast::<FILE_ID_BOTH_DIR_INFO>();
                (&*p, std::slice::from_raw_parts((&raw const (*p).FileName).cast::<u16>(), (*p).FileNameLength as usize / 2))
            };
            if name != [46] && name != [46, 46] {
                out.push(Item {
                    name: std::ffi::OsString::from_wide(name),
                    size: e.AllocationSize as u64,
                    length: e.EndOfFile as u64,
                    id: e.FileId as u64,
                    attributes: e.FileAttributes,
                    // For reparse points this field holds the tag.
                    tag: e.EaSize,
                });
            }
            if e.NextEntryOffset == 0 {
                break;
            }
            at += e.NextEntryOffset as usize;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(ssd: bool) -> Disk {
        Disk {
            number: 0,
            model: String::new(),
            serial: String::new(),
            firmware: String::new(),
            bus: "SATA",
            ssd: Some(ssd),
            size: 0,
            health: Health::Unknown,
            reasons: vec![],
            temperature: None,
            hours: None,
            wear: None,
            written: None,
            attributes: vec![],
            note: String::new(),
        }
    }

    fn sector(rows: &[(u8, u16, u8, u64)]) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        for (i, (id, flags, norm, raw)) in rows.iter().enumerate() {
            let o = 2 + i * 12;
            b[o] = *id;
            b[o + 1..o + 3].copy_from_slice(&flags.to_le_bytes());
            b[o + 3] = *norm;
            b[o + 5..o + 11].copy_from_slice(&raw.to_le_bytes()[..6]);
        }
        b
    }

    #[test]
    fn healthy_ata_disk() {
        let mut d = blank(false);
        apply_ata(&mut d, &sector(&[(5, 1, 100, 0), (9, 0, 90, 0x0A00_0000_2710), (194, 0, 64, 0x0014_0000_0024), (199, 0, 200, 3)]), &[]);
        assert_eq!((d.health, d.hours, d.temperature), (Health::Good, Some(10_000), Some(36)));
        assert!(d.reasons.is_empty());
    }

    #[test]
    fn failing_ata_disk() {
        let mut d = blank(false);
        let mut t = vec![0u8; 512];
        t[2] = 5;
        t[3] = 36;
        apply_ata(&mut d, &sector(&[(5, 1, 20, 4000), (197, 0, 100, 8)]), &t);
        assert_eq!((d.health, d.reasons.len()), (Health::Critical, 3));
        let mut d = blank(false);
        apply_ata(&mut d, &sector(&[(197, 0, 100, 8)]), &t);
        assert_eq!(d.health, Health::Warning);
    }

    #[test]
    fn nvme_health() {
        let mut log = vec![0u8; 512];
        log[1..3].copy_from_slice(&(273u16 + 41).to_le_bytes());
        (log[3], log[4], log[5]) = (100, 10, 7);
        log[48..56].copy_from_slice(&2_000_000u64.to_le_bytes());
        log[128..136].copy_from_slice(&1234u64.to_le_bytes());
        let mut d = blank(true);
        apply_nvme(&mut d, &log);
        assert_eq!((d.health, d.temperature, d.wear, d.hours, d.written), (Health::Good, Some(41), Some(7), Some(1234), Some(1_024_000_000_000)));
        log[0] = 4;
        log[160] = 2;
        let mut d = blank(true);
        apply_nvme(&mut d, &log);
        assert_eq!((d.health, d.reasons.len()), (Health::Critical, 2));
    }

    #[test]
    fn reads_this_machine() {
        assert!(volumes().iter().any(|v| v.root == "C:\\" && v.total > v.free && v.file_system == "NTFS"));
        let d = disks();
        assert!(!d.is_empty() && d[0].size > 1 << 30, "{d:?}");
        assert!(activity(d[0].number).unwrap().read > 0);
    }

    #[test]
    fn measures_folders() {
        let t = std::env::temp_dir().join("tdt-usage");
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("a\\b")).unwrap();
        std::fs::write(t.join("a\\b\\x"), [0; 3000]).unwrap();
        std::fs::write(t.join("a\\y"), [0; 100_000]).unwrap();
        std::fs::hard_link(t.join("a\\y"), t.join("a\\b\\same")).unwrap();
        std::fs::write(t.join("z"), [0; 10]).unwrap();
        for u in [usage(&t, true, &|| false), walk(&t, &|| false)] {
            assert_eq!(u.iter().map(|u| (u.files, u.is_dir)).collect::<Vec<_>>(), [(3, true), (1, false)]);
            // Size on disk is rounded up to clusters, and the linked file counts once.
            assert!((103_000..180_000).contains(&u[0].size) && (8..=65_536).contains(&u[1].size), "{u:?}");
        }
        let _ = std::fs::remove_dir_all(&t);
    }

    /// Compares the file table with a walk. Run with: cargo test --lib -- --ignored --nocapture table_agrees
    #[test]
    #[ignore]
    fn table_agrees() {
        let roots = std::env::var("TDT_ROOTS").unwrap_or("C:\\;C:\\Windows".into());
        for root in roots.split(';') {
            let t = std::time::Instant::now();
            let mut w = walk(Path::new(root), &|| false);
            let walk = t.elapsed();
            let t = std::time::Instant::now();
            let m = crate::collect::mft::children(Path::new(root), true, &|| false).unwrap_or_default();
            println!("{root}: walk {walk:?}, table {:?}, rows {} {}", t.elapsed(), w.len(), m.len());
            w.sort_by(|a, b| a.path.cmp(&b.path));
            for u in w {
                let n = u.path.file_name().unwrap();
                let c = m.iter().find(|c| c.name == n).map(|c| (c.size, c.files));
                if c != Some((u.size, u.files)) {
                    println!("  {}: walk {} {}, table {c:?}", n.display(), u.size, u.files);
                }
            }
        }
    }
}
