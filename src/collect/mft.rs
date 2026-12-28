//! Folder sizes of a whole NTFS volume, read from its Master File Table.
//!
//! Asking for every folder costs a round trip each. The table holds the name, parent and
//! size of every file in one place, so it can be read at the speed of the disk. Opening a
//! volume needs administrator rights.

use crate::sys::{from_wide, wide};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Error, Result};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows::core::PCWSTR;

type Cancel<'a> = &'a (dyn Fn() -> bool + Sync);

const ROOT: u32 = 5;
/// Records below this number belong to NTFS itself.
const FIRST_FILE: u32 = 16;
const DIR: u8 = 1;
const LINK: u8 = 2;

/// One name of a file or folder. A file with hard links has several.
struct Name {
    rec: u32,
    parent: u32,
    at: u32,
    len: u8,
}

/// What one thread read. An extension record reports under the record it belongs to.
#[derive(Default)]
struct Part {
    names: Vec<Name>,
    text: Vec<u16>,
    /// Record, flags, size on disk.
    facts: Vec<(u32, u8, u64)>,
    /// Pieces of the table itself: first cluster within the table, runs on the disk.
    table: Vec<(u64, Vec<(u64, u64)>)>,
}

pub struct Child {
    pub name: std::ffi::OsString,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
}

pub struct Index {
    parts: Vec<Part>,
    flags: Vec<u8>,
    /// By record: size on disk, for folders including everything below.
    size: Vec<u64>,
    /// By record: number of files below a folder.
    files: Vec<u32>,
    /// Record -> parent that a file with several names is counted under.
    home: HashMap<u32, u32>,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// NTFS replaces the last two bytes of every sector with a check number. Puts the real
/// bytes back; None for a record that is unused or was being written.
fn fixup(r: &mut [u8]) -> Option<()> {
    if r.get(..4)? != b"FILE" {
        return None;
    }
    let (at, n) = (u16_at(r, 4)? as usize, u16_at(r, 6)? as usize);
    let check = u16_at(r, at)?;
    for i in 1..n {
        let end = i * 512 - 2;
        if u16_at(r, end)? != check {
            return None;
        }
        let v = u16_at(r, at + i * 2)?;
        r[end..end + 2].copy_from_slice(&v.to_le_bytes());
    }
    Some(())
}

/// Decodes a run list to (first cluster, clusters). Holes are left out.
fn runs(mut b: &[u8]) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut start = 0i64;
    while let Some(&h) = b.first() {
        let (l, o) = ((h & 15) as usize, (h >> 4) as usize);
        if h == 0 || l == 0 || l > 8 || o > 8 || b.len() < 1 + l + o {
            break;
        }
        let mut n = [0u8; 8];
        n[..l].copy_from_slice(&b[1..1 + l]);
        if o > 0 {
            let mut d = [if b[l + o] & 0x80 != 0 { 0xff } else { 0u8 }; 8];
            d[..o].copy_from_slice(&b[1 + l..1 + l + o]);
            start = start.wrapping_add(i64::from_le_bytes(d));
            out.push((start as u64, u64::from_le_bytes(n)));
        }
        b = &b[1 + l + o..];
    }
    out
}

/// Reads one record whose check numbers were already undone.
fn decode(rec: u32, r: &[u8], p: &mut Part) -> Option<()> {
    let state = u16_at(r, 22)?;
    if state & 1 == 0 {
        return None;
    }
    let base = u64_at(r, 32)? & 0xffff_ffff_ffff;
    let owner = if base == 0 { rec } else { base as u32 };
    let mut flags = if state & 2 != 0 { DIR } else { 0 };
    let mut size = 0u64;
    let mut o = u16_at(r, 20)? as usize;
    while let (Some(kind), Some(len)) = (u32_at(r, o), u32_at(r, o + 4)) {
        if kind == u32::MAX || len < 24 {
            break;
        }
        let Some(a) = r.get(o..o + len as usize) else { break };
        let resident = a[8] == 0;
        let value = || {
            let (n, at) = (u32_at(a, 16)? as usize, u16_at(a, 20)? as usize);
            a.get(at..at + n)
        };
        match kind {
            // File name. Type 2 is the short 8.3 alias of another name.
            0x30 if resident => {
                if let Some(v) = value()
                    && v.len() >= 66
                    && v[65] != 2
                    && let Some(n) = v.get(66..66 + v[64] as usize * 2)
                {
                    let at = p.text.len() as u32;
                    p.text.extend(n.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)));
                    p.names.push(Name { rec: owner, parent: u64_at(v, 0)? as u32, at, len: v[64] });
                }
            }
            // Contents: the unnamed stream, or the one that holds them when Windows compressed the file.
            0x80 if a[9] == 0 || is_compact(a) => {
                if resident {
                    size += (u32_at(a, 16)? as u64).next_multiple_of(8);
                } else if u64_at(a, 16)? == 0 {
                    // Compressed and sparse streams keep the space really used in a field of its own.
                    let partial = u16_at(a, 12)? & 0x8001 != 0;
                    size += u64_at(a, if partial { 64 } else { 40 })?;
                }
                if owner == 0 && !resident {
                    p.table.push((u64_at(a, 16)?, runs(a.get(u16_at(a, 32)? as usize..)?)));
                }
            }
            // Reparse point. Only links have this bit; OneDrive files do not.
            0xc0 if resident && value().and_then(|v| u32_at(v, 0)).is_some_and(|t| t & 0x2000_0000 != 0) => flags |= LINK,
            _ => {}
        }
        o += len as usize;
    }
    p.facts.push((owner, flags, size));
    Some(())
}

