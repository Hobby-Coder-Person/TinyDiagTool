//! Lower pane of the process page: everything about one process.

use super::processes::handle_table;
use super::*;
use crate::collect::{inspect, network};
use crate::sys::sign::{self, Trust};
use std::sync::atomic::{AtomicBool, Ordering as Atomic};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Summary,
    Modules,
    Threads,
    Handles,
    Network,
    Memory,
    Strings,
    Environment,
    Privileges,
    #[cfg(feature = "lab")]
    Values,
    #[cfg(feature = "lab")]
    Hex,
}

const TABS: &[(Tab, &str)] = &[
    (Tab::Summary, "Summary"),
    (Tab::Modules, "Modules"),
    (Tab::Threads, "Threads"),
    (Tab::Handles, "Handles"),
    (Tab::Network, "Network"),
    (Tab::Memory, "Memory"),
    (Tab::Strings, "Strings"),
    (Tab::Environment, "Environment"),
    (Tab::Privileges, "Privileges"),
    #[cfg(feature = "lab")]
    (Tab::Values, "Values"),
    #[cfg(feature = "lab")]
    (Tab::Hex, "Hex"),
];

type Res<T> = Loader<Result<Vec<T>, String>>;

pub struct Detail {
    pid: u32,
    tab: Tab,
    filter: String,
    st: TableState,
    modules: Res<inspect::Module>,
    threads: Res<inspect::Thread>,
    handles: Res<inspect::OpenHandle>,
    network: Loader<Vec<network::Connection>>,
    regions: Res<inspect::Region>,
    strings: Res<inspect::FoundString>,
    env: Res<(String, String)>,
    privileges: Res<(String, bool)>,
    min_len: usize,
    cancel: Arc<AtomicBool>,
    #[cfg(feature = "lab")]
    values: super::values::Values,
    #[cfg(feature = "lab")]
    hex: super::values::Hex,
}

/// Shows the loading or error state, or passes the rows on.
fn loaded<T: Send + Sync + 'static>(ui: &mut Ui, l: &Res<T>, f: impl FnOnce(&mut Ui, &[T])) {
    match l.get().as_deref() {
        None => spinner_text(ui, "Reading"),
        Some(Err(e)) => empty(ui, e),
        Some(Ok(v)) => f(ui, v),
    }
}

impl Detail {
    pub fn new(pid: u32) -> Detail {
        Detail {
            pid,
            tab: Tab::Summary,
            filter: String::new(),
            st: TableState::new(0, false),
            modules: Default::default(),
            threads: Default::default(),
            handles: Default::default(),
            network: Default::default(),
            regions: Default::default(),
            strings: Default::default(),
            env: Default::default(),
            privileges: Default::default(),
            min_len: 6,
            cancel: Default::default(),
            #[cfg(feature = "lab")]
            values: Default::default(),
            #[cfg(feature = "lab")]
            hex: Default::default(),
        }
    }

    pub fn set_pid(&mut self, pid: u32) {
        if pid != self.pid {
            self.cancel.store(true, Atomic::Relaxed);
            let tab = self.tab;
            *self = Detail { tab, ..Detail::new(pid) };
        }
    }

    fn reload(&mut self) {
        self.cancel.store(true, Atomic::Relaxed);
        self.cancel = Default::default();
        self.modules.reset();
        self.threads.reset();
        self.handles.reset();
        self.regions.reset();
        self.env.reset();
        self.privileges.reset();
    }

