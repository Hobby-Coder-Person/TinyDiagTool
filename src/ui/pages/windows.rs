//! Window manager.

use super::*;
use crate::collect::window::{self, Show, Win};
use std::time::Duration;

pub struct Windows {
    data: Loader<(Vec<Win>, Vec<[i32; 4]>)>,
    all: bool,
    filter: String,
    st: TableState,
    edit: Option<(isize, [i32; 4])>,
    opacity: Option<(isize, u8)>,
}

impl Default for Windows {
    fn default() -> Self {
        Windows { data: Default::default(), all: false, filter: String::new(), st: TableState::new(0, false), edit: None, opacity: None }
    }
}

impl Windows {
    fn detail(&mut self, ui: &mut Ui, s: &Shared, w: &Win, l: &[Win], mons: &[[i32; 4]]) {
        let h = w.hwnd;
        ui.horizontal(|ui| {
            ui.label(bold(if w.title.is_empty() { "(no title)" } else { &w.title }).size(15.0));
            if w.hung {
                ui.colored_label(pal(ui).bad, "Not responding");
            }
            if !w.on_screen && !w.minimized {
                ui.colored_label(pal(ui).warn, "Outside all monitors");
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            canvas(ui, w, l, mons);
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if ui.button("Bring to front").clicked() {
                        window::focus(h);
                    }
                    if ui.button("Move to main monitor").clicked() {
                        s.check(window::center(w));
                        self.edit = None;
                    }
                    if ui.button("Minimize").clicked() {
                        window::show(h, Show::Minimize);
                    }
                    if w.minimized || w.maximized {
                        if ui.button("Restore").clicked() {
                            window::show(h, Show::Restore);
                        }
                    } else if ui.button("Maximize").clicked() {
                        window::show(h, Show::Maximize);
                    }
                    if ui.button(if w.visible { "Hide" } else { "Show" }).clicked() {
                        window::show(h, if w.visible { Show::Hide } else { Show::Unhide });
                    }
                    if ui.button("Close").clicked() {
                        s.check(window::close(h));
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (mut top, mut ghost, mut frame) = (w.topmost, w.click_through, w.framed);
                    if ui.checkbox(&mut top, "Always on top").changed() {
                        s.check(window::set_topmost(h, top));
                    }
                    if ui.checkbox(&mut ghost, "Clicks pass through").changed() {
                        s.check(window::set_click_through(h, ghost));
                    }
                    if ui.checkbox(&mut frame, "Title bar and border").changed() {
                        s.check(window::set_frame(h, frame));
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    muted(ui, "Opacity");
                    let mut a = self.opacity.filter(|o| o.0 == h).map(|o| o.1).unwrap_or(w.opacity);
                    // Not below 10%: an invisible window is hard to find again.
                    let r = ui.add(egui::Slider::new(&mut a, 26..=255).show_value(false));
                    r.widget_info(|| egui::WidgetInfo::slider(true, a as f64, "Opacity"));
                    muted(ui, format!("{:.0}%", a as f32 / 2.55));
                    if r.changed() {
                        self.opacity = Some((h, a));
                        s.check(window::set_opacity(h, a));
                    } else if !r.dragged() {
                        self.opacity = None;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let mut r = self.edit.filter(|e| e.0 == h).map(|e| e.1).unwrap_or(w.rect);
                    let before = r;
                    for (i, n) in ["X", "Y", "Width", "Height"].iter().enumerate() {
                        muted(ui, *n);
                        let min = if i < 2 { -32768 } else { 1 };
                        ui.add(egui::DragValue::new(&mut r[i]).range(min..=32767));
                    }
                    if r != before {
                        self.edit = Some((h, r));
                    }
                    let changed = self.edit.is_some_and(|e| e.0 == h);
                    if ui.add_enabled(changed && !w.minimized, egui::Button::new("Apply")).clicked() {
                        s.check(window::place(h, r));
                        self.edit = None;
                    }
                });
            });
        });
    }
}

