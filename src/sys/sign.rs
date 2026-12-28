//! Authenticode verification, embedded and catalog. Most Windows binaries are
//! signed through a catalog, so checking only embedded signatures (as the old
//! version did) reports them as unsigned.

use super::{Handle, wide};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::Catalog::*;
use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
use windows::Win32::Security::WinTrust::*;
use windows::Win32::Storage::FileSystem::*;
use windows::core::{PCWSTR, PWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, PartialOrd, Ord)]
pub enum Trust {
    Valid,
    Unsigned,
    /// Signed, but the signature does not verify (tampered, expired or untrusted root).
    Invalid,
    Missing,
}

#[derive(Clone, Debug, Serialize)]
pub struct Signature {
    pub trust: Trust,
    pub signer: String,
    pub catalog: bool,
}

impl Signature {
    pub fn is_microsoft(&self) -> bool {
        self.trust == Trust::Valid && self.signer.starts_with("Microsoft")
    }

    pub fn label(&self) -> String {
        match self.trust {
            Trust::Valid if self.signer.is_empty() => "Signed".into(),
            Trust::Valid => self.signer.clone(),
            Trust::Unsigned => "Unsigned".into(),
            Trust::Invalid => format!("Invalid signature {}", self.signer).trim().into(),
            Trust::Missing => "File not found".into(),
        }
    }
}

const TRUST_E_NOSIGNATURE: i32 = 0x800B0100u32 as i32;
const TRUST_E_SUBJECT_FORM_UNKNOWN: i32 = 0x800B0003u32 as i32;
const TRUST_E_PROVIDER_UNKNOWN: i32 = 0x800B0001u32 as i32;

unsafe fn signer_of(state: HANDLE) -> String {
    unsafe {
        let prov = WTHelperProvDataFromStateData(state);
        if prov.is_null() {
            return String::new();
        }
        let sgnr = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
        if sgnr.is_null() {
            return String::new();
        }
        let cert = WTHelperGetProvCertFromChain(sgnr, 0);
        if cert.is_null() || (*cert).pCert.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 256];
        let n = CertGetNameStringW((*cert).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf));
        String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])
    }
}

unsafe fn run_verify(data: &mut WINTRUST_DATA) -> (i32, String) {
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = WTD_REVOKE_NONE;
    // Never go online: the tool must work, and stay fast, on isolated machines.
    data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    unsafe {
        let status = WinVerifyTrust(HWND::default(), &mut action, data as *mut _ as *mut c_void);
        let signer = signer_of(data.hWVTStateData);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND::default(), &mut action, data as *mut _ as *mut c_void);
        (status, signer)
    }
}

pub fn verify(path: &str) -> Signature {
    let make = |trust, signer, catalog| Signature { trust, signer, catalog };
    let p = wide(path);
    unsafe {
        let Ok(h) = CreateFileW(
            PCWSTR(p.as_ptr()),
            FILE_GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            let missing = !std::path::Path::new(path).exists();
            return make(if missing { Trust::Missing } else { Trust::Invalid }, String::new(), false);
        };
        let file = Handle(h);

        let mut info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: PCWSTR(p.as_ptr()),
            hFile: file.raw(),
            ..Default::default()
        };
        let mut data = WINTRUST_DATA { dwUnionChoice: WTD_CHOICE_FILE, ..Default::default() };
        data.Anonymous.pFile = &mut info;
        let (status, signer) = run_verify(&mut data);
        if status == 0 {
            return make(Trust::Valid, signer, false);
        }
        if !matches!(status, TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN | TRUST_E_PROVIDER_UNKNOWN) {
            return make(Trust::Invalid, signer, false);
        }
        match verify_catalog(&file, &p) {
            Some((0, signer)) => make(Trust::Valid, signer, true),
            Some((_, signer)) => make(Trust::Invalid, signer, true),
            None => make(Trust::Unsigned, String::new(), false),
        }
    }
}

