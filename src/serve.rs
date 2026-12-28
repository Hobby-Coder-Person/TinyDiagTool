//! `--serve`: answers requests from another program, one JSON object per line.
//!
//! Request `{"id":1,"method":"services","params":{}}`, answer `{"id":1,"result":...}` or
//! `{"id":1,"error":"..."}`. Requests run side by side, so answers may come in another order.
//! Everything ends when the input closes; a repair that is under way is finished first.
//!
//! The method `elevate` shows one UAC prompt and starts a second copy with administrator
//! rights. From then on this process only passes lines on to it.

use crate::collect::*;
use crate::live::{Frame, Meters};
use crate::sys::exec::Job;
use crate::sys::{self, Com, Handle, token, wide};
use crate::{repair, report};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::{GetProcessId, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::core::{PCWSTR, w};

/// Raised when a method or a field changes in a way that callers notice.
pub const PROTOCOL: u32 = 1;

type Res<T> = Result<T, String>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A request that takes long: it can be stopped and asked for its output so far.
#[derive(Clone)]
struct Work {
    method: String,
    since: Instant,
    stop: Arc<AtomicBool>,
    job: Arc<Mutex<Option<Job>>>,
}

impl Work {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

#[derive(Clone)]
struct Server {
    out: Arc<Mutex<Box<dyn Write + Send>>>,
    work: Arc<Mutex<HashMap<u64, Work>>>,
    /// Input of the copy with administrator rights.
    helper: Arc<Mutex<Option<File>>>,
}

struct Params(Map<String, Value>);

impl Params {
    fn opt(&self, k: &str) -> Option<&str> {
        self.0.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
    }
    fn str(&self, k: &str) -> Res<&str> {
        self.opt(k).ok_or(format!("\"{k}\" is missing."))
    }
    fn num(&self, k: &str, default: u64, min: u64, max: u64) -> u64 {
        self.0.get(k).and_then(Value::as_u64).unwrap_or(default).clamp(min, max)
    }
    fn on(&self, k: &str) -> bool {
        self.0.get(k).and_then(Value::as_bool).unwrap_or(false)
    }
    fn pid(&self) -> Res<u32> {
        self.0.get("pid").and_then(Value::as_u64).and_then(|p| p.try_into().ok()).ok_or("\"pid\" is missing.".into())
    }
    /// A process to change. Windows uses numbers again, so the name has to fit as well.
    fn target(&self) -> Res<u32> {
        let (pid, name) = (self.pid()?, self.str("name")?);
        match process::list_basic().iter().find(|p| p.pid == pid) {
            Some(p) if p.name.eq_ignore_ascii_case(name) => Ok(pid),
            Some(p) => Err(format!("Process {pid} is {}, not {name}.", p.name)),
            None => Err(format!("There is no process {pid}.")),
        }
    }
    /// A file to create. An existing one is never replaced.
    fn new_file(&self, k: &str, endings: &[&str]) -> Res<&Path> {
        let p = Path::new(self.str(k)?);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !p.is_absolute() || !endings.contains(&ext.as_str()) {
            return Err(format!("The path must be absolute and end in .{}.", endings.join(" or .")));
        }
        if p.exists() {
            return Err(format!("{} exists already.", p.display()));
        }
        Ok(p)
    }
}

fn value(v: impl Serialize) -> Res<Value> {
    serde_json::to_value(v).map_err(|e| e.to_string())
}

/// Runs until the input closes. Returns the exit code.
pub fn run(pipes: Option<&str>) -> i32 {
    let done = match pipes {
        None => serve(std::io::stdin().lock(), Box::new(std::io::stdout())),
        Some(p) => connect(p).map(|(i, o)| serve(BufReader::new(i), Box::new(o))).unwrap_or(1),
    };
    // Threads that still read something are of no use to anyone now.
    std::process::exit(done)
}

fn serve(input: impl BufRead, out: Box<dyn Write + Send>) -> i32 {
    let s = Server { out: Arc::new(Mutex::new(out)), work: Default::default(), helper: Default::default() };
    for line in input.split(b'\n') {
        let Ok(line) = line else { break };
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if let Some(h) = lock(&s.helper).as_mut() {
            let _ = h.write_all(&line).and_then(|_| h.write_all(b"\n"));
            continue;
        }
        let r: Value = match serde_json::from_slice(&line) {
            Ok(r) => r,
            Err(e) => {
                s.say(&json!({"id": null, "error": format!("This line is not JSON: {e}")}).to_string());
                continue;
            }
        };
        let id = r["id"].as_u64().unwrap_or(0);
        let method = r["method"].as_str().unwrap_or_default().to_owned();
        let params = Params(r["params"].as_object().cloned().unwrap_or_default());
        let w = Work { method, since: Instant::now(), stop: Default::default(), job: Default::default() };
        lock(&s.work).insert(id, w.clone());
        let s = s.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.answer(&w, &params)))
                .unwrap_or_else(|_| Err(format!("{} failed unexpectedly.", w.method)));
            let text = match r {
                Ok(v) => format!("{{\"id\":{id},\"result\":{v}}}"),
                Err(e) => json!({"id": id, "error": e}).to_string(),
            };
            s.say(&text);
            lock(&s.work).remove(&id);
        });
    }
    *lock(&s.helper) = None;
    // Stopping a repair half-way could do harm.
    while lock(&s.work).values().any(|w| lock(&w.job).as_ref().is_some_and(|j| j.running())) {
        std::thread::sleep(Duration::from_millis(200));
    }
    0
}

