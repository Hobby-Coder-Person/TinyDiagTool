//! Start page: what is wrong, and how busy the machine is.

use super::*;
use crate::live::Series;
use crate::report::{self, Level, Snapshot};
use std::sync::Mutex;

#[derive(Default)]
pub struct Overview {
    snap: Loader<Snapshot>,
    progress: Arc<Mutex<Vec<String>>>,
}

impl Overview {
    fn scan(&self, s: &Shared) {
        let days = s.settings.borrow().event_days;
        let p = self.progress.clone();
        p.lock().unwrap().clear();
        self.snap.start(move || {
            report::collect(days, &|part| {
                p.lock().unwrap().push(part.to_owned());
                crate::sys::task::wake();
            })
        });
    }

    fn export(&self, s: &Shared, html: bool) {
        let Some(snap) = self.snap.get() else { return };
        s.run("Report saved", move || {
            let day = &snap.generated_local[..10];
            let ext = if html { "html" } else { "json" };
            let name = format!("{} {day}.{ext}", snap.system.computer);
            let kind = if html { ("Web page", "*.html") } else { ("JSON data", "*.json") };
            let Some(p) = crate::sys::dialog::save(&name, &[kind]) else { return Err(String::new()) };
            std::fs::write(&p, if html { report::html(&snap) } else { report::json(&snap) }).map_err(|e| e.to_string())
        });
    }
}

impl Page for Overview {
    fn id(&self) -> &'static str {
        "overview"
    }
    fn title(&self) -> &'static str {
        "Overview"
    }
    fn icon(&self) -> &'static str {
        icon::HOME
    }
    fn keywords(&self) -> &'static str {
        "report export health findings cpu memory dashboard"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        right(ui, |ui| {
            if ui.add_enabled(!self.snap.busy(), egui::Button::new("Check again")).clicked() {
                self.scan(s);
            }
            ui.add_enabled_ui(self.snap.get().is_some(), |ui| {
                ui.menu_button("Export report", |ui| {
                    if ui.button("Web page (HTML)").clicked() {
                        self.export(s, true);
                        ui.close();
                    }
                    if ui.button("Data (JSON)").clicked() {
                        self.export(s, false);
                        ui.close();
                    }
                    if ui.button("Copy findings as text").clicked()
                        && let Some(x) = self.snap.get()
                    {
                        let t: Vec<_> = x.findings.iter().map(|f| format!("[{:?}] {}\r\n    {}", f.level, f.title, f.detail)).collect();
                        ui.ctx().copy_text(format!("{}, {}\r\n\r\n{}", x.system.computer, x.generated_local, t.join("\r\n")));
                        s.ok("Findings copied");
                        ui.close();
                    }
                });
            });
        });
    }

    fn refresh(&mut self, s: &Shared) {
        self.scan(s);
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        if self.snap.get().is_none() && !self.snap.busy() && !self.snap.failed() {
            self.scan(s);
        }
        egui::Panel::right("side")
            .exact_size((ui.available_width() * 0.36).clamp(270.0, 430.0))
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 18, ..Default::default() }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.load(ui, s));
            });
        self.findings(ui, s);
    }
}

