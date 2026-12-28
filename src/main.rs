//! Opens the window, or runs a report on the command line.
#![windows_subsystem = "windows"]

use tdt::{cli, shell, sys};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::PCWSTR;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // Output goes to the console that started us. Redirected output keeps working.
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
    let o = match cli::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if o.headless() {
        std::process::exit(cli::run(&o));
    }
    if let Err(e) = shell::run(o.page.as_deref()) {
        let (t, c) = (sys::wide(&format!("The window could not be opened.\n\n{e}")), sys::wide(tdt::ui::TITLE));
        unsafe {
            MessageBoxW(None, PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), MB_ICONERROR);
        }
        std::process::exit(1);
    }
}