impl Server {
    fn say(&self, line: &str) {
        let mut o = lock(&self.out);
        let _ = o.write_all(line.as_bytes()).and_then(|_| o.write_all(b"\n")).and_then(|_| o.flush());
    }

    fn answer(&self, w: &Work, p: &Params) -> Res<Value> {
        let done = json!({"done": true});
        match w.method.as_str() {
            "hello" => Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "protocol": PROTOCOL,
                "elevated": token::is_elevated(),
                "user": token::current_user(),
                "pid": std::process::id(),
            })),
            "elevate" => self.elevate(),
            "stop" => {
                let target = self.find(p)?;
                target.stop.store(true, Ordering::Relaxed);
                if let Some(j) = lock(&target.job).as_ref() {
                    j.cancel();
                }
                Ok(done)
            }
            "progress" => {
                let target = self.find(p)?;
                let output = lock(&target.job).as_ref().map(|j| j.output().to_string());
                Ok(json!({"method": target.method, "seconds": target.since.elapsed().as_secs(), "output": output}))
            }

            "report" => {
                let file = p.opt("path").map(|_| p.new_file("path", &["html", "json"])).transpose()?;
                let s = report::collect(p.num("days", 7, 1, 3650) as u32, &|_| {});
                if let Some(f) = file {
                    let html = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("html"));
                    std::fs::write(f, if html { report::html(&s) } else { report::json(&s) }).map_err(|e| format!("{}: {e}", f.display()))?;
                }
                value(s)
            }
            "system" => Ok(json!({"system": hardware::system(), "memory": hardware::memory(), "uptime_secs": hardware::uptime_secs()})),

            "processes" => {
                let mut s = process::Sampler::default();
                s.sample();
                std::thread::sleep(Duration::from_millis(p.num("sample_ms", 1000, 200, 10_000)));
                value(s.sample())
            }
            "process" => inspect_process(p),
            "handles" => {
                let pid = p.0.contains_key("pid").then(|| p.pid()).transpose()?;
                // Without this, handles of services and other users stay out of reach.
                token::enable_privilege("SeDebugPrivilege");
                value(inspect::handles(pid, p.opt("filter").unwrap_or_default(), &|| w.stopped())?)
            }
            "profile" => profile(p, w),
            "process_action" => {
                let pid = p.target()?;
                match p.str("action")? {
                    "end" => inspect::kill(pid).map(|_| done),
                    "end_tree" => inspect::kill_tree(pid).map(|n| json!({"ended": n})),
                    "suspend" => inspect::suspend(pid, true).map(|_| done),
                    "resume" => inspect::suspend(pid, false).map(|_| done),
                    "priority" => {
                        let want = p.str("priority")?;
                        let class = inspect::PRIORITIES.iter().find(|x| x.0.eq_ignore_ascii_case(want) && x.0 != "Realtime");
                        inspect::set_priority(pid, class.ok_or(format!("There is no priority \"{want}\"."))?.1).map(|_| done)
                    }
                    "dump" => {
                        let f = p.new_file("path", &["dmp"])?;
                        inspect::dump(pid, &f.to_string_lossy(), p.on("full")).map(|n| json!({"path": f, "bytes": n}))
                    }
                    a => Err(format!("There is no action \"{a}\".")),
                }
            }

            "services" => value(service::list()?),
            "service_dependents" => value(service::dependents(p.str("name")?)?),
            "service_action" => {
                let name = p.str("name")?;
                match p.str("action")? {
                    "start" => service::start(name),
                    "stop" => service::stop(name),
                    "restart" => service::restart(name),
                    "automatic" => service::set_start(name, service::Start::Automatic),
                    "automatic_delayed" => service::set_start(name, service::Start::AutomaticDelayed),
                    "manual" => service::set_start(name, service::Start::Manual),
                    "disabled" => service::set_start(name, service::Start::Disabled),
                    a => Err(format!("There is no action \"{a}\".")),
                }?;
                value(service::list()?.into_iter().find(|s| s.name.eq_ignore_ascii_case(name)))
            }
            "startup" => {
                let l = startup::list();
                let fixed: Vec<bool> = l.iter().map(|e| e.source == startup::Source::Fixed).collect();
                let mut v = value(l)?;
                for (e, fixed) in v.as_array_mut().into_iter().flatten().zip(fixed) {
                    e["switchable"] = (!fixed).into();
                }
                Ok(v)
            }
            "startup_set" => {
                let (name, place) = (p.str("name")?, p.str("location")?);
                let mut l = startup::list();
                l.retain(|e| e.name == name && e.location == place);
                match &l[..] {
                    [e] => startup::set_enabled(e, p.on("enabled")).map(|_| done),
                    [] => Err(format!("There is no startup entry \"{name}\" at \"{place}\".")),
                    _ => Err("Several startup entries have this name and location.".into()),
                }
            }
            "drivers" => {
                let l = driver::list();
                let odd: Vec<bool> = l.iter().map(|d| d.suspicious()).collect();
                let mut v = value(l)?;
                for (d, odd) in v.as_array_mut().into_iter().flatten().zip(odd) {
                    d["suspicious"] = odd.into();
                }
                Ok(v)
            }
            "events" => {
                let (mut l, denied) = events::scan(p.num("days", 7, 1, 3650) as u32, p.num("max_each", 200, 1, 5000) as usize);
                if let Some(s) = p.opt("signal") {
                    l.retain(|e| e.signal.eq_ignore_ascii_case(s));
                }
                let texts: Vec<String> = l.iter().take(p.num("texts", 0, 0, 50) as usize).map(events::message).collect();
                Ok(json!({"events": l, "texts": texts, "denied": denied}))
            }

            "disks" => Ok(json!({"volumes": storage::volumes(), "disks": storage::disks()})),
            "usage" => {
                let path = Path::new(p.str("path")?);
                if !path.is_absolute() || !path.is_dir() {
                    return Err(format!("{} is not a folder. Give an absolute path.", path.display()));
                }
                value(storage::usage(path, p.on("fresh"), &|| w.stopped()))
            }
            "check_file" => {
                let path = p.str("path")?;
                let m = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
                if !m.is_file() {
                    return Err(format!("{path} is not a file."));
                }
                Ok(json!({"path": path, "size": m.len(), "version": sys::sign::file_version(path), "signature": *sys::sign::check(path)}))
            }

            "network" => Ok(json!({"adapters": network::adapters(), "wifi": network::wifi(), "isolated": repair::is_isolated()})),
            "connections" => value(network::connections()),
            "dns_cache" => value(network::dns_cache()),
            "lookup" => {
                let kind = match p.opt("type").unwrap_or("A").to_uppercase().as_str() {
                    "A" => 1,
                    "NS" => 2,
                    "CNAME" => 5,
                    "SOA" => 6,
                    "PTR" => 12,
                    "MX" => 15,
                    "TXT" => 16,
                    "AAAA" => 28,
                    "SRV" => 33,
                    k => return Err(format!("There is no record type \"{k}\" here.")),
                };
                value(network::lookup(p.str("host")?, kind, p.opt("server").unwrap_or_default())?)
            }
            "net_test" => {
                let t = network::Tool { stop: w.stop.clone(), ..Default::default() };
                let host = p.str("host")?;
                match p.str("test")? {
                    "ping" => network::ping(host, p.num("count", 4, 1, 100) as u32, &t),
                    "trace" => network::traceroute(host, &t),
                    "ports" => network::test_ports(host, &network::parse_ports(p.str("ports")?)?, &t),
                    k => Err(format!("There is no test \"{k}\".")),
                }?;
                let lines = lock(&t.lines).clone();
                value(lines)
            }

            "security" => {
                let c = security::checks();
                Ok(json!({"score": security::score(&c), "checks": c}))
            }
            "software" => Ok(json!({"programs": software::programs(), "pending_restart": software::pending_restart()})),
            "update_history" => value(software::update_history(p.num("max", 60, 1, 1000) as i32)?),
            "missing_updates" => value(software::available_updates()?),
            "accounts" => Ok(json!({
                "users": accounts::users(),
                "administrators": accounts::administrators(),
                "sessions": accounts::sessions(),
            })),

            "repairs" => Ok(repair::REPAIRS
                .iter()
                .map(|r| {
                    json!({"title": r.title, "group": r.group, "what": r.what, "script": r.script, "admin": r.admin, "restart": r.restart, "warning": r.confirm})
                })
                .collect()),
            "repair" => {
                let title = p.str("title")?;
                let r = repair::REPAIRS.iter().find(|r| r.title.eq_ignore_ascii_case(title)).ok_or(format!("There is no repair \"{title}\"."))?;
                if r.admin && !token::is_elevated() {
                    return Err("This repair needs administrator rights.".into());
                }
                let j = r.run();
                *lock(&w.job) = Some(j.clone());
                while j.running() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Ok(json!({
                    "title": r.title,
                    "exit_code": j.exit_code(),
                    "stopped": j.cancelled(),
                    "seconds": j.elapsed().as_secs(),
                    "output": *j.output(),
                    "restart_needed": r.restart,
                }))
            }
            m => Err(format!("There is no method \"{m}\".")),
        }
    }

    fn find(&self, p: &Params) -> Res<Work> {
        lock(&self.work).get(&p.num("target", 0, 0, u64::MAX)).cloned().ok_or("This request is not running.".into())
    }

    fn elevate(&self) -> Res<Value> {
        if !token::is_elevated() {
            let (to, from) = start_helper()?;
            let s = self.clone();
            // From now on `serve` sends every line to the helper.
            *lock(&self.helper) = Some(to);
            std::thread::spawn(move || {
                for line in BufReader::new(from).split(b'\n').map_while(|l| l.ok()) {
                    s.say(&String::from_utf8_lossy(&line));
                }
                *lock(&s.helper) = None;
                s.say("{\"event\":\"helper_gone\"}");
            });
        }
        Ok(json!({"elevated": true}))
    }
}

