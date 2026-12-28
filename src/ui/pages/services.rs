use super::*;
use crate::collect::service::{self, Service, Start, State};

#[derive(Clone, Copy, PartialEq)]
enum Show {
    All,
    Running,
    Stopped,
    Problems,
}

pub struct Services {
    data: Loader<Result<Vec<Service>, String>>,
    watch: Watch,
    filter: String,
    show: Show,
    st: TableState,
}

impl Default for Services {
    fn default() -> Self {
        Services { data: Default::default(), watch: Default::default(), filter: String::new(), show: Show::All, st: TableState::new(0, false) }
    }
}

fn act(ui: &mut Ui, s: &Shared, x: &Service) {
    let running = x.state == State::Running;
    let (name, label) = (x.name.clone(), x.display.clone());
    if ui.add_enabled(x.state == State::Stopped && x.start != Start::Disabled, egui::Button::new("Start")).clicked() {
        let n = name.clone();
        s.run(format!("{label} started"), move || service::start(&n));
        ui.close();
    }
    if ui.add_enabled(running, egui::Button::new("Stop")).clicked() {
        ask(s, &name, &label, "Stop", format!("{label} stopped"), service::stop);
        ui.close();
    }
    if ui.add_enabled(running, egui::Button::new("Restart")).clicked() {
        ask(s, &name, &label, "Restart", format!("{label} restarted"), service::restart);
        ui.close();
    }
    ui.menu_button("Start type", |ui| {
        for t in [Start::Automatic, Start::AutomaticDelayed, Start::Manual, Start::Disabled] {
            if ui.selectable_label(x.start == t, t.label()).clicked() {
                let n = name.clone();
                s.run(format!("{label} set to {}", t.label().to_lowercase()), move || service::set_start(&n, t));
                ui.close();
            }
        }
    });
}

fn ask(s: &Shared, name: &str, label: &str, verb: &'static str, done: String, f: fn(&str) -> Result<(), String>) {
    let n = name.to_owned();
    let deps = service::dependents(name).unwrap_or_default();
    let text = if deps.is_empty() {
        "Programs that use this service lose their connection to it.".to_owned()
    } else {
        format!("These services depend on it and are affected as well: {}.", deps.join(", "))
    };
    s.confirm(format!("{verb} {label}?"), text, verb, move |s| s.run(done, move || f(&n)));
}

impl Page for Services {
    fn id(&self) -> &'static str {
        "services"
    }
    fn title(&self) -> &'static str {
        "Services"
    }
    fn icon(&self) -> &'static str {
        icon::GEAR
    }
    fn group(&self) -> &'static str {
        "System"
    }
    fn keywords(&self) -> &'static str {
        "service start stop restart disable"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        tabs(ui, &mut self.show, &[(Show::All, "All"), (Show::Running, "Running"), (Show::Stopped, "Stopped"), (Show::Problems, "Problems")]);
        search(ui, &mut self.filter, "Filter services", 220.0);
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.start(service::list);
    }

    fn navigate(&mut self, g: &Goto) {
        if let Some(f) = &g.filter {
            self.filter = f.clone();
            self.show = Show::All;
        } else {
            self.show = Show::Problems;
        }
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.ensure(service::list);
        if self.watch.changed(s) {
            self.refresh(s);
        }
        let l = match self.data.get().as_deref() {
            None => return spinner_text(ui, "Reading services"),
            Some(Err(e)) => return empty(ui, e),
            Some(Ok(l)) => l.clone(),
        };
        if let Some(x) = l.iter().find(|x| self.st.selected == Some(hash(&x.name))) {
            egui::Panel::bottom("service")
                .default_size(190.0)
                .resizable(true)
                .frame(egui::Frame::new().inner_margin(egui::Margin { top: 10, ..Default::default() }))
                .show(ui, |ui| {
                    fixed(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(&x.display).size(15.0));
                            ui.add_space(8.0);
                            act(ui, s, x);
                            if x.pid > 0 && ui.button("Show process").clicked() {
                                s.go(Goto { page: "processes", pid: Some(x.pid), ..Default::default() });
                            }
                        });
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            facts(
                                ui,
                                "service",
                                &[
                                    ("Name", x.name.clone()),
                                    ("Description", x.description.clone()),
                                    ("Command", x.command.clone()),
                                    ("Account", x.account.clone()),
                                    ("Depends on", x.depends_on.join(", ")),
                                    (
                                        "Last error",
                                        if x.exit_code == 0 || x.exit_code == 1077 { String::new() } else { crate::sys::win_error(x.exit_code) },
                                    ),
                                    ("Note", x.warnings.join(", ")),
                                ],
                            );
                        });
                    });
                });
        }
        let mut rows: Vec<_> = l
            .iter()
            .filter(|x| match self.show {
                Show::All => true,
                Show::Running => x.state != State::Stopped,
                Show::Stopped => x.state == State::Stopped,
                Show::Problems => x.failed_to_start() || !x.warnings.is_empty(),
            })
            .filter(|x| matches(&self.filter, &[&x.name, &x.display, &x.command, &x.account]))
            .collect();
        if rows.is_empty() {
            return empty(
                ui,
                if self.show == Show::Problems {
                    "Every automatic service is running, and no service is set up in a risky way."
                } else {
                    "No service matches."
                },
            );
        }
        let st = &mut self.st;
        rows.sort_by(|a, b| {
            st.order(match st.sort {
                1 => a.state.cmp(&b.state),
                2 => a.start.cmp(&b.start),
                3 => a.pid.cmp(&b.pid),
                4 => cmp_text(&a.account, &b.account),
                5 => cmp_text(&a.name, &b.name),
                _ => cmp_text(&a.display, &b.display),
            })
            .then_with(|| cmp_text(&a.display, &b.display))
        });
        const C: [Col; 6] =
            [col("Service", 320.0), col("State", 90.0), col("Start type", 150.0), num("PID", 60.0), col("Account", 170.0), rest("Name")];
        let p = pal(ui);
        table(
            ui,
            "services",
            &C,
            &rows,
            st,
            |x| hash(&x.name),
            |ui, x, c| match c {
                0 => {
                    if x.failed_to_start() || !x.warnings.is_empty() {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let why = if x.warnings.is_empty() { crate::sys::win_error(x.exit_code) } else { x.warnings.join(", ") };
                        ui.label(icon_text(icon::WARNING, 12.0).color(p.warn)).on_hover_text(why);
                    }
                    text(ui, &x.display);
                }
                1 if x.state == State::Running => text_in(ui, "Running", p.good),
                1 => text_in(ui, &format!("{:?}", x.state), p.muted),
                2 => text(ui, &format!("{}{}", x.start.label(), if x.trigger { ", trigger" } else { "" })),
                3 if x.pid > 0 => text_in(ui, &x.pid.to_string(), p.muted),
                4 => text_in(ui, &x.account, p.muted),
                5 => text_in(ui, &x.name, p.muted),
                _ => {}
            },
            |ui, x| {
                act(ui, s, x);
                ui.separator();
                if ui.button("Open file location").clicked() {
                    s.check(crate::sys::reveal(&x.binary));
                    ui.close();
                }
                copy_item(ui, "Copy name", &x.name);
                copy_item(ui, "Copy command", &x.command);
            },
        );
    }
}

/// Stable row key for things that are named by text.
pub fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}