/// Small map of all monitors with the window in it.
fn canvas(ui: &mut Ui, w: &Win, l: &[Win], mons: &[[i32; 4]]) {
    let p = pal(ui);
    let (area, _) = ui.allocate_exact_size(egui::vec2(230.0, 140.0), egui::Sense::hover());
    let Some(first) = mons.first() else { return };
    let b = mons.iter().fold([first[0], first[1], first[0] + first[2], first[1] + first[3]], |a, m| {
        [a[0].min(m[0]), a[1].min(m[1]), a[2].max(m[0] + m[2]), a[3].max(m[1] + m[3])]
    });
    let scale = (area.width() / (b[2] - b[0]) as f32).min(area.height() / (b[3] - b[1]) as f32);
    let map = |r: [i32; 4]| {
        egui::Rect::from_min_size(
            area.min + egui::vec2((r[0] - b[0]) as f32, (r[1] - b[1]) as f32) * scale,
            egui::vec2(r[2] as f32, r[3] as f32) * scale,
        )
    };
    let paint = ui.painter_at(area.expand(1.0));
    for m in mons {
        paint.rect(map(*m).shrink(1.0), 2.0, p.raised, egui::Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
    }
    for x in l.iter().filter(|x| x.hwnd != w.hwnd && x.visible && !x.minimized && !x.title.is_empty()) {
        paint.rect_stroke(map(x.rect), 1.0, egui::Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
    }
    if !w.minimized {
        paint.rect(map(w.rect), 1.0, p.accent.gamma_multiply(0.35), egui::Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
    }
}

impl Page for Windows {
    fn id(&self) -> &'static str {
        "windows"
    }
    fn title(&self) -> &'static str {
        "Windows"
    }
    fn icon(&self) -> &'static str {
        icon::WINDOWS
    }
    fn group(&self) -> &'static str {
        "Tools"
    }
    fn keywords(&self) -> &'static str {
        "window manager topmost transparent opacity off screen lost hidden"
    }

    fn header(&mut self, ui: &mut Ui, _: &Shared) {
        search(ui, &mut self.filter, "Filter by title, program, class", 230.0);
        if ui.checkbox(&mut self.all, "Show hidden windows").changed() {
            self.data.reset();
        }
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.reset();
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        let all = self.all;
        self.data.refresh_every(Duration::from_secs(1), move || (window::list(all), window::monitors()));
        let Some(d) = self.data.get() else { return spinner_text(ui, "Reading windows") };
        let f = s.live.frame();
        let program = |w: &Win| f.process(w.pid).map(|p| p.name.clone()).unwrap_or_default();
        if let Some(w) = d.0.iter().find(|w| self.st.selected == Some(w.hwnd as u64)) {
            egui::Panel::bottom("window")
                .default_size(210.0)
                .resizable(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin { top: 10, ..Default::default() }))
                .show(ui, |ui| self.detail(ui, s, w, &d.0, &d.1));
        }
        let p = pal(ui);
        let mut rows: Vec<_> = d.0.iter().map(|w| (w, program(w))).filter(|(w, n)| matches(&self.filter, &[&w.title, n, &w.class])).collect();
        if rows.is_empty() {
            return empty(ui, "No window matches.");
        }
        let st = &mut self.st;
        rows.sort_by(|a, b| {
            st.order(match st.sort {
                1 => cmp_text(&a.1, &b.1),
                2 => state(a.0).cmp(&state(b.0)),
                3 => a.0.rect.cmp(&b.0.rect),
                4 => cmp_text(&a.0.class, &b.0.class),
                _ => cmp_text(&a.0.title, &b.0.title),
            })
        });
        const C: [Col; 5] = [col("Title", 380.0), col("Program", 170.0), col("State", 170.0), col("Position", 190.0), rest("Class")];
        let ev = table(
            ui,
            "windows",
            &C,
            &rows,
            st,
            |r| r.0.hwnd as u64,
            |ui, (w, n), c| match c {
                0 if w.title.is_empty() => text_in(ui, "(no title)", p.muted),
                0 => text(ui, &w.title),
                1 => text(ui, n),
                2 => text_in(ui, &state(w), if w.hung || (!w.on_screen && w.visible && !w.minimized) { p.warn } else { p.muted }),
                3 => text_in(ui, &format!("{}, {}  {} x {}", w.rect[0], w.rect[1], w.rect[2], w.rect[3]), p.muted),
                _ => text_in(ui, &w.class, p.muted),
            },
            |ui, (w, _)| {
                if ui.button("Bring to front").clicked() {
                    window::focus(w.hwnd);
                    ui.close();
                }
                if ui.button("Move to main monitor").clicked() {
                    s.check(window::center(w));
                    ui.close();
                }
                if ui.button("Show process").clicked() {
                    s.go(Goto { page: "processes", pid: Some(w.pid), ..Default::default() });
                    ui.close();
                }
                copy_item(ui, "Copy title", &w.title);
                copy_item(ui, "Copy window handle", &format!("0x{:X}", w.hwnd));
            },
        );
        if ev.clicked {
            self.edit = None;
        }
    }
}

fn state(w: &Win) -> String {
    let mut v = Vec::new();
    v.push(match () {
        _ if w.hung => "not responding",
        _ if !w.visible => "hidden",
        _ if w.minimized => "minimized",
        _ if !w.on_screen => "off screen",
        _ if w.maximized => "maximized",
        _ => "normal",
    });
    if w.topmost {
        v.push("on top");
    }
    if w.click_through {
        v.push("click-through");
    }
    v.join(", ")
}
