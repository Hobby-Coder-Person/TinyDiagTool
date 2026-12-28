//! Ctrl+K: jump to pages, processes, services, startup items and repairs.

use super::pages::Page;
use super::theme::{icon, pal};
use super::widgets::*;
use super::{Goto, Shared};
use crate::collect::service::{self, Service};
use crate::sys::task::Loader;
use egui::{Key, Modifiers, Ui};

#[derive(Default)]
pub struct CommandPalette {
    shown: bool,
    fresh: bool,
    text: String,
    pick: usize,
    services: Loader<Vec<Service>>,
}

struct Hit {
    icon: &'static str,
    name: String,
    kind: &'static str,
    to: Goto,
}

/// Lower is better; `None` does not match.
fn rank(name: &str, q: &str) -> Option<usize> {
    let n = name.to_lowercase();
    let i = n.find(q)?;
    let word_start = i == 0 || !n[..i].chars().next_back().is_some_and(char::is_alphanumeric);
    Some(i.min(50) + if word_start { 0 } else { 100 })
}

impl CommandPalette {
    pub fn open(&mut self) {
        self.shown = true;
        self.fresh = true;
        self.text.clear();
        self.pick = 0;
        self.services.start(|| service::list().unwrap_or_default());
    }

    fn hits(&self, pages: &[Box<dyn Page>], s: &Shared) -> Vec<Hit> {
        let q = self.text.trim().to_lowercase();
        let mut v: Vec<(usize, Hit)> = Vec::new();
        for p in pages {
            // Extra words let "ping" or "bitlocker" find the right page.
            let hit = if q.is_empty() { Some(0) } else { rank(p.title(), &q).or_else(|| p.keywords().contains(&q).then_some(60)) };
            if let Some(r) = hit {
                v.push((r, Hit { icon: p.icon(), name: p.title().into(), kind: "Page", to: Goto { page: p.id(), ..Default::default() } }));
            }
        }
        if !q.is_empty() {
            for r in crate::repair::REPAIRS {
                if let Some(n) = rank(r.title, &q) {
                    v.push((
                        n + 10,
                        Hit { icon: icon::REPAIR, name: r.title.into(), kind: "Repair", to: Goto { page: "repairs", ..Default::default() } },
                    ));
                }
            }
            for p in &s.live.frame().processes {
                let n = rank(&p.name, &q).or_else(|| (p.pid.to_string() == q).then_some(0));
                if let Some(n) = n {
                    let to = Goto { page: "processes", pid: Some(p.pid), ..Default::default() };
                    v.push((n + 20, Hit { icon: icon::PULSE, name: format!("{} ({})", p.name, p.pid), kind: "Process", to }));
                }
            }
            for x in self.services.get().iter().flat_map(|l| l.iter()) {
                if let Some(n) = rank(&x.display, &q).or_else(|| rank(&x.name, &q)) {
                    let to = Goto { page: "services", filter: Some(x.name.clone()), ..Default::default() };
                    v.push((n + 30, Hit { icon: icon::GEAR, name: x.display.clone(), kind: "Service", to }));
                }
            }
        }
        v.sort_by_key(|h| h.0);
        v.truncate(60);
        v.into_iter().map(|h| h.1).collect()
    }

    pub fn ui(&mut self, ui: &mut Ui, pages: &[Box<dyn Page>], s: &Shared) -> Option<Goto> {
        if !self.shown {
            return None;
        }
        let hits = self.hits(pages, s);
        let (up, down, enter) = ui.input_mut(|i| {
            (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter))
        });
        if down {
            self.pick += 1;
        }
        if up {
            self.pick = self.pick.saturating_sub(1);
        }
        self.pick = self.pick.min(hits.len().saturating_sub(1));
        let mut chosen = enter.then_some(self.pick);
        let m = egui::Modal::new("palette".into()).show(ui.ctx(), |ui| {
            ui.set_width(520.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .hint_text("Page, process, PID, service or repair")
                    .desired_width(f32::INFINITY)
                    .font(egui::FontId::proportional(16.0))
                    .margin(egui::Margin::symmetric(10, 8)),
            );
            if std::mem::take(&mut self.fresh) || !r.has_focus() {
                r.request_focus();
            }
            if r.changed() {
                self.pick = 0;
            }
            ui.add_space(4.0);
            egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for (i, h) in hits.iter().enumerate() {
                    let p = pal(ui);
                    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
                    if i == self.pick || resp.hovered() {
                        ui.painter().rect_filled(rect, 4.0, if i == self.pick { p.select } else { p.raised });
                    }
                    let at = |x: f32| egui::pos2(rect.left() + x, rect.center().y);
                    let paint = ui.painter().with_clip_rect(rect.shrink2(egui::vec2(6.0, 0.0)));
                    paint.text(
                        at(18.0),
                        egui::Align2::CENTER_CENTER,
                        h.icon,
                        egui::FontId::new(13.0, egui::FontFamily::Name(super::theme::ICON.into())),
                        p.muted,
                    );
                    paint.text(at(36.0), egui::Align2::LEFT_CENTER, &h.name, egui::FontId::proportional(13.5), p.text);
                    paint.text(
                        egui::pos2(rect.right() - 10.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        h.kind,
                        egui::FontId::proportional(12.0),
                        p.muted,
                    );
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{} {}", h.kind, h.name)));
                    if i == self.pick && (up || down) {
                        resp.scroll_to_me(None);
                    }
                    if resp.clicked() {
                        chosen = Some(i);
                    }
                }
                if hits.is_empty() {
                    empty(ui, "Nothing found");
                }
            });
        });
        if m.should_close() {
            self.shown = false;
        }
        let to = hits.into_iter().nth(chosen?)?.to;
        self.shown = false;
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn ranking() {
        assert!(rank("Print Spooler", "spool") < rank("Winspool", "spool"));
        assert_eq!(rank("abc", "x"), None);
        assert_eq!(rank("Überwachung", "wach"), Some(105));
    }
}
