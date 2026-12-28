//! Bytes sent and received per process, from the kernel network ETW provider.
//! Needs administrator rights.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Diagnostics::Etw::*;
use windows::core::{GUID, PCWSTR, PWSTR};

const NAME: &str = "TinyDiagTool-Network";
const PROVIDER: GUID = GUID::from_u128(0x7DD42A49_5329_4832_8DFD_43D979153A88);

type Totals = Mutex<HashMap<u32, (u64, u64)>>;

pub struct NetTrace {
    totals: Box<Totals>,
    session: CONTROLTRACE_HANDLE,
    consumer: PROCESSTRACE_HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[repr(C)]
struct Props {
    p: EVENT_TRACE_PROPERTIES,
    name: [u16; 64],
}

fn props() -> Props {
    let mut x = Props { p: Default::default(), name: [0; 64] };
    x.p.Wnode.BufferSize = size_of::<Props>() as u32;
    x.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    x.p.Wnode.ClientContext = 1;
    x.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    x.p.LoggerNameOffset = std::mem::offset_of!(Props, name) as u32;
    x
}

fn stop(session: CONTROLTRACE_HANDLE) {
    let n = crate::sys::wide(NAME);
    let mut p = props();
    unsafe {
        let _ = ControlTraceW(session, PCWSTR(n.as_ptr()), &mut p.p, EVENT_TRACE_CONTROL_STOP);
    }
}

unsafe extern "system" fn on_event(e: *mut EVENT_RECORD) {
    unsafe {
        let e = &*e;
        // Payload of every data event starts with PID and size.
        if e.UserContext.is_null() || e.UserDataLength < 8 {
            return;
        }
        let sent = match e.EventHeader.EventDescriptor.Id {
            10 | 26 | 42 | 58 => true,
            11 | 27 | 43 | 59 => false,
            _ => return,
        };
        let d = e.UserData as *const u32;
        let (pid, size) = (d.read_unaligned(), d.add(1).read_unaligned() as u64);
        let mut m = (*(e.UserContext as *const Totals)).lock().unwrap();
        let t = m.entry(pid).or_default();
        if sent { t.1 += size } else { t.0 += size }
    }
}

impl NetTrace {
    pub fn start() -> Result<NetTrace, String> {
        // A crashed instance leaves its session behind, and names are unique.
        stop(CONTROLTRACE_HANDLE::default());
        let n = crate::sys::wide(NAME);
        let totals: Box<Totals> = Default::default();
        unsafe {
            let mut session = CONTROLTRACE_HANDLE::default();
            let mut p = props();
            let r = StartTraceW(&mut session, PCWSTR(n.as_ptr()), &mut p.p);
            if r != ERROR_SUCCESS {
                return Err(crate::sys::win_error(r.0));
            }
            let r = EnableTraceEx2(session, &PROVIDER, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, 0, 0, 0, None);
            if r != ERROR_SUCCESS {
                stop(session);
                return Err(crate::sys::win_error(r.0));
            }
            let mut log = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(n.as_ptr() as *mut _), ..Default::default() };
            log.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            log.Anonymous2.EventRecordCallback = Some(on_event);
            log.Context = &*totals as *const Totals as *mut c_void;
            let consumer = OpenTraceW(&mut log);
            if consumer.Value == u64::MAX {
                stop(session);
                return Err("The trace could not be opened.".into());
            }
            let thread = std::thread::spawn(move || {
                let _ = ProcessTrace(&[consumer], None, None);
            });
            Ok(NetTrace { totals, session, consumer, thread: Some(thread) })
        }
    }

    /// Totals since start: PID to (received, sent).
    pub fn totals(&self) -> HashMap<u32, (u64, u64)> {
        self.totals.lock().unwrap().clone()
    }
}

impl Drop for NetTrace {
    fn drop(&mut self) {
        stop(self.session);
        unsafe {
            let _ = CloseTrace(self.consumer);
        }
        // The callback uses `totals`, so the consumer must be gone before it is freed.
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn counts_own_traffic() {
        if !crate::sys::token::is_elevated() {
            return;
        }
        let t = NetTrace::start().unwrap();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let a = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let mut v = Vec::new();
            l.accept().unwrap().0.read_to_end(&mut v).unwrap();
            v.len()
        });
        let mut c = std::net::TcpStream::connect(a).unwrap();
        c.write_all(&vec![7u8; 500_000]).unwrap();
        drop(c);
        assert_eq!(h.join().unwrap(), 500_000);
        // Real-time buffers are flushed once a second.
        let me = std::process::id();
        let begin = std::time::Instant::now();
        loop {
            let (rx, tx) = t.totals().get(&me).copied().unwrap_or_default();
            if tx >= 500_000 && rx >= 500_000 {
                break;
            }
            assert!(begin.elapsed().as_secs() < 8, "rx {rx} tx {tx}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