    /// Returns false when the pane was closed.
    pub fn ui(&mut self, ui: &mut Ui, s: &Shared) -> bool {
        let frame = s.live.frame();
        let me = frame.process(self.pid);
        let mut open = true;
        ui.horizontal(|ui| {
            ui.label(bold(match me {
                Some(p) => format!("{} ({})", p.name, p.pid),
                None => format!("Process {} has ended", self.pid),
            }));
            let before = self.tab;
            tabs(ui, &mut self.tab, TABS);
            if self.tab != before {
                self.st = TableState::new(0, false);
                self.filter.clear();
            }
            right(ui, |ui| {
                if icon_button(ui, icon::CLOSE, "Close details").clicked() {
                    open = false;
                }
                if icon_button(ui, icon::REFRESH, "Read again").clicked() {
                    self.reload();
                }
            });
        });
        ui.add_space(2.0);
        let pid = self.pid;
        ui.push_id(self.tab as u8, |ui| match self.tab {
            Tab::Summary => match me {
                Some(p) => summary(ui, p, &frame),
                None => empty(ui, "The process is no longer running."),
            },
            Tab::Modules => self.modules(ui, s),
            Tab::Threads => {
                self.threads.refresh_every(Duration::from_secs(3), move || inspect::threads(pid));
                self.threads(ui);
            }
            Tab::Handles => {
                self.handles.ensure(move || inspect::handles(Some(pid), "", &|| false));
                self.handles(ui, s);
            }
            Tab::Network => {
                self.network.refresh_every(Duration::from_secs(2), network::connections);
                match self.network.get() {
                    None => spinner_text(ui, "Reading"),
                    Some(l) => {
                        let rows: Vec<_> = l.iter().filter(|c| c.pid == pid).collect();
                        if rows.is_empty() {
                            empty(ui, "No open ports or connections.");
                        } else {
                            super::network::connection_table(ui, s, &rows, &mut self.st, false);
                        }
                    }
                }
            }
            Tab::Memory => {
                self.regions.ensure(move || inspect::regions(pid));
                self.regions(ui);
            }
            Tab::Strings => self.strings(ui),
            Tab::Environment => {
                self.env.ensure(move || inspect::environment(pid));
                self.pairs(ui);
            }
            Tab::Privileges => {
                self.privileges.ensure(move || inspect::privileges(pid));
                self.privileges(ui);
            }
            #[cfg(feature = "lab")]
            Tab::Values => {
                if let Some(a) = self.values.ui(ui, s, pid) {
                    self.hex.show(a);
                    self.tab = Tab::Hex;
                }
            }
            #[cfg(feature = "lab")]
            Tab::Hex => self.hex.ui(ui, s, pid),
        });
        open
    }

    fn filter_box(&mut self, ui: &mut Ui, hint: &str) {
        search(ui, &mut self.filter, hint, 220.0);
        ui.add_space(4.0);
    }

