//! Process list and tree with all per-process actions.

use super::process_detail::Detail;
use super::*;
use crate::collect::inspect;
use crate::collect::process::Process;
use crate::live::Frame;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering as Atomic};

#[derive(Clone, Copy, PartialEq)]
enum View {
    Tree,
    List,
    Handles,
}

pub struct Processes {
    view: View,
    filter: String,
    table: TableState,
    collapsed: HashSet<u32>,
    detail: Option<Detail>,
    find: String,
    found: Loader<Result<Vec<inspect::OpenHandle>, String>>,
    found_table: TableState,
    cancel: Arc<AtomicBool>,
}

impl Default for Processes {
    fn default() -> Self {
        Processes {
            view: View::Tree,
            filter: String::new(),
            table: TableState::new(0, false),
            collapsed: HashSet::new(),
            detail: None,
            find: String::new(),
            found: Loader::default(),
            found_table: TableState::new(0, false),
            cancel: Default::default(),
        }
    }
}

struct Row<'a> {
    p: &'a Process,
    depth: usize,
    children: bool,
    net: f64,
}

const COLS: [Col; 10] = [
    col("Name", 250.0),
    num("PID", 56.0),
    num("CPU", 52.0),
    num("Memory", 76.0),
    num("Disk", 78.0),
    num("Network", 78.0),
    num("Threads", 56.0),
    col("User", 120.0),
    col("Publisher", 150.0),
    rest("Description"),
];

impl Processes {
    fn sort(&self, a: &Row, b: &Row) -> std::cmp::Ordering {
        let (x, y) = (a.p, b.p);
        let o = match self.table.sort {
            1 => x.pid.cmp(&y.pid),
            2 => x.cpu.total_cmp(&y.cpu),
            3 => x.working_set.cmp(&y.working_set),
            4 => (x.read_rate + x.write_rate).total_cmp(&(y.read_rate + y.write_rate)),
            5 => a.net.total_cmp(&b.net),
            6 => x.threads.cmp(&y.threads),
            7 => cmp_text(&x.info.user, &y.info.user),
            8 => cmp_text(&x.info.company, &y.info.company),
            9 => cmp_text(&x.info.description, &y.info.description),
            _ => cmp_text(&x.name, &y.name),
        };
        self.table.order(o).then(x.pid.cmp(&y.pid))
    }

