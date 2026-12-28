//! Registry access with owned keys and Unicode names.

use super::{from_wide, wide};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, PWSTR};

pub use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER as HKCU, HKEY_LOCAL_MACHINE as HKLM};

pub struct Key(HKEY);

#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub kind: u32,
    pub data: Vec<u8>,
}

impl Value {
    pub fn text(&self) -> String {
        match REG_VALUE_TYPE(self.kind) {
            REG_SZ | REG_EXPAND_SZ => from_wide(&self.units()),
            REG_MULTI_SZ => String::from_utf16_lossy(&self.units()).split('\0').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("; "),
            REG_DWORD => self.dword().map(|d| d.to_string()).unwrap_or_default(),
            _ => self.data.iter().take(64).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" "),
        }
    }

    pub fn dword(&self) -> Option<u32> {
        (self.kind == REG_DWORD.0).then(|| self.data.get(..4)?.try_into().ok().map(u32::from_le_bytes)).flatten()
    }

    fn units(&self) -> Vec<u16> {
        self.data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    }
}

impl Key {
    fn open_with(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Option<Key> {
        let mut k = HKEY::default();
        let p = wide(path);
        let r = unsafe { RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, access, &mut k) };
        (r == ERROR_SUCCESS).then_some(Key(k))
    }

    pub fn open(root: HKEY, path: &str) -> Option<Key> {
        Self::open_with(root, path, KEY_READ | KEY_WOW64_64KEY)
    }

    pub fn open_rw(root: HKEY, path: &str) -> Option<Key> {
        Self::open_with(root, path, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY)
    }

    pub fn create(root: HKEY, path: &str) -> Result<Key, String> {
        let mut k = HKEY::default();
        let p = wide(path);
        let r = unsafe {
            RegCreateKeyExW(root, PCWSTR(p.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY, None, &mut k, None)
        };
        if r == ERROR_SUCCESS { Ok(Key(k)) } else { Err(super::win_error(r.0)) }
    }

    pub fn exists(root: HKEY, path: &str) -> bool {
        Self::open(root, path).is_some()
    }

    pub fn value(&self, name: &str) -> Option<Value> {
        let n = wide(name);
        let mut kind = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        unsafe {
            if RegQueryValueExW(self.0, PCWSTR(n.as_ptr()), None, Some(&mut kind), None, Some(&mut size)) != ERROR_SUCCESS {
                return None;
            }
            loop {
                let mut data = vec![0u8; size as usize];
                let r = RegQueryValueExW(self.0, PCWSTR(n.as_ptr()), None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut size));
                if r == ERROR_MORE_DATA {
                    continue;
                }
                if r != ERROR_SUCCESS {
                    return None;
                }
                data.truncate(size as usize);
                return Some(Value { kind: kind.0, data });
            }
        }
    }

    pub fn str(&self, name: &str) -> Option<String> {
        self.value(name).map(|v| v.text()).filter(|s| !s.is_empty())
    }

    pub fn u32(&self, name: &str) -> Option<u32> {
        self.value(name).and_then(|v| v.dword())
    }

    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut buf = [0u16; 256];
        for i in 0.. {
            let mut len = buf.len() as u32;
            let r = unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        out
    }

    pub fn values(&self) -> Vec<(String, Value)> {
        let mut names = Vec::new();
        let mut buf = vec![0u16; 16_384];
        for i in 0.. {
            let mut len = buf.len() as u32;
            let r = unsafe { RegEnumValueW(self.0, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
            if r != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        names.into_iter().filter_map(|n| self.value(&n).map(|v| (n, v))).collect()
    }

    pub fn set(&self, name: &str, v: &Value) -> Result<(), String> {
        let n = wide(name);
        let r = unsafe { RegSetValueExW(self.0, PCWSTR(n.as_ptr()), None, REG_VALUE_TYPE(v.kind), Some(&v.data)) };
        if r == ERROR_SUCCESS { Ok(()) } else { Err(super::win_error(r.0)) }
    }

    pub fn delete_value(&self, name: &str) -> Result<(), String> {
        let n = wide(name);
        let r = unsafe { RegDeleteValueW(self.0, PCWSTR(n.as_ptr())) };
        if r == ERROR_SUCCESS { Ok(()) } else { Err(super::win_error(r.0)) }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub fn read_str(root: HKEY, path: &str, name: &str) -> Option<String> {
    Key::open(root, path)?.str(name)
}

pub fn read_u32(root: HKEY, path: &str, name: &str) -> Option<u32> {
    Key::open(root, path)?.u32(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_text() {
        let sz = |k: REG_VALUE_TYPE, s: &str| Value { kind: k.0, data: s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        assert_eq!(sz(REG_SZ, "héllo\0").text(), "héllo");
        assert_eq!(sz(REG_MULTI_SZ, "a\0b\0\0").text(), "a; b");
        assert_eq!(Value { kind: REG_DWORD.0, data: vec![2, 1, 0, 0] }.dword(), Some(258));
        assert_eq!(Value { kind: REG_DWORD.0, data: vec![2] }.dword(), None);
    }

    #[test]
    fn long_values_roundtrip() {
        // The C++ version truncated its buffer at 1024 bytes.
        let path = "Software\\TinyDiagTool\\SelfTest";
        let k = Key::create(HKCU, path).unwrap();
        let text: String = "x".repeat(5000);
        let v = Value { kind: REG_SZ.0, data: wide(&text).iter().flat_map(|u| u.to_le_bytes()).collect() };
        k.set("long", &v).unwrap();
        assert_eq!(k.str("long").unwrap(), text);
        k.delete_value("long").unwrap();
        assert!(k.value("long").is_none());
        drop(k);
        let p = wide("Software\\TinyDiagTool\\SelfTest");
        unsafe {
            let _ = RegDeleteKeyW(HKCU, PCWSTR(p.as_ptr()));
        }
    }
}
