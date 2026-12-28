//! Elevation, privileges and restarting under another token.

use super::{Handle, err_text, from_wide, wide};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, PWSTR, w};

fn own_token(access: TOKEN_ACCESS_MASK) -> Option<Handle> {
    let mut t = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut t).ok()? };
    Some(Handle(t))
}

pub fn token_elevated(token: HANDLE) -> Option<bool> {
    let mut e = TOKEN_ELEVATION::default();
    let mut n = 0;
    unsafe {
        GetTokenInformation(token, TokenElevation, Some(&mut e as *mut _ as *mut _), size_of_val(&e) as u32, &mut n).ok()?;
    }
    Some(e.TokenIsElevated != 0)
}

pub fn is_elevated() -> bool {
    use std::sync::OnceLock;
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| own_token(TOKEN_QUERY).and_then(|t| token_elevated(t.raw())).unwrap_or(false))
}

pub fn enable_privilege(name: &str) -> bool {
    let Some(t) = own_token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY) else { return false };
    let n = wide(name);
    let mut luid = LUID::default();
    unsafe {
        if LookupPrivilegeValueW(None, PCWSTR(n.as_ptr()), &mut luid).is_err() {
            return false;
        }
        let tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(t.raw(), false, Some(&tp), 0, None, None).is_ok() && GetLastError() != ERROR_NOT_ALL_ASSIGNED
    }
}

/// `DOMAIN\user` for a SID, or its string form when it does not resolve.
pub unsafe fn sid_name(sid: PSID) -> String {
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut nl, mut dl) = (256u32, 256u32);
    let mut kind = SID_NAME_USE::default();
    unsafe {
        if LookupAccountSidW(None, sid, Some(PWSTR(name.as_mut_ptr())), &mut nl, Some(PWSTR(domain.as_mut_ptr())), &mut dl, &mut kind).is_ok() {
            let (n, d) = (from_wide(&name), from_wide(&domain));
            return if d.is_empty() { n } else { format!("{d}\\{n}") };
        }
        let mut s = PWSTR::null();
        if Authorization::ConvertSidToStringSidW(sid, &mut s).is_ok() {
            let out = super::from_pwstr(s);
            LocalFree(Some(HLOCAL(s.0 as *mut _)));
            return out;
        }
    }
    String::new()
}

/// Raw SID bytes of a token's user, usable as a cache key.
pub fn token_user_sid(token: HANDLE) -> Option<Vec<u8>> {
    unsafe {
        let mut n = 0;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut n);
        if n == 0 {
            return None;
        }
        // u64 storage keeps TOKEN_USER aligned.
        let mut buf = vec![0u64; (n as usize).div_ceil(8)];
        GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), n, &mut n).ok()?;
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let len = GetLengthSid(tu.User.Sid) as usize;
        Some(std::slice::from_raw_parts(tu.User.Sid.0 as *const u8, len).to_vec())
    }
}

pub fn current_user() -> String {
    own_token(TOKEN_QUERY).and_then(|t| token_user_sid(t.raw())).map(|sid| unsafe { sid_name(PSID(sid.as_ptr() as *mut _)) }).unwrap_or_default()
}

/// Starts an elevated copy through UAC. The caller exits on success.
pub fn restart_as_admin(args: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (f, a) = (wide(&exe.to_string_lossy()), wide(args));
    let r = unsafe { ShellExecuteW(None, w!("runas"), PCWSTR(f.as_ptr()), PCWSTR(a.as_ptr()), None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err("Elevation was cancelled or is blocked by policy.".into()) }
}

/// Starts a copy as LocalSystem on this desktop, for items that even
/// administrators cannot open. The caller exits on success.
pub fn restart_as_system(args: &str) -> Result<(), String> {
    if !is_elevated() {
        return Err("Restart as administrator first.".into());
    }
    if !enable_privilege("SeDebugPrivilege") {
        return Err("SeDebugPrivilege is not available to this account.".into());
    }
    let step = |what: &str, e: windows::core::Error| format!("{what}: {}", err_text(&e));
    unsafe {
        let mut session = 0;
        ProcessIdToSessionId(GetCurrentProcessId(), &mut session).map_err(|e| step("Session", e))?;
        // winlogon runs as SYSTEM inside our own session, so its token already fits this desktop.
        let pid = crate::collect::process::list_basic()
            .into_iter()
            .find(|p| p.session == session && p.name.eq_ignore_ascii_case("winlogon.exe"))
            .map(|p| p.pid)
            .ok_or("winlogon.exe was not found in this session.")?;
        let proc = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|e| step("Open winlogon", e))?);
        let mut t = HANDLE::default();
        OpenProcessToken(proc.raw(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut t).map_err(|e| step("Open token", e))?;
        let t = Handle(t);
        let mut p = HANDLE::default();
        DuplicateTokenEx(
            t.raw(),
            TOKEN_ACCESS_MASK(0x0200_0000), // MAXIMUM_ALLOWED
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut p,
        )
        .map_err(|e| step("Duplicate token", e))?;
        let p = Handle(p);
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut cmd = wide(&format!("\"{}\" {args}", exe.display()));
        let mut desk = wide("winsta0\\default");
        let si = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desk.as_mut_ptr()), ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessWithTokenW(
            p.raw(),
            CREATE_PROCESS_LOGON_FLAGS(0),
            None,
            Some(PWSTR(cmd.as_mut_ptr())),
            PROCESS_CREATION_FLAGS(0),
            None,
            None,
            &si,
            &mut pi,
        )
        .map_err(|e| step("Start process", e))?;
        drop((Handle(pi.hProcess), Handle(pi.hThread)));
    }
    Ok(())
}