fn is_compact(a: &[u8]) -> bool {
    const NAME: &str = "WofCompressedData";
    let at = u16_at(a, 10).unwrap_or(0) as usize;
    a[9] as usize == NAME.len() && a.get(at..at + NAME.len() * 2).is_some_and(|n| n.as_chunks().0.iter().zip(NAME.bytes()).all(|(c, b)| *c == [b, 0]))
}

/// Unbuffered reads need memory aligned to a sector.
struct Aligned(Vec<u8>, usize);

impl Aligned {
    fn new(n: usize) -> Aligned {
        let v = vec![0u8; n + 4096];
        let o = v.as_ptr().align_offset(4096);
        Aligned(v, o)
    }
    fn get(&mut self, n: usize) -> &mut [u8] {
        &mut self.0[self.1..][..n]
    }
}

struct Layout {
    cluster: u64,
    record: usize,
    /// Bytes of the table in use, and where it begins on the volume.
    length: u64,
    start: u64,
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |c| c.get()).min(8)
}

fn in_parallel(work: impl Fn(&mut Part) -> Result<()> + Sync) -> Result<Vec<Part>> {
    std::thread::scope(|s| {
        let all: Vec<_> = (0..threads())
            .map(|_| {
                s.spawn(|| {
                    let mut p = Part::default();
                    work(&mut p).map(|_| p)
                })
            })
            .collect();
        all.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(Error::other("reading the file table failed")))).collect()
    })
}

fn stopped() -> Error {
    Error::other("stopped")
}

/// Reads the table from the disk in large pieces.
fn read_raw(open: &(dyn Fn() -> Result<File> + Sync), l: &Layout, cancel: Cancel) -> Result<Vec<Part>> {
    const CHUNK: u64 = 4 << 20;
    let mut mem = Aligned::new(65536);
    let first = mem.get(l.record.max(4096));
    open()?.seek_read(first, l.start)?;
    let mut p = Part::default();
    fixup(&mut first[..l.record]).and_then(|_| decode(0, &first[..l.record], &mut p)).ok_or_else(|| Error::other("unknown file table"))?;
    let mut pieces = p.table;
    let mut parts = Vec::new();
    let mut done = 0;
    // The table of a full disk can be so scattered that later records describe where its end is.
    while done < pieces.len() {
        let mut jobs = Vec::new(); // place on disk, bytes, first record
        for (first, runs) in &pieces[done..] {
            let mut at = first * l.cluster;
            for &(start, n) in runs {
                let bytes = (n * l.cluster).min(l.length.saturating_sub(at));
                for k in (0..bytes).step_by(CHUNK as usize) {
                    jobs.push((start * l.cluster + k, CHUNK.min(bytes - k), ((at + k) / l.record as u64) as u32));
                }
                at += n * l.cluster;
            }
        }
        done = pieces.len();
        let next = AtomicUsize::new(0);
        let got = in_parallel(|p| {
            let f = open()?;
            let mut mem = Aligned::new(CHUNK as usize);
            while let Some(&(at, len, rec)) = jobs.get(next.fetch_add(1, Relaxed)) {
                if cancel() {
                    return Err(stopped());
                }
                let b = mem.get(len.next_multiple_of(4096) as usize);
                let n = f.seek_read(b, at)?;
                if n < len as usize {
                    return Err(Error::other("the disk returned less than asked for"));
                }
                for (i, r) in b[..len as usize].chunks_exact_mut(l.record).enumerate() {
                    if fixup(r).is_some() {
                        decode(rec + i as u32, r, p);
                    }
                }
            }
            Ok(())
        })?;
        for mut g in got {
            for t in g.table.drain(..) {
                if !pieces.iter().any(|p| p.0 == t.0) {
                    pieces.push(t);
                }
            }
            parts.push(g);
        }
    }
    Ok(parts)
}

