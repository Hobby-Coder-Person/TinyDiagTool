//! Kernel drivers that are loaded right now, with their signers.

use super::process::query_system;
use super::startup::split_command;
use crate::sys::sign::{self, Signature, Trust};
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Debug, Serialize)]
pub struct Driver {
    pub name: String,
    pub path: String,
    pub base: u64,
    pub size: u32,
    pub company: String,
    pub description: String,
    pub version: String,
    pub signature: Arc<Signature>,
}

#[repr(C)]
struct RawModule {
    section: usize,
    mapped: usize,
    base: usize,
    size: u32,
    flags: u32,
    order: [u16; 3],
    name_offset: u16,
    path: [u8; 256],
}

pub fn list() -> Vec<Driver> {
    const SYSTEM_MODULE_INFORMATION: u32 = 11;
    let mut buf = Vec::new();
    if !query_system(SYSTEM_MODULE_INFORMATION, &mut buf) {
        return Vec::new();
    }
    let count = buf[0] as u32 as usize;
    let mods = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(1) as *const RawModule, count) };
    mods.iter()
        .map(|m| {
            let end = m.path.iter().position(|&b| b == 0).unwrap_or(256);
            let raw = String::from_utf8_lossy(&m.path[..end]).into_owned();
            // Windows reports some boot drivers by bare name.
            let mut path = split_command(&raw).0;
            if !path.contains('\\') || !std::path::Path::new(&path).exists() {
                let file = path.rsplit('\\').next().unwrap_or("").to_owned();
                let p = format!("{}\\System32\\drivers\\{file}", crate::sys::windows_dir());
                if std::path::Path::new(&p).exists() {
                    path = p;
                }
            }
            let v = sign::file_version(&path);
            // The dump stack loads renamed copies (dump_storahci.sys) with no file on disk.
            let name = path.rsplit('\\').next().unwrap_or("").to_owned();
            Driver {
                signature: sign::check(&path),
                name,
                path,
                base: m.base as u64,
                size: m.size,
                company: v.company,
                description: v.description,
                version: v.version,
            }
        })
        .collect()
}

impl Driver {
    pub fn is_dump_copy(&self) -> bool {
        self.signature.trust == Trust::Missing && self.name.to_lowercase().starts_with("dump_")
    }

    pub fn suspicious(&self) -> bool {
        self.signature.trust != Trust::Valid && !self.is_dump_copy()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_signed_kernel_modules() {
        let l = super::list();
        assert!(l.len() > 50);
        assert!(l[0].name.to_lowercase().starts_with("ntoskrnl") && l[0].signature.is_microsoft(), "{:?}", l[0]);
        let bad: Vec<_> = l.iter().filter(|d| d.suspicious()).map(|d| (&d.path, &d.signature)).collect();
        assert!(bad.len() < 5, "{bad:?}");
    }
}
