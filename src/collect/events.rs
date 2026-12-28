//! Event log signals: the few events worth looking at, explained.

use crate::sys::{from_wide, wide};
use serde::Serialize;
use std::collections::HashMap;
use windows::Win32::System::EventLog::*;
use windows::core::PCWSTR;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Severity {
    Critical,
    Warning,
    Info,
}

/// One pattern to look for.
pub struct Signal {
    pub title: &'static str,
    pub channel: &'static str,
    pub provider: &'static str,
    pub ids: &'static [u32],
    pub severity: Severity,
    pub meaning: &'static str,
}

const SYS: &str = "System";
const APP: &str = "Application";
const SEC: &str = "Security";
const DEF: &str = "Microsoft-Windows-Windows Defender/Operational";
use Severity::*;

pub const SIGNALS: &[Signal] = &[
    Signal {
        title: "Blue screen",
        channel: SYS,
        provider: "Microsoft-Windows-WER-SystemErrorReporting",
        ids: &[1001],
        severity: Critical,
        meaning: "Windows stopped with a bug check. Look at recent driver changes and the dump in C:\\Windows\\Minidump.",
    },
    Signal {
        title: "Unexpected shutdown",
        channel: SYS,
        provider: "Microsoft-Windows-Kernel-Power",
        ids: &[41],
        severity: Critical,
        meaning: "Power loss, a hard reset or a freeze. Check the power supply, temperatures and memory.",
    },
    Signal {
        title: "Bad block on disk",
        channel: SYS,
        provider: "disk",
        ids: &[7, 11, 51, 153, 154],
        severity: Critical,
        meaning: "The disk or its connection has errors. Back up now, then check SMART data and cables.",
    },
    Signal {
        title: "Storage controller reset",
        channel: SYS,
        provider: "storahci",
        ids: &[129],
        severity: Warning,
        meaning: "A disk did not answer in time. Often a cable, firmware or power saving problem.",
    },
    Signal {
        title: "NVMe controller reset",
        channel: SYS,
        provider: "stornvme",
        ids: &[11, 129],
        severity: Warning,
        meaning: "The SSD did not answer in time. Check its firmware and temperature.",
    },
    Signal {
        title: "File system damage",
        channel: SYS,
        provider: "Microsoft-Windows-Ntfs",
        ids: &[55, 98, 130, 137, 140],
        severity: Warning,
        meaning: "NTFS found or repaired damage. Run a disk check.",
    },
    Signal {
        title: "Hardware error",
        channel: SYS,
        provider: "Microsoft-Windows-WHEA-Logger",
        ids: &[1, 17, 18, 19, 20, 46, 47],
        severity: Critical,
        meaning: "The CPU, memory or PCIe bus reported an error. Undo overclocking and test the memory.",
    },
    Signal {
        title: "Service crashed",
        channel: SYS,
        provider: "Service Control Manager",
        ids: &[7031, 7034],
        severity: Warning,
        meaning: "A service ended unexpectedly.",
    },
    Signal {
        title: "Service did not start",
        channel: SYS,
        provider: "Service Control Manager",
        ids: &[7000, 7001, 7011, 7022, 7023, 7024],
        severity: Warning,
        meaning: "A service failed to start or to answer.",
    },
    Signal {
        title: "Service installed",
        channel: SYS,
        provider: "Service Control Manager",
        ids: &[7045],
        severity: Info,
        meaning: "A new service was added. Expected after installing software; otherwise look closer.",
    },
    Signal {
        title: "Display driver recovered",
        channel: SYS,
        provider: "Display",
        ids: &[4101],
        severity: Warning,
        meaning: "The graphics driver hung and was restarted. Update it and check GPU temperatures.",
    },
    Signal {
        title: "Low virtual memory",
        channel: SYS,
        provider: "Microsoft-Windows-Resource-Exhaustion-Detector",
        ids: &[2004],
        severity: Warning,
        meaning: "Windows ran out of commit memory. The event names the largest processes.",
    },
    Signal {
        title: "Update failed",
        channel: SYS,
        provider: "Microsoft-Windows-WindowsUpdateClient",
        ids: &[20],
        severity: Warning,
        meaning: "A Windows update could not be installed.",
    },
    Signal {
        title: "Restart or shutdown",
        channel: SYS,
        provider: "User32",
        ids: &[1074],
        severity: Info,
        meaning: "A user or program asked for a restart. The event tells who and why.",
    },
    Signal {
        title: "Application crash",
        channel: APP,
        provider: "Application Error",
        ids: &[1000],
        severity: Warning,
        meaning: "A program crashed. The faulting module often names the culprit.",
    },
    Signal {
        title: "Application hang",
        channel: APP,
        provider: "Application Hang",
        ids: &[1002],
        severity: Warning,
        meaning: "A program stopped responding and was closed.",
    },
    Signal {
        title: ".NET crash",
        channel: APP,
        provider: ".NET Runtime",
        ids: &[1026],
        severity: Warning,
        meaning: "A .NET program ended with an unhandled exception.",
    },
    Signal {
        title: "Malware found",
        channel: DEF,
        provider: "Microsoft-Windows-Windows Defender",
        ids: &[1006, 1015, 1116],
        severity: Critical,
        meaning: "Defender detected malware. Make sure that it was removed.",
    },
    Signal {
        title: "Malware action failed",
        channel: DEF,
        provider: "Microsoft-Windows-Windows Defender",
        ids: &[1008, 1118, 1119],
        severity: Critical,
        meaning: "Defender could not remove a threat. Run an offline scan.",
    },
    Signal {
        title: "Protection switched off",
        channel: DEF,
        provider: "Microsoft-Windows-Windows Defender",
        ids: &[5001, 5010, 5012],
        severity: Critical,
        meaning: "A part of Defender was disabled. Malware does this as well.",
    },
    Signal {
        title: "Failed sign-in",
        channel: SEC,
        provider: "Microsoft-Windows-Security-Auditing",
        ids: &[4625],
        severity: Warning,
        meaning: "Wrong credentials. Many of them in a row suggest a password attack.",
    },
    Signal {
        title: "Account locked",
        channel: SEC,
        provider: "Microsoft-Windows-Security-Auditing",
        ids: &[4740],
        severity: Warning,
        meaning: "Too many failed sign-ins.",
    },
    Signal {
        title: "Account or group changed",
        channel: SEC,
        provider: "Microsoft-Windows-Security-Auditing",
        ids: &[4720, 4726, 4732],
        severity: Info,
        meaning: "A user was created or deleted, or was added to a local group.",
    },
    Signal {
        title: "Security log cleared",
        channel: SEC,
        provider: "Microsoft-Windows-Eventlog",
        ids: &[1102],
        severity: Critical,
        meaning: "Somebody erased the security log.",
    },
];

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub signal: &'static str,
    pub severity: Severity,
    pub meaning: &'static str,
    pub channel: &'static str,
    pub id: u32,
    pub provider: String,
    pub record: u64,
    pub time: i64,
    /// Short description made from the event data.
    pub summary: String,
    pub data: Vec<(String, String)>,
}