    fn modules(&mut self, ui: &mut Ui, s: &Shared) {
        let pid = self.pid;
        self.modules.ensure(move || inspect::modules(pid));
        ui.horizontal(|ui| {
            self.filter_box(ui, "Filter modules");
            #[cfg(feature = "lab")]
            if ui.button("Load a DLL").on_hover_text("Makes this process load a DLL of your choice").clicked() {
                self.modules.reset();
                s.run("DLL loaded", move || {
                    let Some(p) = crate::sys::dialog::open(&[("DLL", "*.dll")]) else { return Err(String::new()) };
                    crate::lab::memory::load_dll(pid, &p.to_string_lossy())
                });
            }
        });
        let (st, filter, p) = (&mut self.st, &self.filter, pal(ui));
        loaded(ui, &self.modules, |ui, l| {
            let mut rows: Vec<_> = l.iter().filter(|m| matches(filter, &[&m.name, &m.path])).map(|m| (m, sign::check_later(&m.path))).collect();
            let signer = |x: &Option<Arc<sign::Signature>>| x.as_ref().map(|s| s.label()).unwrap_or_default();
            rows.sort_by(|a, b| {
                st.order(match st.sort {
                    1 => cmp_text(&signer(&a.1), &signer(&b.1)),
                    2 => a.0.size.cmp(&b.0.size),
                    3 => a.0.base.cmp(&b.0.base),
                    4 => cmp_text(&a.0.path, &b.0.path),
                    _ => cmp_text(&a.0.name, &b.0.name),
                })
            });
            const C: [Col; 5] = [col("Module", 180.0), col("Signer", 200.0), num("Size", 70.0), num("Base", 130.0), rest("Path")];
            table(
                ui,
                "modules",
                &C,
                &rows,
                st,
                |r| r.0.base,
                |ui, (m, sig), c| match c {
                    0 => text(ui, &m.name),
                    1 => match sig {
                        None => text_in(ui, "checking", p.muted),
                        Some(x) if x.trust == Trust::Valid => text_in(ui, &x.signer, p.muted),
                        Some(x) => text_in(ui, &x.label(), p.warn),
                    },
                    2 => text(ui, &fmt::bytes(m.size as u64)),
                    3 => mono(ui, &format!("{:X}", m.base)),
                    _ => text_in(ui, &m.path, p.muted),
                },
                |ui, (m, _)| {
                    if ui.button("Open file location").clicked() {
                        s.check(crate::sys::reveal(&m.path));
                        ui.close();
                    }
                    copy_item(ui, "Copy path", &m.path);
                    #[cfg(feature = "lab")]
                    if ui.button("Unload module").clicked() {
                        let base = m.base;
                        s.confirm(format!("Unload {}?", m.name), "The process crashes if it still uses the module.", "Unload", move |s| {
                            s.run("Module unloaded", move || crate::lab::memory::unload_dll(pid, base))
                        });
                        ui.close();
                    }
                },
            );
        });
    }

    fn threads(&mut self, ui: &mut Ui) {
        let (st, p) = (&mut self.st, pal(ui));
        loaded(ui, &self.threads, |ui, l| {
            let mut rows: Vec<_> = l.iter().collect();
            rows.sort_by(|a, b| {
                st.order(match st.sort {
                    1 => cmp_text(&a.location, &b.location),
                    2 => a.state.cmp(b.state),
                    3 => a.cpu_seconds.total_cmp(&b.cpu_seconds),
                    4 => a.switches.cmp(&b.switches),
                    5 => a.priority.cmp(&b.priority),
                    6 => a.started.cmp(&b.started),
                    _ => a.tid.cmp(&b.tid),
                })
            });
            const C: [Col; 7] = [
                num("Thread", 60.0),
                col("Start address", 260.0),
                col("State", 150.0),
                num("CPU time", 80.0),
                num("Switches", 80.0),
                num("Priority", 60.0),
                rest("Started"),
            ];
            table(
                ui,
                "threads",
                &C,
                &rows,
                st,
                |t| t.tid as u64,
                |ui, t, c| match c {
                    0 => text(ui, &t.tid.to_string()),
                    1 if t.unbacked => {
                        text_in(ui, &format!("{:X}, outside any module", t.start), p.warn);
                    }
                    1 if t.location.is_empty() => mono(ui, &if t.start == 0 { String::new() } else { format!("{:X}", t.start) }),
                    1 => mono(ui, &t.location),
                    2 => text_in(ui, t.state, p.muted),
                    3 => text(ui, &format!("{:.2} s", t.cpu_seconds)),
                    4 => text(ui, &t.switches.to_string()),
                    5 => text(ui, &t.priority.to_string()),
                    _ => text_in(ui, &crate::sys::local_time(t.started), p.muted),
                },
                |ui, t| copy_item(ui, "Copy start address", &format!("0x{:X}", t.start)),
            );
        });
    }

    fn handles(&mut self, ui: &mut Ui, s: &Shared) {
        self.filter_box(ui, "Filter handles");
        let (st, filter) = (&mut self.st, &self.filter);
        loaded(ui, &self.handles, |ui, l| {
            let mut rows: Vec<_> =
                l.iter().filter(|h| if filter.is_empty() { !h.name.is_empty() } else { matches(filter, &[&h.name, &h.kind]) }).collect();
            rows.sort_by(|a, b| {
                st.order(match st.sort {
                    1 => cmp_text(&a.kind, &b.kind),
                    2 => cmp_text(&a.name, &b.name),
                    _ => a.value.cmp(&b.value),
                })
            });
            handle_table(ui, s, "handles", &rows, st, false);
        });
    }

