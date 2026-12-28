//! Everything that starts by itself: Run keys, startup folders, scheduled
//! tasks and lesser-known persistence points.

use crate::sys::reg::{HKCU, HKEY, HKLM, Key};
use crate::sys::sign::{self, Signature, Trust};
use crate::sys::{Com, err_text, expand_env, from_pwstr};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
use windows::core::{BSTR, Interface};

#[derive(Clone, Debug, Serialize, PartialEq)]
pub enum Source {
    /// Run key; the string is the key path.
    Registry {
        machine: bool,
        key: String,
    },
    Folder {
        file: String,
    },
    Task {
        path: String,
    },
    /// Shown for information, not switchable here.
    Fixed,
}

#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub name: String,
    pub command: String,
    pub binary: String,
    pub location: String,
    pub enabled: bool,
    pub publisher: String,
    pub description: String,
    pub signature: Arc<Signature>,
    pub risk: u8,
    pub reasons: Vec<&'static str>,
    #[serde(skip)]
    pub source: Source,
}

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_ONCE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce";
const RUN32: &str = "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Subkey and subfolder used by Autoruns and the previous TDT for disabled items.
const DISABLED: &str = "AutorunsDisabled";

/// Splits a command line into program and arguments. Handles quotes,
/// environment variables, and unquoted paths with spaces the way Windows does.
pub fn split_command(cmd: &str) -> (String, String) {
    let cmd = expand_env(cmd.trim());
    let cmd = cmd.strip_prefix("\\??\\").unwrap_or(&cmd);
    if let Some(rest) = cmd.strip_prefix('"') {
        let (exe, args) = rest.split_once('"').unwrap_or((rest, ""));
        return (absolute(exe), args.trim().to_owned());
    }
    let mut at = 0;
    loop {
        let end = cmd[at..].find(' ').map(|i| at + i).unwrap_or(cmd.len());
        let part = &cmd[..end];
        let lower = part.to_lowercase();
        let known_ext = [".exe", ".com", ".bat", ".cmd", ".sys", ".dll", ".vbs", ".js", ".ps1"].iter().any(|e| lower.ends_with(e));
        if known_ext || end == cmd.len() {
            if known_ext {
                return (absolute(part), cmd[end..].trim().to_owned());
            }
            break;
        }
        at = end + 1;
    }
    let (exe, args) = cmd.split_once(' ').unwrap_or((cmd, ""));
    (absolute(exe), args.trim().to_owned())
}

/// Finds bare names such as `rundll32.exe` in the system folders.
fn absolute(exe: &str) -> String {
    let win = crate::sys::windows_dir();
    let lower = exe.to_lowercase();
    if let Some(rest) = lower.strip_prefix("\\systemroot\\").or_else(|| lower.strip_prefix("system32\\").map(|_| lower.as_str())) {
        return format!("{win}\\{}", &exe[exe.len() - rest.len()..]);
    }
    if exe.is_empty() || exe.contains('\\') || exe.contains('/') {
        return exe.to_owned();
    }
    for dir in [format!("{win}\\System32"), win.clone(), format!("{win}\\System32\\WindowsPowerShell\\v1.0")] {
        for ext in ["", ".exe"] {
            let p = format!("{dir}\\{exe}{ext}");
            if Path::new(&p).is_file() {
                return p;
            }
        }
    }
    exe.to_owned()
}

