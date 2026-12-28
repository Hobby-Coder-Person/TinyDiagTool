//! Input macros: record, replay, replay backwards, type text.

use super::*;
use crate::lab::macros::{self, Hotkeys, Input, Macro, PlayOptions};

pub struct Macros {
    rec: Arc<Macro>,
    speed: f32,
    repeat: u32,
    relative: bool,
    swap: bool,
    text: String,
    delay: u64,
    hotkeys: Option<Hotkeys>,
    error: Option<String>,
    loaded: Loader<Result<Macro, String>>,
}

impl Default for Macros {
    fn default() -> Self {
        Macros {
            rec: Default::default(),
            speed: 1.0,
            repeat: 1,
            relative: false,
            swap: true,
            text: String::new(),
            delay: 20,
            hotkeys: None,
            error: None,
            loaded: Default::default(),
        }
    }
}

/// Opposites for walking back: W/S, A/D and the arrow keys.
const OPPOSITES: [(u16, u16); 4] = [(0x57, 0x53), (0x41, 0x44), (0x26, 0x28), (0x25, 0x27)];

impl Macros {
    fn options(&self) -> PlayOptions {
        PlayOptions { speed: self.speed, repeat: self.repeat, relative: self.relative }
    }

    fn toggle_record(&mut self) {
        if macros::recording() {
            macros::stop_recording();
        } else {
            self.note(macros::start_recording());
        }
    }

    fn play(&mut self, backwards: bool) {
        if macros::playing() {
            macros::stop_playing();
            return;
        }
        let m = if backwards { Arc::new(self.rec.reversed(if self.swap { &OPPOSITES } else { &[] })) } else { self.rec.clone() };
        let r = macros::play(m, self.options());
        self.note(r);
    }

    fn note(&mut self, r: Result<(), String>) {
        self.error = r.err();
    }
}

