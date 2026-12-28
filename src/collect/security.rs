//! Security posture: is this machine configured the way it should be?

use crate::sys::Com;
use crate::sys::reg::{HKLM, Key, read_str, read_u32};
use crate::sys::wmi::Wmi;
use serde::Serialize;
use windows::Win32::NetworkManagement::WindowsFirewall::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Status {
    Bad,
    Warn,
    /// Could not be read, usually for lack of rights.
    Unknown,
    Info,
    Good,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub area: &'static str,
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    pub advice: &'static str,
}

struct List(Vec<Check>);

impl List {
    fn add(&mut self, area: &'static str, name: &'static str, status: Status, detail: impl Into<String>, advice: &'static str) {
        let advice = if matches!(status, Status::Good | Status::Unknown) { "" } else { advice };
        self.0.push(Check { area, name, status, detail: detail.into(), advice });
    }
}

const LSA: &str = "SYSTEM\\CurrentControlSet\\Control\\Lsa";
const TS: &str = "SYSTEM\\CurrentControlSet\\Control\\Terminal Server";
const POLICY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System";

pub fn checks() -> Vec<Check> {
    let mut l = List(Vec::new());
    antivirus(&mut l);
    firewall(&mut l);
    platform(&mut l);
    encryption(&mut l);
    accounts(&mut l);
    exposure(&mut l);
    l.0
}

/// Decodes Security Center's `productState`: (enabled, up to date).
fn product_state(s: u64) -> (bool, bool) {
    (s >> 12 & 0xF == 1, s >> 4 & 0xF == 0)
}

fn antivirus(l: &mut List) {
    const A: &str = "Malware protection";
    let mut other_active = false;
    if let Ok(w) = Wmi::connect("root\\SecurityCenter2") {
        for r in w.query("SELECT * FROM AntiVirusProduct") {
            let name = r.str("displayName");
            if name.contains("Defender") {
                continue;
            }
            let (on, fresh) = product_state(r.u64("productState"));
            other_active |= on;
            let (st, d) = match (on, fresh) {
                (true, true) => (Status::Good, format!("{name} is on and up to date")),
                (true, false) => (Status::Warn, format!("{name} is on, but its definitions are old")),
                _ => (Status::Info, format!("{name} is installed but off")),
            };
            l.add(A, "Antivirus product", st, d, "Update the product or remove it when it is no longer licensed.");
        }
    }
    let rows = Wmi::connect("root\\Microsoft\\Windows\\Defender").map(|w| w.query("SELECT * FROM MSFT_MpComputerStatus")).unwrap_or_default();
    let Some(r) = rows.first() else {
        let st = if other_active { Status::Info } else { Status::Unknown };
        l.add(A, "Microsoft Defender", st, "Status is not available", "");
        return;
    };
    let on = r.bool("RealTimeProtectionEnabled");
    let mode = r.str("AMRunningMode");
    if on {
        l.add(A, "Defender real-time protection", Status::Good, format!("On ({mode} mode)"), "");
    } else if other_active {
        l.add(A, "Defender real-time protection", Status::Info, "Off, another antivirus is active", "");
    } else {
        l.add(A, "Defender real-time protection", Status::Bad, "Off", "Turn on real-time protection in Windows Security.");
    }
    if on {
        let age = r.u64("AntivirusSignatureAge");
        let st = if age > 7 { Status::Warn } else { Status::Good };
        // 65535 means that no definitions were ever installed.
        let d = if age >= 65535 {
            "Never updated".into()
        } else {
            format!("{} old, version {}", crate::fmt::count(age as usize, "day"), r.str("AntivirusSignatureVersion"))
        };
        l.add(A, "Defender definitions", st, d, "Run Windows Update or Update-MpSignature.");
    }
    let tamper = r.bool("IsTamperProtected");
    let st = if tamper || other_active { Status::Good } else { Status::Warn };
    l.add(A, "Tamper protection", st, if tamper { "On" } else { "Off" }, "Without it, malware running as administrator can switch Defender off.");
}

