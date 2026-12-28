use super::*;
use crate::collect::storage::{self, Disk, Health, Usage, Volume};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq)]
enum View {
    Disks,
    Usage,
}

pub struct Storage {
    view: View,
    data: Loader<(Vec<Volume>, Vec<Disk>)>,
    disk: Option<u32>,
    st: TableState,
    path: PathBuf,
    usage: Loader<Vec<Usage>>,
    cancel: Arc<AtomicBool>,
    usage_st: TableState,
}

impl Default for Storage {
    fn default() -> Self {
        Storage {
            view: View::Disks,
            data: Default::default(),
            disk: None,
            st: TableState::new(0, false),
            path: PathBuf::new(),
            usage: Default::default(),
            cancel: Default::default(),
            usage_st: TableState::new(1, true),
        }
    }
}

fn read() -> (Vec<Volume>, Vec<Disk>) {
    (storage::volumes(), storage::disks())
}

impl Storage {
    /// `fresh` reads the drive again instead of using what is known from a moment ago.
    fn measure(&mut self, p: PathBuf, fresh: bool) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Default::default();
        self.usage.reset();
        self.usage_st.selected = None;
        self.path = p.clone();
        self.view = View::Usage;
        let c = self.cancel.clone();
        self.usage.start(move || storage::usage(&p, fresh, &|| c.load(Ordering::Relaxed)));
    }

    fn disks(&mut self, ui: &mut Ui, s: &Shared) {
        let Some(d) = self.data.get() else { return spinner_text(ui, "Reading disks") };
        let (vols, disks) = &*d;
        let p = pal(ui);
        let f = s.live.frame();
        let mut open = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(bold("Volumes").size(15.0));
            egui::Grid::new("volumes").num_columns(5).spacing([22.0, 8.0]).show(ui, |ui| {
                for v in vols {
                    ui.label(bold(v.root.trim_end_matches('\\')));
                    ui.label(format!(
                        "{}{}",
                        if v.label.is_empty() { v.kind } else { &v.label },
                        if v.file_system.is_empty() { String::new() } else { format!(", {}", v.file_system) }
                    ));
                    bar(ui, v.used_percent(), load_color(p, v.used_percent()), 200.0);
                    ui.label(format!("{} free of {}", fmt::bytes(v.free), fmt::bytes(v.total)));
                    if ui.button("What uses the space?").clicked() {
                        open = Some(PathBuf::from(&v.root));
                    }
                    ui.end_row();
                }
            });
            ui.add_space(16.0);
            ui.label(bold("Disks").size(15.0));
            for x in disks {
                let (c, t) = match x.health {
                    Health::Good => (p.good, "Healthy"),
                    Health::Warning => (p.warn, "Needs attention"),
                    Health::Critical => (p.bad, "Failing"),
                    Health::Unknown => (p.muted, "Health unknown"),
                };
                card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(bold(format!("Disk {}: {}", x.number, x.model)));
                        ui.colored_label(c, t);
                        right(ui, |ui| {
                            if !x.attributes.is_empty() {
                                let shown = self.disk == Some(x.number);
                                if ui.button(if shown { "Hide attributes" } else { "Show attributes" }).clicked() {
                                    self.disk = (!shown).then_some(x.number);
                                }
                            }
                            if let Some(l) = f.disks.iter().find(|l| l.number == x.number) {
                                muted(
                                    ui,
                                    format!("{:.0}% active, read {}/s, write {}/s", l.active, fmt::bytes(l.read as u64), fmt::bytes(l.write as u64)),
                                );
                            }
                        });
                    });
                    for r in &x.reasons {
                        ui.colored_label(c, r);
                    }
                    let kind = match x.ssd {
                        Some(true) => "SSD, ",
                        Some(false) => "Hard disk, ",
                        None => "",
                    };
                    facts(
                        ui,
                        &format!("disk{}", x.number),
                        &[
                            ("Type", format!("{kind}{}, {}", x.bus, fmt::bytes(x.size))),
                            ("Serial number", x.serial.clone()),
                            ("Firmware", x.firmware.clone()),
                            ("Temperature", x.temperature.map(|t| format!("{t} °C")).unwrap_or_default()),
                            ("Power-on time", x.hours.map(|h| format!("{h} hours ({} days)", h / 24)).unwrap_or_default()),
                            ("Endurance used", x.wear.map(|w| format!("{w}%")).unwrap_or_default()),
                            ("Data written", x.written.map(fmt::bytes).unwrap_or_default()),
                            ("Note", x.note.clone()),
                        ],
                    );
                    if self.disk == Some(x.number) {
                        ui.add_space(6.0);
                        self.st.selected = None;
                        ui.allocate_ui(egui::vec2(ui.available_width(), (x.attributes.len() as f32 + 1.5) * ROW), |ui| {
                            attributes(ui, x, &mut self.st)
                        });
                    }
                });
                ui.add_space(4.0);
            }
        });
        if let Some(r) = open {
            self.measure(r, true);
        }
    }

    fn usage(&mut self, ui: &mut Ui, s: &Shared) {
        if self.path.as_os_str().is_empty() {
            let root = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
            self.measure(root.into(), true);
        }
        let mut go = None;
        ui.horizontal(|ui| {
            let up = self.path.parent().map(PathBuf::from);
            if ui.add_enabled(up.is_some(), egui::Button::new("Up")).clicked() {
                go = up;
            }
            ui.label(bold(self.path.display().to_string()));
            if self.usage.busy() {
                spinner(ui);
                muted(ui, "Measuring");
                if ui.button("Stop").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            } else if let Some(l) = self.usage.get() {
                let (b, n) = l.iter().fold((0, 0), |a, u| (a.0 + u.size, a.1 + u.files));
                muted(ui, format!("{} in {}", fmt::bytes(b), fmt::count(n as usize, "file")));
            }
        });
        muted(
            ui,
            if crate::sys::token::is_elevated() {
                "Size on disk. Files with several names (hard links) count once."
            } else {
                "Size on disk. Folders without read permission count as empty. Restart as administrator to measure NTFS drives almost instantly."
            },
        );
        ui.add_space(6.0);
        if let Some(l) = self.usage.get() {
            if l.is_empty() {
                empty(ui, "This folder is empty or cannot be read.");
            } else {
                let total: u64 = l.iter().map(|u| u.size).sum::<u64>().max(1);
                let mut rows: Vec<_> = l.iter().collect();
                let st = &mut self.usage_st;
                let name = |u: &Usage| u.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                rows.sort_by(|a, b| {
                    st.order(match st.sort {
                        0 => cmp_text(&name(a), &name(b)),
                        3 => a.files.cmp(&b.files),
                        _ => a.size.cmp(&b.size),
                    })
                });
                const C: [Col; 4] = [col("Name", 340.0), num("Size", 90.0), col("Share", 220.0), num("Files", 90.0)];
                let p = pal(ui);
                let ev = table(
                    ui,
                    "usage",
                    &C,
                    &rows,
                    st,
                    |u| super::services::hash(&u.path.to_string_lossy()),
                    |ui, u, c| match c {
                        0 => {
                            if u.is_dir {
                                ui.label(icon_text("\u{E8B7}", 13.0).color(p.accent));
                            } else {
                                ui.add_space(21.0);
                            }
                            text(ui, &name(u));
                        }
                        1 => text(ui, &fmt::bytes(u.size)),
                        2 => {
                            let pc = u.size as f32 / total as f32 * 100.0;
                            bar(ui, pc, p.accent, 140.0);
                            text_in(ui, &format!("{pc:.0}%"), p.muted);
                        }
                        _ => text_in(ui, &u.files.to_string(), p.muted),
                    },
                    |ui, u| {
                        if ui.button("Show in Explorer").clicked() {
                            s.check(crate::sys::reveal(&u.path.to_string_lossy()));
                            ui.close();
                        }
                        copy_item(ui, "Copy path", &u.path.to_string_lossy());
                    },
                );
                if ev.double_clicked {
                    go = rows
                        .iter()
                        .find(|u| u.is_dir && st.selected == Some(super::services::hash(&u.path.to_string_lossy())))
                        .map(|u| u.path.clone());
                }
            }
        }
        if let Some(p) = go {
            self.measure(p, false);
        }
    }
}

