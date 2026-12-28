use super::services::hash;
use super::*;
use crate::collect::software::{self, Available, Program, Update};

#[derive(Clone, Copy, PartialEq)]
enum View {
    Programs,
    History,
    Available,
}

pub struct Software {
    view: View,
    filter: String,
    programs: Loader<Vec<Program>>,
    st: TableState,
    history: Loader<Result<Vec<Update>, String>>,
    history_st: TableState,
    available: Loader<Result<Vec<Available>, String>>,
    available_st: TableState,
    restart: Loader<Vec<&'static str>>,
    watch: Watch,
}

impl Default for Software {
    fn default() -> Self {
        Software {
            view: View::Programs,
            filter: String::new(),
            programs: Default::default(),
            st: TableState::new(0, false),
            history: Default::default(),
            history_st: TableState::new(0, true),
            available: Default::default(),
            available_st: TableState::new(0, false),
            restart: Default::default(),
            watch: Default::default(),
        }
    }
}

impl Page for Software {
    fn id(&self) -> &'static str {
        "software"
    }
    fn title(&self) -> &'static str {
        "Software"
    }
    fn icon(&self) -> &'static str {
        icon::APPS
    }
    fn group(&self) -> &'static str {
        "Machine"
    }
    fn keywords(&self) -> &'static str {
        "installed programs uninstall windows update patches hotfix kb restart pending"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        tabs(ui, &mut self.view, &[(View::Programs, "Programs"), (View::History, "Update history"), (View::Available, "Missing updates")]);
        search(ui, &mut self.filter, "Filter", 200.0);
        right(ui, |ui| {
            let busy = match self.view {
                View::Programs => self.programs.busy(),
                View::History => self.history.busy(),
                View::Available => self.available.busy(),
            };
            if reload(ui, busy) {
                self.refresh(s);
            }
            if ui.button("Windows Update").clicked() {
                s.check(crate::sys::shell_open("ms-settings:windowsupdate", ""));
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.restart.start(software::pending_restart);
        match self.view {
            View::Programs => self.programs.start(software::programs),
            View::History => self.history.start(|| software::update_history(300)),
            View::Available => self.available.start(software::available_updates),
        }
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        let p = pal(ui);
        self.restart.ensure(software::pending_restart);
        if let Some(r) = self.restart.get().filter(|r| !r.is_empty()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(icon_text(icon::WARNING, 14.0).color(p.warn));
                ui.label(format!("A restart is pending: {}.", r.join(", ")));
            });
            ui.add_space(4.0);
        }
        match self.view {
            View::Programs => {
                self.programs.ensure(software::programs);
                if self.watch.changed(s) {
                    self.programs.start(software::programs);
                }
                let Some(l) = self.programs.get() else { return spinner_text(ui, "Reading programs") };
                let mut rows: Vec<_> = l.iter().filter(|x| matches(&self.filter, &[&x.name, &x.publisher, &x.version])).collect();
                if rows.is_empty() {
                    return empty(ui, "No program matches.");
                }
                let st = &mut self.st;
                rows.sort_by(|a, b| {
                    st.order(match st.sort {
                        1 => cmp_text(&a.version, &b.version),
                        2 => cmp_text(&a.publisher, &b.publisher),
                        3 => a.installed.cmp(&b.installed),
                        4 => a.size.cmp(&b.size),
                        5 => a.scope.cmp(b.scope),
                        _ => cmp_text(&a.name, &b.name),
                    })
                });
                const C: [Col; 6] =
                    [col("Name", 340.0), col("Version", 140.0), col("Publisher", 220.0), col("Installed", 90.0), num("Size", 80.0), rest("Scope")];
                table(
                    ui,
                    "programs",
                    &C,
                    &rows,
                    st,
                    |x| hash(&format!("{}{}{}", x.name, x.version, x.scope)),
                    |ui, x, c| match c {
                        0 => text(ui, &x.name),
                        1 => text(ui, &x.version),
                        2 => text_in(ui, &x.publisher, p.muted),
                        3 => text_in(ui, &x.installed, p.muted),
                        4 if x.size > 0 => text_in(ui, &fmt::bytes(x.size), p.muted),
                        5 => text_in(ui, x.scope, p.muted),
                        _ => {}
                    },
                    |ui, x| {
                        if ui.add_enabled(!x.uninstall.is_empty(), egui::Button::new("Uninstall")).clicked() {
                            let x = Program::clone(x);
                            s.confirm(format!("Uninstall {}?", x.name), "This opens the uninstaller of the program.", "Uninstall", move |s| {
                                s.run(format!("{}: uninstaller closed", x.name), move || software::uninstall(&x))
                            });
                            ui.close();
                        }
                        if ui.add_enabled(!x.location.is_empty(), egui::Button::new("Open folder")).clicked() {
                            s.check(crate::sys::shell_open(&x.location, ""));
                            ui.close();
                        }
                        copy_item(ui, "Copy name and version", &format!("{} {}", x.name, x.version));
                    },
                );
            }
            View::History => {
                self.history.ensure(|| software::update_history(300));
                let d = self.history.get();
                let l = match d.as_deref() {
                    None => return spinner_text(ui, "Reading the update history"),
                    Some(Err(e)) => return empty(ui, e),
                    Some(Ok(l)) => l,
                };
                let mut rows: Vec<_> = l.iter().enumerate().filter(|x| matches(&self.filter, &[&x.1.title, x.1.result])).collect();
                if rows.is_empty() {
                    return empty(ui, "No update was installed yet.");
                }
                let st = &mut self.history_st;
                rows.sort_by(|a, b| {
                    st.order(match st.sort {
                        1 => a.1.result.cmp(b.1.result),
                        2 => cmp_text(&a.1.title, &b.1.title),
                        _ => a.1.when.cmp(&b.1.when),
                    })
                });
                table(
                    ui,
                    "history",
                    &[col("Time", 150.0), col("Result", 170.0), rest("Update")],
                    &rows,
                    st,
                    |x| x.0 as u64,
                    |ui, (_, x), c| match c {
                        0 => text_in(ui, &crate::sys::local_time(x.when), p.muted),
                        1 if x.failed => text_in(ui, &format!("{} (0x{:08X})", x.result, x.code), p.bad),
                        1 => text_in(ui, x.result, p.muted),
                        _ => text(ui, &x.title),
                    },
                    |ui, (_, x)| {
                        copy_item(ui, "Copy title", &x.title);
                        copy_item(ui, "Copy error code", &if x.failed { format!("0x{:08X}", x.code) } else { String::new() });
                    },
                );
            }
            View::Available => {
                let d = self.available.get();
                let l = match d.as_deref() {
                    None if self.available.busy() => return spinner_text(ui, "Asking Windows Update. This can take some minutes."),
                    None => {
                        ui.add_space(30.0);
                        ui.vertical_centered(|ui| {
                            muted(ui, "Asks Windows Update, or your WSUS server, which updates this computer lacks. Nothing is installed.");
                            ui.add_space(8.0);
                            if primary(ui, "Search for missing updates").clicked() {
                                self.available.start(software::available_updates);
                            }
                        });
                        return;
                    }
                    Some(Err(e)) => return empty(ui, e),
                    Some(Ok(l)) if l.is_empty() => return empty(ui, "This computer is up to date."),
                    Some(Ok(l)) => l,
                };
                let mut rows: Vec<_> = l.iter().filter(|x| matches(&self.filter, &[&x.title, &x.kb])).collect();
                let st = &mut self.available_st;
                rows.sort_by(|a, b| {
                    st.order(match st.sort {
                        1 => a.kb.cmp(&b.kb),
                        2 => a.severity.cmp(&b.severity),
                        3 => a.size.cmp(&b.size),
                        _ => cmp_text(&a.title, &b.title),
                    })
                });
                table(
                    ui,
                    "available",
                    &[col("Update", 560.0), col("KB", 100.0), col("Severity", 90.0), num("Size", 80.0), rest("")],
                    &rows,
                    st,
                    |x| hash(&x.title),
                    |ui, x, c| match c {
                        0 => text(ui, &x.title),
                        1 => text_in(ui, &x.kb, p.muted),
                        2 => text_in(ui, &x.severity, if x.severity == "Critical" { p.bad } else { p.muted }),
                        3 => text_in(ui, &fmt::bytes(x.size), p.muted),
                        _ => text_in(ui, if x.downloaded { "Downloaded" } else { "" }, p.muted),
                    },
                    |ui, x| copy_item(ui, "Copy title", &x.title),
                );
            }
        }
    }
}
