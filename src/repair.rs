//! Common repairs, each a plain Windows command the user can read first.

use crate::sys::exec::Job;

pub struct Repair {
    pub group: &'static str,
    pub title: &'static str,
    pub what: &'static str,
    pub script: &'static str,
    pub admin: bool,
    pub restart: bool,
    /// Asked before running, when the command interrupts or removes something.
    pub confirm: Option<&'static str>,
}

const fn r(group: &'static str, title: &'static str, what: &'static str, script: &'static str) -> Repair {
    Repair { group, title, what, script, admin: true, restart: false, confirm: None }
}

pub const REPAIRS: &[Repair] = &[
    r("Windows files", "Check system files", "Verifies protected system files and replaces damaged ones. Takes 5 to 15 minutes.", "sfc.exe /scannow"),
    r(
        "Windows files",
        "Check the component store",
        "Looks for damage in the store that sfc repairs from. Takes a few minutes, changes nothing.",
        "dism.exe /Online /Cleanup-Image /ScanHealth",
    ),
    r(
        "Windows files",
        "Repair the component store",
        "Downloads healthy files from Windows Update. Run this when sfc could not repair everything.",
        "dism.exe /Online /Cleanup-Image /RestoreHealth",
    ),
    r(
        "Windows files",
        "Clean up the component store",
        "Removes replaced versions of updates to free space.",
        "dism.exe /Online /Cleanup-Image /StartComponentCleanup",
    ),
    r("Disk", "Scan the system drive", "Online NTFS scan. Nothing is changed.", "chkdsk.exe $env:SystemDrive /scan"),
    Repair {
        restart: true,
        confirm: Some("Windows will check and repair the system drive at the next restart. This can take a long time on large disks."),
        ..r(
            "Disk",
            "Repair the system drive at restart",
            "Schedules an offline spot fix of damage found by the scan.",
            "Repair-Volume -DriveLetter $env:SystemDrive[0] -OfflineScanAndFix",
        )
    },
    Repair {
        confirm: Some("Files in the temporary folders that are older than 7 days will be deleted for good."),
        ..r(
            "Disk",
            "Delete old temporary files",
            "Removes files older than 7 days from the user and Windows temp folders. Files in use stay.",
            "$n=0;$b=0;foreach($d in $env:TEMP,\"$env:SystemRoot\\Temp\"){Get-ChildItem -LiteralPath $d -Recurse -File -Force -ErrorAction SilentlyContinue|Where-Object{$_.LastWriteTime -lt (Get-Date).AddDays(-7)}|ForEach-Object{$s=$_.Length;try{Remove-Item -LiteralPath $_.FullName -Force -ErrorAction Stop;$n++;$b+=$s}catch{}}};\"$n files deleted, $([math]::Round($b/1MB)) MB freed\"",
        )
    },
    Repair { admin: false, ..r("Network", "Clear the DNS cache", "Forgets cached names, e.g. after a DNS change.", "ipconfig.exe /flushdns") },
    Repair {
        confirm: Some("The network connection drops for a moment. A remote session may be cut off."),
        ..r("Network", "Renew the IP address", "Releases and renews all DHCP leases.", "ipconfig.exe /release|Out-Null;ipconfig.exe /renew")
    },
    Repair {
        restart: true,
        confirm: Some("Network filters of VPN or security software may need to be installed again afterwards."),
        ..r(
            "Network",
            "Reset Winsock and TCP/IP",
            "Restores the network stack to its defaults. Static addresses are lost.",
            "netsh.exe winsock reset;netsh.exe int ip reset",
        )
    },
    r("Network", "Synchronize the clock", "Wrong time breaks sign-in, certificates and TLS.", "Start-Service w32time;w32tm.exe /resync /rediscover"),
    Repair {
        confirm: Some("All waiting print jobs of all printers will be deleted."),
        ..r(
            "Services",
            "Clear the print queue",
            "Stops the spooler, deletes stuck jobs and starts it again.",
            "Stop-Service Spooler -Force;Remove-Item \"$env:SystemRoot\\System32\\spool\\PRINTERS\\*\" -Force -ErrorAction SilentlyContinue;Start-Service Spooler;Get-Service Spooler|Format-Table -AutoSize",
        )
    },
    Repair {
        confirm: Some("Windows Update downloads everything again, and its history starts empty."),
        ..r(
            "Services",
            "Reset Windows Update",
            "Renames the download cache, for updates that keep failing.",
            "$s='wuauserv','bits','cryptsvc';Stop-Service $s -Force;$t=Get-Date -Format yyyyMMddHHmmss;foreach($d in \"$env:SystemRoot\\SoftwareDistribution\",\"$env:SystemRoot\\System32\\catroot2\"){if(Test-Path $d){Rename-Item $d \"$d.$t.old\"}};Start-Service $s;Get-Service $s|Format-Table -AutoSize",
        )
    },
    Repair {
        admin: false,
        confirm: Some("The taskbar and all open Explorer windows close and the taskbar starts again."),
        ..r(
            "Services",
            "Restart Explorer",
            "For a stuck taskbar, tray or desktop.",
            "Stop-Process -Name explorer -Force;Start-Sleep 2;if(-not(Get-Process explorer -ErrorAction SilentlyContinue)){Start-Process explorer};'Explorer was restarted'",
        )
    },
    Repair { admin: false, ..r("Policy", "Apply group policy", "Fetches and applies all policies again.", "gpupdate.exe /force /wait:120") },
    r("Policy", "Show applied policies", "Lists the applied group policy objects.", "gpresult.exe /r"),
    r(
        "Power",
        "Find what drains energy",
        "Watches the machine for 15 seconds and writes an HTML report to the desktop.",
        "$f=Join-Path ([Environment]::GetFolderPath('Desktop')) 'energy-report.html';powercfg.exe /energy /duration 15 /output $f;\"Report: $f\"",
    ),
    Repair {
        admin: false,
        ..r(
            "Power",
            "Battery report",
            "Writes capacity history to an HTML report on the desktop.",
            "$f=Join-Path ([Environment]::GetFolderPath('Desktop')) 'battery-report.html';powercfg.exe /batteryreport /output $f;\"Report: $f\"",
        )
    },
    r(
        "Power",
        "What keeps the PC awake",
        "Lists programs and drivers that block sleep, and the last wake source.",
        "powercfg.exe /requests;powercfg.exe /lastwake",
    ),
];