fn inspect_process(p: &Params) -> Res<Value> {
    let pid = p.pid()?;
    token::enable_privilege("SeDebugPrivilege");
    let mut out = Map::new();
    let parts = p.opt("parts").unwrap_or("modules,threads,memory,privileges");
    for part in parts.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let v = match part {
            "modules" => inspect::modules(pid).map(|l| {
                let row = |m: &inspect::Module| {
                    let s = sys::sign::check(&m.path);
                    json!({"name": m.name, "path": m.path, "base": m.base, "size": m.size, "signature": *s})
                };
                l.iter().map(row).collect()
            }),
            "threads" => inspect::threads(pid).and_then(value),
            "memory" => inspect::regions(pid).and_then(value),
            "handles" => inspect::handles(Some(pid), "", &|| false).and_then(value),
            "privileges" => inspect::privileges(pid).and_then(value),
            "environment" => inspect::environment(pid).and_then(value),
            _ => return Err(format!("There is no part \"{part}\".")),
        };
        // One part that Windows refuses must not hide the others.
        out.insert(part.into(), v.unwrap_or_else(|e| json!({"error": e})));
    }
    Ok(out.into())
}

/// How one process developed while it was watched.
#[derive(Serialize, Clone)]
struct Track {
    pid: u32,
    name: String,
    path: String,
    /// It was there at the first look, and still at the last.
    from_start: bool,
    to_end: bool,
    cpu_avg: f32,
    cpu_max: f32,
    read_bytes: f64,
    written_bytes: f64,
    received_bytes: f64,
    sent_bytes: f64,
    private_first: u64,
    private_last: u64,
    private_max: u64,
    working_set_last: u64,
    handles_first: u32,
    handles_last: u32,
    threads_first: u32,
    threads_last: u32,
    #[serde(skip)]
    cpu_sum: f64,
}

