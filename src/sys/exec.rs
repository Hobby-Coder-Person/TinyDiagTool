//! Runs console programs hidden, with live output and cancellation.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Decodes console output: UTF-8, UTF-16 (sfc.exe) or the OEM code page.
pub fn decode(b: &[u8]) -> String {
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    let odd_nuls = b.iter().skip(1).step_by(2).filter(|&&x| x == 0).count();
    if b.len() >= 4 && odd_nuls * 2 > b.len() / 2 {
        let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).filter(|&c| c != 0xFEFF).collect();
        return String::from_utf16_lossy(&u);
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return s.to_owned();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
        let mut u = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut u));
        String::from_utf16_lossy(&u)
    }
}

/// Applies carriage returns the way a console does, so progress lines
/// (DISM, sfc) replace each other instead of piling up.
pub fn fold_progress(s: &str) -> String {
    let s = s.replace("\r\r\n", "\n").replace("\r\n", "\n");
    if !s.contains('\r') {
        return s;
    }
    s.split('\n').map(|l| l.rsplit('\r').find(|p| !p.trim().is_empty()).unwrap_or("")).collect::<Vec<_>>().join("\n")
}

/// Keeps only the last of several progress lines, such as `[==  12.0% ]`. PowerShell turns
/// carriage returns into line breaks, so `fold_progress` does not see them.
fn fold_percent(s: &str) -> String {
    let shape = |l: &str| l.contains('%').then(|| l.chars().filter(|c| !c.is_ascii_digit() && !" =.,:".contains(*c)).collect::<String>());
    let mut out: Vec<&str> = Vec::new();
    let mut last: Option<(usize, String)> = None;
    for l in s.lines() {
        let k = shape(l);
        if let (Some((at, old)), Some(new)) = (&last, &k)
            && old == new
        {
            out.truncate(*at);
        }
        if k.is_some() || !l.trim().is_empty() {
            last = k.map(|k| (out.len(), k));
        }
        out.push(l);
    }
    out.join("\n")
}

/// A running or finished command. Cheap to clone.
#[derive(Clone)]
pub struct Job {
    pub title: String,
    fold: bool,
    raw: Arc<Mutex<Vec<u8>>>,
    text: Arc<Mutex<(usize, Arc<String>)>>,
    running: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    code: Arc<AtomicU32>,
    started: Instant,
    ended: Arc<Mutex<Option<Duration>>>,
}

impl Job {
    pub fn spawn(title: &str, program: &str, args: &[&str]) -> Job {
        let mut c = Command::new(program);
        c.args(args);
        Self::spawn_command(title, c)
    }

    /// Runs a script with Windows PowerShell; quoting is preserved.
    pub fn powershell(title: &str, script: &str) -> Job {
        let full = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ProgressPreference='SilentlyContinue';{script}");
        Self::spawn(
            title,
            &format!("{}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", super::windows_dir()),
            &["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &full],
        )
    }

    fn spawn_command(title: &str, mut cmd: Command) -> Job {
        let job = Job {
            title: title.to_owned(),
            fold: false,
            raw: Default::default(),
            text: Arc::new(Mutex::new((0, Arc::new(String::new())))),
            running: Arc::new(AtomicBool::new(true)),
            cancelled: Default::default(),
            code: Default::default(),
            started: Instant::now(),
            ended: Default::default(),
        };
        let j = job.clone();
        std::thread::spawn(move || {
            cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW);
            match cmd.spawn() {
                Err(e) => {
                    j.push(format!("Could not start: {e}\n").as_bytes());
                    j.code.store(u32::MAX, Ordering::Relaxed);
                }
                Ok(mut child) => {
                    let pump = |mut r: Box<dyn Read + Send>| {
                        let j = j.clone();
                        std::thread::spawn(move || {
                            let mut buf = [0u8; 4096];
                            while let Ok(n) = r.read(&mut buf) {
                                if n == 0 {
                                    break;
                                }
                                j.push(&buf[..n]);
                            }
                        })
                    };
                    let threads = [pump(Box::new(child.stdout.take().unwrap())), pump(Box::new(child.stderr.take().unwrap()))];
                    let code = loop {
                        match child.try_wait() {
                            Ok(Some(s)) => break s.code().unwrap_or(-1) as u32,
                            Err(_) => break u32::MAX,
                            Ok(None) => {}
                        }
                        if j.cancelled.load(Ordering::Relaxed) {
                            // Children (e.g. of cmd or powershell) must go too.
                            let _ = Command::new("taskkill")
                                .args(["/T", "/F", "/PID", &child.id().to_string()])
                                .creation_flags(CREATE_NO_WINDOW)
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                            let _ = child.kill();
                            let _ = child.wait();
                            break u32::MAX;
                        }
                        std::thread::sleep(Duration::from_millis(40));
                    };
                    j.code.store(code, Ordering::Relaxed);
                    if !j.cancelled.load(Ordering::Relaxed) {
                        for t in threads {
                            let _ = t.join();
                        }
                    }
                }
            }
            *j.ended.lock().unwrap() = Some(j.started.elapsed());
            j.running.store(false, Ordering::Release);
            super::task::wake();
        });
        job
    }

