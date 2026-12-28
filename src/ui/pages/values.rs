//! Value search and hex view of the process detail pane.

use super::*;
use crate::collect::inspect;
use crate::lab::memory::{self, Compare, Hit, KINDS, Kind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub struct Values {
    kind: Kind,
    value: String,
    hits: Loader<Result<Vec<Hit>, String>>,
    how: Compare,
    st: TableState,
    new: String,
    cancel: Arc<AtomicBool>,
    now: Loader<Vec<(u64, Vec<u8>)>>,
    pid: u32,
}

impl Default for Values {
    fn default() -> Self {
        Values {
            kind: Kind::I32,
            value: String::new(),
            hits: Default::default(),
            how: Compare::Equal,
            st: TableState::new(0, false),
            new: String::new(),
            cancel: Default::default(),
            now: Default::default(),
            pid: 0,
        }
    }
}

const SHOWN: usize = 1000;

impl Values {
    /// Returns an address to show in the hex view.
    pub fn ui(&mut self, ui: &mut Ui, s: &Shared, pid: u32) -> Option<u64> {
        self.pid = pid;
        let p = pal(ui);
        let hits = self.hits.get();
        let started = matches!(hits.as_deref(), Some(Ok(_)));
        let busy = self.hits.busy();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!started && !busy, |ui| {
                let cur = KINDS.iter().find(|k| k.0 == self.kind).map(|k| k.1).unwrap_or("");
                egui::ComboBox::from_id_salt("kind").selected_text(cur).show_ui(ui, |ui| {
                    for (k, n) in KINDS {
                        ui.selectable_value(&mut self.kind, k, n);
                    }
                });
            });
            if started {
                let names = [
                    (Compare::Equal, "is now"),
                    (Compare::Changed, "has changed"),
                    (Compare::Unchanged, "is unchanged"),
                    (Compare::Greater, "went up"),
                    (Compare::Less, "went down"),
                ];
                let cur = names.iter().find(|n| n.0 == self.how).map(|n| n.1).unwrap_or("");
                egui::ComboBox::from_id_salt("how").selected_text(cur).show_ui(ui, |ui| {
                    for (k, n) in names {
                        ui.selectable_value(&mut self.how, k, n);
                    }
                });
            }
            let mut enter = false;
            if !started || self.how == Compare::Equal {
                let r = search(ui, &mut self.value, "Value to find", 140.0);
                enter = entered(ui, &r);
            }
            if busy {
                if ui.button("Stop").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
                spinner(ui);
            } else if !started {
                if primary(ui, "Search").clicked() || enter {
                    self.cancel = Default::default();
                    let (k, v, c) = (self.kind, self.value.clone(), self.cancel.clone());
                    self.hits.start(move || memory::first_scan(pid, k, &v, &|| c.load(Ordering::Relaxed)));
                }
            } else if let Some(old) = hits.clone() {
                if primary(ui, "Narrow down").clicked() || enter {
                    let (k, h, v) = (self.kind, self.how, self.value.clone());
                    self.hits.start(move || memory::next_scan(pid, k, old.as_ref().as_ref().map(|v| v.as_slice()).unwrap_or(&[]), h, &v));
                }
                if ui.button("New search").clicked() {
                    self.hits.reset();
                    self.how = Compare::Equal;
                }
            }
        });
        ui.add_space(4.0);
        let l = match hits.as_deref() {
            None => {
                if !busy {
                    muted(ui, "Finds a number in the memory of the process. Change it in the program and narrow down until one address is left.");
                }
                return None;
            }
            Some(Err(e)) => {
                ui.colored_label(p.bad, e);
                return None;
            }
            Some(Ok(l)) => l,
        };
        let sel = l.iter().find(|h| self.st.selected == Some(h.addr)).copied();
        let mut jump = None;
        ui.horizontal(|ui| {
            muted(
                ui,
                if l.len() > SHOWN {
                    format!("{} matches, the first {SHOWN} are shown", l.len())
                } else {
                    fmt::count(l.len(), "match").replace("matchs", "matches")
                },
            );
            let Some(h) = sel else { return };
            ui.separator();
            search(ui, &mut self.new, "New value", 120.0);
            let data = self.kind.parse(&self.new);
            if ui.add_enabled(data.is_some(), egui::Button::new("Write")).clicked()
                && let Some(d) = data.clone()
            {
                s.run("Value written", move || memory::write(pid, h.addr, &d));
            }
            if memory::is_frozen(pid, h.addr) {
                if ui.button("Unfreeze").clicked() {
                    memory::unfreeze(pid, h.addr);
                }
            } else if ui.add_enabled(data.is_some(), egui::Button::new("Freeze")).on_hover_text("Writes the new value again and again").clicked()
                && let Some(d) = data
            {
                memory::freeze(pid, h.addr, d);
            }
            if ui.button("Show in hex view").clicked() {
                jump = Some(h.addr);
            }
        });
        let rows = &l[..l.len().min(SHOWN)];
        let (addrs, size): (Vec<u64>, _) = (rows.iter().map(|h| h.addr).collect(), self.kind.size());
        self.now.refresh_every(Duration::from_millis(1000), move || {
            // One open and one read per page instead of one per row.
            let mut out = Vec::with_capacity(addrs.len());
            let (mut page, mut data) = (u64::MAX, Vec::new());
            for a in addrs {
                if a & !0xFFF != page {
                    page = a & !0xFFF;
                    data = inspect::read_memory(pid, page, 0x1000).unwrap_or_default();
                }
                let o = (a - page) as usize;
                out.push((a, data.get(o..o + size).map(<[u8]>::to_vec).unwrap_or_default()));
            }
            out
        });
        let now = self.now.get();
        let kind = self.kind;
        let cur = |a: u64| now.as_ref().and_then(|n| n.binary_search_by_key(&a, |x| x.0).ok().map(|i| kind.show(&n[i].1))).unwrap_or_default();
        table(
            ui,
            "hits",
            &[num("", 140.0), col("", 200.0), col("", 200.0), rest("")],
            rows,
            &mut self.st,
            |h| h.addr,
            |ui, h, c| match c {
                0 => mono(ui, &format!("{:X}", h.addr)),
                1 => text(ui, &cur(h.addr)),
                2 => text_in(ui, &format!("found as {}", kind.show(&h.bytes)), p.muted),
                _ if memory::is_frozen(pid, h.addr) => text_in(ui, "Frozen", p.accent),
                _ => {}
            },
            |ui, h| copy_item(ui, "Copy address", &format!("0x{:X}", h.addr)),
        );
        jump
    }
}