struct Evt(EVT_HANDLE);

impl Drop for Evt {
    fn drop(&mut self) {
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}

fn query_text(s: &Signal, days: u32) -> String {
    let ids = s.ids.iter().map(|i| format!("EventID={i}")).collect::<Vec<_>>().join(" or ");
    // Some ids also report good news, e.g. Ntfs 98 "volume is healthy".
    let level = if s.channel == SYS && s.severity != Info { " and Level>=1 and Level<=3" } else { "" };
    format!("*[System[Provider[@Name='{}'] and ({ids}){level} and TimeCreated[timediff(@SystemTime) <= {}]]]", s.provider, days as u64 * 86_400_000)
}

fn run(channel: &str, query: &str, max: usize, mut f: impl FnMut(&str)) -> Result<(), u32> {
    let (c, q) = (wide(channel), wide(query));
    unsafe {
        let h = EvtQuery(None, PCWSTR(c.as_ptr()), PCWSTR(q.as_ptr()), EvtQueryChannelPath.0 | EvtQueryReverseDirection.0)
            .map_err(|e| (e.code().0 & 0xFFFF) as u32)?;
        let h = Evt(h);
        let mut left = max;
        while left > 0 {
            let mut ev = [0isize; 32];
            let mut n = 0;
            if EvtNext(h.0, &mut ev, 5000, 0, &mut n).is_err() || n == 0 {
                break;
            }
            for &e in &ev[..n as usize] {
                let e = Evt(EVT_HANDLE(e));
                if left > 0
                    && let Some(xml) = render(&e)
                {
                    f(&xml);
                    left -= 1;
                }
            }
        }
    }
    Ok(())
}

unsafe fn render(e: &Evt) -> Option<String> {
    let (mut used, mut props) = (0, 0);
    unsafe {
        let _ = EvtRender(None, e.0, EvtRenderEventXml.0, 0, None, &mut used, &mut props);
        let mut buf = vec![0u16; used as usize / 2 + 1];
        EvtRender(None, e.0, EvtRenderEventXml.0, (buf.len() * 2) as u32, Some(buf.as_mut_ptr() as *mut _), &mut used, &mut props).ok()?;
        Some(from_wide(&buf))
    }
}

/// Newest first. The second value lists logs that need administrator rights.
pub fn scan(days: u32, max_each: usize) -> (Vec<Event>, Vec<&'static str>) {
    let mut out = Vec::new();
    let mut denied = Vec::new();
    for s in SIGNALS {
        let r = run(s.channel, &query_text(s, days), max_each, |xml| {
            let (id, record, time, provider) = system_fields(xml);
            let data = event_data(xml);
            out.push(Event {
                signal: s.title,
                severity: s.severity,
                meaning: s.meaning,
                channel: s.channel,
                id,
                provider,
                record,
                time,
                summary: summarize(id, s.channel, &data),
                data,
            });
        });
        if r == Err(5) && !denied.contains(&s.channel) {
            denied.push(s.channel);
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse((e.time, e.record)));
    (out, denied)
}

/// The full text as Event Viewer shows it.
pub fn message(e: &Event) -> String {
    let (c, q) = (wide(e.channel), wide(&format!("*[System[EventRecordID={}]]", e.record)));
    let p = wide(&e.provider);
    unsafe {
        let Ok(h) = EvtQuery(None, PCWSTR(c.as_ptr()), PCWSTR(q.as_ptr()), EvtQueryChannelPath.0) else { return String::new() };
        let h = Evt(h);
        let mut ev = [0isize; 1];
        let mut n = 0;
        if EvtNext(h.0, &mut ev, 5000, 0, &mut n).is_err() || n == 0 {
            return String::new();
        }
        let ev = Evt(EVT_HANDLE(ev[0]));
        let Ok(m) = EvtOpenPublisherMetadata(None, PCWSTR(p.as_ptr()), PCWSTR::null(), 0, 0) else { return String::new() };
        let m = Evt(m);
        let mut buf = vec![0u16; 32_768];
        let mut used = 0;
        match EvtFormatMessage(Some(m.0), Some(ev.0), 0, None, EvtFormatMessageEvent.0, Some(&mut buf), &mut used) {
            Ok(()) => from_wide(&buf).replace('\r', "").trim().to_owned(),
            Err(_) => String::new(),
        }
    }
}

// ---------------------------------------------------------------- XML

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    Some(&s[i..i + s[i..].find(b)?])
}

fn attr(tag: &str, name: &str) -> Option<String> {
    // Windows writes single quotes.
    ["'", "\""].iter().find_map(|q| between(tag, &format!("{name}={q}"), q)).map(unescape)
}

fn system_fields(xml: &str) -> (u32, u64, i64, String) {
    let text = |n: &str| {
        let i = xml.find(&format!("<{n}"))?;
        between(&xml[i..], ">", "<")
    };
    let id = text("EventID").and_then(|s| s.parse().ok()).unwrap_or(0);
    let rec = text("EventRecordID").and_then(|s| s.parse().ok()).unwrap_or(0);
    let time = between(xml, "<TimeCreated", ">").and_then(|t| attr(t, "SystemTime")).map(|t| parse_time(&t)).unwrap_or(0);
    let prov = between(xml, "<Provider", ">").and_then(|t| attr(t, "Name")).unwrap_or_default();
    (id, rec, time, prov)
}

/// `2026-01-31T12:34:56.789Z` to Unix time.
fn parse_time(s: &str) -> i64 {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).take(6).filter_map(|p| p.parse().ok()).collect();
    let [y, m, d, h, mi, sec] = n[..] else { return 0 };
    // Days from civil, Howard Hinnant's algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86400 + h * 3600 + mi * 60 + sec
}

