//! Building blocks shared by all pages.

use super::theme::{BOLD, ICON, Palette, icon, pal};
use egui::{Align, Color32, FontFamily, FontId, Layout, Response, RichText, Sense, Stroke, Ui, WidgetInfo, WidgetType, vec2};
use egui_extras::{Column, TableBuilder};
use std::cmp::Ordering;

pub const ROW: f32 = 26.0;

pub fn icon_text(i: &str, size: f32) -> RichText {
    RichText::new(i).font(FontId::new(size, FontFamily::Name(ICON.into())))
}

pub fn bold(s: impl Into<String>) -> RichText {
    RichText::new(s).family(FontFamily::Name(BOLD.into()))
}

pub fn muted(ui: &mut Ui, s: impl Into<String>) -> Response {
    let c = pal(ui).muted;
    ui.label(RichText::new(s).color(c))
}

/// Icon-only button; `name` is the tooltip and what screen readers say.
pub fn icon_button(ui: &mut Ui, i: &str, name: &str) -> Response {
    let r = ui.add(egui::Button::new(icon_text(i, 14.0)).frame_when_inactive(false)).on_hover_text(name);
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    r
}

/// Button with an icon in front of its text.
pub fn button(ui: &mut Ui, i: &str, text: &str) -> Response {
    let c = ui.visuals().text_color();
    let mut j = egui::text::LayoutJob::default();
    let f = |fam: FontFamily, size| egui::TextFormat {
        font_id: FontId::new(size, fam),
        color: Color32::PLACEHOLDER,
        valign: Align::Center,
        ..Default::default()
    };
    j.append(i, 0.0, f(FontFamily::Name(ICON.into()), 13.0));
    j.append(text, 7.0, f(FontFamily::Proportional, 13.5));
    let _ = c;
    let r = ui.button(j);
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    r
}

/// The one main action of a view.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let p = pal(ui);
    ui.add(egui::Button::new(bold(text).color(p.on_accent)).fill(p.accent))
}

pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.scope(|ui| {
        let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(egui::Margin {
            left: 8,
            right: 24,
            top: 5,
            bottom: 5,
        }));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, hint));
        // The clear button sits inside the field.
        if !text.is_empty() {
            let rect = egui::Rect::from_center_size(r.rect.right_center() - vec2(13.0, 0.0), vec2(16.0, 16.0));
            let x = ui.interact(rect, r.id.with("clear"), Sense::click());
            let c = if x.hovered() { pal(ui).text } else { pal(ui).muted };
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon::CLOSE, FontId::new(10.0, FontFamily::Name(ICON.into())), c);
            x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear"));
            if x.clicked() {
                text.clear();
            }
        }
        r
    })
    .inner
}

/// Row of exclusive options.
pub fn tabs<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (v, name) in options {
            changed |= ui.selectable_value(value, *v, *name).changed();
        }
    });
    changed
}

/// `text` with every search word in any of the fields.
pub fn matches(filter: &str, fields: &[&str]) -> bool {
    if filter.is_empty() {
        return true;
    }
    let hay = fields.join("\u{1}").to_lowercase();
    filter.to_lowercase().split_whitespace().all(|w| hay.contains(w))
}

/// Like egui's spinner, but with 15 instead of unlimited frames a second: without a
/// graphics card (servers, virtual machines, Remote Desktop) every frame costs processor time.
pub fn spinner(ui: &mut Ui) {
    let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ProgressIndicator, true, "Busy"));
    if !ui.is_rect_visible(r) {
        return;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
    let start = (ui.input(|i| i.time) * 0.9 % 1.0) as f32 * std::f32::consts::TAU;
    let points = (0..=24).map(|i| r.center() + 6.0 * egui::Vec2::angled(start + i as f32 / 24.0 * 4.4)).collect();
    ui.painter().add(egui::Shape::line(points, egui::Stroke::new(2.0, pal(ui).muted)));
}

pub fn spinner_text(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        spinner(ui);
        muted(ui, text);
    });
}

/// Centred explanation where data would be.
pub fn empty(ui: &mut Ui, text: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| muted(ui, text));
}

pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| f(ui))
        .inner
}

/// Label and value pairs in two aligned columns. Values can be selected.
pub fn facts(ui: &mut Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id).num_columns(2).spacing([20.0, 5.0]).show(ui, |ui| {
        for (k, v) in rows.iter().filter(|r| !r.1.trim().is_empty()) {
            muted(ui, *k);
            ui.add(egui::Label::new(v.as_str()).wrap());
            ui.end_row();
        }
    });
}

pub fn bar(ui: &mut Ui, percent: f32, color: Color32, width: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let p = pal(ui);
    ui.painter().rect_filled(r, 3.0, p.raised);
    let mut f = r;
    f.set_width(r.width() * (percent / 100.0).clamp(0.0, 1.0));
    ui.painter().rect_filled(f, 3.0, color);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::ProgressIndicator, true, format!("{percent:.0}%")));
    resp
}

pub fn load_color(p: &Palette, percent: f32) -> Color32 {
    match percent {
        x if x >= 95.0 => p.bad,
        x if x >= 85.0 => p.warn,
        _ => p.accent,
    }
}

// ---------------------------------------------------------------- chart

pub struct Line<'a> {
    pub name: &'a str,
    pub values: &'a [f32],
    pub color: Color32,
}

/// Time chart with the newest value on the right. `max` fixes the scale;
/// without it the scale follows the data in round steps.
pub fn chart(ui: &mut Ui, height: f32, lines: &[Line], max: Option<f32>, fmt: impl Fn(f32) -> String) {
    let p = pal(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let paint = ui.painter_at(rect.expand(1.0));
    let peak = lines.iter().flat_map(|l| l.values.iter().copied()).fold(0.0f32, f32::max);
    let top = max.unwrap_or_else(|| nice_max(peak));
    for i in 0..=2 {
        let y = rect.top() + rect.height() * i as f32 / 2.0;
        paint.hline(rect.x_range(), y, Stroke::new(1.0, p.line));
    }
    let n = crate::live::HISTORY;
    let x = |i: usize, len: usize| rect.right() - (len - 1 - i) as f32 / (n - 1) as f32 * rect.width();
    let y = |v: f32| rect.bottom() - (v / top).clamp(0.0, 1.0) * (rect.height() - 1.0);
    for l in lines {
        let pts: Vec<_> = l.values.iter().enumerate().map(|(i, v)| egui::pos2(x(i, l.values.len()), y(*v))).collect();
        if lines.len() == 1 && pts.len() > 1 {
            // Filled below, as a mesh, because the outline is not convex.
            let mut m = egui::Mesh::default();
            let fill = l.color.gamma_multiply(0.16);
            for q in &pts {
                m.colored_vertex(*q, fill);
                m.colored_vertex(egui::pos2(q.x, rect.bottom()), fill);
            }
            for i in 0..pts.len() as u32 - 1 {
                m.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
                m.add_triangle(i * 2 + 1, i * 2 + 2, i * 2 + 3);
            }
            paint.add(m);
        }
        paint.line(pts, Stroke::new(1.5, l.color));
    }
    if max.is_none() {
        paint.text(rect.left_top() + vec2(2.0, 1.0), egui::Align2::LEFT_TOP, fmt(top), FontId::proportional(11.0), p.muted);
    }
    resp.widget_info(|| {
        let now: Vec<_> = lines.iter().map(|l| format!("{} {}", l.name, fmt(l.values.last().copied().unwrap_or(0.0)))).collect();
        WidgetInfo::labeled(WidgetType::Image, true, now.join(", "))
    });
    if let Some(at) = resp.hover_pos() {
        let len = lines.iter().map(|l| l.values.len()).max().unwrap_or(0);
        let back = ((rect.right() - at.x) / rect.width() * (n - 1) as f32).round() as usize;
        if back < len {
            let i = len - 1 - back;
            paint.vline(x(i, len), rect.y_range(), Stroke::new(1.0, p.muted));
            resp.on_hover_ui_at_pointer(|ui| {
                for l in lines {
                    ui.horizontal(|ui| {
                        ui.colored_label(l.color, l.name);
                        ui.label(fmt(l.values.get(i).copied().unwrap_or(0.0)));
                    });
                }
            });
        }
    }
}

/// Next of 1, 2, 5 times a power of 1024 or 10.
fn nice_max(v: f32) -> f32 {
    let mut unit = 1024.0f32;
    while v > unit * 1000.0 {
        unit *= 1024.0;
    }
    for d in [1.0, 10.0, 100.0] {
        for s in [1.0, 2.0, 5.0] {
            if v <= unit * s * d {
                return unit * s * d;
            }
        }
    }
    unit * 1000.0
}

// ---------------------------------------------------------------- table

pub struct Col {
    pub name: &'static str,
    width: f32,
    fill: bool,
    pub right: bool,
}

pub const fn col(name: &'static str, width: f32) -> Col {
    Col { name, width, fill: false, right: false }
}

/// Numbers, aligned to the right.
pub const fn num(name: &'static str, width: f32) -> Col {
    Col { name, width, fill: false, right: true }
}

/// Takes the remaining width. Use it for the last column.
pub const fn rest(name: &'static str) -> Col {
    Col { name, width: 120.0, fill: true, right: false }
}

#[derive(Clone)]
pub struct TableState {
    pub sort: usize,
    pub desc: bool,
    pub selected: Option<u64>,
    /// Scroll the selected row into view once.
    pub reveal: bool,
}

impl TableState {
    pub fn new(sort: usize, desc: bool) -> Self {
        TableState { sort, desc, selected: None, reveal: false }
    }

    pub fn order(&self, o: Ordering) -> Ordering {
        if self.desc { o.reverse() } else { o }
    }
}

pub struct TableEvents {
    pub clicked: bool,
    pub double_clicked: bool,
}

/// Virtualised table: only visible rows are laid out. Arrow keys move the
/// selection while the pointer is over the table or a row was clicked last.
pub fn table<T>(
    ui: &mut Ui,
    id: &str,
    cols: &[Col],
    rows: &[T],
    st: &mut TableState,
    key: impl Fn(&T) -> u64,
    mut cell: impl FnMut(&mut Ui, &T, usize),
    mut menu: impl FnMut(&mut Ui, &T),
) -> TableEvents {
    let p = pal(ui);
    let mut ev = TableEvents { clicked: false, double_clicked: false };
    let table_id = egui::Id::new(("table", id));
    let focus_id = table_id.with("focus");
    let mut pos = st.selected.and_then(|s| rows.iter().position(|r| key(r) == s));
    let active = ui.data(|d| d.get_temp::<bool>(focus_id)).unwrap_or(false) && ui.memory(|m| m.focused().is_none());
    if active && !rows.is_empty() {
        let page = (ui.available_height() / ROW) as isize - 2;
        let step = ui.input_mut(|i| {
            let mut k = |key| i.consume_key(egui::Modifiers::NONE, key) as isize;
            k(egui::Key::ArrowDown) - k(egui::Key::ArrowUp) + page * (k(egui::Key::PageDown) - k(egui::Key::PageUp)) - 1_000_000 * k(egui::Key::Home)
                + 1_000_000 * k(egui::Key::End)
        });
        if step != 0 {
            let n = (pos.map(|p| p as isize).unwrap_or(-1) + step).clamp(0, rows.len() as isize - 1) as usize;
            pos = Some(n);
            st.selected = Some(key(&rows[n]));
            st.reveal = true;
            ev.clicked = true;
        }
    }
    let avail = ui.available_width();
    let fixed: f32 = cols.iter().map(|c| c.width).sum();
    // A fixed id: with one that depends on what was drawn before, a detail pane that opens
    // on a right click would change it and close the menu at once.
    ui.scope_builder(egui::UiBuilder::new().id(table_id), |ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
        ui.style_mut().interaction.selectable_labels = false;
        // Wide tables scroll sideways instead of crushing their last column.
        egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_min_width(avail.max(fixed));
            let mut t = TableBuilder::new(ui)
                .striped(false)
                .resizable(true)
                .sense(Sense::click())
                .auto_shrink([false, false])
                .cell_layout(Layout::left_to_right(Align::Center));
            for c in cols {
                t = t.column(if c.fill { Column::remainder().at_least(80.0).clip(true) } else { Column::initial(c.width).at_least(36.0).clip(true) });
            }
            if st.reveal {
                st.reveal = false;
                if let Some(n) = pos {
                    t = t.scroll_to_row(n, None);
                }
            }
            let titled = cols.iter().any(|c| !c.name.is_empty());
            t.header(if titled { 24.0 } else { 0.0 }, |mut h| {
                for (i, c) in cols.iter().enumerate() {
                    let (_, r) = h.col(|ui| {
                        let lay = if c.right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
                        ui.with_layout(lay, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.add(egui::Label::new(RichText::new(c.name).small().color(p.muted)).truncate());
                            if st.sort == i && !c.name.is_empty() {
                                ui.label(icon_text(if st.desc { icon::DOWN } else { icon::UP }, 8.0).color(p.muted));
                            }
                        });
                    });
                    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Sort by {}", c.name)));
                    if r.clicked() && !c.name.is_empty() {
                        if st.sort == i {
                            st.desc = !st.desc;
                        } else {
                            st.sort = i;
                            st.desc = c.right;
                        }
                    }
                }
            })
            .body(|b| {
                b.rows(ROW, rows.len(), |mut row| {
                    let r = &rows[row.index()];
                    let k = key(r);
                    row.set_selected(st.selected == Some(k));
                    for (i, c) in cols.iter().enumerate() {
                        row.col(|ui| {
                            if c.right {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| cell(ui, r, i));
                            } else {
                                cell(ui, r, i);
                            }
                        });
                    }
                    let resp = row.response();
                    if resp.clicked() || resp.secondary_clicked() {
                        st.selected = Some(k);
                        ev.clicked = true;
                        resp.ctx.data_mut(|d| d.insert_temp(focus_id, true));
                    }
                    if resp.double_clicked() {
                        ev.double_clicked = true;
                    }
                    resp.context_menu(|ui| {
                        ui.set_min_width(190.0);
                        menu(ui, r);
                    });
                });
            });
        });
    });
    // A click elsewhere gives the arrow keys back.
    if ui.input(|i| i.pointer.any_pressed()) && !ui.rect_contains_pointer(ui.min_rect()) {
        ui.data_mut(|d| d.insert_temp(focus_id, false));
    }
    ev
}

