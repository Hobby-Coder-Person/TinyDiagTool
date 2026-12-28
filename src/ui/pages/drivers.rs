use super::*;
use crate::collect::driver::{self, Driver};

pub struct Drivers {
    data: Loader<Vec<Driver>>,
    filter: String,
    hide_microsoft: bool,
    st: TableState,
}

impl Default for Drivers {
    fn default() -> Self {
        Drivers { data: Default::default(), filter: String::new(), hide_microsoft: false, st: TableState::new(0, false) }
    }
}

impl Page for Drivers {
    fn id(&self) -> &'static str {
        "drivers"
    }
    fn title(&self) -> &'static str {
        "Drivers"
    }
    fn icon(&self) -> &'static str {
        icon::CHIP
    }
    fn group(&self) -> &'static str {
        "System"
    }
    fn keywords(&self) -> &'static str {
        "kernel driver unsigned signature sys"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        search(ui, &mut self.filter, "Filter drivers", 220.0);
        ui.checkbox(&mut self.hide_microsoft, "Hide Microsoft");
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
            if let Some(l) = self.data.get() {
                let bad = l.iter().filter(|d| d.suspicious()).count();
                let c = if bad > 0 { pal(ui).warn } else { pal(ui).muted };
                ui.colored_label(
                    c,
                    if bad > 0 { format!("{} loaded, {bad} without a valid signature", l.len()) } else { format!("{} loaded, all signed", l.len()) },
                );
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.start(driver::list);
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.ensure(driver::list);
        let Some(l) = self.data.get() else { return spinner_text(ui, "Reading drivers and checking signatures") };
        let mut rows: Vec<_> = l
            .iter()
            .filter(|d| !self.hide_microsoft || !d.signature.is_microsoft())
            .filter(|d| matches(&self.filter, &[&d.name, &d.path, &d.signature.signer, &d.company, &d.description]))
            .collect();
        if rows.is_empty() {
            return empty(
                ui,
                if l.is_empty() { "Windows does not list the loaded drivers. Restart as administrator." } else { "No driver matches." },
            );
        }
        let st = &mut self.st;
        // Suspicious drivers come first in any order.
        rows.sort_by(|a, b| {
            b.suspicious().cmp(&a.suspicious()).then_with(|| {
                st.order(match st.sort {
                    1 => cmp_text(&a.signature.label(), &b.signature.label()),
                    2 => cmp_text(&a.description, &b.description),
                    3 => cmp_text(&a.version, &b.version),
                    4 => a.size.cmp(&b.size),
                    5 => cmp_text(&a.path, &b.path),
                    _ => cmp_text(&a.name, &b.name),
                })
            })
        });
        const C: [Col; 6] =
            [col("Driver", 180.0), col("Signer", 220.0), col("Description", 260.0), col("Version", 150.0), num("Size", 70.0), rest("Path")];
        let p = pal(ui);
        table(
            ui,
            "drivers",
            &C,
            &rows,
            st,
            |d| super::services::hash(&d.name) ^ d.base,
            |ui, d, c| match c {
                0 => text(ui, &d.name),
                1 if d.suspicious() => text_in(ui, &d.signature.label(), p.warn),
                1 if d.is_dump_copy() => {
                    ui.colored_label(p.muted, "Crash dump copy")
                        .on_hover_text("Windows keeps a renamed copy of the disk driver in memory for writing crash dumps. It has no file.");
                }
                1 => text_in(ui, &d.signature.label(), p.muted),
                2 => text(ui, &d.description),
                3 => text_in(ui, &d.version, p.muted),
                4 => text_in(ui, &fmt::bytes(d.size as u64), p.muted),
                _ => text_in(ui, &d.path, p.muted),
            },
            |ui, d| {
                if ui.button("Open file location").clicked() {
                    s.check(crate::sys::reveal(&d.path));
                    ui.close();
                }
                copy_item(ui, "Copy path", &d.path);
            },
        );
    }
}