impl Repair {
    pub fn run(&self) -> Job {
        Job::powershell(self.title, self.script).folded()
    }
}

/// Where the names of switched-off adapters are kept, so that isolation can
/// be undone after a restart or by another administrator.
fn state_file() -> std::path::PathBuf {
    let base = std::env::var("ProgramData").unwrap_or_else(|_| "C:\\ProgramData".into());
    std::path::Path::new(&base).join("TinyDiagTool").join("isolated-adapters.txt")
}

pub fn is_isolated() -> bool {
    state_file().exists()
}

/// Cuts the machine off the network by disabling every active adapter.
pub fn isolate() -> Job {
    let f = state_file().display().to_string().replace('\'', "''");
    // The list is written first: if anything fails later, restore still works.
    Job::powershell(
        "Isolate from network",
        &format!(
            "$ErrorActionPreference='Stop';$a=@(Get-NetAdapter|Where-Object AdminStatus -eq 'Up');if(!$a){{'No active adapter';exit}};\
             New-Item -ItemType Directory -Force (Split-Path '{f}')|Out-Null;Set-Content -LiteralPath '{f}' -Value $a.InterfaceGuid -Encoding ASCII;\
             $a|Disable-NetAdapter -Confirm:$false;$a|ForEach-Object{{\"Disabled: $($_.Name)\"}}"
        ),
    )
}

pub fn restore_network() -> Job {
    let f = state_file().display().to_string().replace('\'', "''");
    Job::powershell(
        "Restore network",
        &format!(
            "$ErrorActionPreference='Stop';$g=Get-Content -LiteralPath '{f}';\
             Get-NetAdapter|Where-Object{{$g -contains $_.InterfaceGuid}}|ForEach-Object{{Enable-NetAdapter -Name $_.Name -Confirm:$false;\"Enabled: $($_.Name)\"}};\
             Remove-Item -LiteralPath '{f}'"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses every script with PowerShell without running it.
    #[test]
    fn scripts_parse() {
        let mut test = String::from("$bad=0;");
        for r in REPAIRS {
            let s = r.script.replace('\'', "''");
            test += &format!(
                "$e=$null;[void][Management.Automation.Language.Parser]::ParseInput('{s}',[ref]$null,[ref]$e);if($e){{$bad++;$e[0].Message}};"
            );
        }
        test += "exit $bad";
        let j = Job::powershell("parse", &test);
        assert_eq!(j.wait(std::time::Duration::from_secs(60)), Some(0), "{}", j.output());
    }
}
