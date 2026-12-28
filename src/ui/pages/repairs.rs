use super::*;
use crate::repair::REPAIRS;

pub struct Repairs;

impl Page for Repairs {
    fn id(&self) -> &'static str {
        "repairs"
    }
    fn title(&self) -> &'static str {
        "Repairs"
    }
    fn icon(&self) -> &'static str {
        icon::REPAIR
    }
    fn group(&self) -> &'static str {
        "Tools"
    }
    fn keywords(&self) -> &'static str {
        "sfc dism chkdsk winsock reset spooler fix cleanup temp"
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        let p = pal(ui);
        let admin = crate::sys::token::is_elevated();
        let running = s.job_running();
        muted(ui, "Each repair runs Microsoft's own tools. The output appears below while it runs.");
        ui.add_space(8.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut group = "";
            for r in REPAIRS {
                if r.group != group {
                    if !group.is_empty() {
                        ui.add_space(10.0);
                    }
                    group = r.group;
                    ui.label(bold(group).size(15.0));
                }
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2((ui.available_width() - 110.0).min(720.0), 40.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(r.title);
                            let what = format!("{}{}", r.what, if r.restart { " Restart the computer afterwards." } else { "" });
                            ui.add(egui::Label::new(egui::RichText::new(what).color(p.muted)).wrap());
                        },
                    );
                    let b = ui
                        .add_enabled((admin || !r.admin) && !running, egui::Button::new("Run").min_size(egui::vec2(64.0, 0.0)))
                        .on_hover_text(r.script);
                    let b = b.on_disabled_hover_text(if running { "Another command is still running" } else { "Needs administrator rights" });
                    b.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::WidgetType::Button, (admin || !r.admin) && !running, format!("Run: {}", r.title))
                    });
                    if b.clicked() {
                        match r.confirm {
                            None => s.start_job(r.run()),
                            Some(c) => s.confirm(format!("{}?", r.title), c, "Run", |s| s.start_job(r.run())),
                        }
                    }
                });
                ui.add_space(2.0);
            }
        });
    }
}
