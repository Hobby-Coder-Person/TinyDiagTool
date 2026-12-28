use super::*;
use crate::sys::token;
use crate::ui::settings::{Look, Settings};

pub struct SettingsPage;

impl Page for SettingsPage {
    fn id(&self) -> &'static str {
        "settings"
    }
    fn title(&self) -> &'static str {
        "Settings"
    }
    fn icon(&self) -> &'static str {
        icon::GEAR
    }
    fn keywords(&self) -> &'static str {
        "theme dark light zoom tray portable about version system"
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        let old = s.settings.borrow().clone();
        let mut n = old.clone();
        let mut portable = Settings::is_portable();
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("settings").num_columns(2).spacing([28.0, 14.0]).show(ui, |ui| {
                muted(ui, "Theme");
                tabs(ui, &mut n.look, &[(Look::System, "Same as Windows"), (Look::Light, "Light"), (Look::Dark, "Dark")]);
                ui.end_row();
                muted(ui, "Text size");
                tabs(ui, &mut n.zoom, &[(0.85, "Small"), (1.0, "Normal"), (1.15, "Large"), (1.35, "Very large")]);
                ui.end_row();
                muted(ui, "Update live data");
                tabs(ui, &mut n.interval_ms, &[(500, "Twice a second"), (1000, "Every second"), (2000, "Every 2 s"), (5000, "Every 5 s"), (0, "Paused")]);
                ui.end_row();
                muted(ui, "Event log period");
                ui.add(egui::DragValue::new(&mut n.event_days).range(1..=365).suffix(" days"));
                ui.end_row();
                muted(ui, "Closing the window");
                ui.checkbox(&mut n.tray, "Keep running in the notification area");
                ui.end_row();
                muted(ui, "Settings file");
                ui.vertical(|ui| {
                    if ui.checkbox(&mut portable, "Keep settings beside the program (for a USB stick)").changed() {
                        s.check(n.set_portable(portable));
                    }
                    if let Some(p) = Settings::path() {
                        muted(ui, p.display().to_string());
                    }
                });
                ui.end_row();
                muted(ui, "Rights");
                ui.vertical(|ui| {
                    let user = token::current_user();
                    let system = crate::ui::is_system();
                    ui.label(format!("{user}{}", if token::is_elevated() { ", elevated" } else { "" }));
                    if ui.add_enabled(token::is_elevated() && !system, egui::Button::new("Restart as SYSTEM")).on_disabled_hover_text(if system { "Already running as SYSTEM" } else { "Restart as administrator first" }).clicked() {
                        s.confirm(
                            "Restart as SYSTEM?",
                            "The SYSTEM account may change protected parts of Windows without a further question. Use it only when administrator rights are not enough.",
                            "Restart",
                            |s| match token::restart_as_system("--page settings") {
                                Ok(()) => s.exit.set(true),
                                Err(e) => s.fail(e),
                            },
                        );
                    }
                });
                ui.end_row();
            });
            ui.add_space(24.0);
            ui.label(bold("About").size(15.0));
            ui.label(format!("TDT - Tiny Diag Tool {}{}", env!("CARGO_PKG_VERSION"), if cfg!(feature = "lab") { "" } else { ", without input macros and memory editing" }));
            muted(ui, "Everything stays on this computer. The program contacts the network only for the tools you start.");
            ui.horizontal(|ui| {
                if ui.button("Project page").clicked() {
                    s.check(crate::sys::shell_open(env!("CARGO_PKG_REPOSITORY"), ""));
                }
            });
            ui.add_space(10.0);
            muted(ui, "Shortcuts: Ctrl+K finds anything, F5 reloads the page, Alt+Left goes back. Right-click a row for its actions.");
        });
        if n != old {
            n.apply(ui.ctx());
            s.live.set_interval(n.interval_ms);
            s.check(n.save());
            *s.settings.borrow_mut() = n;
        }
    }
}