    fn regions(&mut self, ui: &mut Ui) {
        let (st, p) = (&mut self.st, pal(ui));
        #[cfg(feature = "lab")]
        let jump = std::cell::Cell::new(None);
        loaded(ui, &self.regions, |ui, l| {
            let odd = l.iter().filter(|r| r.suspicious).count();
            if odd > 0 {
                ui.colored_label(
                    p.warn,
                    format!(
                        "{} of private executable memory. Normal for browsers, .NET and Java; a sign of injected code elsewhere.",
                        fmt::count(odd, "region")
                    ),
                );
            }
            let mut rows: Vec<_> = l.iter().collect();
            rows.sort_by(|a, b| {
                st.order(match st.sort {
                    1 => a.size.cmp(&b.size),
                    2 => a.protect.cmp(b.protect),
                    3 => a.kind.cmp(b.kind),
                    4 => cmp_text(&a.detail, &b.detail),
                    _ => a.base.cmp(&b.base),
                })
            });
            const C: [Col; 5] = [num("Address", 130.0), num("Size", 80.0), col("Protection", 130.0), col("Kind", 80.0), rest("File")];
            table(
                ui,
                "regions",
                &C,
                &rows,
                st,
                |r| r.base,
                |ui, r, c| match c {
                    0 => mono(ui, &format!("{:X}", r.base)),
                    1 => text(ui, &fmt::bytes(r.size)),
                    2 if r.suspicious => text_in(ui, r.protect, p.warn),
                    2 => text(ui, r.protect),
                    3 => text_in(ui, r.kind, p.muted),
                    _ => text_in(ui, &r.detail, p.muted),
                },
                |ui, r| {
                    copy_item(ui, "Copy address", &format!("0x{:X}", r.base));
                    #[cfg(feature = "lab")]
                    if ui.button("Show in hex view").clicked() {
                        jump.set(Some(r.base));
                        ui.close();
                    }
                },
            );
        });
        #[cfg(feature = "lab")]
        if let Some(a) = jump.get() {
            self.hex.show(a);
            self.tab = Tab::Hex;
        }
    }

