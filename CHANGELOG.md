# Changelog

## 2.1.0

### Added

- `--serve`: other programs can ask for single pieces of data, measure performance over time and run actions, as lines of JSON. [TinyDiagTool-MCP](https://github.com/Hobby-Coder-Person/Jacks-MCPs/tree/main/TinyDiagTool-MCP) uses it to let AI agents work with TDT.

### Fixed

- The computer name was missing when TDT was started without the usual environment variables
- Searching the open handles of all processes took half a minute on a busy computer

## 2.0.0

Rewritten in Rust with a new interface.

### Added

- Overview with findings by severity, and reports as HTML or JSON
- Command line for scripts: `--report`, `--json`, `--check`
- Event log signals, driver list, security checks, software and updates, users and sessions, repairs
- SMART and NVMe health, and space usage by folder
- Adapters, ping, trace route, port test, DNS lookup and DNS cache
- Emergency network isolation
- Network use per process (as administrator)
- Search across pages, processes and services with Ctrl+K
- Light and dark theme, text size, portable settings
- Thread start addresses, privileges, environment and dumps of a process

### Fixed

- Process and handle numbers above 65535 were cut off, so handles were shown for the wrong process
- Handle types were always "Unknown", and each search leaked threads
- Windows files that are signed through a catalog were shown as unsigned
- Paths with characters outside the system code page did not work
- Disabled 32-bit startup entries disappeared, and deleting disabled entries went to the wrong registry key
- Lists froze the window while they loaded
- IPv6 connections were missing
- PowerShell commands with quotes broke
- The Defender state came from a single registry value and was often wrong
- The display resolution was shown as the year and week of manufacture

### Changed

- The window is drawn only when something changes, not all the time
- The EXE is no longer packed with UPX, which many antivirus programs flag
- Windows 10 or later is required
