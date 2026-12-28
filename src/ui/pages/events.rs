use super::*;
use crate::collect::events::{self, Event, Severity};

#[derive(Default)]
struct Data {
    list: Vec<Event>,
    denied: Vec<&'static str>,
    days: u32,
}

pub struct Events {
    data: Loader<Data>,
    days: u32,
    signal: Option<&'static str>,
    filter: String,
    st: TableState,
    message: Loader<String>,
    message_for: Option<u64>,
}

impl Default for Events {
    fn default() -> Self {
        Events {
            data: Default::default(),
            days: 0,
            signal: None,
            filter: String::new(),
            st: TableState::new(0, true),
            message: Default::default(),
            message_for: None,
        }
    }
}

fn key(e: &Event) -> u64 {
    super::services::hash(e.channel) ^ e.record
}

impl Events {
    fn load(&self) {
        let days = self.days;
        self.data.start(move || {
            let (list, denied) = events::scan(days, 500);
            Data { list, denied, days }
        });
    }
}

impl Page for Events {
    fn id(&self) -> &'static str {
        "events"
    }
    fn title(&self) -> &'static str {
        "Event log"
    }
    fn icon(&self) -> &'static str {
        icon::HISTORY
    }
    fn group(&self) -> &'static str {
        "System"
    }
    fn keywords(&self) -> &'static str {
        "event viewer crash blue screen bsod logon error history"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        if self.days == 0 {
            self.days = s.settings.borrow().event_days;
        }
        let mut opts = vec![(1, "1 day"), (7, "7 days"), (30, "30 days"), (90, "90 days")];
        let own = format!("{} days", self.days);
        if !opts.iter().any(|o| o.0 == self.days) {
            opts.push((self.days, &own));
        }
        let mut d = self.days;
        if tabs(ui, &mut d, &opts) {
            self.days = d;
        }
        search(ui, &mut self.filter, "Filter events", 200.0);
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.load();
            }
            if ui.button("Event Viewer").clicked() {
                s.check(crate::sys::shell_open("eventvwr.msc", ""));
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.load();
    }

    fn navigate(&mut self, _: &Goto) {
        self.signal = None;
        self.filter.clear();
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        let _ = s;
        if !self.data.busy() && !self.data.failed() && self.data.get().is_none_or(|d| d.days != self.days) {
            self.load();
        }
        let Some(d) = self.data.get() else { return spinner_text(ui, "Searching the event logs") };
        let p = pal(ui);
        let color = |s: Severity| match s {
            Severity::Critical => p.bad,
            Severity::Warning => p.warn,
            Severity::Info => p.muted,
        };
        egui::Panel::left("signals")
            .default_size(270.0)
            .size_range(200.0..=420.0)
            .resizable(true)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { right: 12, ..Default::default() }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let row = |ui: &mut Ui, name: &str, n: usize, c, sel: bool| {
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 27.0), egui::Sense::click());
                        if sel || resp.hovered() {
                            ui.painter().rect_filled(r, 4.0, if sel { p.select } else { p.panel });
                        }
                        ui.painter().circle_filled(r.left_center() + egui::vec2(12.0, 0.0), 3.5, c);
                        ui.painter().text(
                            r.left_center() + egui::vec2(24.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            name,
                            egui::FontId::proportional(13.5),
                            p.text,
                        );
                        ui.painter().text(
                            r.right_center() - egui::vec2(8.0, 0.0),
                            egui::Align2::RIGHT_CENTER,
                            n.to_string(),
                            egui::FontId::proportional(12.5),
                            p.muted,
                        );
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, format!("{name}, {n}")));
                        resp
                    };
                    if row(ui, "Everything", d.list.len(), p.muted, self.signal.is_none()).clicked() {
                        self.signal = None;
                    }
                    for (sig, n, _) in events::group(&d.list) {
                        if row(ui, sig.title, n, color(sig.severity), self.signal == Some(sig.title)).on_hover_text(sig.meaning).clicked() {
                            self.signal = Some(sig.title);
                        }
                    }
                    if !d.denied.is_empty() {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("Not searched, needs administrator rights: {}", d.denied.join(", ")))
                                    .small()
                                    .color(p.muted),
                            )
                            .wrap(),
                        );
                    }
                });
            });
        let sel = d.list.iter().find(|e| self.st.selected == Some(key(e)));
        if let Some(e) = sel {
            if self.message_for != self.st.selected {
                self.message_for = self.st.selected;
                self.message.reset();
                let e = e.clone();
                self.message.start(move || events::message(&e));
            }
            egui::Panel::bottom("event")
                .default_size(230.0)
                .resizable(true)
                .frame(egui::Frame::new().inner_margin(egui::Margin { top: 10, ..Default::default() }))
                .show(ui, |ui| {
                    fixed(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(bold(e.signal).size(15.0));
                            muted(ui, format!("{}, event {}, {}", e.provider, e.id, crate::sys::local_time(e.time)));
                            right(ui, |ui| {
                                if icon_button(ui, icon::CLOSE, "Close event").clicked() {
                                    self.st.selected = None;
                                }
                            });
                        });
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            ui.add(egui::Label::new(e.meaning).wrap());
                            ui.add_space(6.0);
                            match self.message.get() {
                                None => {
                                    spinner(ui);
                                }
                                Some(m) if m.is_empty() => {
                                    facts(ui, "data", &e.data.iter().map(|(k, v)| (k.as_str(), v.clone())).collect::<Vec<_>>())
                                }
                                Some(m) => {
                                    ui.add(egui::Label::new(egui::RichText::new(m.as_str()).color(p.muted)).wrap());
                                }
                            }
                        });
                    });
                });
        }
        let mut rows: Vec<_> = d
            .list
            .iter()
            .filter(|e| self.signal.is_none_or(|x| x == e.signal))
            .filter(|e| matches(&self.filter, &[e.signal, &e.summary, &e.provider, &e.id.to_string()]))
            .collect();
        if rows.is_empty() {
            return empty(ui, if d.list.is_empty() { "No notable events in this period." } else { "No event matches." });
        }
        let st = &mut self.st;
        rows.sort_by(|a, b| {
            st.order(match st.sort {
                1 => a.severity.cmp(&b.severity).then_with(|| a.signal.cmp(b.signal)),
                2 => cmp_text(&a.summary, &b.summary),
                _ => a.time.cmp(&b.time),
            })
            .then(b.time.cmp(&a.time))
        });
        const C: [Col; 3] = [col("Time", 150.0), col("Event", 200.0), rest("Detail")];
        table(
            ui,
            "events",
            &C,
            &rows,
            st,
            |e| key(e),
            |ui, e, c| match c {
                0 => text_in(ui, &crate::sys::local_time(e.time), p.muted),
                1 => {
                    ui.colored_label(color(e.severity), "\u{25CF}");
                    text(ui, e.signal);
                }
                _ => text(ui, &e.summary),
            },
            |ui, e| {
                copy_item(ui, "Copy detail", &e.summary);
                copy_item(ui, "Copy all data", &e.data.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\r\n"));
            },
        );
    }
}