/// 0 (fine) to 100, with the reasons spelled out.
pub fn risk(command: &str, binary: &str, sig: &Signature) -> (u8, Vec<&'static str>) {
    let mut score = 0i32;
    let mut why = Vec::new();
    let mut add = |n: i32, reason: &'static str| {
        score += n;
        why.push(reason);
    };
    match sig.trust {
        Trust::Unsigned => add(30, "Not digitally signed"),
        Trust::Invalid => add(60, "Signature is invalid"),
        Trust::Missing => add(25, "Target file is missing"),
        Trust::Valid => {}
    }
    let (b, c) = (binary.to_lowercase(), command.to_lowercase());
    if super::process::is_temp_path(&b) {
        add(40, "Starts from a temporary folder");
    } else if b.contains("\\appdata\\") && matches!(sig.trust, Trust::Unsigned | Trust::Invalid) {
        add(15, "Unsigned program in a user profile");
    }
    let exe = b.rsplit('\\').next().unwrap_or("");
    if ["powershell.exe", "pwsh.exe", "wscript.exe", "cscript.exe", "mshta.exe", "regsvr32.exe"].contains(&exe) {
        add(20, "Starts a script interpreter");
        let hidden = ["-enc", " -e ", "frombase64", "downloadstring", "-w hidden", "-windowstyle hidden", "http://", "https://"];
        if hidden.iter().any(|h| c.contains(h)) {
            add(40, "Hidden, encoded or downloading command");
        }
        if super::process::is_temp_path(&c) {
            add(30, "Script is in a temporary folder");
        }
    }
    (score.clamp(0, 100) as u8, why)
}

fn build(name: &str, command: &str, location: &str, enabled: bool, source: Source) -> Entry {
    let mut binary = split_command(command).0;
    if let Source::Folder { file } = &source {
        binary = shortcut_target(file).unwrap_or_else(|| file.clone());
    }
    let signature =
        if binary.is_empty() { Arc::new(Signature { trust: Trust::Missing, signer: String::new(), catalog: false }) } else { sign::check(&binary) };
    let v = sign::file_version(&binary);
    let (risk, reasons) = risk(command, &binary, &signature);
    Entry {
        name: name.to_owned(),
        command: command.to_owned(),
        location: location.to_owned(),
        enabled,
        publisher: if signature.trust == Trust::Valid && !signature.signer.is_empty() { signature.signer.clone() } else { v.company },
        description: v.description,
        binary,
        signature,
        risk,
        reasons,
        source,
    }
}

fn shortcut_target(file: &str) -> Option<String> {
    use windows::Win32::System::Com::{IPersistFile, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    if !file.to_lowercase().ends_with(".lnk") {
        return None;
    }
    let _com = Com::init();
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let f = crate::sys::wide(file);
        pf.Load(windows::core::PCWSTR(f.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        Some(crate::sys::from_wide(&buf)).filter(|s| !s.is_empty())
    }
}

pub fn list() -> Vec<Entry> {
    let mut out = Vec::new();
    registry(&mut out);
    folders(&mut out);
    fixed_points(&mut out);
    if let Err(e) = tasks(&mut out) {
        eprintln!("Scheduled tasks: {e}");
    }
    out
}

fn registry(out: &mut Vec<Entry>) {
    for (root, machine, hive) in [(HKCU, false, "HKCU"), (HKLM, true, "HKLM")] {
        for (key, label) in [(RUN, "Run"), (RUN32, "Run (32-bit)"), (RUN_ONCE, "RunOnce")] {
            let loc = format!("{hive} {label}");
            for (path, by_folder) in [(key.to_owned(), true), (format!("{key}\\{DISABLED}"), false)] {
                let Some(k) = Key::open(root, &path) else { continue };
                for (name, v) in k.values() {
                    // Task Manager keeps its own on/off flag next to the Run key.
                    let on = by_folder && approved(root, key, &name);
                    out.push(build(&name, &v.text(), &loc, on, Source::Registry { machine, key: key.to_owned() }));
                }
            }
        }
    }
}

fn approved_path(run_key: &str) -> &'static str {
    if run_key == RUN32 {
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run32"
    } else {
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"
    }
}

const APPROVED_FOLDER: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder";

fn approved_flag(root: HKEY, path: &str, name: &str) -> bool {
    // First byte: even = enabled, odd = disabled by the user or policy.
    Key::open(root, path).and_then(|k| k.value(name)).and_then(|v| v.data.first().copied()).is_none_or(|b| b & 1 == 0)
}

fn approved(root: HKEY, run_key: &str, name: &str) -> bool {
    run_key == RUN_ONCE || approved_flag(root, approved_path(run_key), name)
}

fn folder(id: &windows::core::GUID) -> Option<String> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = from_pwstr(p);
        CoTaskMemFree(Some(p.0 as *const _));
        Some(s)
    }
}

