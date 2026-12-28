//! Local users, administrators and signed-in sessions.

// Constant names come from the Windows headers.
#![allow(non_upper_case_globals)]

use crate::sys::{err_text, filetime_to_unix, from_pwstr, from_wide, wide};
use serde::Serialize;
use windows::Win32::NetworkManagement::NetManagement::*;
use windows::Win32::Security::{CreateWellKnownSid, LookupAccountSidW, PSID, SID_NAME_USE, WinBuiltinAdministratorsSid};
use windows::Win32::System::RemoteDesktop::*;
use windows::core::{PCWSTR, PWSTR};

#[derive(Clone, Debug, Serialize)]
pub struct User {
    pub name: String,
    pub full_name: String,
    pub comment: String,
    pub rid: u32,
    pub enabled: bool,
    pub locked: bool,
    pub admin: bool,
    pub password_never_expires: bool,
    pub password_not_required: bool,
    pub password_age_days: u32,
    pub last_logon: i64,
}

pub fn users() -> Vec<User> {
    let admins = administrators();
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut out = Vec::new();
    let mut resume = 0u32;
    loop {
        let (mut buf, mut read, mut total) = (std::ptr::null_mut(), 0, 0);
        let r = unsafe {
            NetUserEnum(PCWSTR::null(), 3, FILTER_NORMAL_ACCOUNT, &mut buf, MAX_PREFERRED_LENGTH, &mut read, &mut total, Some(&mut resume))
        };
        if buf.is_null() {
            break;
        }
        for u in unsafe { std::slice::from_raw_parts(buf as *const USER_INFO_3, read as usize) } {
            let name = unsafe { from_pwstr(u.usri3_name) };
            let f = u.usri3_flags;
            let has = |x: USER_ACCOUNT_FLAGS| f.0 & x.0 != 0;
            let full = format!("{host}\\{name}");
            out.push(User {
                admin: admins.iter().any(|a| a.eq_ignore_ascii_case(&full)),
                full_name: unsafe { from_pwstr(u.usri3_full_name) },
                comment: unsafe { from_pwstr(u.usri3_comment) },
                rid: u.usri3_user_id,
                enabled: !has(UF_ACCOUNTDISABLE),
                locked: has(UF_LOCKOUT),
                password_never_expires: has(UF_DONT_EXPIRE_PASSWD),
                password_not_required: has(UF_PASSWD_NOTREQD),
                password_age_days: u.usri3_password_age / 86400,
                last_logon: u.usri3_last_logon as i64,
                name,
            });
        }
        unsafe { NetApiBufferFree(Some(buf as *const _)) };
        const ERROR_MORE_DATA: u32 = 234;
        if r != ERROR_MORE_DATA {
            break;
        }
    }
    out
}

/// Members of the local administrators group, whatever its localized name.
pub fn administrators() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut sid = [0u32; 17];
        let mut len = 68;
        let psid = PSID(sid.as_mut_ptr() as *mut _);
        if CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(psid), &mut len).is_err() {
            return out;
        }
        let (mut name, mut dom) = ([0u16; 256], [0u16; 256]);
        let (mut nl, mut dl, mut kind) = (256, 256, SID_NAME_USE::default());
        if LookupAccountSidW(None, psid, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(dom.as_mut_ptr())), &mut dl, &mut kind).is_err() {
            return out;
        }
        let (mut buf, mut read, mut total) = (std::ptr::null_mut(), 0, 0);
        NetLocalGroupGetMembers(PCWSTR::null(), PCWSTR(name.as_ptr()), 3, &mut buf, MAX_PREFERRED_LENGTH, &mut read, &mut total, None);
        if !buf.is_null() {
            for m in std::slice::from_raw_parts(buf as *const LOCALGROUP_MEMBERS_INFO_3, read as usize) {
                out.push(from_pwstr(m.lgrmi3_domainandname));
            }
            NetApiBufferFree(Some(buf as *const _));
        }
    }
    out
}

#[derive(Clone, Debug, Serialize)]
pub struct Session {
    pub id: u32,
    pub user: String,
    pub station: String,
    pub client: String,
    pub state: &'static str,
    pub logon: i64,
    pub idle_secs: u64,
}

pub fn sessions() -> Vec<Session> {
    let mut out = Vec::new();
    unsafe {
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        if WTSEnumerateSessionsW(None, 0, 1, &mut p, &mut n).is_err() {
            return out;
        }
        for s in std::slice::from_raw_parts(p, n as usize) {
            let user = query_text(s.SessionId, WTSUserName);
            if user.is_empty() {
                continue;
            }
            let domain = query_text(s.SessionId, WTSDomainName);
            let mut session = Session {
                id: s.SessionId,
                user: format!("{domain}\\{user}"),
                station: from_pwstr(s.pWinStationName),
                client: query_text(s.SessionId, WTSClientName),
                state: match s.State {
                    WTSActive => "Active",
                    WTSConnected => "Connected",
                    WTSDisconnected => "Disconnected",
                    WTSIdle => "Idle",
                    _ => "Other",
                },
                logon: 0,
                idle_secs: 0,
            };
            let (mut b, mut len) = (PWSTR::null(), 0);
            if WTSQuerySessionInformationW(None, s.SessionId, WTSSessionInfo, &mut b, &mut len).is_ok() {
                let i = &*(b.0 as *const WTSINFOW);
                session.logon = filetime_to_unix(i.LogonTime as u64);
                if i.LastInputTime > 0 {
                    session.idle_secs = (i.CurrentTime - i.LastInputTime).max(0) as u64 / 10_000_000;
                }
                WTSFreeMemory(b.0 as *mut _);
            }
            out.push(session);
        }
        WTSFreeMemory(p as *mut _);
    }
    out
}

unsafe fn query_text(id: u32, class: WTS_INFO_CLASS) -> String {
    let (mut b, mut len) = (PWSTR::null(), 0);
    unsafe {
        if WTSQuerySessionInformationW(None, id, class, &mut b, &mut len).is_err() {
            return String::new();
        }
        let s = from_wide(std::slice::from_raw_parts(b.0, len as usize / 2));
        WTSFreeMemory(b.0 as *mut _);
        s
    }
}

pub fn sign_out(id: u32) -> Result<(), String> {
    unsafe { WTSLogoffSession(None, id, false) }.map_err(|e| err_text(&e))
}

pub fn disconnect(id: u32) -> Result<(), String> {
    unsafe { WTSDisconnectSession(None, id, false) }.map_err(|e| err_text(&e))
}

/// Shows a message box in another session without waiting for an answer.
pub fn message(id: u32, text: &str) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MESSAGEBOX_RESULT};
    let (title, text) = (wide("Message from your administrator"), wide(text));
    let mut r = MESSAGEBOX_RESULT::default();
    unsafe {
        WTSSendMessageW(
            None,
            id,
            PCWSTR(title.as_ptr()),
            (title.len() * 2) as u32,
            PCWSTR(text.as_ptr()),
            (text.len() * 2) as u32,
            MB_OK | MB_ICONINFORMATION,
            0,
            &mut r,
            false,
        )
    }
    .map_err(|e| err_text(&e))
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_accounts() {
        let u = super::users();
        assert!(u.iter().any(|u| u.rid == 500) && u.iter().any(|u| u.rid == 501), "{u:?}");
        assert!(!super::administrators().is_empty());
        assert!(super::sessions().iter().all(|s| s.user.contains('\\') && s.logon > 0));
    }
}
