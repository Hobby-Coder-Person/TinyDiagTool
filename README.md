# TDT - Tiny Diag Tool

A portable Windows diagnostics toolkit for IT specialists and system administrators. One EXE, no installation, no runtime to install, no telemetry.

![Overview page](docs/overview.png)

## What it does

| Page | What you get |
| --- | --- |
| **Overview** | One check of the whole machine with findings by severity, live charts, and a report as HTML or JSON |
| **Processes** | Tree and list with CPU, memory, disk and network per process. Modules with signatures, threads, handles, memory, strings, environment, privileges. End, suspend, priority, processor affinity, dumps, DLL loading and unloading, memory search and editing. "Who has a file open?" |
| **Services** | Start, stop, restart, start type, dependencies, failed automatic services, unquoted paths |
| **Startup** | Run keys, startup folders, scheduled tasks and other start points with publisher, signature and a risk score |
| **Drivers** | Loaded kernel drivers and their signatures |
| **Event log** | Crashes, blue screens, failed updates, disk errors, sign-in failures and malware detections, explained in plain words |
| **Hardware** | Processor, memory modules, graphics, displays, battery, firmware, devices with problems |
| **Storage** | SMART and NVMe health, volumes, and which folders use the space (as administrator, NTFS drives are read from their file table, usually within seconds) |
| **Network** | Connections (IPv4 and IPv6), adapters, ping, trace route, port test, DNS lookup, DNS cache, emergency isolation |
| **Security** | Defender, firewall, Secure Boot, TPM, BitLocker, UAC, LSA protection, SMB, RDP and more, with advice |
| **Software** | Programs, update history, missing updates, pending restart |
| **Users** | Sessions, local accounts, administrators |
| **Repairs** | sfc, DISM, chkdsk, Windows Update, network stack and more, with live output |
| **PowerShell** | Runs your scripts and shows the output |
| **Windows** | Find lost windows, keep them on top, set opacity, position and frame |
| **Input macros** | Record and replay keyboard and mouse, type text into remote consoles |

Press **Ctrl+K** to find any page, process or service. Right-click a row for its actions.

## Requirements

Windows 10 or 11, 64-bit. The program starts with normal rights. Some data, such as disk health and the security log, needs administrator rights; use **Restart as administrator**.

The EXE is not code-signed, so Windows may show a SmartScreen warning. Input macros, memory editing and DLL loading use the same Windows functions as some malware, so an antivirus program may object to them. You can [build a version without them](#build).

## Command line

For scripts and remote management tools:

```powershell
Start-Process .\TinyDiagTool.exe '--report C:\Temp\report.html' -Wait
```

```powershell
.\TinyDiagTool.exe --json | ConvertFrom-Json
```

| Option | Meaning |
| --- | --- |
| `--report FILE` | Write a report. The extension picks the format: `.html` or `.json` |
| `--json` | Print the report as JSON |
| `--check` | Print the findings only. Exit code 0: nothing important, 2: warnings, 3: critical findings |
| `--days N` | How far to look back in the event log, default 7 |
| `--page NAME` | Open the window on a page, e.g. `storage` |
| `--serve` | Answer requests from another program, see [below](#for-other-programs-and-ai-agents) |

A report contains the computer name, serial numbers, user names and installed software. Treat it as confidential.

## For other programs and AI agents

[TinyDiagTool-MCP](https://github.com/Hobby-Coder-Person/Jacks-MCPs/tree/main/TinyDiagTool-MCP) lets AI agents diagnose, profile and repair a PC with TDT.

It uses `--serve`, which reads one JSON request per line from standard input and writes one answer per line:

```json
{"id": 1, "method": "profile", "params": {"seconds": 10}}
```

The methods are listed in [src/serve.rs](src/serve.rs). There is no network port: only the program that started TDT can send requests. Actions such as ending a process are carried out without a question, so the calling program has to ask the user.

## Settings

Settings are stored in `%LOCALAPPDATA%\TinyDiagTool`. To carry them on a USB stick, turn on **Keep settings beside the program**.

## Build

You need [Rust](https://rustup.rs) and the Visual Studio Build Tools with the Windows SDK.

```powershell
cargo build --release
```

The EXE is `target\release\TinyDiagTool.exe`.

Without input macros, memory editing and DLL loading:

```powershell
cargo build --release --no-default-features
```

Tests: `cargo test`. They run against the real machine, change only things that they create themselves, and restore those.

## License

MIT