fn folders(out: &mut Vec<Entry>) {
    for (id, root, label) in [(&FOLDERID_Startup, HKCU, "Startup folder (user)"), (&FOLDERID_CommonStartup, HKLM, "Startup folder (all users)")] {
        let Some(dir) = folder(id) else { continue };
        for (d, active) in [(dir.clone(), true), (format!("{dir}\\{DISABLED}"), false)] {
            for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if name.eq_ignore_ascii_case("desktop.ini") || !f.path().is_file() {
                    continue;
                }
                let file = f.path().to_string_lossy().into_owned();
                let on = active && approved_flag(root, APPROVED_FOLDER, &name);
                out.push(build(&name, &file, label, on, Source::Folder { file: file.clone() }));
            }
        }
    }
}

/// Places that should hold a known value; anything else is reported.
fn fixed_points(out: &mut Vec<Entry>) {
    const NT: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    if let Some(k) = Key::open(HKLM, &format!("{NT}\\Winlogon")) {
        for (value, default) in [("Shell", "explorer.exe"), ("Userinit", "userinit.exe")] {
            for part in k.str(value).unwrap_or_default().split(',').map(str::trim).filter(|p| !p.is_empty()) {
                let is_default = split_command(part).0.to_lowercase().ends_with(&format!("\\{default}"));
                if !is_default {
                    out.push(flag(build(value, part, "Winlogon", true, Source::Fixed), "Replaces or extends a Winlogon default"));
                }
            }
        }
    }
    if let Some(k) = Key::open(HKLM, &format!("{NT}\\Windows"))
        && k.u32("LoadAppInit_DLLs") == Some(1)
    {
        for dll in k.str("AppInit_DLLs").unwrap_or_default().split([',', ' ']).filter(|s| !s.is_empty()) {
            out.push(flag(build(dll, dll, "AppInit_DLLs", true, Source::Fixed), "Loaded into every process"));
        }
    }
    let ifeo = format!("{NT}\\Image File Execution Options");
    for sub in Key::open(HKLM, &ifeo).map(|k| k.subkeys()).unwrap_or_default() {
        if let Some(d) = Key::open(HKLM, &format!("{ifeo}\\{sub}")).and_then(|k| k.str("Debugger")) {
            out.push(flag(build(&sub, &d, "Image hijack (IFEO)", true, Source::Fixed), "Runs instead of the named program"));
        }
    }
}

fn flag(mut e: Entry, why: &'static str) -> Entry {
    e.risk = (e.risk + 40).min(100);
    e.reasons.push(why);
    e
}

fn task_service() -> windows::core::Result<ITaskService> {
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let e = VARIANT::default();
        s.Connect(&e, &e, &e, &e)?;
        Ok(s)
    }
}

fn tasks(out: &mut Vec<Entry>) -> Result<(), String> {
    let _com = Com::init();
    unsafe {
        let s = task_service().map_err(|e| err_text(&e))?;
        let root = s.GetFolder(&BSTR::from("\\")).map_err(|e| err_text(&e))?;
        task_folder(&root, out);
    }
    Ok(())
}

unsafe fn task_folder(f: &ITaskFolder, out: &mut Vec<Entry>) {
    unsafe {
        if let Ok(tasks) = f.GetTasks(TASK_ENUM_HIDDEN.0) {
            for i in 1..=tasks.Count().unwrap_or(0) {
                if let Ok(t) = tasks.get_Item(&VARIANT::from(i)) {
                    let _ = one_task(&t, out);
                }
            }
        }
        if let Ok(subs) = f.GetFolders(0) {
            for i in 1..=subs.Count().unwrap_or(0) {
                if let Ok(s) = subs.get_Item(&VARIANT::from(i)) {
                    task_folder(&s, out);
                }
            }
        }
    }
}