impl Overview {
    fn findings(&self, ui: &mut Ui, s: &Shared) {
        let p = pal(ui);
        let Some(x) = self.snap.get() else {
            if self.snap.failed() {
                empty(ui, "The check failed. Press F5 to try again.");
                return;
            }
            let done = self.progress.lock().unwrap().len();
            spinner_text(ui, &format!("Checking this computer, {done} of 13 areas done"));
            return;
        };
        let n = |l| x.findings.iter().filter(|f| f.level == l).count();
        let (bad, warn) = (n(Level::Critical), n(Level::Warning));
        ui.horizontal(|ui| {
            let (i, c, t) = match (bad, warn) {
                (0, 0) => (icon::CHECK, p.good, "No problems found".to_owned()),
                (0, w) => (icon::WARNING, p.warn, fmt::count(w, "warning")),
                (b, 0) => (icon::ERROR, p.bad, fmt::count(b, "critical finding")),
                (b, w) => (icon::ERROR, p.bad, format!("{}, {}", fmt::count(b, "critical finding"), fmt::count(w, "warning"))),
            };
            ui.label(icon_text(i, 20.0).color(c));
            ui.label(bold(t).size(16.0));
            if self.snap.busy() {
                spinner(ui);
            } else {
                muted(ui, format!("checked at {}", x.generated_local.get(11..16).unwrap_or("")));
            }
        });
        if !x.elevated {
            muted(ui, "Disk health, the security log and some services can only be checked as administrator.");
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for f in &x.findings {
                let (i, c) = match f.level {
                    Level::Critical => (icon::ERROR, p.bad),
                    Level::Warning => (icon::WARNING, p.warn),
                    Level::Info => (icon::INFO, p.muted),
                };
                let r = ui
                    .scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
                        let hover = ui.response().hovered();
                        egui::Frame::new()
                            .fill(if hover { p.panel } else { p.bg })
                            .corner_radius(5.0)
                            .inner_margin(egui::Margin::symmetric(8, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.style_mut().interaction.selectable_labels = false;
                                ui.horizontal_top(|ui| {
                                    ui.label(icon_text(i, 15.0).color(c));
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.add(egui::Label::new(bold(&f.title)).wrap());
                                        if !f.detail.is_empty() {
                                            ui.add(egui::Label::new(egui::RichText::new(&f.detail).color(p.muted)).wrap());
                                        }
                                    });
                                });
                            });
                    })
                    .response;
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &f.title));
                if r.clicked() {
                    s.open_page(f.page);
                }
            }
        });
    }

    fn load(&self, ui: &mut Ui, s: &Shared) {
        let p = pal(ui);
        let f = s.live.frame();
        let h = |x| s.live.history(x);
        let block = |ui: &mut Ui, name: &str, value: String, page: &'static str, draw: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Label::new(bold(name)).sense(egui::Sense::click()).selectable(false))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    s.open_page(page);
                }
                right(ui, |ui| muted(ui, value));
            });
            draw(ui);
            ui.add_space(12.0);
        };
        let ghz = if f.mhz > 0 { format!(" at {:.1} GHz", f.mhz as f32 / 1000.0) } else { String::new() };
        block(ui, "Processor", format!("{:.0}%{ghz}", f.cpu), "processes", &mut |ui| {
            chart(ui, 62.0, &[Line { name: "Processor", values: &h(Series::Cpu), color: p.accent }], Some(100.0), |v| format!("{v:.0}%"))
        });
        let m = &f.memory;
        block(ui, "Memory", format!("{} of {}", fmt::bytes(m.total - m.available), fmt::bytes(m.total)), "processes", &mut |ui| {
            chart(ui, 62.0, &[Line { name: "Memory", values: &h(Series::Memory), color: p.accent }], Some(100.0), |v| format!("{v:.0}%"))
        });
        let (r, w) = f.disk_rate();
        let rate = |v: f64| if v < 1.0 { "0 B/s".to_owned() } else { fmt::rate(v) };
        block(ui, "Disk", format!("read {}, write {}", rate(r), rate(w)), "storage", &mut |ui| {
            let (a, b) = (h(Series::DiskRead), h(Series::DiskWrite));
            chart(ui, 62.0, &[Line { name: "Read", values: &a, color: p.blue }, Line { name: "Write", values: &b, color: p.orange }], None, |v| {
                rate(v as f64)
            })
        });
        block(ui, "Network", format!("in {}, out {}", rate(f.net_total.rx), rate(f.net_total.tx)), "network", &mut |ui| {
            let (a, b) = (h(Series::NetRx), h(Series::NetTx));
            chart(ui, 62.0, &[Line { name: "In", values: &a, color: p.blue }, Line { name: "Out", values: &b, color: p.orange }], None, |v| {
                rate(v as f64)
            })
        });
        if !f.gpus.is_empty() {
            block(ui, "Graphics", format!("{:.0}%", f.gpu()), "hardware", &mut |ui| {
                chart(ui, 62.0, &[Line { name: "Graphics", values: &h(Series::Gpu), color: p.accent }], Some(100.0), |v| format!("{v:.0}%"))
            });
        }
        if let Some(x) = self.snap.get() {
            let y = &x.system;
            facts(
                ui,
                "machine",
                &[
                    ("Computer", y.computer.clone()),
                    ("Windows", format!("{}, build {}", y.os, y.build)),
                    ("Model", format!("{} {}", y.manufacturer, y.model)),
                    ("Processor", y.cpu.clone()),
                    ("Running for", fmt::duration(crate::collect::hardware::uptime_secs())),
                ],
            );
        }
    }
}
