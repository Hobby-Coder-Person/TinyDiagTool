use super::*;
use crate::collect::hardware::{self, System};
use crate::live::Series;

#[derive(Default)]
pub struct Hardware {
    data: Loader<System>,
}

impl Page for Hardware {
    fn id(&self) -> &'static str {
        "hardware"
    }
    fn title(&self) -> &'static str {
        "Hardware"
    }
    fn icon(&self) -> &'static str {
        icon::PC
    }
    fn group(&self) -> &'static str {
        "Machine"
    }
    fn keywords(&self) -> &'static str {
        "cpu ram memory gpu graphics display monitor battery bios serial number device mainboard"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
            if ui.button("Device Manager").clicked() {
                s.check(crate::sys::shell_open("devmgmt.msc", ""));
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.start(hardware::system);
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.ensure(hardware::system);
        let Some(y) = self.data.get() else { return spinner_text(ui, "Reading hardware") };
        let f = s.live.frame();
        let p = pal(ui);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            if !y.problem_devices.is_empty() {
                card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(bold("Devices with problems").color(p.warn));
                    for d in &y.problem_devices {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(if d.name.is_empty() { &d.id } else { &d.name });
                            muted(ui, format!("{} (code {})", d.meaning, d.code));
                        });
                    }
                });
            }
            let wide = ui.available_width() > 820.0;
            let half = |ui: &mut Ui, left: &mut dyn FnMut(&mut Ui), right: &mut dyn FnMut(&mut Ui)| {
                if wide {
                    ui.columns(2, |c| {
                        left(&mut c[0]);
                        right(&mut c[1]);
                    });
                } else {
                    left(ui);
                    right(ui);
                }
            };
            let part = |ui: &mut Ui, title: &str, f: &mut dyn FnMut(&mut Ui)| {
                card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(bold(title).size(15.0));
                    f(ui);
                })
            };
            half(
                ui,
                &mut |ui| {
                    part(ui, "Processor", &mut |ui| {
                        facts(
                            ui,
                            "cpu",
                            &[
                                ("Model", y.cpu.clone()),
                                ("Cores", format!("{} cores, {} threads", y.cores, y.threads)),
                                ("Clock", format!("{:.2} GHz now, {:.2} GHz base", f.mhz as f32 / 1000.0, y.base_mhz as f32 / 1000.0)),
                                ("Load", format!("{:.0}%", f.cpu)),
                            ],
                        );
                        cores(ui, &f.cores);
                    })
                },
                &mut |ui| {
                    part(ui, "Memory", &mut |ui| {
                        let m = &f.memory;
                        facts(
                            ui,
                            "ram",
                            &[
                                ("In use", format!("{} of {} ({:.0}%)", fmt::bytes(m.total - m.available), fmt::bytes(m.total), m.used_percent())),
                                ("Committed", format!("{} of {}", fmt::bytes(m.commit), fmt::bytes(m.commit_limit))),
                                ("Cached", fmt::bytes(m.cached)),
                                ("Kernel pools", format!("{} paged, {} non-paged", fmt::bytes(m.paged_pool), fmt::bytes(m.nonpaged_pool))),
                                ("Slots", if y.memory_slots > 0 { format!("{} of {} used", y.memory.len(), y.memory_slots) } else { String::new() }),
                            ],
                        );
                        for x in &y.memory {
                            let speed = if x.speed > 0 { format!(" at {} MT/s", x.speed) } else { String::new() };
                            ui.horizontal_wrapped(|ui| {
                                muted(ui, &x.slot);
                                ui.label(format!("{} {}{speed}", fmt::bytes(x.size), x.kind).trim().replace("  ", " "));
                                muted(ui, format!("{} {}", x.maker, x.part).replace("None", ""));
                            });
                        }
                    })
                },
            );
            half(
                ui,
                &mut |ui| {
                    part(ui, "Graphics", &mut |ui| {
                        for (i, g) in y.gpus.iter().enumerate() {
                            let l = f.gpus.get(&g.luid).copied().unwrap_or_default();
                            facts(
                                ui,
                                &format!("gpu{i}"),
                                &[
                                    ("Model", g.name.clone()),
                                    ("Load", if g.luid.is_empty() { String::new() } else { format!("{:.0}%", l.percent) }),
                                    (
                                        "Memory",
                                        if g.memory > 0 { format!("{} of {}", fmt::bytes(l.memory), fmt::bytes(g.memory)) } else { String::new() },
                                    ),
                                    (
                                        "Driver",
                                        format!(
                                            "{} {}",
                                            g.driver,
                                            if g.driver_date.is_empty() { String::new() } else { format!("from {}", g.driver_date) }
                                        ),
                                    ),
                                ],
                            );
                            ui.add_space(4.0);
                        }
                        if !f.gpus.is_empty() {
                            chart(ui, 50.0, &[Line { name: "Graphics", values: &s.live.history(Series::Gpu), color: p.accent }], Some(100.0), |v| {
                                format!("{v:.0}%")
                            });
                        }
                    })
                },
                &mut |ui| {
                    part(ui, "Displays", &mut |ui| {
                        if y.displays.is_empty() {
                            muted(ui, "No display is connected to this session.");
                        }
                        for (i, d) in y.displays.iter().enumerate() {
                            facts(
                                ui,
                                &format!("display{i}"),
                                &[
                                    (
                                        "Name",
                                        format!("{}{}", if d.name.is_empty() { &d.device } else { &d.name }, if d.primary { " (main)" } else { "" }),
                                    ),
                                    ("Mode", format!("{} x {} at {} Hz", d.width, d.height, d.hz)),
                                    ("Made", d.made.clone()),
                                ],
                            );
                            ui.add_space(4.0);
                        }
                    })
                },
            );
            half(
                ui,
                &mut |ui| {
                    part(ui, "Computer", &mut |ui| {
                        facts(
                            ui,
                            "machine",
                            &[
                                ("Name", y.computer.clone()),
                                ("Domain or workgroup", y.domain.clone()),
                                ("Model", format!("{} {}{}", y.manufacturer, y.model, if y.virtual_machine { " (virtual)" } else { "" })),
                                ("Serial number", y.serial.clone()),
                                ("Mainboard", y.board.clone()),
                                ("Firmware", format!("{}, {}", y.bios, y.bios_date)),
                            ],
                        )
                    })
                },
                &mut |ui| {
                    part(ui, "Windows", &mut |ui| {
                        facts(
                            ui,
                            "os",
                            &[
                                ("Version", y.os.clone()),
                                ("Build", y.build.clone()),
                                ("Installed", crate::sys::local_time(y.installed)),
                                ("Running for", fmt::duration(hardware::uptime_secs())),
                            ],
                        )
                    });
                    if let Some(b) = &y.battery {
                        part(ui, "Battery", &mut |ui| {
                            let state = if b.charging {
                                ", charging"
                            } else if b.on_ac {
                                ", on mains"
                            } else {
                                ", discharging"
                            };
                            facts(
                                ui,
                                "battery",
                                &[
                                    ("Charge", format!("{}%{state}", b.percent)),
                                    ("Time left", b.minutes_left.map(|m| fmt::duration(m as u64 * 60)).unwrap_or_default()),
                                    ("Health", b.health().map(|h| format!("{h}% of the original capacity")).unwrap_or_default()),
                                    (
                                        "Capacity",
                                        if b.design_mwh > 0 {
                                            format!("{:.1} of {:.1} Wh", b.full_mwh as f32 / 1000.0, b.design_mwh as f32 / 1000.0)
                                        } else {
                                            String::new()
                                        },
                                    ),
                                    ("Charge cycles", if b.cycles > 0 { b.cycles.to_string() } else { String::new() }),
                                ],
                            );
                        });
                    }
                },
            );
        });
    }
}

/// One small column per logical processor.
fn cores(ui: &mut Ui, v: &[f32]) {
    let p = pal(ui);
    let w = ((ui.available_width() - 4.0) / v.len().max(1) as f32).clamp(4.0, 26.0);
    let per_row = (ui.available_width() / w) as usize;
    for row in v.chunks(per_row.max(1)) {
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w * row.len() as f32, 40.0), egui::Sense::hover());
        for (i, x) in row.iter().enumerate() {
            let cell = egui::Rect::from_min_size(r.min + egui::vec2(i as f32 * w, 0.0), egui::vec2(w - 2.0, 40.0));
            ui.painter().rect_filled(cell, 2.0, p.raised);
            let mut f = cell;
            f.min.y = cell.bottom() - cell.height() * (x / 100.0).clamp(0.0, 1.0);
            ui.painter().rect_filled(f, 2.0, load_color(p, *x));
        }
        let at = resp.hover_pos().map(|q| ((q.x - r.left()) / w) as usize);
        if let Some(x) = at.and_then(|i| row.get(i)) {
            resp.on_hover_text(format!("CPU {}: {x:.0}%", at.unwrap_or(0)));
        }
    }
}