/// Asks NTFS for each record. For volumes that Windows does not let programs read directly.
fn read_records(open: &(dyn Fn() -> Result<File> + Sync), l: &Layout, cancel: Cancel) -> Result<Vec<Part>> {
    const CHUNK: u64 = 16384;
    let count = l.length / l.record as u64;
    let next = AtomicUsize::new(0);
    in_parallel(|p| {
        let f = open()?;
        let mut buf = vec![0u64; (l.record + 16).div_ceil(8)];
        loop {
            let low = next.fetch_add(1, Relaxed) as u64 * CHUNK;
            if low >= count {
                return Ok(());
            }
            if cancel() {
                return Err(stopped());
            }
            // The answer is the closest used record at or below the wanted one, so going down skips the unused.
            let mut at = (low + CHUNK).min(count);
            while at > low {
                let want = at as i64 - 1;
                let size = (buf.len() * 8) as u32;
                let r = unsafe {
                    DeviceIoControl(
                        HANDLE(f.as_raw_handle()),
                        FSCTL_GET_NTFS_FILE_RECORD,
                        Some((&raw const want).cast()),
                        8,
                        Some(buf.as_mut_ptr().cast()),
                        size,
                        Some(&mut 0),
                        None,
                    )
                };
                if let Err(e) = r {
                    if low == 0 && at == 1 {
                        return Err(e.into());
                    }
                    at -= 1;
                    continue;
                }
                let rec = buf[0] & 0xffff_ffff_ffff;
                if rec < low || rec >= at {
                    break;
                }
                let b = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), size as usize) };
                if let Some(r) = b.get(12..12 + u32_at(b, 8).unwrap_or(0) as usize) {
                    decode(rec as u32, r, p);
                }
                at = rec;
            }
        }
    })
}

impl Index {
    fn build(parts: Vec<Part>) -> Index {
        let top = parts.iter().flat_map(|p| &p.facts).map(|f| f.0 as usize + 1).max().unwrap_or(0);
        let mut x = Index { flags: vec![0; top], size: vec![0; top], files: vec![0; top], home: HashMap::new(), parts };
        for &(rec, flags, size) in x.parts.iter().flat_map(|p| &p.facts) {
            x.flags[rec as usize] |= flags;
            x.size[rec as usize] += size;
        }
        for p in &mut x.parts {
            p.facts = Vec::new();
            p.names.retain(|n| n.rec >= FIRST_FILE && (n.rec as usize) < top && (n.parent as usize) < top);
        }

        let mut up = vec![0u32; top]; // parent of a folder
        let mut names = vec![0u16; top]; // names of a file, folders inside a folder
        for n in x.parts.iter().flat_map(|p| &p.names) {
            let r = n.rec as usize;
            if x.flags[r] & DIR != 0 {
                x.size[r] = 0;
                up[r] = n.parent;
            } else {
                names[r] = names[r].saturating_add(1);
            }
        }
        // A file with several names counts under the one closest to the root, but under the
        // component store only if it is nowhere else.
        let stores: Vec<u32> = (x.parts.iter())
            .flat_map(|p| p.names.iter().filter(|n| p.text[n.at as usize..][..n.len as usize].iter().copied().eq("WinSxS".encode_utf16())))
            .map(|n| n.rec)
            .collect();
        let depth = |mut r: u32| {
            let mut d = 0;
            while r != ROOT && r != 0 && d < 1000 {
                d += if stores.contains(&r) { 1000 } else { 1 };
                r = up[r as usize];
            }
            d
        };
        let mut best: HashMap<u32, (u32, u32)> = HashMap::new();
        for n in x.parts.iter().flat_map(|p| &p.names) {
            let (r, to) = (n.rec as usize, n.parent as usize);
            if x.flags[r] & (DIR | LINK) != 0 {
                continue;
            }
            x.files[to] += 1;
            if names[r] == 1 {
                x.size[to] += x.size[r];
            } else {
                let place = (depth(n.parent), n.parent);
                best.entry(n.rec).and_modify(|b| *b = place.min(*b)).or_insert(place);
            }
        }
        for (rec, (_, to)) in best {
            x.size[to as usize] += x.size[rec as usize];
            x.home.insert(rec, to);
        }

        // Add folders to their parents, innermost first.
        let mut inside = vec![0u32; top];
        let dirs: Vec<u32> = (FIRST_FILE..top as u32).filter(|&r| x.flags[r as usize] & DIR != 0 && up[r as usize] != 0).collect();
        for &r in &dirs {
            inside[up[r as usize] as usize] += 1;
        }
        let mut ready: Vec<u32> = dirs.into_iter().filter(|&r| inside[r as usize] == 0).collect();
        while let Some(r) = ready.pop() {
            let to = up[r as usize];
            if r == ROOT || to == 0 {
                continue;
            }
            x.size[to as usize] += x.size[r as usize];
            x.files[to as usize] += x.files[r as usize];
            inside[to as usize] -= 1;
            if inside[to as usize] == 0 {
                ready.push(to);
            }
        }
        x
    }

