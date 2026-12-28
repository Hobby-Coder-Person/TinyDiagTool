//! Installed programs, Windows updates and pending restarts.

// Constant names come from the Windows headers.
#![allow(non_upper_case_globals)]

use crate::sys::reg::{HKCU, HKLM, Key};
use crate::sys::{Com, err_text};
use serde::Serialize;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::UpdateAgent::*;
use windows::core::BSTR;

#[derive(Clone, Debug, Serialize)]
pub struct Program {
    pub name: String,
    pub version: String,
    pub publisher: String,
    /// `YYYY-MM-DD` or empty.
    pub installed: String,
    pub size: u64,
    pub scope: &'static str,
    pub location: String,
    #[serde(skip)]
    pub uninstall: String,
}

pub fn programs() -> Vec<Program> {
    const U: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    const U32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    let mut out: Vec<Program> = Vec::new();
    for (root, path, scope) in [(HKLM, U, "All users"), (HKLM, U32, "All users (32-bit)"), (HKCU, U, "Current user")] {
        for sub in Key::open(root, path).map(|k| k.subkeys()).unwrap_or_default() {
            let Some(k) = Key::open(root, &format!("{path}\\{sub}")) else { continue };
            let s = |n: &str| k.str(n).unwrap_or_default();
            // The same rules as "Installed apps": no components, no patches.
            if s("DisplayName").is_empty() || k.u32("SystemComponent") == Some(1) || !s("ParentKeyName").is_empty() {
                continue;
            }
            let uninstall = s("UninstallString");
            out.push(Program {
                name: s("DisplayName"),
                version: s("DisplayVersion"),
                publisher: s("Publisher"),
                installed: install_date(&s("InstallDate")),
                size: k.u32("EstimatedSize").unwrap_or(0) as u64 * 1024,
                scope,
                location: s("InstallLocation"),
                uninstall: if k.u32("NoRemove") == Some(1) { String::new() } else { uninstall },
            });
        }
    }
    out.sort_by_key(|p| p.name.to_lowercase());
    out.dedup_by(|a, b| a.name == b.name && a.version == b.version && a.scope == b.scope);
    out
}

fn install_date(s: &str) -> String {
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) { format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]) } else { String::new() }
}

/// Opens the program's own uninstaller, which asks the user itself.
pub fn uninstall(p: &Program) -> Result<(), String> {
    if p.uninstall.is_empty() {
        return Err("This program has no uninstaller.".into());
    }
    let (exe, args) = super::startup::split_command(&p.uninstall);
    // MSI packages often register "/I", which opens repair instead of removal.
    let args = if exe.to_lowercase().ends_with("msiexec.exe") { args.replacen("/I", "/X", 1) } else { args };
    crate::sys::shell_open(&exe, &args)
}

/// Why Windows wants a restart. Empty when it does not.
pub fn pending_restart() -> Vec<&'static str> {
    const CV: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion";
    let mut why = Vec::new();
    if Key::exists(HKLM, &format!("{CV}\\Component Based Servicing\\RebootPending")) {
        why.push("Component servicing");
    }
    if Key::exists(HKLM, &format!("{CV}\\WindowsUpdate\\Auto Update\\RebootRequired")) {
        why.push("Windows Update");
    }
    const SM: &str = "SYSTEM\\CurrentControlSet\\Control\\Session Manager";
    if Key::open(HKLM, SM).and_then(|k| k.str("PendingFileRenameOperations")).is_some() {
        why.push("Files to replace");
    }
    const NAME: &str = "SYSTEM\\CurrentControlSet\\Control\\ComputerName";
    let name = |k: &str| crate::sys::reg::read_str(HKLM, &format!("{NAME}\\{k}"), "ComputerName");
    if name("ActiveComputerName") != name("ComputerName") {
        why.push("Computer rename");
    }
    why
}

#[derive(Clone, Debug, Serialize)]
pub struct Update {
    pub title: String,
    pub when: i64,
    pub result: &'static str,
    pub failed: bool,
    pub code: i32,
}

fn session() -> Result<IUpdateSearcher, String> {
    unsafe {
        let s: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER).map_err(|e| err_text(&e))?;
        s.CreateUpdateSearcher().map_err(|e| err_text(&e))
    }
}

/// OLE automation date (days since 1899-12-30, UTC here) to Unix time.
fn ole_date(d: f64) -> i64 {
    ((d - 25569.0) * 86400.0).round() as i64
}

pub fn update_history(max: i32) -> Result<Vec<Update>, String> {
    let _com = Com::init();
    let s = session()?;
    let mut out = Vec::new();
    unsafe {
        let n = s.GetTotalHistoryCount().map_err(|e| err_text(&e))?.min(max);
        if n == 0 {
            return Ok(out);
        }
        let h = s.QueryHistory(0, n).map_err(|e| err_text(&e))?;
        for i in 0..h.Count().unwrap_or(0) {
            let Ok(e) = h.get_Item(i) else { continue };
            let code = e.ResultCode().unwrap_or_default();
            out.push(Update {
                title: e.Title().unwrap_or_default().to_string(),
                when: ole_date(e.Date().unwrap_or(0.0)),
                result: match code {
                    orcSucceeded => "Installed",
                    orcSucceededWithErrors => "Installed with errors",
                    orcFailed => "Failed",
                    orcAborted => "Cancelled",
                    orcInProgress => "In progress",
                    _ => "Not started",
                },
                failed: code == orcFailed,
                code: e.HResult().unwrap_or(0),
            });
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize)]
pub struct Available {
    pub title: String,
    pub severity: String,
    pub size: u64,
    pub kb: String,
    pub downloaded: bool,
}

/// Asks the configured update service. Takes from seconds to minutes.
pub fn available_updates() -> Result<Vec<Available>, String> {
    let _com = Com::init();
    let s = session()?;
    unsafe {
        let r = s.Search(&BSTR::from("IsInstalled=0 and IsHidden=0")).map_err(|e| format!("Windows Update: {}", err_text(&e)))?;
        let l = r.Updates().map_err(|e| err_text(&e))?;
        Ok((0..l.Count().unwrap_or(0))
            .filter_map(|i| l.get_Item(i).ok())
            .map(|u| {
                let kb = u.KBArticleIDs().and_then(|k| k.get_Item(0)).map(|k| format!("KB{k}")).unwrap_or_default();
                Available {
                    title: u.Title().unwrap_or_default().to_string(),
                    severity: u.MsrcSeverity().unwrap_or_default().to_string(),
                    // DECIMAL: whole numbers have scale 0.
                    size: u.MaxDownloadSize().map(|d| d.Anonymous2.Lo64).unwrap_or(0),
                    kb,
                    downloaded: u.IsDownloaded().is_ok_and(|b| b.as_bool()),
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(install_date("20260131"), "2026-01-31");
        assert_eq!(install_date("1/31/2026"), "");
        assert_eq!(ole_date(25569.5), 43200);
    }

    #[test]
    fn reads_software() {
        assert!(programs().iter().all(|p| !p.name.is_empty()));
        pending_restart();
        let h = update_history(50);
        assert!(h.is_ok(), "{h:?}");
    }
}