    fn rows<'a>(&self, f: &'a Frame) -> Vec<Row<'a>> {
        let make = |p: &'a Process| Row {
            p,
            depth: 0,
            children: false,
            net: f.process_net.as_ref().and_then(|n| n.get(&p.pid)).map(|(a, b)| a + b).unwrap_or(0.0),
        };
        if self.view == View::List || !self.filter.is_empty() {
            let pid_filter = self.filter.trim();
            let mut v: Vec<_> = f
                .processes
                .iter()
                .filter(|p| {
                    p.pid.to_string() == pid_filter
                        || matches(&self.filter, &[&p.name, &p.info.path, &p.info.user, &p.info.company, &p.info.description, &p.info.command_line])
                })
                .map(make)
                .collect();
            v.sort_by(|a, b| self.sort(a, b));
            return v;
        }
        let known: HashSet<u32> = f.processes.iter().map(|p| p.pid).collect();
        let mut kids: HashMap<u32, Vec<Row>> = HashMap::new();
        for p in &f.processes {
            let parent = if known.contains(&p.ppid) && p.ppid != p.pid { p.ppid } else { 0 };
            kids.entry(parent).or_default().push(make(p));
        }
        for v in kids.values_mut() {
            v.sort_by(|a, b| self.sort(b, a));
        }
        let mut out = Vec::with_capacity(f.processes.len());
        let mut stack = kids.remove(&0).unwrap_or_default();
        while let Some(mut r) = stack.pop() {
            if let Some(mut c) = kids.remove(&r.p.pid) {
                r.children = true;
                if !self.collapsed.contains(&r.p.pid) {
                    c.iter_mut().for_each(|k| k.depth = r.depth + 1);
                    stack.append(&mut c);
                }
            }
            out.push(r);
        }
        out
    }

    fn list(&mut self, ui: &mut Ui, s: &Shared) {
        let f = s.live.frame();
        if f.processes.is_empty() {
            spinner_text(ui, "Reading processes");
            return;
        }
        let rows = self.rows(&f);
        if rows.is_empty() {
            return empty(ui, "No process matches.");
        }
        let toggle = std::cell::Cell::new(None);
        let detail = std::cell::Cell::new(None);
        let (p, collapsed) = (pal(ui), &self.collapsed);
        let tree = self.view == View::Tree && self.filter.is_empty();
        let mut st = self.table.clone();
        let has_net = f.process_net.is_some();
        let ev = table(
            ui,
            "processes",
            &COLS,
            &rows,
            &mut st,
            |r| r.p.pid as u64,
            |ui, r, c| {
                let x = r.p;
                match c {
                    0 => {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if tree {
                            ui.add_space(r.depth as f32 * 14.0);
                            if r.children {
                                let shut = collapsed.contains(&x.pid);
                                let b = ui.add(
                                    egui::Label::new(icon_text(if shut { icon::RIGHT } else { icon::DOWN }, 9.0).color(p.muted))
                                        .sense(egui::Sense::click()),
                                );
                                b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, if shut { "Expand" } else { "Collapse" }));
                                if b.clicked() {
                                    toggle.set(Some(x.pid));
                                }
                            } else {
                                ui.add_space(13.0);
                            }
                        }
                        if !x.info.flags.is_empty() {
                            ui.label(icon_text(icon::WARNING, 12.0).color(p.warn)).on_hover_text(x.info.flags.join("\n"));
                        }
                        if x.suspended {
                            text_in(ui, &format!("{} (suspended)", x.name), p.muted);
                        } else {
                            text(ui, &x.name);
                        }
                    }
                    1 => text_in(ui, &x.pid.to_string(), p.muted),
                    2 if x.cpu >= 0.05 => text(ui, &format!("{:.1}%", x.cpu)),
                    3 => text(ui, &fmt::bytes(x.working_set)),
                    4 => text(ui, &fmt::rate(x.read_rate + x.write_rate)),
                    5 if has_net => text(ui, &fmt::rate(r.net)),
                    6 => text_in(ui, &x.threads.to_string(), p.muted),
                    7 => text_in(ui, x.info.user.rsplit('\\').next().unwrap_or(""), p.muted),
                    8 => text_in(ui, &x.info.company, p.muted),
                    9 => text_in(ui, &x.info.description, p.muted),
                    _ => {}
                }
            },
            |ui, r| {
                if menu(ui, r.p, s) {
                    detail.set(Some(r.p.pid));
                }
            },
        );
        self.table = st;
        if let Some(pid) = toggle.get()
            && !self.collapsed.remove(&pid)
        {
            self.collapsed.insert(pid);
        }
        let open =
            detail.get().or(if ev.double_clicked || (ev.clicked && self.detail.is_some()) { self.table.selected.map(|p| p as u32) } else { None });
        if let Some(pid) = open {
            self.show_detail(pid);
        }
    }

    fn show_detail(&mut self, pid: u32) {
        match &mut self.detail {
            Some(d) => d.set_pid(pid),
            None => self.detail = Some(Detail::new(pid)),
        }
    }

    fn handles(&mut self, ui: &mut Ui, s: &Shared) {
        ui.horizontal(|ui| {
            let r = search(ui, &mut self.find, "Part of a file, folder or registry name", 340.0);
            let go = entered(ui, &r);
            let ready = self.find.trim().len() >= 2;
            if self.found.busy() {
                if ui.button("Stop").clicked() {
                    self.cancel.store(true, Atomic::Relaxed);
                }
                spinner(ui);
            } else if (ui.add_enabled(ready, egui::Button::new("Find")).clicked() || go) && ready {
                let q = self.find.trim().to_owned();
                self.cancel = Default::default();
                let c = self.cancel.clone();
                self.found.start(move || inspect::handles(None, &q, &|| c.load(Atomic::Relaxed)));
            }
            muted(ui, "Finds the programs that keep a file or folder open.");
        });
        ui.add_space(6.0);
        match self.found.get().as_deref() {
            None => {}
            Some(Err(e)) => empty(ui, e),
            Some(Ok(l)) if l.is_empty() => empty(
                ui,
                if crate::sys::token::is_elevated() {
                    "No program has it open."
                } else {
                    "No program of yours has it open. Restart as administrator to search all programs."
                },
            ),
            Some(Ok(l)) => {
                let mut rows: Vec<_> = l.iter().collect();
                let st = &mut self.found_table;
                rows.sort_by(|a, b| {
                    st.order(match st.sort {
                        1 => a.pid.cmp(&b.pid),
                        2 => cmp_text(&a.kind, &b.kind),
                        3 => cmp_text(&a.name, &b.name),
                        _ => cmp_text(&a.process, &b.process),
                    })
                });
                handle_table(ui, s, "found", &rows, st, true);
            }
        }
    }
}