/// Contents of a resizable pane, which must not change its size when they are shorter or taller.
pub fn fixed<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    let r = ui.available_rect_before_wrap();
    ui.allocate_rect(r, Sense::hover());
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r));
    inner.shrink_clip_rect(r.expand2(vec2(2.0, 0.0)));
    f(&mut inner)
}

/// Table cell text: one line, cut off with an ellipsis, full text on hover.
pub fn text(ui: &mut Ui, s: &str) {
    ui.add(egui::Label::new(s).truncate());
}

pub fn text_in(ui: &mut Ui, s: &str, c: Color32) {
    ui.add(egui::Label::new(RichText::new(s).color(c)).truncate());
}

pub fn mono(ui: &mut Ui, s: &str) {
    ui.add(egui::Label::new(RichText::new(s).monospace()).truncate());
}

/// Case-insensitive comparison for text columns.
pub fn cmp_text(a: &str, b: &str) -> Ordering {
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase))
}

/// Menu entry that copies text.
pub fn copy_item(ui: &mut Ui, name: &str, value: &str) {
    if ui.add_enabled(!value.is_empty(), egui::Button::new(name)).clicked() {
        ui.ctx().copy_text(value.to_owned());
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_words() {
        assert!(matches("", &["x"]) && matches("foo BAR", &["Foo.exe", "C:\\bar"]) && !matches("foo baz", &["foo", "bar"]));
        // Words do not match across field borders.
        assert!(!matches("ab", &["a", "b"]));
    }

    #[test]
    fn chart_scale() {
        assert_eq!([nice_max(0.0), nice_max(1500.0), nice_max(6.0 * 1024.0 * 1024.0)], [1024.0, 2048.0, 10.0 * 1024.0 * 1024.0]);
    }
}
