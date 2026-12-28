//! Minimal WMI client. Used only for data with no direct API, and never in a
//! fast polling loop.

use super::Com;
use std::rc::Rc;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::*;
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, PCWSTR};

const NEXT_TIMEOUT_MS: i32 = 15_000;

pub struct Wmi {
    services: IWbemServices,
    // Declared last: COM must outlive the interface.
    com: Rc<Com>,
}

/// Keeps COM alive, so rows may outlive their connection.
pub struct Row(IWbemClassObject, #[allow(dead_code)] Rc<Com>);

impl Wmi {
    pub fn connect(namespace: &str) -> Result<Wmi, String> {
        let com = Com::init();
        let run = || -> windows::core::Result<IWbemServices> {
            unsafe {
                let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
                let empty = BSTR::new();
                let services =
                    locator.ConnectServer(&BSTR::from(namespace), &empty, &empty, &empty, WBEM_FLAG_CONNECT_USE_MAX_WAIT.0, &empty, None)?;
                CoSetProxyBlanket(
                    &services,
                    RPC_C_AUTHN_WINNT,
                    RPC_C_AUTHZ_NONE,
                    None,
                    RPC_C_AUTHN_LEVEL_PKT_PRIVACY,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                )?;
                Ok(services)
            }
        };
        run().map(|services| Wmi { services, com: Rc::new(com) }).map_err(|e| super::err_text(&e))
    }

    pub fn query(&self, wql: &str) -> Vec<Row> {
        let mut rows = Vec::new();
        unsafe {
            let Ok(e) = self.services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(wql), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)
            else {
                return rows;
            };
            loop {
                let mut obj = [None];
                let mut n = 0;
                let _ = e.Next(NEXT_TIMEOUT_MS, &mut obj, &mut n);
                match obj[0].take() {
                    Some(o) if n > 0 => rows.push(Row(o, self.com.clone())),
                    _ => break,
                }
            }
        }
        rows
    }
}

impl Row {
    fn get(&self, name: &str) -> VARIANT {
        let mut v = VARIANT::default();
        let n = super::wide(name);
        unsafe {
            let _ = self.0.Get(PCWSTR(n.as_ptr()), 0, &mut v, None, None);
        }
        v
    }

    pub fn str(&self, name: &str) -> String {
        let v = self.get(name);
        unsafe {
            if matches!(v.vt(), VT_NULL | VT_EMPTY) {
                return String::new();
            }
            let mut out = VARIANT::default();
            if VariantChangeType(&mut out, &v, VAR_CHANGE_FLAGS(0), VT_BSTR).is_err() {
                return String::new();
            }
            BSTR::try_from(&out).map(|b| b.to_string().trim().to_owned()).unwrap_or_default()
        }
    }

    pub fn u64(&self, name: &str) -> u64 {
        let s = self.str(name);
        s.parse::<u64>().or_else(|_| s.parse::<i64>().map(|i| i as u32 as u64)).unwrap_or(0)
    }

    pub fn bool(&self, name: &str) -> bool {
        bool::try_from(&self.get(name)).unwrap_or(false)
    }

    /// Array of 16/32-bit integers, e.g. EDID names or service lists.
    pub fn ints(&self, name: &str) -> Vec<u32> {
        let v = self.get(name);
        let mut out = Vec::new();
        unsafe {
            if v.vt().0 & VT_ARRAY.0 == 0 {
                return out;
            }
            let elem = VARENUM(v.vt().0 & !VT_ARRAY.0);
            let arr = v.Anonymous.Anonymous.Anonymous.parray;
            let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(arr, 1), SafeArrayGetUBound(arr, 1)) else { return out };
            for i in lo..=hi {
                let mut x = 0u32;
                if matches!(elem, VT_I4 | VT_UI4 | VT_I2 | VT_UI2 | VT_UI1) && SafeArrayGetElement(arr, &i, &mut x as *mut _ as *mut _).is_ok() {
                    out.push(x);
                }
            }
        }
        out
    }
}
