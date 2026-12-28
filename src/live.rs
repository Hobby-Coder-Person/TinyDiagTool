//! One background thread samples everything that changes all the time, so
//! that pages share the same numbers and nothing is measured twice.

use crate::collect::hardware::{CpuMeter, GpuLoad, GpuMeter, Memory, cpu_mhz, memory};
use crate::collect::nettrace::NetTrace;
use crate::collect::network::{Counters, counters};
use crate::collect::process::{Process, Sampler};
use crate::collect::storage::{Activity, activity, disk_numbers};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const HISTORY: usize = 180;

#[derive(Clone, Copy, Default, Debug)]
pub struct DiskLoad {
    pub number: u32,
    pub read: f64,
    pub write: f64,
    /// Share of time with requests in progress, in percent.
    pub active: f32,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct NetLoad {
    pub rx: f64,
    pub tx: f64,
    pub errors: u64,
    pub discards: u64,
}

#[derive(Clone, Default)]
pub struct Frame {
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub mhz: u32,
    pub memory: Memory,
    pub gpus: HashMap<String, GpuLoad>,
    pub disks: Vec<DiskLoad>,
    /// By interface index.
    pub net: HashMap<u32, NetLoad>,
    pub net_total: NetLoad,
    pub processes: Vec<Process>,
    /// Bytes per second by PID (received, sent); only with administrator rights.
    pub process_net: Option<HashMap<u32, (f64, f64)>>,
}

impl Frame {
    pub fn gpu(&self) -> f32 {
        self.gpus.values().map(|g| g.percent).fold(0.0, f32::max)
    }
    pub fn disk_rate(&self) -> (f64, f64) {
        self.disks.iter().fold((0.0, 0.0), |a, d| (a.0 + d.read, a.1 + d.write))
    }
    pub fn process(&self, pid: u32) -> Option<&Process> {
        self.processes.iter().find(|p| p.pid == pid)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Series {
    Cpu,
    Memory,
    Gpu,
    DiskRead,
    DiskWrite,
    NetRx,
    NetTx,
}

#[derive(Default)]
struct State {
    frame: Arc<Frame>,
    history: VecDeque<[f32; 7]>,
}

pub struct Live {
    state: Arc<Mutex<State>>,
    /// Milliseconds; 0 pauses.
    interval: Arc<AtomicU64>,
    kick: Arc<(Mutex<bool>, Condvar)>,
}

impl Live {
    pub fn start(interval_ms: u64) -> Live {
        let live = Live { state: Default::default(), interval: Arc::new(AtomicU64::new(interval_ms)), kick: Default::default() };
        let (state, interval, kick) = (live.state.clone(), live.interval.clone(), live.kick.clone());
        std::thread::spawn(move || {
            let mut m = Meters::new();
            // Two quick samples, so that rates are there from the start.
            m.sample();
            std::thread::sleep(Duration::from_millis(250));
            loop {
                let ms = interval.load(Ordering::Relaxed);
                if ms > 0 {
                    let f = m.sample();
                    let (r, w) = f.disk_rate();
                    let point = [f.cpu, f.memory.used_percent(), f.gpu(), r as f32, w as f32, f.net_total.rx as f32, f.net_total.tx as f32];
                    let mut s = state.lock().unwrap();
                    s.history.push_back(point);
                    if s.history.len() > HISTORY {
                        s.history.pop_front();
                    }
                    s.frame = Arc::new(f);
                    drop(s);
                    crate::sys::task::wake();
                }
                let wait = Duration::from_millis(if ms == 0 { 3_600_000 } else { ms });
                let mut flag = kick.0.lock().unwrap();
                if !*flag {
                    flag = kick.1.wait_timeout_while(flag, wait, |k| !*k).unwrap().0;
                }
                *flag = false;
            }
        });
        live
    }

    pub fn frame(&self) -> Arc<Frame> {
        self.state.lock().unwrap().frame.clone()
    }

    pub fn history(&self, s: Series) -> Vec<f32> {
        self.state.lock().unwrap().history.iter().map(|p| p[s as usize]).collect()
    }

    pub fn set_interval(&self, ms: u64) {
        if self.interval.swap(ms, Ordering::Relaxed) != ms {
            self.refresh();
        }
    }

    /// Samples right away, e.g. after a process was ended.
    pub fn refresh(&self) {
        *self.kick.0.lock().unwrap() = true;
        self.kick.1.notify_one();
    }
}

pub struct Meters {
    cpu: CpuMeter,
    gpu: Option<GpuMeter>,
    procs: Sampler,
    trace: Option<NetTrace>,
    disks: Vec<u32>,
    disks_at: Instant,
    last_disk: HashMap<u32, Activity>,
    last_net: HashMap<u32, Counters>,
    last_trace: HashMap<u32, (u64, u64)>,
    last: Instant,
}

impl Default for Meters {
    fn default() -> Self {
        Self::new()
    }
}

impl Meters {
    pub fn new() -> Meters {
        Meters {
            cpu: CpuMeter::default(),
            gpu: GpuMeter::new(),
            procs: Sampler::default(),
            trace: crate::sys::token::is_elevated().then(|| NetTrace::start().ok()).flatten(),
            disks: disk_numbers(),
            disks_at: Instant::now(),
            last_disk: HashMap::new(),
            last_net: HashMap::new(),
            last_trace: HashMap::new(),
            last: Instant::now(),
        }
    }

    pub fn sample(&mut self) -> Frame {
        let secs = self.last.elapsed().as_secs_f64().max(0.05);
        self.last = Instant::now();
        // Notice disks that were plugged in.
        if self.disks_at.elapsed() > Duration::from_secs(30) {
            self.disks = disk_numbers();
            self.disks_at = Instant::now();
        }
        let cores = self.cpu.sample();
        let mut f = Frame {
            cpu: if cores.is_empty() { 0.0 } else { cores.iter().sum::<f32>() / cores.len() as f32 },
            mhz: cpu_mhz(cores.len()),
            cores,
            memory: memory(),
            gpus: self.gpu.as_mut().map(|g| g.sample()).unwrap_or_default(),
            processes: self.procs.sample(),
            ..Default::default()
        };
        for &n in &self.disks {
            let Some(now) = activity(n) else { continue };
            if let Some(b) = self.last_disk.insert(n, now) {
                let span = (now.at - b.at).max(1) as f32;
                f.disks.push(DiskLoad {
                    number: n,
                    read: now.read.saturating_sub(b.read) as f64 / secs,
                    write: now.written.saturating_sub(b.written) as f64 / secs,
                    active: (100.0 - (now.idle - b.idle) as f32 / span * 100.0).clamp(0.0, 100.0),
                });
            }
        }
        let net = counters();
        for (i, c) in &net {
            let b = self.last_net.get(i).copied().unwrap_or(*c);
            let l = NetLoad {
                rx: c.rx.saturating_sub(b.rx) as f64 / secs,
                tx: c.tx.saturating_sub(b.tx) as f64 / secs,
                errors: c.errors,
                discards: c.discards,
            };
            f.net.insert(*i, l);
            f.net_total.rx += l.rx;
            f.net_total.tx += l.tx;
        }
        self.last_net = net;
        if let Some(t) = &self.trace {
            let now = t.totals();
            let rates = now
                .iter()
                .map(|(pid, (rx, tx))| {
                    let b = self.last_trace.get(pid).copied().unwrap_or_default();
                    (*pid, (rx.saturating_sub(b.0) as f64 / secs, tx.saturating_sub(b.1) as f64 / secs))
                })
                .filter(|(_, (r, t))| *r > 0.0 || *t > 0.0)
                .collect();
            self.last_trace = now;
            f.process_net = Some(rates);
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_and_pauses() {
        let l = Live::start(100);
        std::thread::sleep(Duration::from_millis(1500));
        let f = l.frame();
        assert!(f.processes.len() > 20 && !f.cores.is_empty() && f.memory.total > 0 && !f.disks.is_empty());
        assert!(f.disks.iter().all(|d| (0.0..=100.0).contains(&d.active)));
        assert!(l.history(Series::Memory).iter().all(|v| *v > 0.0 && *v < 100.0));
        l.set_interval(0);
        std::thread::sleep(Duration::from_millis(400));
        let n = l.history(Series::Cpu).len();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(l.history(Series::Cpu).len(), n);
    }
}