    pub fn children(&self, folder: u32) -> Vec<Child> {
        use std::os::windows::ffi::OsStringExt;
        let mut out = Vec::new();
        for p in &self.parts {
            for n in p.names.iter().filter(|n| n.parent == folder) {
                let (r, flags) = (n.rec as usize, self.flags[n.rec as usize]);
                if flags & LINK != 0 {
                    continue;
                }
                let is_dir = flags & DIR != 0;
                let elsewhere = self.home.get(&n.rec).is_some_and(|&h| h != folder);
                out.push(Child {
                    name: std::ffi::OsString::from_wide(&p.text[n.at as usize..][..n.len as usize]),
                    size: if elsewhere { 0 } else { self.size[r] },
                    files: if is_dir { self.files[r] as u64 } else { 1 },
                    is_dir,
                });
            }
        }
        out
    }
}

/// The volume a folder is on, as a device, and the record of the folder.
fn locate(folder: &Path) -> Option<(String, u32)> {
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut mount, mut name) = ([0u16; 1024], [0u16; 64]);
    unsafe {
        GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut mount).ok()?;
        GetVolumeNameForVolumeMountPointW(PCWSTR(mount.as_ptr()), &mut name).ok()?;
    }
    let volume = from_wide(&name);
    let (mut info, mut serial) = (BY_HANDLE_FILE_INFORMATION::default(), 0);
    let f = File::options().access_mode(FILE_READ_ATTRIBUTES.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(folder).ok()?;
    let root = wide(&volume);
    unsafe {
        GetFileInformationByHandle(HANDLE(f.as_raw_handle()), &mut info).ok()?;
        GetVolumeInformationW(PCWSTR(root.as_ptr()), None, Some(&mut serial), None, None, None).ok()?;
    }
    // A link on the way may lead to another volume.
    (info.dwVolumeSerialNumber == serial).then(|| (volume.trim_end_matches('\\').to_string(), info.nFileIndexLow))
}

fn layout(f: &File) -> Result<Layout> {
    let mut d = NTFS_VOLUME_DATA_BUFFER::default();
    let size = size_of_val(&d) as u32;
    unsafe {
        DeviceIoControl(HANDLE(f.as_raw_handle()), FSCTL_GET_NTFS_VOLUME_DATA, None, 0, Some((&raw mut d).cast()), size, Some(&mut 0), None)?;
    }
    let (cluster, record) = (d.BytesPerCluster as u64, d.BytesPerFileRecordSegment as usize);
    if cluster == 0 || !(512..=65536).contains(&record) {
        return Err(Error::other("unknown volume layout"));
    }
    Ok(Layout { cluster, record, length: d.MftValidDataLength as u64, start: d.MftStartLcn as u64 * cluster })
}

fn read(volume: &str, cancel: Cancel) -> Result<Index> {
    let l = layout(&File::open(volume)?)?;
    let raw = || File::options().read(true).custom_flags(FILE_FLAG_NO_BUFFERING.0).open(volume);
    let parts = read_raw(&raw, &l, cancel).or_else(|e| if cancel() { Err(e) } else { read_records(&|| File::open(volume), &l, cancel) })?;
    Ok(Index::build(parts))
}