    fn strings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let r = search(ui, &mut self.filter, "Text to find, or empty for all", 240.0);
            let enter = entered(ui, &r);
            muted(ui, "At least");
            ui.add(egui::DragValue::new(&mut self.min_len).range(3..=64).suffix(" characters"));
            if self.strings.busy() {
                if ui.button("Stop").clicked() {
                    self.cancel.store(true, Atomic::Relaxed);
                }
                spinner(ui);
            } else if ui.button("Search memory").clicked() || enter {
                self.cancel = Default::default();
                let (pid, f, n, c) = (self.pid, self.filter.trim().to_owned(), self.min_len, self.cancel.clone());
                self.strings.start(move || inspect::strings(pid, &f, n, &|| c.load(Atomic::Relaxed)));
            }
            if let Some(Ok(l)) = self.strings.get().as_deref() {
                muted(ui, format!("{} found", l.len()));
            }
        });
        ui.add_space(4.0);
        if self.strings.get().is_none() {
            return;
        }
        let (st, p) = (&mut self.st, pal(ui));
        loaded(ui, &self.strings, |ui, l| {
            // Up to 200,000 rows, so they stay in address order and are not sorted per frame.
            const C: [Col; 3] = [num("", 130.0), col("", 60.0), rest("")];
            table(
                ui,
                "strings",
                &C,
                l,
                st,
                |r| r.addr,
                |ui, r, c| match c {
                    0 => mono(ui, &format!("{:X}", r.addr)),
                    1 => text_in(ui, if r.wide { "UTF-16" } else { "ASCII" }, p.muted),
                    _ => mono(ui, &r.text),
                },
                |ui, r| {
                    copy_item(ui, "Copy text", &r.text);
                    copy_item(ui, "Copy address", &format!("0x{:X}", r.addr));
                },
            );
        });
    }

    fn pairs(&mut self, ui: &mut Ui) {
        self.filter_box(ui, "Filter variables");
        let (st, filter, p) = (&mut self.st, &self.filter, pal(ui));
        loaded(ui, &self.env, |ui, l| {
            let mut rows: Vec<_> = l.iter().enumerate().filter(|(_, r)| matches(filter, &[&r.0, &r.1])).collect();
            rows.sort_by(|a, b| st.order(if st.sort == 1 { cmp_text(&a.1.1, &b.1.1) } else { cmp_text(&a.1.0, &b.1.0) }));
            table(
                ui,
                "env",
                &[col("Variable", 220.0), rest("Value")],
                &rows,
                st,
                |r| r.0 as u64,
                |ui, (_, r), c| {
                    if c == 0 { text(ui, &r.0) } else { text_in(ui, &r.1, p.muted) }
                },
                |ui, (_, r)| copy_item(ui, "Copy value", &r.1),
            );
        });
    }

    fn privileges(&mut self, ui: &mut Ui) {
        let (st, p) = (&mut self.st, pal(ui));
        loaded(ui, &self.privileges, |ui, l| {
            let mut rows: Vec<_> = l.iter().enumerate().collect();
            rows.sort_by(|a, b| st.order(if st.sort == 1 { a.1.1.cmp(&b.1.1) } else { a.1.0.cmp(&b.1.0) }));
            table(
                ui,
                "privileges",
                &[col("Privilege", 300.0), rest("State")],
                &rows,
                st,
                |r| r.0 as u64,
                |ui, (_, r), c| {
                    if c == 0 {
                        text(ui, &r.0)
                    } else if r.1 {
                        text(ui, "Enabled")
                    } else {
                        text_in(ui, "Disabled", p.muted)
                    }
                },
                |ui, (_, r)| copy_item(ui, "Copy name", &r.0),
            );
        });
    }
}

fn summary(ui: &mut Ui, x: &crate::collect::process::Process, f: &crate::live::Frame) {
    let p = pal(ui);
    let i = &x.info;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for w in &i.flags {
            ui.horizontal(|ui| {
                ui.label(icon_text(icon::WARNING, 13.0).color(p.warn));
                ui.colored_label(p.warn, *w);
            });
        }
        let sig = if i.path.is_empty() { None } else { sign::check_later(&i.path) };
        let sig = match sig {
            None if i.path.is_empty() => String::new(),
            None => "checking".into(),
            Some(s) => format!("{}{}", s.label(), if s.catalog { " (catalog)" } else { "" }),
        };
        let parent = f.process(x.ppid).map(|q| format!("{} ({})", q.name, q.pid)).unwrap_or_else(|| "has ended".into());
        facts(
            ui,
            "summary",
            &[
                ("Description", i.description.clone()),
                ("Signature", sig),
                ("Path", i.path.clone()),
                ("Command line", i.command_line.clone()),
                ("User", format!("{}{}", i.user, if i.elevated { ", elevated" } else { "" })),
                ("Started", crate::sys::local_time(x.started)),
                ("Parent", parent),
                ("Session", x.session.to_string()),
                ("Memory", format!("{} working set, {} private", fmt::bytes(x.working_set), fmt::bytes(x.private_bytes))),
                ("Objects", format!("{} handles, {} threads", x.handles, x.threads)),
                (
                    "Architecture",
                    if i.path.is_empty() {
                        ""
                    } else if i.wow64 {
                        "32-bit"
                    } else {
                        "64-bit"
                    }
                    .into(),
                ),
            ],
        );
    });
}