fn profile(p: &Params, w: &Work) -> Res<Value> {
    let only = p.0.contains_key("pid").then(|| p.pid()).transpose()?;
    let length = Duration::from_secs(p.num("seconds", 10, 1, 3600));
    let step = Duration::from_millis(p.num("interval_ms", 1000, 200, 60_000));
    if let Some(pid) = only
        && !process::list_basic().iter().any(|x| x.pid == pid)
    {
        return Err(format!("There is no process {pid}."));
    }
    token::enable_privilege("SeDebugPrivilege");
    let mut meters = Meters::new();
    let before = only.and_then(|pid| inspect::threads(pid).ok());
    meters.sample();
    let begin = Instant::now();
    let mut last = begin;
    let mut tracks: HashMap<(u32, i64), Track> = HashMap::new();
    let (mut points, mut own) = (Vec::new(), Vec::new());
    let mut disks: HashMap<u32, (f64, f32)> = HashMap::new();
    let mut frames = 0u32;
    while begin.elapsed() < length && !w.stopped() {
        let next = (last + step).min(begin + length);
        while Instant::now() < next && !w.stopped() {
            std::thread::sleep((next - Instant::now().min(next)).min(Duration::from_millis(100)));
        }
        let f: Frame = meters.sample();
        let secs = last.elapsed().as_secs_f64();
        last = Instant::now();
        frames += 1;
        let (read, write) = f.disk_rate();
        points.push(json!([
            round(begin.elapsed().as_secs_f64()),
            round(f.cpu as f64),
            round(f.memory.used_percent() as f64),
            round(f.gpu() as f64),
            read as u64,
            write as u64,
            f.net_total.rx as u64,
            f.net_total.tx as u64
        ]));
        for d in &f.disks {
            let x = disks.entry(d.number).or_default();
            *x = (x.0 + d.active as f64, x.1.max(d.active));
        }
        for t in tracks.values_mut() {
            t.to_end = false;
        }
        for x in f.processes.iter().filter(|x| only.is_none_or(|p| p == x.pid) && x.pid != 0) {
            let net = f.process_net.as_ref().and_then(|n| n.get(&x.pid)).copied().unwrap_or_default();
            let t = tracks.entry((x.pid, x.started)).or_insert_with(|| Track {
                pid: x.pid,
                name: x.name.clone(),
                path: x.info.path.clone(),
                from_start: frames == 1,
                to_end: true,
                cpu_avg: 0.0,
                cpu_max: 0.0,
                read_bytes: 0.0,
                written_bytes: 0.0,
                received_bytes: 0.0,
                sent_bytes: 0.0,
                private_first: x.private_bytes,
                private_last: 0,
                private_max: 0,
                working_set_last: 0,
                handles_first: x.handles,
                handles_last: 0,
                threads_first: x.threads,
                threads_last: 0,
                cpu_sum: 0.0,
            });
            t.to_end = true;
            t.cpu_sum += x.cpu as f64 * secs;
            t.cpu_max = t.cpu_max.max(x.cpu);
            t.read_bytes += x.read_rate * secs;
            t.written_bytes += x.write_rate * secs;
            t.received_bytes += net.0 * secs;
            t.sent_bytes += net.1 * secs;
            t.private_last = x.private_bytes;
            t.private_max = t.private_max.max(x.private_bytes);
            t.working_set_last = x.working_set;
            (t.handles_last, t.threads_last) = (x.handles, x.threads);
            if only.is_some() {
                own.push(json!([
                    round(begin.elapsed().as_secs_f64()),
                    round(x.cpu as f64),
                    x.private_bytes,
                    x.working_set,
                    x.handles,
                    x.threads,
                    x.read_rate as u64,
                    x.write_rate as u64
                ]));
            }
        }
    }
    let seconds = begin.elapsed().as_secs_f64().max(0.001);
    let mut tracks: Vec<Track> = tracks.into_values().collect();
    for t in &mut tracks {
        t.cpu_avg = (t.cpu_sum / seconds) as f32;
    }
    tracks.sort_by(|a, b| b.cpu_avg.total_cmp(&a.cpu_avg));
    // Where the time of a single process went: its threads, and the code each one started in.
    let threads = only.zip(before).and_then(|(pid, before)| {
        let old: HashMap<(u32, i64), f64> = before.iter().map(|t| ((t.tid, t.started), t.cpu_seconds)).collect();
        let mut l: Vec<_> = (inspect::threads(pid).ok()?.into_iter())
            .map(|t| (t.cpu_seconds - old.get(&(t.tid, t.started)).copied().unwrap_or(0.0), t))
            .filter(|x| x.0 > 0.0)
            .collect();
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        Some(l.into_iter().map(|(s, t)| json!({"tid": t.tid, "cpu_seconds": round(s), "start": t.location, "state": t.state})).collect::<Vec<_>>())
    });
    Ok(json!({
        "seconds": round(seconds),
        "stopped": w.stopped(),
        "processors": std::thread::available_parallelism().map_or(1, |n| n.get()),
        "network_per_process": token::is_elevated(),
        "columns": ["seconds", "cpu_percent", "memory_percent", "gpu_percent", "disk_read_bps", "disk_write_bps", "net_in_bps", "net_out_bps"],
        "samples": points,
        "disks": disks.into_iter().map(|(n, (sum, max))| json!({"number": n, "active_avg": round(sum / frames.max(1) as f64), "active_max": round(max as f64)})).collect::<Vec<_>>(),
        "processes": tracks,
        "process_columns": ["seconds", "cpu_percent", "private_bytes", "working_set", "handles", "threads", "read_bps", "write_bps"],
        "process_samples": own,
        "threads": threads,
    }))
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ---------------------------------------------------------------- the copy with administrator rights

const PREFIX: &str = r"\\.\pipe\tinydiagtool-";

/// One pipe for each direction: reading and writing the same one at once would block.
fn pipe(name: &str, access: FILE_FLAGS_AND_ATTRIBUTES) -> Res<File> {
    let n = wide(name);
    let h = unsafe {
        CreateNamedPipeW(
            PCWSTR(n.as_ptr()),
            access | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1 << 16,
            1 << 16,
            0,
            None,
        )
    };
    if h.is_invalid() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(unsafe { File::from_raw_handle(h.0) })
}

fn start_helper() -> Res<(File, File)> {
    use std::hash::{BuildHasher, RandomState};
    let name = format!("{PREFIX}{}-{:016x}", std::process::id(), RandomState::new().hash_one(Instant::now()));
    let to = pipe(&format!("{name}-in"), PIPE_ACCESS_OUTBOUND)?;
    let from = pipe(&format!("{name}-out"), PIPE_ACCESS_INBOUND)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (file, args) = (wide(&exe.to_string_lossy()), wide(&format!("--serve={name}")));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        ..Default::default()
    };
    let _com = Com::init();
    if unsafe { ShellExecuteExW(&mut i) }.is_err() || i.hProcess.is_invalid() {
        return Err("Administrator rights were not given: the prompt was declined, or cannot be shown here.".into());
    }
    let process = Handle(i.hProcess);
    let helper = unsafe { GetProcessId(process.raw()) };
    // If the helper ends before it connects, connect in its place so that nothing waits for ever.
    std::thread::spawn(move || {
        unsafe { WaitForSingleObject(process.raw(), INFINITE) };
        let _ = File::open(format!("{name}-in"));
        let _ = File::options().write(true).open(format!("{name}-out"));
    });
    for f in [&to, &from] {
        let h = HANDLE(f.as_raw_handle());
        let mut client = 0;
        unsafe {
            let _ = ConnectNamedPipe(h, None); // fails if the helper was faster, which is fine
            if GetNamedPipeClientProcessId(h, &mut client).is_err() || client != helper {
                return Err("The copy with administrator rights did not start.".into());
            }
        }
    }
    Ok((to, from))
}

