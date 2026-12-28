//! Full snapshot of a machine, what stands out in it, and its export.

use crate::collect::events::Severity;
use crate::collect::security::{Check, Status};
use crate::collect::storage::{Disk, Health, Volume};
use crate::collect::*;
use crate::{fmt, sys};
use serde::Serialize;
use std::fmt::Write;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Level {
    Critical,
    Warning,
    Info,
}

#[derive(Clone, Debug, Serialize)]
pub struct Finding {
    pub level: Level,
    pub title: String,
    pub detail: String,
    /// Page of the app that shows more.
    pub page: &'static str,
}

#[derive(Default, Serialize)]
pub struct Snapshot {
    pub tool: String,
    pub generated: i64,
    pub generated_local: String,
    pub elevated: bool,
    pub event_days: u32,
    pub uptime_secs: u64,
    pub findings: Vec<Finding>,
    pub security_score: u32,
    pub system: hardware::System,
    pub memory: hardware::Memory,
    pub volumes: Vec<Volume>,
    pub disks: Vec<Disk>,
    pub security: Vec<Check>,
    pub adapters: Vec<network::Adapter>,
    pub wifi: Option<network::Wifi>,
    pub connections: Vec<network::Connection>,
    pub services: Vec<service::Service>,
    pub startup: Vec<startup::Entry>,
    pub drivers: Vec<driver::Driver>,
    pub events: Vec<events::Event>,
    /// Logs that could not be read without administrator rights.
    pub events_denied: Vec<&'static str>,
    pub programs: Vec<software::Program>,
    pub update_history: Vec<software::Update>,
    pub pending_restart: Vec<&'static str>,
    pub users: Vec<accounts::User>,
    pub sessions: Vec<accounts::Session>,
    pub processes: Vec<process::Process>,
}

/// Collects everything in parallel; the slowest part sets the pace. A part
/// that fails is reported through `progress` and left empty.
pub fn collect(days: u32, progress: &(dyn Fn(&str) + Sync)) -> Snapshot {
    let snap = Mutex::new(Snapshot {
        tool: format!("TDT - Tiny Diag Tool {}", env!("CARGO_PKG_VERSION")),
        generated: sys::unix_now(),
        generated_local: sys::local_time(sys::unix_now()),
        elevated: sys::token::is_elevated(),
        event_days: days,
        uptime_secs: hardware::uptime_secs(),
        memory: hardware::memory(),
        ..Default::default()
    });
    macro_rules! part {
        ($scope:ident, $name:literal, $work:expr, |$s:ident, $v:ident| $store:expr) => {
            $scope.spawn(|| match std::panic::catch_unwind(|| $work) {
                Ok($v) => {
                    let mut guard = snap.lock().unwrap();
                    let $s = &mut *guard;
                    $store;
                    drop(guard);
                    progress($name);
                }
                Err(_) => progress(concat!($name, ": failed")),
            })
        };
    }
    std::thread::scope(|t| {
        part!(t, "System", hardware::system(), |s, v| s.system = v);
        part!(t, "Volumes", storage::volumes(), |s, v| s.volumes = v);
        part!(t, "Disks", storage::disks(), |s, v| s.disks = v);
        part!(t, "Security", security::checks(), |s, v| s.security = v);
        part!(t, "Network", (network::adapters(), network::wifi(), network::connections()), |s, v| (s.adapters, s.wifi, s.connections) = v);
        part!(t, "Services", service::list().unwrap_or_default(), |s, v| s.services = v);
        part!(t, "Startup", startup::list(), |s, v| s.startup = v);
        part!(t, "Drivers", driver::list(), |s, v| s.drivers = v);
        part!(t, "Events", events::scan(days, 200), |s, v| (s.events, s.events_denied) = v);
        part!(t, "Programs", (software::programs(), software::pending_restart()), |s, v| (s.programs, s.pending_restart) = v);
        part!(t, "Updates", software::update_history(60).unwrap_or_default(), |s, v| s.update_history = v);
        part!(t, "Accounts", (accounts::users(), accounts::sessions()), |s, v| (s.users, s.sessions) = v);
        part!(
            t,
            "Processes",
            {
                let mut p = process::Sampler::default();
                p.sample();
                std::thread::sleep(std::time::Duration::from_secs(1));
                p.sample()
            },
            |s, v| s.processes = v
        );
    });
    let mut s = snap.into_inner().unwrap();
    s.security_score = security::score(&s.security);
    s.findings = findings(&s);
    s
}

