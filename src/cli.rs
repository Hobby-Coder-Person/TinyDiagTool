//! Command line, for scripts and remote management tools.

use crate::report::{self, Level};
use std::path::PathBuf;

pub const HELP: &str = "\
TDT - Tiny Diag Tool

Without options the window opens.

  --report FILE     Write a report and exit. The extension picks the format:
                    .html or .json
  --json            Print the report as JSON
  --check           Print the findings only
  --days N          How far to look back in the event log (default 7)
  --page NAME       Open the window on a page, e.g. --page storage
  --serve           Answer requests as lines of JSON, for other programs
  --version         Show the version
  --help            Show this text

Exit codes: 0 done, 1 error or bad option. With --check: 0 nothing important,
2 warnings, 3 critical findings.

The program is a windowed application, so PowerShell and cmd do not wait for it
by themselves. In scripts use one of these:
  Start-Process TinyDiagTool.exe '--report C:\\out.html' -Wait
  TinyDiagTool.exe --json | ConvertFrom-Json
";

#[derive(Debug, PartialEq, Default)]
pub struct Options {
    pub report: Option<PathBuf>,
    pub json: bool,
    pub check: bool,
    pub days: u32,
    pub page: Option<String>,
    /// Pipe names, or empty for standard input and output.
    pub serve: Option<String>,
    pub help: bool,
    pub version: bool,
}

impl Options {
    pub fn headless(&self) -> bool {
        self.report.is_some() || self.serve.is_some() || self.json || self.check || self.help || self.version
    }
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut o = Options { days: 7, ..Default::default() };
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let (key, inline) = match a.split_once('=') {
            Some((k, v)) => (k.to_owned(), Some(v.to_owned())),
            None => (a.clone(), None),
        };
        let mut value = || inline.clone().or_else(|| it.next()).filter(|v| !v.is_empty()).ok_or(format!("{key} needs a value."));
        match key.as_str() {
            "--report" => {
                let p = PathBuf::from(value()?);
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if ext != "html" && ext != "json" {
                    return Err("The report file must end in .html or .json.".into());
                }
                o.report = Some(p);
            }
            "--days" => o.days = value()?.parse().ok().filter(|d| (1..=3650).contains(d)).ok_or("--days needs a number from 1 to 3650.")?,
            "--page" => o.page = Some(value()?.to_lowercase()),
            "--serve" => o.serve = Some(inline.clone().unwrap_or_default()),
            "--json" => o.json = true,
            "--check" => o.check = true,
            "--help" | "-h" | "/?" => o.help = true,
            "--version" | "-V" => o.version = true,
            _ => return Err(format!("Unknown option {a}. Try --help.")),
        }
    }
    Ok(o)
}

/// Runs a headless request and returns the exit code.
pub fn run(o: &Options) -> i32 {
    // println! panics when the reader of a pipe goes away; ignore that instead.
    let out = |s: &str| {
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), "{s}");
    };
    if o.help {
        out(HELP);
        return 0;
    }
    if o.version {
        out(env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if let Some(p) = &o.serve {
        return crate::serve::run(Some(p.as_str()).filter(|p| !p.is_empty()));
    }
    let s = report::collect(o.days, &|_| {});
    if let Some(p) = &o.report {
        let html = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("html"));
        if let Err(e) = std::fs::write(p, if html { report::html(&s) } else { report::json(&s) }) {
            eprintln!("{}: {e}", p.display());
            return 1;
        }
    }
    if o.json {
        out(&report::json(&s));
    }
    if o.check {
        for f in &s.findings {
            out(&format!("{:<9} {}{}{}", format!("{:?}", f.level), f.title, if f.detail.is_empty() { "" } else { " - " }, f.detail));
        }
        return match s.findings.first().map(|f| f.level) {
            Some(Level::Critical) => 3,
            Some(Level::Warning) => 2,
            _ => 0,
        };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Options, String> {
        parse(s.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn parses_options() {
        assert_eq!(p("").unwrap(), Options { days: 7, ..Default::default() });
        let o = p("--report C:\\a.HTML --days=30 --check").unwrap();
        assert!(o.report.is_some() && o.days == 30 && o.check && o.headless());
        assert!(!p("--page Storage").unwrap().headless());
        assert!(p("--serve").unwrap().headless() && p("--serve").unwrap().serve.unwrap().is_empty());
        assert_eq!(p("--page Storage").unwrap().page.unwrap(), "storage");
        for bad in ["--report", "--report a.txt", "--days 0", "--days x", "--nope", "file"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }
}