unsafe fn verify_catalog(file: &Handle, path: &[u16]) -> Option<(i32, String)> {
    unsafe {
        let mut admin = 0isize;
        CryptCATAdminAcquireContext2(&mut admin, None, w!("SHA256"), None, None).ok()?;
        let mut result = None;
        let mut len = 0u32;
        let _ = CryptCATAdminCalcHashFromFileHandle2(admin, file.raw(), &mut len, None, None);
        let mut hash = vec![0u8; len as usize];
        if len > 0 && CryptCATAdminCalcHashFromFileHandle2(admin, file.raw(), &mut len, Some(hash.as_mut_ptr()), None).is_ok() {
            let ctx = CryptCATAdminEnumCatalogFromHash(admin, &hash, None, None);
            if ctx != 0 {
                let mut ci = CATALOG_INFO { cbStruct: size_of::<CATALOG_INFO>() as u32, ..Default::default() };
                if CryptCATCatalogInfoFromContext(ctx, &mut ci, 0).is_ok() {
                    let mut tag: Vec<u16> = hash.iter().flat_map(|b| format!("{b:02X}").encode_utf16().collect::<Vec<_>>()).collect();
                    tag.push(0);
                    let mut cat = WINTRUST_CATALOG_INFO {
                        cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
                        pcwszCatalogFilePath: PCWSTR(ci.wszCatalogFile.as_ptr()),
                        pcwszMemberTag: PCWSTR(tag.as_ptr()),
                        pcwszMemberFilePath: PCWSTR(path.as_ptr()),
                        hMemberFile: file.raw(),
                        pbCalculatedFileHash: hash.as_mut_ptr(),
                        cbCalculatedFileHash: len,
                        hCatAdmin: admin,
                        ..Default::default()
                    };
                    let mut data = WINTRUST_DATA { dwUnionChoice: WTD_CHOICE_CATALOG, ..Default::default() };
                    data.Anonymous.pCatalog = &mut cat;
                    result = Some(run_verify(&mut data));
                }
                let _ = CryptCATAdminReleaseCatalogContext(admin, ctx, 0);
            }
        }
        let _ = CryptCATAdminReleaseContext(admin, 0);
        result
    }
}

type Cache = Mutex<HashMap<String, Arc<Signature>>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Blocking, cached for the lifetime of the process.
pub fn check(path: &str) -> Arc<Signature> {
    let key = path.to_lowercase();
    if let Some(s) = cache().lock().unwrap().get(&key) {
        return s.clone();
    }
    let s = Arc::new(verify(path));
    cache().lock().unwrap().insert(key, s.clone());
    s
}

/// Returns a cached result, or queues the file for a background check.
pub fn check_later(path: &str) -> Option<Arc<Signature>> {
    struct Queue {
        tx: mpsc::Sender<String>,
        seen: HashSet<String>,
    }
    static Q: OnceLock<Mutex<Queue>> = OnceLock::new();
    let key = path.to_lowercase();
    if let Some(s) = cache().lock().unwrap().get(&key) {
        return Some(s.clone());
    }
    let q = Q.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for p in rx {
                check(&p);
                super::task::wake();
            }
        });
        Mutex::new(Queue { tx, seen: HashSet::new() })
    });
    let mut q = q.lock().unwrap();
    if q.seen.insert(key) {
        let _ = q.tx.send(path.to_owned());
    }
    None
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct FileVersion {
    pub company: String,
    pub description: String,
    pub version: String,
}

pub fn file_version(path: &str) -> FileVersion {
    let p = wide(path);
    let mut out = FileVersion::default();
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(p.as_ptr()), None);
        if size == 0 {
            return out;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(p.as_ptr()), None, size, buf.as_mut_ptr() as *mut _).is_err() {
            return out;
        }
        let query = |sub: &str| -> Option<(*const c_void, u32)> {
            let s = wide(sub);
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(buf.as_ptr() as *const _, PCWSTR(s.as_ptr()), &mut ptr, &mut len).as_bool() && len > 0).then_some((ptr as *const _, len))
        };
        let (mut lang, mut cp) = (0x0409u16, 0x04B0u16);
        if let Some((t, len)) = query("\\VarFileInfo\\Translation")
            && len >= 4
        {
            let t = t as *const u16;
            lang = t.read_unaligned();
            cp = t.add(1).read_unaligned();
        }
        let get = |name: &str| {
            query(&format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\{name}"))
                .map(|(s, _)| super::from_pwstr(PWSTR(s as *mut u16)).trim().to_owned())
                .unwrap_or_default()
        };
        out.company = get("CompanyName");
        out.description = get("FileDescription");
        // "10.0.26100.1 (WinBuild.160101.0800)": the build lab says nothing useful.
        out.version = get("FileVersion").split(" (").next().unwrap_or_default().to_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_binaries_verify() {
        let root = super::super::windows_dir();
        for f in ["System32\\cmd.exe", "System32\\ntdll.dll", "explorer.exe"] {
            let s = verify(&format!("{root}\\{f}"));
            assert_eq!(s.trust, Trust::Valid, "{f}: {s:?}");
            assert!(s.signer.contains("Microsoft"), "{f}: {s:?}");
        }
    }

    #[test]
    fn unsigned_missing_and_tampered() {
        let me = std::env::current_exe().unwrap();
        assert_eq!(verify(me.to_str().unwrap()).trust, Trust::Unsigned);
        assert_eq!(verify("C:\\no\\such\\file.exe").trust, Trust::Missing);

        // A changed byte breaks the catalog hash, so the copy must not be trusted.
        let mut b = std::fs::read(format!("{}\\System32\\cmd.exe", super::super::windows_dir())).unwrap();
        let mid = b.len() / 2;
        b[mid] ^= 0xFF;
        let t = std::env::temp_dir().join("tdt-tampered.exe");
        std::fs::write(&t, b).unwrap();
        assert_ne!(verify(t.to_str().unwrap()).trust, Trust::Valid);
        let _ = std::fs::remove_file(t);
    }
}