    /// Shows progress lines as one line that changes.
    pub fn folded(mut self) -> Job {
        self.fold = true;
        self
    }

    fn push(&self, b: &[u8]) {
        let mut r = self.raw.lock().unwrap();
        r.extend_from_slice(b);
        if r.len() > MAX_OUTPUT {
            let cut = (r.len() - MAX_OUTPUT) & !1;
            r.drain(..cut);
        }
        drop(r);
        super::task::wake();
    }

    pub fn output(&self) -> Arc<String> {
        let raw = self.raw.lock().unwrap();
        let mut t = self.text.lock().unwrap();
        if t.0 != raw.len() || raw.len() == MAX_OUTPUT {
            let s = fold_progress(&decode(&raw));
            *t = (raw.len(), Arc::new(if self.fold { fold_percent(&s) } else { s }));
        }
        t.1.clone()
    }

    pub fn running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn exit_code(&self) -> i32 {
        self.code.load(Ordering::Relaxed) as i32
    }

    pub fn elapsed(&self) -> Duration {
        self.ended.lock().unwrap().unwrap_or_else(|| self.started.elapsed())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Blocks until done; `None` on timeout (the command is then stopped).
    pub fn wait(&self, timeout: Duration) -> Option<i32> {
        let t = Instant::now();
        while self.running() {
            if t.elapsed() > timeout {
                self.cancel();
                return None;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Some(self.exit_code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_encodings() {
        assert_eq!(decode("plain é".as_bytes()), "plain é");
        let u: Vec<u8> = "Beginning scan".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&u), "Beginning scan");
        assert_eq!(fold_progress("a\r\n10%\r20%\r30%\r\nb"), "a\n30%\nb");
        assert_eq!(fold_progress("x\r\r\ny"), "x\ny");
        assert_eq!(fold_percent("a\n\n[= 1.0% ]\n\n[== 20.0% ]\n[====100.0%====]\ndone\n5%"), "a\n\n[====100.0%====]\ndone\n5%");
        assert_eq!(fold_percent("C: 5% free\nD: 7% free"), "C: 5% free\nD: 7% free");
    }

    #[test]
    fn powershell_keeps_quotes() {
        let j = Job::powershell("t", "Write-Output \"it's `\"quoted`\" ü\"; exit 3");
        assert_eq!(j.wait(Duration::from_secs(40)), Some(3));
        assert_eq!(j.output().trim(), "it's \"quoted\" ü");
    }

    #[test]
    fn cancel_stops_tree() {
        let j = Job::spawn("t", "cmd", &["/c", "ping -n 60 127.0.0.1"]);
        std::thread::sleep(Duration::from_millis(400));
        j.cancel();
        let t = Instant::now();
        while j.running() && t.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!j.running() && j.cancelled());
    }
}