unsafe fn one_task(t: &IRegisteredTask, out: &mut Vec<Entry>) -> windows::core::Result<()> {
    unsafe {
        let name = t.Name()?.to_string();
        let path = t.Path()?.to_string();
        let enabled = t.Enabled()?.as_bool();
        let actions = t.Definition()?.Actions()?;
        let mut n = 0;
        actions.Count(&mut n)?;
        for i in 1..=n {
            let a = actions.get_Item(i)?;
            // COM-handler actions have no command line.
            let Ok(x) = a.cast::<IExecAction>() else { continue };
            let (mut exe, mut args) = (BSTR::new(), BSTR::new());
            x.Path(&mut exe)?;
            x.Arguments(&mut args)?;
            let exe = exe.to_string();
            let exe = exe.trim().trim_matches('"');
            let cmd = if exe.contains(' ') { format!("\"{exe}\" {args}") } else { format!("{exe} {args}") };
            let folder = path.rsplit_once('\\').map(|(f, _)| f).filter(|f| !f.is_empty()).unwrap_or("\\");
            out.push(build(&name, cmd.trim(), &format!("Task {folder}"), enabled, Source::Task { path: path.clone() }));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- changes

/// Turns an entry on or off the same way Task Manager does, so both agree.
pub fn set_enabled(e: &Entry, on: bool) -> Result<(), String> {
    let root = |machine: bool| if machine { HKLM } else { HKCU };
    match &e.source {
        Source::Registry { machine, key } => {
            if key == RUN_ONCE {
                return Err("RunOnce entries run a single time and cannot be switched off. Delete it instead.".into());
            }
            let root = root(*machine);
            // Items parked by Autoruns or the old TDT go back to the Run key first.
            let parked = format!("{key}\\{DISABLED}");
            if on
                && let Some(p) = Key::open_rw(root, &parked)
                && let Some(v) = p.value(&e.name)
            {
                Key::create(root, key)?.set(&e.name, &v)?;
                p.delete_value(&e.name)?;
            }
            set_approved(root, approved_path(key), &e.name, on)
        }
        Source::Folder { file } => {
            let machine = e.location.contains("all users");
            let p = Path::new(file);
            if on && let Some(dir) = p.parent().filter(|d| d.ends_with(DISABLED)).and_then(|d| d.parent()) {
                let to = dir.join(&e.name);
                if to.exists() {
                    return Err(format!("{} already exists.", to.display()));
                }
                std::fs::rename(p, to).map_err(|e| e.to_string())?;
            }
            set_approved(root(machine), APPROVED_FOLDER, &e.name, on)
        }
        Source::Task { path } => with_task(path, |t| unsafe { t.SetEnabled(VARIANT_BOOL::from(on)) }),
        Source::Fixed => Err("Change this value in the registry editor.".into()),
    }
}

fn set_approved(root: HKEY, path: &str, name: &str, on: bool) -> Result<(), String> {
    const REG_BINARY: u32 = 3;
    let mut data = vec![if on { 2u8 } else { 3 }, 0, 0, 0];
    let ticks = if on { 0 } else { (crate::sys::unix_now() + 11_644_473_600) as u64 * 10_000_000 };
    data.extend(ticks.to_le_bytes());
    Key::create(root, path)?.set(name, &crate::sys::reg::Value { kind: REG_BINARY, data })
}

fn with_task(path: &str, f: impl FnOnce(&IRegisteredTask) -> windows::core::Result<()>) -> Result<(), String> {
    let _com = Com::init();
    let run = || unsafe {
        let t = task_service()?.GetFolder(&BSTR::from("\\"))?.GetTask(&BSTR::from(path))?;
        f(&t)
    };
    run().map_err(|e| err_text(&e))
}

pub fn run_task(path: &str) -> Result<(), String> {
    with_task(path, |t| unsafe { t.Run(&VARIANT::default()).map(|_| ()) })
}

/// Removes the entry for good. Only the autostart, never the program.
pub fn delete(e: &Entry) -> Result<(), String> {
    match &e.source {
        Source::Registry { machine, key } => {
            let root = if *machine { HKLM } else { HKCU };
            let mut done = false;
            for path in [key.clone(), format!("{key}\\{DISABLED}")] {
                if let Some(k) = Key::open_rw(root, &path)
                    && k.value(&e.name).is_some()
                {
                    k.delete_value(&e.name)?;
                    done = true;
                }
            }
            // Otherwise a later entry with this name would start out disabled.
            if done && let Some(k) = Key::open_rw(root, approved_path(key)) {
                let _ = k.delete_value(&e.name);
            }
            if done { Ok(()) } else { Err("The entry could not be opened for writing.".into()) }
        }
        Source::Folder { file } => {
            std::fs::remove_file(file).map_err(|e| e.to_string())?;
            if let Some(k) = Key::open_rw(if e.location.contains("all users") { HKLM } else { HKCU }, APPROVED_FOLDER) {
                let _ = k.delete_value(&e.name);
            }
            Ok(())
        }
        Source::Task { path } => {
            let _com = Com::init();
            unsafe { task_service().and_then(|s| s.GetFolder(&BSTR::from("\\"))).and_then(|f| f.DeleteTask(&BSTR::from(path), 0)) }
                .map_err(|e| err_text(&e))
        }
        Source::Fixed => Err("Change this value in the registry editor.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(trust: Trust) -> Signature {
        Signature { trust, signer: "X".into(), catalog: false }
    }

    #[test]
    fn splits_commands() {
        let w = crate::sys::windows_dir();
        let t = |c: &str| split_command(c);
        assert_eq!(t("\"C:\\a b\\c.exe\" /x"), ("C:\\a b\\c.exe".into(), "/x".into()));
        assert_eq!(t("C:\\a b\\c.exe /x y"), ("C:\\a b\\c.exe".into(), "/x y".into()));
        assert_eq!(t("%SystemRoot%\\System32\\cmd.exe").0.to_lowercase(), format!("{w}\\system32\\cmd.exe").to_lowercase());
        assert_eq!(t("rundll32.exe foo.dll,Bar").0, format!("{w}\\System32\\rundll32.exe"));
        assert_eq!(t("\\SystemRoot\\System32\\drivers\\x.sys").0, format!("{w}\\System32\\drivers\\x.sys"));
        assert_eq!(t("System32\\drivers\\x.sys").0, format!("{w}\\System32\\drivers\\x.sys"));
        assert_eq!(t("\\??\\C:\\d\\x.sys").0, "C:\\d\\x.sys");
        assert_eq!(t("").0, "");
    }

    #[test]
    fn scores_risk() {
        assert_eq!(risk("C:\\x\\a.exe", "C:\\x\\a.exe", &sig(Trust::Valid)).0, 0);
        let bad = risk("powershell -w hidden -enc AAAA", "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", &sig(Trust::Valid));
        assert_eq!((bad.0, bad.1.len()), (60, 2));
        assert_eq!(risk("x", "C:\\Users\\Public\\x.exe", &sig(Trust::Invalid)).0, 100);
    }

    #[test]
    fn registry_toggle_and_delete() {
        let k = Key::create(HKCU, RUN).unwrap();
        let name = "TDT self-test";
        let data = crate::sys::wide("C:\\Windows\\System32\\cmd.exe /c rem").iter().flat_map(|u| u.to_le_bytes()).collect();
        k.set(name, &crate::sys::reg::Value { kind: 1, data }).unwrap();
        let find = || {
            let mut v = Vec::new();
            registry(&mut v);
            v.into_iter().find(|e| e.name == name)
        };
        let e = find().unwrap();
        assert!(e.enabled && e.signature.trust == Trust::Valid);
        set_enabled(&e, false).unwrap();
        assert!(!find().unwrap().enabled);
        set_enabled(&e, true).unwrap();
        assert!(find().unwrap().enabled);
        delete(&e).unwrap();
        assert!(find().is_none());
        let _ = Key::open_rw(HKCU, approved_path(RUN)).map(|k| k.delete_value(name));
    }

    #[test]
    fn reads_tasks() {
        let mut v = Vec::new();
        tasks(&mut v).unwrap();
        assert!(v.len() > 10 && v.iter().all(|e| matches!(e.source, Source::Task { .. })));
    }
}
