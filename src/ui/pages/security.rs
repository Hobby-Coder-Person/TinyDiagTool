use super::*;
use crate::collect::security::{self, Check, Status};

#[derive(Default)]
pub struct Security {
    data: Loader<Vec<Check>>,
    watch: Watch,
}

impl Page for Security {
    fn id(&self) -> &'static str {
        "security"
    }
    fn title(&self) -> &'static str {
        "Security"
    }
    fn icon(&self) -> &'static str {
        icon::SHIELD
    }
    fn group(&self) -> &'static str {
        "Machine"
    }
    fn keywords(&self) -> &'static str {
        "defender firewall bitlocker uac secure boot tpm smb rdp hardening antivirus audit"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        if let Some(l) = self.data.get() {
            let n = security::score(&l);
            let p = pal(ui);
            ui.colored_label(
                if n >= 85 {
                    p.good
                } else if n >= 60 {
                    p.warn
                } else {
                    p.bad
                },
                format!("{n} of 100 points"),
            );
        }
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
            if ui.button("Windows Security").clicked() {
                s.check(crate::sys::shell_open("windowsdefender:", ""));
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.start(security::checks);
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.ensure(security::checks);
        if self.watch.changed(s) {
            self.refresh(s);
        }
        let Some(l) = self.data.get() else { return spinner_text(ui, "Checking security settings") };
        let p = pal(ui);
        let mut areas: Vec<&str> = Vec::new();
        for c in l.iter() {
            if !areas.contains(&c.area) {
                areas.push(c.area);
            }
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for a in areas {
                ui.label(bold(a).size(15.0));
                ui.add_space(2.0);
                egui::Grid::new(a).num_columns(3).spacing([14.0, 8.0]).min_col_width(18.0).show(ui, |ui| {
                    for c in l.iter().filter(|c| c.area == a) {
                        let (i, col, word) = match c.status {
                            Status::Bad => (icon::ERROR, p.bad, "Problem"),
                            Status::Warn => (icon::WARNING, p.warn, "Warning"),
                            Status::Unknown => (icon::INFO, p.muted, "Not known"),
                            Status::Info => (icon::INFO, p.muted, "Note"),
                            Status::Good => (icon::CHECK, p.good, "Good"),
                        };
                        ui.label(icon_text(i, 14.0).color(col)).widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, word));
                        ui.allocate_ui_with_layout(egui::vec2(210.0, 18.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                            ui.set_min_width(210.0);
                            ui.label(c.name);
                        });
                        if !c.advice.is_empty() && matches!(c.status, Status::Bad | Status::Warn | Status::Unknown) {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add(egui::Label::new(&c.detail).wrap());
                                ui.add(egui::Label::new(egui::RichText::new(c.advice).color(p.muted)).wrap());
                            });
                        } else {
                            ui.add(egui::Label::new(&c.detail).wrap());
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(16.0);
            }
        });
    }
}