/// The helper's side. It only talks to another copy of this program.
fn connect(name: &str) -> Option<(File, File)> {
    let parent: u32 = name.strip_prefix(PREFIX)?.split('-').next()?.parse().ok()?;
    // Whoever listens may see who we are, but not act with our rights.
    let i = File::options().read(true).security_qos_flags(SECURITY_IDENTIFICATION.0).open(format!("{name}-in")).ok()?;
    let o = File::options().write(true).security_qos_flags(SECURITY_IDENTIFICATION.0).open(format!("{name}-out")).ok()?;
    for f in [&i, &o] {
        let mut server = 0;
        unsafe { GetNamedPipeServerProcessId(HANDLE(f.as_raw_handle()), &mut server) }.ok()?;
        if server != parent {
            return None;
        }
    }
    let h = inspect::open(parent, windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let own = std::env::current_exe().ok()?;
    process::image_path(h.raw()).eq_ignore_ascii_case(&own.to_string_lossy()).then_some((i, o))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Sends the requests, waits for all answers and returns them by id.
    fn ask(lines: &[Value]) -> HashMap<u64, Value> {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        struct Input(std::sync::mpsc::Receiver<Vec<u8>>);
        impl std::io::Read for Input {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let Ok(l) = self.0.recv() else { return Ok(0) };
                b[..l.len()].copy_from_slice(&l);
                Ok(l.len())
            }
        }
        let sink = Sink::default();
        let out = sink.clone();
        let t = std::thread::spawn(move || serve(BufReader::new(Input(rx)), Box::new(out)));
        for l in lines {
            tx.send(format!("{l}\n").into_bytes()).unwrap();
        }
        let begin = Instant::now();
        let answers = loop {
            let got = String::from_utf8(lock(&sink.0).clone()).unwrap();
            if got.matches('\n').count() >= lines.len() || begin.elapsed().as_secs() > 60 {
                break got;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        drop(tx);
        assert_eq!(t.join().unwrap(), 0);
        answers.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).map(|v| (v["id"].as_u64().unwrap_or(0), v)).collect()
    }

    #[test]
    fn answers_requests() {
        let a = ask(&[
            json!({"id": 1, "method": "hello"}),
            json!({"id": 2, "method": "nonsense"}),
            json!({"id": 3, "method": "process", "params": {"pid": std::process::id(), "parts": "modules,threads"}}),
            json!({"id": 4, "method": "repairs"}),
            json!({"id": 5, "method": "repair", "params": {"title": "none"}}),
            json!({"id": 6, "method": "usage", "params": {"path": "relative"}}),
            json!({"id": 7, "method": "check_file", "params": {"path": r"C:\Windows\System32\kernel32.dll"}}),
        ]);
        assert_eq!(a[&1]["result"]["protocol"], PROTOCOL);
        assert_eq!(crate::sys::computer_name(), std::env::var("COMPUTERNAME").unwrap());
        for bad in [2, 5, 6] {
            assert!(a[&bad]["error"].is_string(), "{a:?}");
        }
        assert!(a[&3]["result"]["modules"].as_array().unwrap().len() > 5 && !a[&3]["result"]["threads"].as_array().unwrap().is_empty());
        assert_eq!(a[&4]["result"].as_array().unwrap().len(), repair::REPAIRS.len());
        assert_eq!(a[&7]["result"]["signature"]["trust"], "Valid");
    }

    #[test]
    fn changes_only_the_named_process() {
        let mut c = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let act =
            |name: &str| ask(&[json!({"id": 1, "method": "process_action", "params": {"pid": c.id(), "name": name, "action": "end"}})])[&1].clone();
        let (wrong, right) = (act("notepad.exe"), act("ping.exe"));
        let _ = c.kill();
        let _ = c.wait();
        assert!(wrong["error"].as_str().unwrap().contains("not notepad.exe"), "{wrong}");
        assert_eq!(right["result"]["done"], true, "{right}");
        let old = std::env::temp_dir().join("tdt-serve.dmp");
        std::fs::write(&old, "keep").unwrap();
        let p = Params(json!({"path": old}).as_object().unwrap().clone());
        assert!(p.new_file("path", &["dmp"]).is_err() && p.new_file("path", &["html"]).is_err());
        std::fs::remove_file(old).unwrap();
    }

    #[test]
    fn profiles_and_stops() {
        let me = std::process::id();
        let busy = Arc::new(AtomicBool::new(true));
        let b = busy.clone();
        let t = std::thread::spawn(move || while b.load(Ordering::Relaxed) {});
        let a = ask(&[
            json!({"id": 1, "method": "profile", "params": {"seconds": 2, "interval_ms": 500, "pid": me}}),
            json!({"id": 2, "method": "profile", "params": {"seconds": 600, "interval_ms": 300}}),
            json!({"id": 3, "method": "progress", "params": {"target": 2}}),
            json!({"id": 4, "method": "stop", "params": {"target": 2}}),
        ]);
        busy.store(false, Ordering::Relaxed);
        t.join().unwrap();
        let r = &a[&1]["result"];
        assert_eq!((r["processes"].as_array().unwrap().len(), r["processes"][0]["pid"].as_u64()), (1, Some(me as u64)), "{r}");
        assert!(r["process_samples"].as_array().unwrap().len() >= 3 && r["processes"][0]["cpu_avg"].as_f64().unwrap() > 0.5, "{r}");
        assert!(r["threads"][0]["cpu_seconds"].as_f64().unwrap() > 0.5, "{}", r["threads"]);
        assert_eq!((&a[&3]["result"]["method"], &a[&2]["result"]["stopped"]), (&json!("profile"), &json!(true)));
    }
}