struct Kept {
    volume: String,
    index: Arc<Index>,
    used: Instant,
}

/// The last volume read, so that going from folder to folder does not read it again.
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
const KEEP: Duration = Duration::from_secs(120);

fn keep(volume: String, index: Arc<Index>) {
    let old = KEPT.lock().unwrap().replace(Kept { volume, index, used: Instant::now() });
    if old.is_none() {
        // It takes some memory, so let go of it once it is no longer needed.
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(20));
                let mut k = KEPT.lock().unwrap();
                if k.as_ref().is_none_or(|k| k.used.elapsed() > KEEP) {
                    *k = None;
                    return;
                }
            }
        });
    }
}

/// Contents of a folder. None if the volume is not NTFS, not local or may not be read.
pub fn children(folder: &Path, fresh: bool, cancel: Cancel) -> Option<Vec<Child>> {
    let (volume, rec) = locate(folder)?;
    if !fresh && let Some(k) = KEPT.lock().unwrap().as_mut().filter(|k| k.volume == volume) {
        k.used = Instant::now();
        let index = k.index.clone();
        return Some(index.children(rec));
    }
    let index = Arc::new(read(&volume, cancel).ok()?);
    keep(volume, index.clone());
    Some(index.children(rec))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(kind: u32, v: &[u8]) -> Vec<u8> {
        let len = (24 + v.len()).next_multiple_of(8);
        let mut a = vec![0u8; len];
        a[..4].copy_from_slice(&kind.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[16..20].copy_from_slice(&(v.len() as u32).to_le_bytes());
        a[20..22].copy_from_slice(&24u16.to_le_bytes());
        a[24..24 + v.len()].copy_from_slice(v);
        a
    }

    fn name(parent: u64, kind: u8, s: &str) -> Vec<u8> {
        let mut v = vec![0u8; 66];
        v[..8].copy_from_slice(&(parent | 1 << 48).to_le_bytes());
        (v[64], v[65]) = (s.len() as u8, kind);
        v.extend(s.encode_utf16().flat_map(|c| c.to_le_bytes()));
        attr(0x30, &v)
    }

    /// Contents outside the record: space reserved, space really used if that differs.
    fn data(stream: &str, reserved: u64, used: Option<u64>, run: &[u8]) -> Vec<u8> {
        let mut a = vec![0u8; 128];
        a[..4].copy_from_slice(&0x80u32.to_le_bytes());
        a[4..8].copy_from_slice(&128u32.to_le_bytes());
        (a[8], a[9], a[10], a[32]) = (1, stream.len() as u8, 72, 112);
        a[40..48].copy_from_slice(&reserved.to_le_bytes());
        if let Some(u) = used {
            a[12..14].copy_from_slice(&0x8000u16.to_le_bytes());
            a[64..72].copy_from_slice(&u.to_le_bytes());
        }
        for (i, c) in stream.bytes().enumerate() {
            a[72 + i * 2] = c;
        }
        a[112..112 + run.len()].copy_from_slice(run);
        a
    }

    fn record(state: u16, base: u64, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; 1024];
        r[..4].copy_from_slice(b"FILE");
        (r[4], r[6], r[20]) = (48, 3, 56);
        r[22..24].copy_from_slice(&state.to_le_bytes());
        r[32..40].copy_from_slice(&base.to_le_bytes());
        let mut o = 56;
        for a in attrs {
            r[o..o + a.len()].copy_from_slice(a);
            o += a.len();
        }
        r[o..o + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        r[48] = 7;
        for i in 1..3 {
            let e = i * 512 - 2;
            (r[48 + i * 2], r[49 + i * 2]) = (r[e], r[e + 1]);
            (r[e], r[e + 1]) = (7, 0);
        }
        r
    }

    /// A small volume: clusters of 4 KB, the table in two places on the disk.
    #[test]
    fn reads_a_volume() {
        let mut recs = vec![vec![0u8; 1024]; 32];
        recs[0] = record(1, 0, &[data("", 32768, None, &[0x11, 4, 1, 0x11, 4, 6])]);
        recs[5] = record(3, 0, &[name(5, 3, ".")]);
        recs[16] = record(3, 0, &[name(5, 1, "Photos")]);
        recs[17] = record(3, 0, &[name(16, 1, "Old")]);
        recs[18] = record(1, 0, &[name(17, 2, "HOLIDA~1.JPG"), name(17, 1, "Holiday 2024.jpg"), data("", 8192, None, &[])]);
        recs[19] = record(1, 0, &[name(5, 0, "small.txt"), attr(0x80, b"hello")]);
        recs[20] = record(1, 0, &[name(17, 1, "link.lib"), name(5, 1, "one.lib"), data("", 4096, None, &[])]);
        recs[21] = record(0, 0, &[name(5, 0, "deleted.txt"), data("", 1 << 50, None, &[])]);
        recs[22] = record(1, 0, &[name(16, 1, "scattered.bin")]);
        recs[23] = record(1, 22, &[data("", 1 << 40, None, &[])]);
        recs[24] = record(1, 0, &[name(5, 0, "sparse"), data("", 1 << 50, Some(65536), &[]), data("other", 1 << 50, None, &[])]);
        recs[25] = record(1, 0, &[name(5, 0, "compact.exe"), data("", 1 << 50, Some(0), &[]), data("WofCompressedData", 12288, None, &[])]);
        recs[26] = record(1, 0, &[name(5, 0, "shortcut"), attr(0xc0, &0xA000_000Cu32.to_le_bytes())]);
        recs[27] = record(1, 0, &[name(5, 0, "torn")]);
        recs[27][510] ^= 1;
        let mut disk = vec![0u8; 4096];
        disk.extend(recs[..16].concat());
        disk.extend([0u8; 8192]);
        disk.extend(recs[16..].concat());
        let path = std::env::temp_dir().join(format!("tdt-mft-{}", std::process::id()));
        std::fs::write(&path, &disk).unwrap();
        let l = Layout { cluster: 4096, record: 1024, length: 32768, start: 4096 };
        let x = read_raw(&|| File::open(&path), &l, &|| false).map(Index::build);
        std::fs::remove_file(path).unwrap();
        let x = x.unwrap();
        let show = |r| {
            let mut v: Vec<_> = x.children(r).into_iter().map(|c| (c.name.into_string().unwrap(), c.size, c.files)).collect();
            v.sort();
            v
        };
        let row = |n: &str, s, f| (n.to_string(), s, f);
        assert_eq!(
            show(ROOT),
            [
                row("Photos", (1 << 40) + 8192, 3),
                row("compact.exe", 12288, 1),
                row("one.lib", 4096, 1),
                row("small.txt", 8, 1),
                row("sparse", 65536, 1)
            ]
        );
        assert_eq!(show(16), [row("Old", 8192, 2), row("scattered.bin", 1 << 40, 1)]);
        assert_eq!(show(17), [row("Holiday 2024.jpg", 8192, 1), row("link.lib", 0, 1)]);
    }

    #[test]
    fn decodes_runs() {
        assert_eq!(runs(&[0x21, 0x18, 0x34, 0x56, 0x11, 4, 0xF0, 0x01, 9, 0]), [(0x5634, 0x18), (0x5624, 4)]);
        assert_eq!(runs(&[0x88]), []);
    }

    #[test]
    fn stops_and_refuses() {
        assert!(children(Path::new(r"\\localhost\nothing"), true, &|| false).is_none());
        assert!(children(Path::new(r"C:\"), true, &|| true).is_none());
    }

    /// Times both ways of reading. Run with: cargo test --lib -- --ignored --nocapture ways
    #[test]
    #[ignore]
    fn ways() {
        let (v, _) = locate(Path::new(r"C:\")).unwrap();
        let l = layout(&File::open(&v).unwrap()).unwrap();
        println!("table {} MB, {} CPUs", l.length >> 20, threads());
        for i in 0..3 {
            for (what, flags) in [("raw", 0), ("raw unbuffered", FILE_FLAG_NO_BUFFERING.0)] {
                let t = Instant::now();
                let p = read_raw(&|| File::options().read(true).custom_flags(flags).open(&v), &l, &|| false);
                let read = t.elapsed();
                match p.map(Index::build) {
                    Ok(x) => println!("{i} {what}: {read:?}, with sums {:?}, root {} in {} files", t.elapsed(), x.size[5], x.files[5]),
                    Err(e) => println!("{i} {what}: {e}"),
                }
            }

            let t = Instant::now();
            let p = read_records(&|| File::open(&v), &l, &|| false).unwrap();
            println!("{i} by record: {:?}, {} names", t.elapsed(), p.iter().map(|p| p.names.len()).sum::<usize>());
        }
    }
}