fn attributes(ui: &mut Ui, d: &Disk, st: &mut TableState) {
    let p = pal(ui);
    const C: [Col; 5] = [num("Id", 36.0), col("Attribute", 260.0), num("Value", 150.0), num("Normalized", 90.0), num("Limit", 60.0)];
    let mut rows: Vec<_> = d.attributes.iter().collect();
    rows.sort_by(|a, b| {
        st.order(match st.sort {
            1 => cmp_text(&a.name, &b.name),
            3 => a.normalized.cmp(&b.normalized),
            4 => a.threshold.cmp(&b.threshold),
            _ => a.id.cmp(&b.id),
        })
    });
    let opt = |v: Option<u8>| v.map(|v| v.to_string()).unwrap_or_default();
    table(
        ui,
        "attributes",
        &C,
        &rows,
        st,
        |a| a.id as u64,
        |ui, a, c| {
            let color = match a.health {
                Health::Critical => p.bad,
                Health::Warning => p.warn,
                _ => p.text,
            };
            match c {
                0 => text_in(ui, &a.id.to_string(), p.muted),
                1 => text_in(ui, &a.name, color),
                2 => text_in(ui, &a.value, color),
                3 => text_in(ui, &opt(a.normalized), p.muted),
                _ => text_in(ui, &opt(a.threshold), p.muted),
            }
        },
        |ui, a| copy_item(ui, "Copy value", &a.value),
    );
}

impl Page for Storage {
    fn id(&self) -> &'static str {
        "storage"
    }
    fn title(&self) -> &'static str {
        "Storage"
    }
    fn icon(&self) -> &'static str {
        icon::DRIVE
    }
    fn group(&self) -> &'static str {
        "Machine"
    }
    fn keywords(&self) -> &'static str {
        "disk smart nvme ssd volume space folder size health"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        tabs(ui, &mut self.view, &[(View::Disks, "Disks and volumes"), (View::Usage, "Space usage")]);
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        match self.view {
            View::Disks => self.data.start(read),
            View::Usage => self.measure(self.path.clone(), true),
        }
    }

    fn navigate(&mut self, _: &Goto) {
        self.view = View::Disks;
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.refresh_every(std::time::Duration::from_secs(60), read);
        match self.view {
            View::Disks => self.disks(ui, s),
            View::Usage => self.usage(ui, s),
        }
    }
}
