//! Runs PowerShell scripts of the user.

use super::*;
use crate::sys::exec::Job;

const EXAMPLES: [(&str, &str); 6] = [
    (
        "Ten largest processes",
        "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 10 Name, Id, @{n='MB';e={[int]($_.WorkingSet64/1MB)}}",
    ),
    ("Installed hotfixes", "Get-HotFix | Sort-Object InstalledOn -Descending"),
    ("Shares on this computer", "Get-SmbShare"),
    ("Applied group policies", "gpresult /r"),
    (
        "Certificates that expire within 60 days",
        "Get-ChildItem Cert:\\LocalMachine\\My | Where-Object NotAfter -lt (Get-Date).AddDays(60) | Select-Object Subject, NotAfter",
    ),
    ("Power requests that prevent sleep", "powercfg /requests"),
];

#[derive(Default)]
pub struct Console {
    script: String,
    history: Vec<String>,
}

impl Console {
    fn run(&mut self, s: &Shared) {
        let t = self.script.trim().to_owned();
        if t.is_empty() || s.job_running() {
            return;
        }
        s.start_job(Job::powershell("PowerShell", &t));
        self.history.retain(|h| *h != t);
        self.history.insert(0, t);
        self.history.truncate(30);
    }
}

impl Page for Console {
    fn id(&self) -> &'static str {
        "powershell"
    }
    fn title(&self) -> &'static str {
        "PowerShell"
    }
    fn icon(&self) -> &'static str {
        icon::TERMINAL
    }
    fn group(&self) -> &'static str {
        "Tools"
    }
    fn keywords(&self) -> &'static str {
        "script command console terminal run"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        ui.menu_button("Examples", |ui| {
            for (n, x) in EXAMPLES {
                if ui.button(n).clicked() {
                    self.script = x.into();
                    ui.close();
                }
            }
        });
        ui.add_enabled_ui(!self.history.is_empty(), |ui| {
            ui.menu_button("History", |ui| {
                for h in self.history.clone() {
                    let first: String = h.lines().next().unwrap_or("").chars().take(70).collect();
                    if ui.button(first).clicked() {
                        self.script = h;
                        ui.close();
                    }
                }
            });
        });
        right(ui, |ui| {
            if ui.button("Open a PowerShell window").clicked() {
                s.check(crate::sys::shell_open("powershell.exe", ""));
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        // Before the editor, which would insert a line break.
        let mut run = ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!self.script.trim().is_empty() && !s.job_running(), |ui| {
                run |= primary(ui, "Run").clicked();
            });
            muted(
                ui,
                if crate::sys::token::is_elevated() {
                    "Ctrl+Enter. Runs with full administrator rights."
                } else {
                    "Ctrl+Enter. Runs with your normal rights."
                },
            );
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let size = ui.available_size();
            let r = ui.add_sized(
                size,
                egui::TextEdit::multiline(&mut self.script).code_editor().hint_text("Type or paste a script").margin(egui::Margin::same(10)),
            );
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Script"));
        });
        // After the editor, so that keys typed in the same frame are included.
        if run {
            self.run(s);
        }
    }
}