fn event_data(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let body = between(xml, "<EventData", "</EventData>").unwrap_or("");
    let mut rest = body;
    while let Some(i) = rest.find("<Data") {
        rest = &rest[i + 5..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        let name = attr(tag, "Name").unwrap_or_else(|| format!("Value {}", out.len() + 1));
        if tag.ends_with('/') {
            out.push((name, String::new()));
            rest = &rest[end + 1..];
            continue;
        }
        let Some(close) = rest.find("</Data>") else { break };
        out.push((name, unescape(&rest[end + 1..close])));
        rest = &rest[close + 7..];
    }
    out
}

fn summarize(id: u32, channel: &str, d: &[(String, String)]) -> String {
    let at = |i: usize| d.get(i).map(|x| x.1.as_str()).unwrap_or("");
    let by = |n: &str| d.iter().find(|x| x.0 == n).map(|x| x.1.as_str()).unwrap_or("");
    let s = match (channel, id) {
        (APP, 1000) => format!("{} crashed in {} ({})", at(0), at(3), at(6)),
        (APP, 1002) => format!("{} stopped responding", at(0)),
        (SYS, 1001) => at(0).to_owned(),
        (SYS, 41) => match by("BugcheckCode").parse::<u32>() {
            Ok(0) | Err(_) => "Power was lost or the machine was reset".into(),
            Ok(c) => format!("Bug check 0x{c:X}"),
        },
        (SYS, 1074) => format!("{} by {}: {}", at(4), at(6), at(2)),
        (SYS, 7031 | 7034 | 7000 | 7001 | 7022..=7024) => at(0).to_owned(),
        // The first value is the time limit in milliseconds.
        (SYS, 7011) => at(1).to_owned(),
        (SYS, 7045) => format!("{}: {}", at(0), at(1)),
        (SYS, 20) => by("updateTitle").to_owned(),
        (SEC, 4625) => format!("{}\\{} from {} (type {})", by("TargetDomainName"), by("TargetUserName"), by("IpAddress"), by("LogonType")),
        (SEC, 4740 | 4720 | 4726) => by("TargetUserName").to_owned(),
        (SEC, 4732) => format!("Added to {}", by("TargetUserName")),
        (DEF, 1006 | 1015 | 1116..=1119) => format!("{} in {}", by("Threat Name"), by("Path")),
        _ => String::new(),
    };
    if !s.is_empty() {
        return s;
    }
    d.iter().map(|x| x.1.trim()).filter(|v| !v.is_empty() && v.len() < 160).take(3).collect::<Vec<_>>().join(", ")
}

/// Events per signal, for the overview: (signal index, count, newest).
pub fn group(events: &[Event]) -> Vec<(&'static Signal, usize, i64)> {
    let mut m: HashMap<&str, (usize, i64)> = HashMap::new();
    for e in events {
        let x = m.entry(e.signal).or_default();
        x.0 += 1;
        x.1 = x.1.max(e.time);
    }
    let mut v: Vec<_> = SIGNALS.iter().filter_map(|s| m.get(s.title).map(|(n, t)| (s, *n, *t))).collect();
    v.sort_by_key(|(s, n, _)| (s.severity, std::cmp::Reverse(*n)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<Event xmlns='x'><System><Provider Name='Application Error' Guid='{a}'/><EventID Qualifiers='0'>1000</EventID>\
        <TimeCreated SystemTime='2024-02-29T12:00:01.5Z'/><EventRecordID>77</EventRecordID></System><EventData>\
        <Data Name='AppName'>a &amp; b.exe</Data><Data>1.0</Data><Data/><Data>ntdll.dll</Data><Data>2</Data><Data>3</Data><Data>c0000005</Data></EventData></Event>";

    #[test]
    fn parses_event_xml() {
        assert_eq!(system_fields(XML), (1000, 77, 1_709_208_001, "Application Error".into()));
        let d = event_data(XML);
        assert_eq!(d.len(), 7);
        assert_eq!(d[0], ("AppName".into(), "a & b.exe".into()));
        assert_eq!(summarize(1000, APP, &d), "a & b.exe crashed in ntdll.dll (c0000005)");
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), 0);
        assert_eq!(parse_time("2026-12-29T01:02:03.4Z"), 1_798_506_123);
        assert_eq!(parse_time("bad"), 0);
    }

    #[test]
    fn queries_are_valid() {
        // An invalid XPath or channel gives another error than "access denied".
        for s in SIGNALS {
            let r = run(s.channel, &query_text(s, 30), 5, |_| {});
            assert!(matches!(r, Ok(()) | Err(5)), "{}: {r:?}", s.title);
        }
        let (e, _) = scan(3650, 20);
        assert!(!e.is_empty());
        assert!(e.windows(2).all(|w| w[0].time >= w[1].time) && e.iter().all(|x| x.time > 0 && x.id > 0));
        assert!(e.iter().take(10).any(|x| !message(x).is_empty()));
    }
}