fn firewall(l: &mut List) {
    const A: &str = "Firewall";
    let _com = Com::init();
    let Ok(p) = (unsafe { CoCreateInstance::<_, INetFwPolicy2>(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }) else {
        l.add(A, "Windows Firewall", Status::Unknown, "The firewall service does not answer", "");
        return;
    };
    let active = unsafe { p.CurrentProfileTypes() }.unwrap_or(0);
    for (id, name) in
        [(NET_FW_PROFILE2_DOMAIN, "Domain profile"), (NET_FW_PROFILE2_PRIVATE, "Private profile"), (NET_FW_PROFILE2_PUBLIC, "Public profile")]
    {
        let used = active & id.0 != 0;
        let suffix = if used { ", in use now" } else { "" };
        match unsafe { p.get_FirewallEnabled(id) } {
            Ok(on) if on.as_bool() => {
                let open = unsafe { p.get_DefaultInboundAction(id) }.is_ok_and(|a| a == NET_FW_ACTION_ALLOW);
                if open {
                    l.add(
                        A,
                        name,
                        Status::Warn,
                        format!("On, but inbound traffic is allowed by default{suffix}"),
                        "Set the default inbound action to Block.",
                    );
                } else {
                    l.add(A, name, Status::Good, format!("On{suffix}"), "");
                }
            }
            Ok(_) => l.add(A, name, if used { Status::Bad } else { Status::Warn }, format!("Off{suffix}"), "Turn the firewall on for this profile."),
            Err(_) => l.add(A, name, Status::Unknown, "Could not be read", ""),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct TpmInfo {
    size: u32,
    version: u32,
    interface: u32,
    revision: u32,
}

#[link(name = "tbs", kind = "raw-dylib")]
unsafe extern "system" {
    fn Tbsi_GetDeviceInfo(size: u32, info: *mut TpmInfo) -> u32;
}

fn platform(l: &mut List) {
    const A: &str = "Platform";
    match read_u32(HKLM, "SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State", "UEFISecureBootEnabled") {
        Some(1) => l.add(A, "Secure Boot", Status::Good, "On", ""),
        Some(_) => l.add(A, "Secure Boot", Status::Warn, "Off", "Turn Secure Boot on in the firmware setup."),
        None => l.add(A, "Secure Boot", Status::Warn, "Not supported (legacy BIOS boot)", "Convert the system disk with mbr2gpt and switch to UEFI."),
    }
    let mut t = TpmInfo::default();
    match (unsafe { Tbsi_GetDeviceInfo(16, &mut t) }, t.version) {
        (0, 2) => l.add(A, "TPM", Status::Good, "Version 2.0", ""),
        (0, _) => l.add(A, "TPM", Status::Warn, "Version 1.2", "Windows 11 and newer features need TPM 2.0."),
        _ => l.add(A, "TPM", Status::Warn, "None found", "Turn the TPM (fTPM or PTT) on in the firmware setup."),
    }

    let dg = Wmi::connect("root\\Microsoft\\Windows\\DeviceGuard").map(|w| w.query("SELECT * FROM Win32_DeviceGuard")).unwrap_or_default();
    match dg.first() {
        Some(r) => {
            let vbs = r.u64("VirtualizationBasedSecurityStatus");
            let running = r.ints("SecurityServicesRunning");
            let (st, d) = match vbs {
                2 => (Status::Good, "Running"),
                1 => (Status::Warn, "Configured, but not running"),
                _ => (Status::Info, "Off"),
            };
            l.add(A, "Virtualization-based security", st, d, "Isolates credentials and kernel code integrity. Needs virtualization in the firmware.");
            let hvci = running.contains(&2);
            l.add(
                A,
                "Memory integrity (HVCI)",
                if hvci { Status::Good } else { Status::Info },
                if hvci { "Running" } else { "Off" },
                "Blocks unsigned kernel code. Check driver compatibility first.",
            );
            let cg = running.contains(&1);
            l.add(
                A,
                "Credential Guard",
                if cg { Status::Good } else { Status::Info },
                if cg { "Running" } else { "Off" },
                "Protects domain credentials. Needs an Enterprise or Education edition.",
            );
        }
        None => l.add(A, "Virtualization-based security", Status::Unknown, "Could not be read", ""),
    }
    let block = read_u32(HKLM, "SYSTEM\\CurrentControlSet\\Control\\CI\\Config", "VulnerableDriverBlocklistEnable");
    match block {
        Some(0) => {
            l.add(A, "Vulnerable driver blocklist", Status::Bad, "Off", "Turn on the Microsoft vulnerable driver blocklist in Windows Security.")
        }
        Some(_) => l.add(A, "Vulnerable driver blocklist", Status::Good, "On", ""),
        None => l.add(A, "Vulnerable driver blocklist", Status::Info, "Windows default", ""),
    }
    match read_u32(HKLM, LSA, "RunAsPPL") {
        Some(1 | 2) => l.add(A, "LSA protection", Status::Good, "On", ""),
        _ => l.add(
            A,
            "LSA protection",
            Status::Info,
            "Not set",
            "Makes it harder to read passwords from memory. Test smart card and VPN plug-ins first.",
        ),
    }
    if read_u32(HKLM, "SYSTEM\\CurrentControlSet\\Control\\SecurityProviders\\WDigest", "UseLogonCredential") == Some(1) {
        l.add(
            A,
            "WDigest",
            Status::Bad,
            "Passwords are kept in memory in clear text",
            "Delete the UseLogonCredential value. Attack tools set it to collect passwords.",
        );
    }
}

/// BitLocker state as Explorer sees it, which works without administrator rights.
fn bitlocker(drive: &str) -> Option<i32> {
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{IShellItem2, SHCreateItemFromParsingName};
    use windows::core::{PCWSTR, w};
    let d = crate::sys::wide(drive);
    unsafe {
        let mut key = Default::default();
        PSGetPropertyKeyFromName(w!("System.Volume.BitLockerProtection"), &mut key).ok()?;
        let item: IShellItem2 = SHCreateItemFromParsingName(PCWSTR(d.as_ptr()), None).ok()?;
        item.GetInt32(&key).ok()
    }
}

fn encryption(l: &mut List) {
    const A: &str = "Encryption";
    let _com = Com::init();
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    for v in super::storage::volumes().iter().filter(|v| v.kind == "Fixed") {
        let is_system = v.root.starts_with(&system);
        let off = if is_system { Status::Warn } else { Status::Info };
        let (st, d) = match bitlocker(&v.root) {
            Some(1) => (Status::Good, "Encrypted"),
            Some(2 | 0) => (off, "Not encrypted"),
            Some(3) => (Status::Info, "Encryption in progress"),
            Some(4) => (Status::Warn, "Decryption in progress"),
            Some(5) => (Status::Warn, "Encrypted, but protection is suspended"),
            Some(6) => (Status::Info, "Locked"),
            _ => (Status::Unknown, "Not available in this edition or session"),
        };
        l.add(
            A,
            "BitLocker",
            st,
            format!("{} {d}", v.root.trim_end_matches('\\')),
            "A lost or stolen disk can be read by anyone. Turn on BitLocker or device encryption.",
        );
    }
}

fn accounts(l: &mut List) {
    const A: &str = "Accounts";
    match read_u32(HKLM, POLICY, "EnableLUA") {
        Some(0) => l.add(
            A,
            "User Account Control",
            Status::Bad,
            "Off",
            "Every program of an administrator runs with full rights. Set EnableLUA to 1 and restart.",
        ),
        _ => match read_u32(HKLM, POLICY, "ConsentPromptBehaviorAdmin") {
            Some(0) => l.add(A, "User Account Control", Status::Warn, "On, but elevates without asking", "Raise the UAC level to the default."),
            _ => l.add(A, "User Account Control", Status::Good, "On", ""),
        },
    }
    const WINLOGON: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon";
    if read_str(HKLM, WINLOGON, "AutoAdminLogon").as_deref() == Some("1") {
        // Only the presence matters; the password itself is never read out.
        let stored = Key::open(HKLM, WINLOGON).is_some_and(|k| k.value("DefaultPassword").is_some());
        if stored {
            l.add(
                A,
                "Automatic sign-in",
                Status::Bad,
                "On, with the password in clear text in the registry",
                "Remove DefaultPassword, or use Sysinternals Autologon, which stores it encrypted.",
            );
        } else {
            l.add(A, "Automatic sign-in", Status::Warn, "On", "Anyone who can reach the machine is signed in.");
        }
    }
    let admins: Vec<_> = super::accounts::administrators();
    if !admins.is_empty() {
        let st = if admins.len() > 4 { Status::Warn } else { Status::Info };
        l.add(A, "Local administrators", st, admins.join(", "), "Keep this group small, and remove accounts that do not need it.");
    }
    for u in super::accounts::users() {
        if u.enabled && u.rid == 501 {
            l.add(A, "Guest account", Status::Bad, "Enabled", "Disable the Guest account.");
        }
        if u.enabled && u.rid == 500 {
            l.add(
                A,
                "Built-in Administrator",
                Status::Warn,
                format!("{} is enabled", u.name),
                "Use a named account instead, or manage the password with LAPS.",
            );
        }
        if u.enabled && u.password_not_required {
            l.add(A, "Password not required", Status::Info, u.name, "The account may have an empty password. Run: net user NAME /passwordreq:yes");
        }
    }
}

fn exposure(l: &mut List) {
    const A: &str = "Remote access";
    if read_u32(HKLM, TS, "fDenyTSConnections") == Some(0) {
        let nla = read_u32(HKLM, &format!("{TS}\\WinStations\\RDP-Tcp"), "UserAuthentication") != Some(0);
        let port = read_u32(HKLM, &format!("{TS}\\WinStations\\RDP-Tcp"), "PortNumber").unwrap_or(3389);
        if nla {
            l.add(
                A,
                "Remote Desktop",
                Status::Info,
                format!("On, port {port}, with network level authentication"),
                "Do not expose it to the internet.",
            );
        } else {
            l.add(
                A,
                "Remote Desktop",
                Status::Bad,
                format!("On, port {port}, without network level authentication"),
                "Require network level authentication.",
            );
        }
    } else {
        l.add(A, "Remote Desktop", Status::Good, "Off", "");
    }
    let server = read_u32(HKLM, "SYSTEM\\CurrentControlSet\\Services\\LanmanServer\\Parameters", "SMB1");
    let client = read_u32(HKLM, "SYSTEM\\CurrentControlSet\\Services\\mrxsmb10", "Start").is_some_and(|s| s != 4);
    let driver = Key::exists(HKLM, "SYSTEM\\CurrentControlSet\\Services\\srv");
    if server == Some(1) || client || (driver && server != Some(0)) {
        l.add(A, "SMB 1", Status::Bad, "Enabled", "Remove the feature: Disable-WindowsOptionalFeature -Online -FeatureName SMB1Protocol");
    } else {
        l.add(A, "SMB 1", Status::Good, "Not available", "");
    }
    let anon = read_u32(HKLM, LSA, "LmCompatibilityLevel");
    if anon.is_some_and(|v| v < 3) {
        l.add(A, "LAN Manager authentication", Status::Bad, "Old LM/NTLMv1 responses are allowed", "Set LmCompatibilityLevel to 5.");
    }
}

/// 0 to 100. Unknown and informational items do not count.
pub fn score(c: &[Check]) -> u32 {
    let (mut got, mut max) = (0, 0);
    for x in c {
        let v = match x.status {
            Status::Good => 2,
            Status::Warn => 1,
            Status::Bad => 0,
            _ => continue,
        };
        got += v;
        max += 2;
    }
    (got * 100u32).checked_div(max).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_product_state() {
        assert_eq!(product_state(397568), (true, true)); // 0x61100
        assert_eq!(product_state(397584), (true, false)); // 0x61110
        assert_eq!(product_state(393472), (false, true)); // 0x60100
    }

    #[test]
    fn runs_all_checks() {
        let c = checks();
        let has = |n: &str| c.iter().any(|x| x.name == n && x.status != Status::Unknown);
        assert!(has("Secure Boot") && has("TPM") && has("Public profile") && has("User Account Control") && has("SMB 1"), "{c:#?}");
        assert!(c.iter().all(|x| x.status != Status::Bad || !x.advice.is_empty()));
        assert!((0..=100).contains(&score(&c)));
    }
}
