use super::services::hash;
use super::*;
use crate::collect::startup::{self, Entry, Source};
use crate::sys::sign::Trust;

#[derive(Clone, Copy, PartialEq)]
enum Show {
    Apps,
    Tasks,
    Suspicious,
    All,
}

pub struct Startup {
    data: Loader<Vec<Entry>>,
    watch: Watch,
    filter: String,
    show: Show,
    hide_microsoft: bool,
    st: TableState,
}

impl Default for Startup {
    fn default() -> Self {
        Startup {
            data: Default::default(),
            watch: Default::default(),
            filter: String::new(),
            show: Show::Apps,
            hide_microsoft: true,
            st: TableState::new(0, false),
        }
    }
}

fn key(e: &Entry) -> u64 {
    hash(&format!("{}|{}|{}", e.location, e.name, e.command))
}

fn toggle(s: &Shared, e: &Entry) {
    let (e, on) = (e.clone(), !e.enabled);
    s.run(format!("{} {}", e.name, if on { "enabled" } else { "disabled" }), move || startup::set_enabled(&e, on));
}

fn menu(ui: &mut Ui, s: &Shared, e: &Entry) {
    if e.source != Source::Fixed {
        if ui.button(if e.enabled { "Disable" } else { "Enable" }).clicked() {
            toggle(s, e);
            ui.close();
        }
        if let Source::Task { path } = &e.source {
            let path = path.clone();
            if ui.button("Run now").clicked() {
                s.run(format!("{} started", e.name), move || startup::run_task(&path));
                ui.close();
            }
        }
        if ui.button("Delete").clicked() {
            let e = e.clone();
            s.confirm(
                format!("Delete the startup entry {}?", e.name),
                "The entry is removed for good. The program itself stays. Disabling has the same effect and can be undone.",
                "Delete",
                move |s| s.run(format!("{} deleted", e.name), move || startup::delete(&e)),
            );
            ui.close();
        }
        ui.separator();
    }
    if ui.add_enabled(e.signature.trust != Trust::Missing, egui::Button::new("Open file location")).clicked() {
        s.check(crate::sys::reveal(&e.binary));
        ui.close();
    }
    copy_item(ui, "Copy command", &e.command);
}

impl Page for Startup {
    fn id(&self) -> &'static str {
        "startup"
    }
    fn title(&self) -> &'static str {
        "Startup"
    }
    fn icon(&self) -> &'static str {
        icon::POWER
    }
    fn group(&self) -> &'static str {
        "System"
    }
    fn keywords(&self) -> &'static str {
        "autoruns autostart scheduled tasks run key persistence boot"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        tabs(ui, &mut self.show, &[(Show::Apps, "Programs"), (Show::Tasks, "Scheduled tasks"), (Show::Suspicious, "Suspicious"), (Show::All, "All")]);
        search(ui, &mut self.filter, "Filter startup items", 200.0);
        ui.checkbox(&mut self.hide_microsoft, "Hide Microsoft");
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.start(startup::list);
    }

    fn navigate(&mut self, _: &Goto) {
        self.show = Show::Suspicious;
        self.filter.clear();
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.ensure(startup::list);
        if self.watch.changed(s) {
            self.refresh(s);
        }
        let Some(l) = self.data.get() else { return spinner_text(ui, "Reading startup items and checking signatures") };
        let is_task = |e: &Entry| matches!(e.source, Source::Task { .. });
        let mut hidden = 0;
        let mut rows: Vec<_> = l
            .iter()
            .filter(|e| match self.show {
                Show::Apps => !is_task(e),
                Show::Tasks => is_task(e),
                Show::Suspicious => e.risk >= 25,
                Show::All => true,
            })
            .filter(|e| matches(&self.filter, &[&e.name, &e.command, &e.publisher, &e.location]))
            .filter(|e| {
                // Suspicious ones are always shown, whoever signed them.
                let hide = self.hide_microsoft && e.signature.is_microsoft() && e.risk < 25;
                hidden += hide as usize;
                !hide
            })
            .collect();
        if rows.is_empty() {
            let note = if hidden > 0 { format!(" {} hidden.", fmt::count(hidden, "Microsoft item")) } else { String::new() };
            return empty(
                ui,
                &format!("{}{note}", if self.show == Show::Suspicious { "Nothing looks suspicious." } else { "No startup item matches." }),
            );
        }
        let st = &mut self.st;
        rows.sort_by(|a, b| {
            st.order(match st.sort {
                1 => b.enabled.cmp(&a.enabled),
                2 => a.risk.cmp(&b.risk),
                3 => cmp_text(&a.publisher, &b.publisher),
                4 => cmp_text(&a.location, &b.location),
                5 => cmp_text(&a.command, &b.command),
                _ => cmp_text(&a.name, &b.name),
            })
            .then_with(|| cmp_text(&a.name, &b.name))
        });
        const C: [Col; 6] =
            [col("Name", 240.0), col("On", 40.0), num("Risk", 44.0), col("Publisher", 180.0), col("Location", 190.0), rest("Command")];
        let p = pal(ui);
        table(
            ui,
            "startup",
            &C,
            &rows,
            st,
            |e| key(e),
            |ui, e, c| match c {
                0 => {
                    if e.enabled {
                        text(ui, &e.name)
                    } else {
                        text_in(ui, &e.name, p.muted)
                    }
                }
                1 => {
                    let mut on = e.enabled;
                    let b = ui.add_enabled(e.source != Source::Fixed, egui::Checkbox::without_text(&mut on));
                    b.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, format!("Start {}", e.name)));
                    if b.changed() {
                        toggle(s, e);
                    }
                }
                2 if e.risk > 0 => {
                    let c = if e.risk >= 80 {
                        p.bad
                    } else if e.risk >= 50 {
                        p.warn
                    } else {
                        p.muted
                    };
                    ui.label(egui::RichText::new(e.risk.to_string()).color(c)).on_hover_text(e.reasons.join("\n"));
                }
                3 => match e.signature.trust {
                    Trust::Valid => text_in(ui, &e.publisher, p.muted),
                    _ => text_in(ui, &e.signature.label(), p.warn),
                },
                4 => text_in(ui, &e.location, p.muted),
                5 => text(ui, &e.command),
                _ => {}
            },
            |ui, e| menu(ui, s, e),
        );
    }
}