/// Table of handles; also used by the detail pane.
pub fn handle_table(ui: &mut Ui, s: &Shared, id: &str, rows: &[&inspect::OpenHandle], st: &mut TableState, with_process: bool) {
    let p = pal(ui);
    const WITH: [Col; 4] = [col("Process", 180.0), num("PID", 60.0), col("Type", 110.0), rest("Name")];
    const WITHOUT: [Col; 3] = [num("Handle", 60.0), col("Type", 110.0), rest("Name")];
    let cols: &[Col] = if with_process { &WITH } else { &WITHOUT };
    let ev = table(
        ui,
        id,
        cols,
        rows,
        st,
        |h| (h.pid as u64) << 32 | h.value,
        |ui, h, c| match (with_process, c) {
            (true, 0) => text(ui, &h.process),
            (true, 1) => text_in(ui, &h.pid.to_string(), p.muted),
            (false, 0) => mono(ui, &format!("{:X}", h.value)),
            (true, 2) | (false, 1) => text_in(ui, &h.kind, p.muted),
            _ => text(ui, &h.name),
        },
        |ui, h| {
            copy_item(ui, "Copy name", &h.name);
            if ui.button("Show process").clicked() {
                s.go(Goto { page: "processes", pid: Some(h.pid), ..Default::default() });
                ui.close();
            }
            ui.separator();
            if ui.button("Close handle").clicked() {
                let (pid, v, name) = (h.pid, h.value, h.process.clone());
                s.confirm(
                    "Close this handle?",
                    format!("{name} does not expect this. It may lose data or crash. Ending the program normally is safer."),
                    "Close handle",
                    move |s| s.run("Handle closed", move || inspect::close_handle(pid, v)),
                );
                ui.close();
            }
        },
    );
    if ev.double_clicked && with_process {
        s.go(Goto { page: "processes", pid: st.selected.map(|k| (k >> 32) as u32), ..Default::default() });
    }
}

/// Context menu. Returns true for "Details".
fn menu(ui: &mut Ui, x: &Process, s: &Shared) -> bool {
    let pid = x.pid;
    let name = x.name.clone();
    let mut details = false;
    if ui.button("Details").clicked() {
        details = true;
        ui.close();
    }
    ui.separator();
    if ui.button("End process").clicked() {
        s.confirm(format!("End {name}?"), "Unsaved data in this program is lost.", "End process", move |s| {
            s.run(format!("{name} ended"), move || inspect::kill(pid));
            s.live.refresh();
        });
        ui.close();
    }
    let name = x.name.clone();
    if ui.button("End process tree").clicked() {
        s.confirm(format!("End {name} and everything it started?"), "Unsaved data in all of these programs is lost.", "End tree", move |s| {
            s.run(format!("{name} and its child processes ended"), move || inspect::kill_tree(pid).map(|_| ()));
            s.live.refresh();
        });
        ui.close();
    }
    let name = x.name.clone();
    if ui.button(if x.suspended { "Resume" } else { "Suspend" }).clicked() {
        let freeze = !x.suspended;
        s.run(format!("{name} {}", if freeze { "suspended" } else { "resumed" }), move || inspect::suspend(pid, freeze));
        s.live.refresh();
        ui.close();
    }
    ui.menu_button("Priority", |ui| {
        for (label, class) in inspect::PRIORITIES {
            if ui.button(label).clicked() {
                s.run(format!("Priority set to {}", label.to_lowercase()), move || inspect::set_priority(pid, class));
                ui.close();
            }
        }
    });
    ui.menu_button("Processors", |ui| affinity(ui, pid, s));
    ui.menu_button("Create dump", |ui| {
        for (label, full) in [("Small (threads and modules)", false), ("Full memory", true)] {
            if ui.button(label).clicked() {
                let file = format!("{} {pid}.dmp", x.name.trim_end_matches(".exe"));
                s.run("Dump written", move || {
                    let Some(p) = crate::sys::dialog::save(&file, &[("Crash dump", "*.dmp")]) else { return Err(String::new()) };
                    inspect::dump(pid, &p.to_string_lossy(), full).map(|_| ())
                });
                ui.close();
            }
        }
    });
    ui.separator();
    let has_path = !x.info.path.is_empty();
    if ui.add_enabled(has_path, egui::Button::new("Open file location")).clicked() {
        s.check(crate::sys::reveal(&x.info.path));
        ui.close();
    }
    copy_item(ui, "Copy path", &x.info.path);
    copy_item(ui, "Copy command line", &x.info.command_line);
    details
}