impl Page for Macros {
    fn id(&self) -> &'static str {
        "macros"
    }
    fn title(&self) -> &'static str {
        "Input macros"
    }
    fn icon(&self) -> &'static str {
        icon::LAB
    }
    fn group(&self) -> &'static str {
        "Tools"
    }
    fn keywords(&self) -> &'static str {
        "record replay keyboard mouse key test type text automation"
    }

    fn poll(&mut self) {
        if let Some(m) = macros::take_recording() {
            self.rec = Arc::new(m);
        }
        for id in self.hotkeys.as_ref().map(|h| h.take()).unwrap_or_default() {
            match id {
                1 => self.toggle_record(),
                2 => self.play(false),
                _ => self.play(true),
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.poll();
        if let Some(r) = self.loaded.get() {
            self.loaded.reset();
            match &*r {
                Ok(m) => self.rec = Arc::new(m.clone()),
                Err(e) if e.is_empty() => {}
                Err(e) => s.fail(e.clone()),
            }
        }
        if let Some(e) = self.error.take() {
            s.fail(e);
        }
        let p = pal(ui);
        let (rec, play) = (macros::recording(), macros::playing());
        egui::Panel::right("monitor")
            .exact_size(300.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(egui::Margin { left: 18, ..Default::default() }))
            .show(ui, |ui| {
                ui.label(bold("Recorded input").size(15.0));
                if rec {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                }
                let l = macros::monitor();
                if l.is_empty() {
                    muted(ui, "Keys and clicks appear here while you record. Useful to test a keyboard or mouse as well.");
                }
                egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                    for x in &l {
                        ui.label(egui::RichText::new(x).monospace());
                    }
                });
            });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                if rec {
                    if primary(ui, "Stop recording").clicked() {
                        macros::stop_recording();
                    }
                    ui.colored_label(p.bad, "Recording everything you type, passwords included");
                } else if play {
                    if primary(ui, "Stop playing").clicked() {
                        macros::stop_playing();
                    }
                    ui.colored_label(p.accent, "Playing");
                } else {
                    if primary(ui, "Record").clicked() {
                        self.toggle_record();
                    }
                    ui.add_enabled_ui(!self.rec.steps.is_empty(), |ui| {
                        if button(ui, icon::PLAY, "Play").clicked() {
                            self.play(false);
                        }
                        if ui.button("Play backwards").clicked() {
                            self.play(true);
                        }
                    });
                }
            });
            ui.add_space(4.0);
            let keys = self.rec.steps.iter().filter(|x| matches!(x.input, Input::Key { down: true, .. })).count();
            let clicks = self.rec.steps.iter().filter(|x| matches!(x.input, Input::Button { down: true, .. })).count();
            muted(
                ui,
                if self.rec.steps.is_empty() {
                    "Nothing recorded yet.".to_owned()
                } else {
                    format!(
                        "Recording: {:.1} s, {}, {}, {} in total",
                        self.rec.duration().as_secs_f32(),
                        fmt::count(keys, "key press"),
                        fmt::count(clicks, "click"),
                        fmt::count(self.rec.steps.len(), "step")
                    )
                },
            );
            ui.add_space(10.0);
            egui::Grid::new("options").num_columns(2).spacing([20.0, 8.0]).show(ui, |ui| {
                muted(ui, "Speed");
                ui.add(egui::Slider::new(&mut self.speed, 0.25..=10.0).logarithmic(true).suffix("x").max_decimals(2));
                ui.end_row();
                muted(ui, "Repeat");
                ui.horizontal(|ui| {
                    let mut forever = self.repeat == 0;
                    let unit = if self.repeat == 1 { " time" } else { " times" };
                    ui.add_enabled(!forever, egui::DragValue::new(&mut self.repeat).range(if forever { 0 } else { 1 }..=100_000).suffix(unit));
                    if ui.checkbox(&mut forever, "Until stopped").changed() {
                        self.repeat = if forever { 0 } else { 1 };
                    }
                });
                ui.end_row();
                muted(ui, "Position");
                ui.checkbox(&mut self.relative, "Relative to the window in front");
                ui.end_row();
                muted(ui, "Backwards");
                ui.checkbox(&mut self.swap, "Swap W/S, A/D and the arrow keys");
                ui.end_row();
                muted(ui, "Hotkeys");
                ui.vertical(|ui| {
                    let mut on = self.hotkeys.is_some();
                    if ui.checkbox(&mut on, "F8 record, F9 play, F10 play backwards").changed() {
                        self.hotkeys = on.then(Hotkeys::new);
                    }
                    if let Some(h) = self.hotkeys.as_ref().filter(|h| !h.missing.is_empty()) {
                        ui.colored_label(p.warn, format!("{} is used by another program", h.missing.join(", ")));
                    }
                });
                ui.end_row();
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.rec.steps.is_empty(), egui::Button::new("Save")).clicked() {
                    let m = self.rec.clone();
                    s.run("Macro saved", move || {
                        let Some(p) = crate::sys::dialog::save("macro.json", &[("Input macro", "*.json")]) else { return Err(String::new()) };
                        std::fs::write(p, serde_json::to_vec(&*m).unwrap_or_default()).map_err(|e| e.to_string())
                    });
                }
                if ui.button("Load").clicked() {
                    self.loaded.start(|| {
                        let Some(p) = crate::sys::dialog::open(&[("Input macro", "*.json")]) else { return Err(String::new()) };
                        let b = std::fs::read(p).map_err(|e| e.to_string())?;
                        serde_json::from_slice(&b).map_err(|_| "This file is not an input macro.".to_owned())
                    });
                }
            });
            ui.add_space(20.0);
            ui.label(bold("Type text").size(15.0));
            muted(ui, "Types into another window, for remote consoles and dialogs that do not accept a paste.");
            ui.add_space(4.0);
            let r = ui.add(egui::TextEdit::multiline(&mut self.text).desired_rows(4).desired_width(f32::INFINITY).hint_text("Text to type"));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Text to type"));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.text.is_empty() && !rec && !play, egui::Button::new("Type in 3 seconds"))
                    .on_hover_text("Click into the target window meanwhile")
                    .clicked()
                {
                    let r = macros::type_text(self.text.clone(), self.delay);
                    self.note(r);
                }
                muted(ui, "Pause between keys");
                ui.add(egui::DragValue::new(&mut self.delay).range(0..=1000).suffix(" ms"));
            });
        });
    }
}