/// What a technician should look at first, worst first.
pub fn findings(s: &Snapshot) -> Vec<Finding> {
    let mut f = Vec::new();
    let mut add = |level, page, title: String, detail: String| f.push(Finding { level, title, detail, page });

    for v in s.volumes.iter().filter(|v| v.kind == "Fixed" && v.total > 0) {
        let p = v.used_percent();
        // A percentage alone cries wolf on large disks.
        let level = match v.free {
            free if free < 2 << 30 || (p > 97.0 && free < 20 << 30) => Level::Critical,
            free if p > 90.0 && free < 50 << 30 => Level::Warning,
            _ => continue,
        };
        // Recovery partitions with a letter are small and full by design.
        if v.total > 4 << 30 {
            add(
                level,
                "storage",
                format!("{} is nearly full", v.root.trim_end_matches('\\')),
                format!("{} free of {}", fmt::bytes(v.free), fmt::bytes(v.total)),
            );
        }
    }
    for d in &s.disks {
        let level = match d.health {
            Health::Critical => Level::Critical,
            Health::Warning => Level::Warning,
            _ => continue,
        };
        add(level, "storage", format!("Disk {} ({}) needs attention", d.number, d.model), d.reasons.join("; "));
    }
    let m = &s.memory;
    if m.used_percent() > 90.0 {
        add(Level::Warning, "processes", "Memory is nearly full".into(), format!("{} of {} available", fmt::bytes(m.available), fmt::bytes(m.total)));
    }
    if m.commit_limit > 0 && m.commit * 100 / m.commit_limit > 90 {
        add(
            Level::Warning,
            "processes",
            "Commit limit is nearly reached".into(),
            "Programs may fail to get memory. Check the page file size.".into(),
        );
    }
    for c in &s.security {
        let level = match c.status {
            Status::Bad => Level::Critical,
            Status::Warn => Level::Warning,
            _ => continue,
        };
        add(level, "security", format!("{}: {}", c.name, c.detail), c.advice.into());
    }
    for (sig, n, last) in events::group(&s.events) {
        let level = match sig.severity {
            Severity::Critical => Level::Critical,
            Severity::Warning if n >= 3 => Level::Warning,
            Severity::Warning => Level::Info,
            Severity::Info => continue,
        };
        add(level, "events", format!("{} ({n}x in {} days)", sig.title, s.event_days), format!("Last {}. {}", sys::local_time(last), sig.meaning));
    }
    for x in s.services.iter().filter(|x| x.failed_to_start()) {
        add(Level::Warning, "services", format!("Service {} is not running", x.display), sys::win_error(x.exit_code));
    }
    for x in s.services.iter().filter(|x| !x.warnings.is_empty()) {
        add(Level::Warning, "services", format!("Service {}: {}", x.display, x.warnings.join(", ").to_lowercase()), x.command.clone());
    }
    for d in s.drivers.iter().filter(|d| d.suspicious()) {
        add(Level::Warning, "drivers", format!("Driver {} is not trusted", d.name), format!("{}, {}", d.signature.label(), d.path));
    }
    for e in s.startup.iter().filter(|e| e.enabled && e.risk >= 50) {
        let level = if e.risk >= 80 { Level::Critical } else { Level::Warning };
        add(level, "startup", format!("Startup item {} looks suspicious", e.name), format!("{}: {}", e.reasons.join("; "), e.command));
    }
    for p in s.processes.iter().filter(|p| !p.info.flags.is_empty()) {
        // Installers run from Temp, so that alone is a hint and no alarm.
        let masked = p.info.flags.iter().any(|f| !f.contains("temporary"));
        add(
            if masked { Level::Critical } else { Level::Info },
            "processes",
            format!("{} ({}): {}", p.name, p.pid, p.info.flags.join(", ").to_lowercase()),
            p.info.path.clone(),
        );
    }
    for d in &s.system.problem_devices {
        let level = if d.code == 22 { Level::Info } else { Level::Warning };
        add(level, "hardware", format!("Device {}", if d.name.is_empty() { &d.id } else { &d.name }), format!("{} (code {})", d.meaning, d.code));
    }
    if let Some(h) = s.system.battery.as_ref().and_then(|b| b.health()).filter(|h| *h < 70) {
        add(Level::Warning, "hardware", format!("Battery holds {h}% of its original capacity"), "Plan a replacement.".into());
    }
    if !s.pending_restart.is_empty() {
        add(Level::Info, "software", "A restart is pending".into(), s.pending_restart.join(", "));
    }
    if s.uptime_secs > 30 * 86400 {
        add(
            Level::Info,
            "software",
            format!("Running for {}", fmt::duration(s.uptime_secs)),
            "Restart to finish updates and clear long-running faults.".into(),
        );
    }
    f.sort_by_key(|x| x.level);
    f
}