fn affinity(ui: &mut Ui, pid: u32, s: &Shared) {
    // Asked on every frame, so that the ticks always show the truth.
    match inspect::affinity(pid) {
        Err(e) => {
            ui.label(e);
        }
        Ok((mask, all)) => {
            egui::Grid::new("cpus").show(ui, |ui| {
                for i in 0..64 {
                    if all & (1 << i) == 0 {
                        continue;
                    }
                    let mut on = mask & (1 << i) != 0;
                    if ui.checkbox(&mut on, format!("CPU {i}")).changed() {
                        let new = mask ^ (1 << i);
                        if new != 0 {
                            s.check(inspect::set_affinity(pid, new));
                        }
                    }
                    if i % 4 == 3 {
                        ui.end_row();
                    }
                }
            });
            if ui.button("Use all").clicked() {
                s.check(inspect::set_affinity(pid, all));
            }
        }
    }
}

impl Page for Processes {
    fn id(&self) -> &'static str {
        "processes"
    }
    fn title(&self) -> &'static str {
        "Processes"
    }
    fn icon(&self) -> &'static str {
        icon::PULSE
    }
    fn group(&self) -> &'static str {
        "System"
    }
    fn keywords(&self) -> &'static str {
        "task manager kill dump handles modules threads memory cpu locked file open file"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        tabs(ui, &mut self.view, &[(View::Tree, "Tree"), (View::List, "List"), (View::Handles, "Who has a file open?")]);
        if self.view == View::Handles {
            return;
        }
        search(ui, &mut self.filter, "Filter by name, PID, path, user", 230.0);
        right(ui, |ui| {
            let f = s.live.frame();
            let paused = s.settings.borrow().interval_ms == 0;
            if ui.available_width() < 270.0 {
                return;
            }
            muted(
                ui,
                format!(
                    "{} processes, {:.0}% CPU, {:.0}% memory{}",
                    f.processes.len(),
                    f.cpu,
                    f.memory.used_percent(),
                    if paused { ", paused" } else { "" }
                ),
            );
        });
    }

    fn refresh(&mut self, s: &Shared) {
        s.live.refresh();
    }

    fn navigate(&mut self, g: &Goto) {
        if let Some(pid) = g.pid {
            self.view = View::Tree;
            self.filter.clear();
            self.collapsed.clear();
            self.table.selected = Some(pid as u64);
            self.table.reveal = true;
            self.show_detail(pid);
        }
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        if self.view == View::Handles {
            self.handles(ui, s);
            return;
        }
        if let Some(d) = &mut self.detail {
            let mut open = true;
            egui::Panel::bottom("detail")
                .default_size(300.0)
                .size_range(160.0..=700.0)
                .resizable(true)
                .frame(egui::Frame::new().inner_margin(egui::Margin { top: 10, ..Default::default() }))
                .show(ui, |ui| {
                    open = fixed(ui, |ui| d.ui(ui, s));
                });
            if !open {
                self.detail = None;
            }
        }
        self.list(ui, s);
    }
}