#[derive(Default)]
pub struct Hex {
    input: String,
    base: u64,
    data: Loader<Result<Vec<u8>, String>>,
    edit_at: String,
    edit: String,
}

const LEN: usize = 4096;

fn parse_addr(s: &str) -> Option<u64> {
    u64::from_str_radix(s.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
}

fn parse_bytes(s: &str) -> Option<Vec<u8>> {
    let h: String = s.split_whitespace().collect();
    if h.is_empty() || !h.len().is_multiple_of(2) || !h.is_ascii() {
        return None;
    }
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect()
}

impl Hex {
    pub fn show(&mut self, addr: u64) {
        self.input = format!("{addr:X}");
        self.edit_at = self.input.clone();
        self.base = addr & !0xF;
        self.data.reset();
    }

    pub fn ui(&mut self, ui: &mut Ui, s: &Shared, pid: u32) {
        let p = pal(ui);
        ui.horizontal(|ui| {
            let r = search(ui, &mut self.input, "Address (hex)", 160.0);
            let enter = entered(ui, &r);
            if (ui.button("Go").clicked() || enter)
                && let Some(a) = parse_addr(&self.input)
            {
                self.show(a);
            }
            if ui.button("Back").clicked() {
                self.show(self.base.saturating_sub(LEN as u64));
            }
            if ui.button("Forward").clicked() {
                self.show(self.base.saturating_add(LEN as u64));
            }
            ui.separator();
            search(ui, &mut self.edit, "New bytes, e.g. 90 90", 150.0);
            muted(ui, "at");
            search(ui, &mut self.edit_at, "Address (hex)", 140.0);
            let job = parse_bytes(&self.edit).zip(parse_addr(&self.edit_at));
            if ui.add_enabled(job.is_some(), egui::Button::new("Write")).clicked()
                && let Some((b, a)) = job
            {
                s.confirm(format!("Write {} at {a:X}?", fmt::count(b.len(), "byte")), "Wrong bytes crash the program.", "Write", move |s| {
                    s.run("Bytes written", move || memory::write(pid, a, &b))
                });
            }
        });
        ui.add_space(4.0);
        if self.base == 0 {
            return empty(ui, "Enter an address, or open one from the Memory or Values tab.");
        }
        let base = self.base;
        self.data.refresh_every(Duration::from_secs(1), move || inspect::read_memory(pid, base, LEN));
        let d = self.data.get();
        let b = match d.as_deref() {
            None => return spinner_text(ui, "Reading"),
            Some(Err(e)) => return empty(ui, e),
            Some(Ok(b)) if b.is_empty() => return empty(ui, "There is no readable memory at this address."),
            Some(Ok(b)) => b,
        };
        let h = ui.text_style_height(&egui::TextStyle::Monospace);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, h, b.len().div_ceil(16), |ui, rows| {
            for r in rows {
                let line = &b[r * 16..b.len().min(r * 16 + 16)];
                let mut hex = String::with_capacity(50);
                for (i, x) in line.iter().enumerate() {
                    hex.push_str(&format!("{x:02X} "));
                    if i == 7 {
                        hex.push(' ');
                    }
                }
                let ascii: String = line.iter().map(|c| if (32..127).contains(c) { *c as char } else { '.' }).collect();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("{:016X}", base + r as u64 * 16)).monospace().color(p.muted));
                    ui.label(egui::RichText::new(format!("{hex:<50}")).monospace());
                    ui.label(egui::RichText::new(ascii).monospace());
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(parse_bytes("90 9A ff"), Some(vec![0x90, 0x9A, 0xFF]));
        assert_eq!((parse_bytes("9"), parse_bytes("zz"), parse_bytes(""), parse_bytes("éa")), (None, None, None, None));
        assert_eq!(parse_addr("0x7FF0"), Some(0x7FF0));
    }
}