pub fn json(s: &Snapshot) -> String {
    serde_json::to_string_pretty(s).unwrap_or_default()
}

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

const STYLE: &str = "
:root{color-scheme:light dark;--b:#fff;--t:#1b1f24;--m:#5b6470;--l:#dfe3e8;--p:#f5f7f9;--a:#0b6bcb;--r:#c22f2f;--w:#9a6200;--g:#1c7c43}
@media(prefers-color-scheme:dark){:root{--b:#16191d;--t:#e6e9ed;--m:#9aa4b0;--l:#2d333b;--p:#1e2227;--a:#6cb2ff;--r:#ff8080;--w:#e5b04c;--g:#6fce95}}
body{background:var(--b);color:var(--t);font:14px/1.5 'Segoe UI',system-ui,sans-serif;margin:0 auto;max-width:1200px;padding:32px 24px}
h1{font-size:24px;margin:0}h2{font-size:17px;margin:32px 0 8px}
.m{color:var(--m)}.tw{overflow-x:auto}
table{border-collapse:collapse;width:100%}th,td{text-align:left;padding:5px 12px 5px 0;border-bottom:1px solid var(--l);vertical-align:top;overflow-wrap:anywhere}
th{color:var(--m);font-weight:600;white-space:nowrap}
.c{color:var(--r);font-weight:600}.w{color:var(--w);font-weight:600}.g{color:var(--g)}
summary{cursor:pointer;font-size:17px;font-weight:600;margin:24px 0 8px}
@media print{body{max-width:none;padding:0}details{break-inside:avoid-page}}
";

struct Html(String);

impl Html {
    fn table(&mut self, title: &str, open: bool, head: &[&str], rows: impl Iterator<Item = Vec<(String, &'static str)>>) {
        let mut n = 0;
        let mut body = String::new();
        for r in rows {
            n += 1;
            body.push_str("<tr>");
            for (v, class) in r {
                if class.is_empty() {
                    let _ = write!(body, "<td>{}</td>", escape(&v));
                } else {
                    let _ = write!(body, "<td class={class}>{}</td>", escape(&v));
                }
            }
            body.push_str("</tr>\n");
        }
        if n == 0 {
            return;
        }
        let open = if open { " open" } else { "" };
        let _ = write!(self.0, "<details{open}><summary>{} ({n})</summary><div class=tw><table><tr>", escape(title));
        for h in head {
            let _ = write!(self.0, "<th>{}</th>", escape(h));
        }
        let _ = write!(self.0, "</tr>\n{body}</table></div></details>\n");
    }
}

fn plain(v: &[&str]) -> Vec<(String, &'static str)> {
    v.iter().map(|s| (s.to_string(), "")).collect()
}

/// A single file with no external parts, readable offline and in print.
pub fn html(s: &Snapshot) -> String {
    let y = &s.system;
    let mut h = Html(String::new());
    let _ = write!(
        h.0,
        "<!DOCTYPE html>\n<html lang=en><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>{0} - diagnostic report</title><style>{STYLE}</style>\n\
         <h1>{0}</h1><p class=m>{1}, {2}{3}</p>\n",
        escape(&y.computer),
        escape(&s.tool),
        s.generated_local,
        if s.elevated { "" } else { ". Collected without administrator rights, so some data is missing." }
    );
    h.table(
        "Findings",
        true,
        &["Level", "Finding", "Detail"],
        s.findings.iter().map(|f| {
            let (l, c) = match f.level {
                Level::Critical => ("Critical", "c"),
                Level::Warning => ("Warning", "w"),
                Level::Info => ("Info", "m"),
            };
            vec![(l.into(), c), (f.title.clone(), ""), (f.detail.clone(), "")]
        }),
    );
    let mut info = vec![
        ("Windows", format!("{} (build {})", y.os, y.build)),
        ("Model", format!("{} {}", y.manufacturer, y.model)),
        ("Serial number", y.serial.clone()),
        ("Mainboard", y.board.clone()),
        ("Firmware", format!("{} ({})", y.bios, y.bios_date)),
        ("Processor", format!("{}, {} cores, {} threads", y.cpu, y.cores, y.threads)),
        ("Memory", format!("{}, {} in use", fmt::bytes(y.ram_total), fmt::bytes(s.memory.total - s.memory.available))),
        ("Domain or workgroup", y.domain.clone()),
        ("Running for", fmt::duration(s.uptime_secs)),
        ("Security score", format!("{} of 100", s.security_score)),
    ];
    info.extend(y.gpus.iter().map(|g| ("Graphics", format!("{}, driver {}", g.name, g.driver))));
    info.extend(y.displays.iter().map(|d| ("Display", format!("{}, {} x {} at {} Hz", d.name, d.width, d.height, d.hz))));
    info.extend(y.battery.iter().map(|b| {
        ("Battery", format!("{}% charged{}", b.percent, b.health().map(|h| format!(", {h}% of the original capacity")).unwrap_or_default()))
    }));
    h.table("System", true, &["Item", "Value"], info.iter().map(|(k, v)| plain(&[k, v])));
    h.table(
        "Security",
        true,
        &["Area", "Check", "State", "Advice"],
        s.security.iter().map(|c| {
            let class = match c.status {
                Status::Bad => "c",
                Status::Warn => "w",
                Status::Good => "g",
                _ => "m",
            };
            vec![(c.area.into(), ""), (c.name.into(), ""), (c.detail.clone(), class), (c.advice.into(), "")]
        }),
    );
    h.table(
        "Disks",
        true,
        &["Disk", "Model", "Size", "Bus", "Health", "Temperature", "Hours", "Notes"],
        s.disks.iter().map(|d| {
            let (t, c) = match d.health {
                Health::Good => ("Good", "g"),
                Health::Warning => ("Warning", "w"),
                Health::Critical => ("Critical", "c"),
                Health::Unknown => ("Unknown", "m"),
            };
            vec![
                (d.number.to_string(), ""),
                (d.model.clone(), ""),
                (fmt::bytes(d.size), ""),
                (d.bus.into(), ""),
                (t.into(), c),
                (d.temperature.map(|t| format!("{t} °C")).unwrap_or_default(), ""),
                (d.hours.map(|t| t.to_string()).unwrap_or_default(), ""),
                (if d.reasons.is_empty() { d.note.clone() } else { d.reasons.join("; ") }, ""),
            ]
        }),
    );
    h.table(
        "Volumes",
        true,
        &["Volume", "Label", "File system", "Size", "Free", "Used"],
        s.volumes
            .iter()
            .map(|v| plain(&[&v.root, &v.label, &v.file_system, &fmt::bytes(v.total), &fmt::bytes(v.free), &format!("{:.0}%", v.used_percent())])),
    );
    h.table(
        "Network adapters",
        true,
        &["Adapter", "State", "Speed", "MAC", "Addresses", "Gateway", "DNS"],
        s.adapters.iter().map(|a| {
            plain(&[
                &a.name,
                if a.up { "Up" } else { "Down" },
                &fmt::bits(a.link_bps),
                &a.mac,
                &a.addresses.join(", "),
                &a.gateways.join(", "),
                &a.dns.join(", "),
            ])
        }),
    );
    h.table(
        "Event log",
        false,
        &["Time", "Event", "Detail", "Id"],
        s.events.iter().map(|e| plain(&[&sys::local_time(e.time), e.signal, &e.summary, &e.id.to_string()])),
    );
    h.table(
        "Startup",
        false,
        &["Name", "State", "Publisher", "Risk", "Location", "Command"],
        s.startup.iter().map(|e| {
            let class = if e.risk >= 50 { "w" } else { "" };
            vec![
                (e.name.clone(), ""),
                (if e.enabled { "On" } else { "Off" }.into(), ""),
                (e.publisher.clone(), ""),
                (e.risk.to_string(), class),
                (e.location.clone(), ""),
                (e.command.clone(), ""),
            ]
        }),
    );
    h.table(
        "Services",
        false,
        &["Name", "Display name", "State", "Start", "Account", "Command"],
        s.services.iter().map(|x| plain(&[&x.name, &x.display, &format!("{:?}", x.state), x.start.label(), &x.account, &x.command])),
    );
    h.table(
        "Drivers",
        false,
        &["Name", "Signer", "Version", "Description", "Path"],
        s.drivers.iter().map(|d| {
            let class = if d.suspicious() { "w" } else { "" };
            vec![(d.name.clone(), ""), (d.signature.label(), class), (d.version.clone(), ""), (d.description.clone(), ""), (d.path.clone(), "")]
        }),
    );
    h.table(
        "Connections",
        false,
        &["Protocol", "Local", "Remote", "State", "Process"],
        s.connections.iter().map(|c| {
            let remote = if c.remote.is_empty() { String::new() } else { format!("{} : {}", c.remote, c.remote_port) };
            plain(&[c.protocol, &format!("{} : {}", c.local, c.local_port), &remote, c.state, &format!("{} ({})", c.process, c.pid)])
        }),
    );
    h.table(
        "Programs",
        false,
        &["Name", "Version", "Publisher", "Installed", "Scope"],
        s.programs.iter().map(|p| plain(&[&p.name, &p.version, &p.publisher, &p.installed, p.scope])),
    );
    h.table(
        "Update history",
        false,
        &["Time", "Update", "Result"],
        s.update_history
            .iter()
            .map(|u| vec![(sys::local_time(u.when), ""), (u.title.clone(), ""), (u.result.into(), if u.failed { "w" } else { "" })]),
    );
    h.table(
        "Local users",
        false,
        &["Name", "Enabled", "Administrator", "Last sign-in"],
        s.users
            .iter()
            .map(|u| plain(&[&u.name, if u.enabled { "Yes" } else { "No" }, if u.admin { "Yes" } else { "No" }, &sys::local_time(u.last_logon)])),
    );
    h.table(
        "Processes",
        false,
        &["Name", "PID", "CPU", "Memory", "User", "Path"],
        s.processes
            .iter()
            .map(|p| plain(&[&p.name, &p.pid.to_string(), &format!("{:.1}%", p.cpu), &fmt::bytes(p.working_set), &p.info.user, &p.info.path])),
    );
    h.0.push_str("</html>\n");
    h.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(total: u64, free: u64) -> Volume {
        Volume { root: "D:\\".into(), label: String::new(), file_system: "NTFS".into(), kind: "Fixed", total: total << 30, free: free << 30 }
    }

    #[test]
    fn disk_space_levels() {
        let level = |t, f| {
            let s = Snapshot { volumes: vec![volume(t, f)], ..Default::default() };
            findings(&s).first().map(|f| f.level)
        };
        assert_eq!(level(100, 1), Some(Level::Critical));
        assert_eq!(level(500, 40), Some(Level::Warning));
        assert_eq!(level(8000, 300), None);
        assert_eq!(level(100, 50), None);
        assert_eq!(level(1, 0), None);
    }

    #[test]
    fn html_is_escaped() {
        let mut s = Snapshot::default();
        s.system.computer = "<script>".into();
        s.findings.push(Finding { level: Level::Critical, title: "a<img src=x>".into(), detail: "\"q\"".into(), page: "" });
        let h = html(&s);
        assert!(!h.contains("<script>") && !h.contains("<img") && h.contains("&lt;img") && h.contains("Critical"));
    }

    #[test]
    fn full_snapshot() {
        let t = std::time::Instant::now();
        let s = collect(7, &|_| {});
        assert!(t.elapsed().as_secs() < 60);
        assert!(!s.system.os.is_empty() && !s.services.is_empty() && !s.security.is_empty() && s.processes.len() > 20);
        assert!(s.findings.windows(2).all(|w| w[0].level <= w[1].level));
        let v: serde_json::Value = serde_json::from_str(&json(&s)).unwrap();
        assert_eq!(v["system"]["computer"], s.system.computer);
        assert!(html(&s).contains("Findings"));
    }
}
