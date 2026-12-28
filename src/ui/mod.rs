//! The application: navigation, dialogs, notices and what pages share.

pub mod pages;
pub mod palette;
pub mod settings;
pub mod theme;
pub mod widgets;

use crate::live::Live;
use crate::sys::exec::Job;
use crate::sys::token;
use egui::{Color32, Key, Modifiers, RichText, Sense, Stroke, Ui, WidgetInfo, WidgetType, vec2};
use pages::Page;
use settings::Settings;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::{icon, pal};
use widgets::*;

pub const TITLE: &str = "TDT - Tiny Diag Tool";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Good,
    Bad,
}

struct Notice {
    kind: Kind,
    text: String,
    at: Instant,
}

struct Confirm {
    title: String,
    text: String,
    verb: String,
    action: Box<dyn FnOnce(&Shared)>,
}

/// What every page can use.
pub struct Shared {
    pub live: Live,
    pub settings: RefCell<Settings>,
    /// Goes up after every completed action, so that pages reload.
    changes: Arc<AtomicU64>,
    notices: Arc<Mutex<Vec<Notice>>>,
    confirm: RefCell<Option<Confirm>>,
    go: RefCell<Option<Goto>>,
    job: RefCell<Option<Job>>,
    pub exit: Cell<bool>,
}

/// Request to open a page, optionally at one item.
#[derive(Clone, Debug, Default)]
pub struct Goto {
    pub page: &'static str,
    pub pid: Option<u32>,
    pub filter: Option<String>,
}

impl Shared {
    fn notice(&self, kind: Kind, text: String) {
        self.notices.lock().unwrap().push(Notice { kind, text, at: Instant::now() });
    }

    pub fn ok(&self, text: impl Into<String>) {
        self.notice(Kind::Good, text.into());
    }

    pub fn fail(&self, text: impl Into<String>) {
        self.notice(Kind::Bad, text.into());
    }

    /// Runs an action on a worker thread and reports how it went. An empty error means the user cancelled.
    pub fn run(&self, done: impl Into<String>, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
        let (done, notices, changes) = (done.into(), self.notices.clone(), self.changes.clone());
        std::thread::spawn(move || {
            let (kind, text) = match f() {
                Ok(()) => (Kind::Good, done),
                Err(e) if e.is_empty() => return,
                Err(e) => (Kind::Bad, e),
            };
            changes.fetch_add(1, Ordering::Release);
            notices.lock().unwrap().push(Notice { kind, text, at: Instant::now() });
            crate::sys::task::wake();
        });
    }

    /// For quick calls that only need a report on failure.
    pub fn check(&self, r: Result<(), String>) {
        if let Err(e) = r {
            self.fail(e);
        }
    }

    pub fn confirm(&self, title: impl Into<String>, text: impl Into<String>, verb: &str, action: impl FnOnce(&Shared) + 'static) {
        *self.confirm.borrow_mut() = Some(Confirm { title: title.into(), text: text.into(), verb: verb.into(), action: Box::new(action) });
    }

    pub fn go(&self, to: Goto) {
        *self.go.borrow_mut() = Some(to);
    }

    pub fn open_page(&self, page: &'static str) {
        self.go(Goto { page, ..Default::default() });
    }

    /// Starts a command whose output appears in the bottom pane.
    pub fn start_job(&self, j: Job) {
        let mut cur = self.job.borrow_mut();
        if cur.as_ref().is_some_and(|c| c.running()) {
            j.cancel();
            drop(cur);
            self.fail("Another command is still running.");
        } else {
            *cur = Some(j);
        }
    }

    pub fn job_running(&self) -> bool {
        self.job.borrow().as_ref().is_some_and(|j| j.running())
    }

    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }
}

/// Reloads page data after an action.
#[derive(Default)]
pub struct Watch(u64);

impl Watch {
    pub fn changed(&mut self, s: &Shared) -> bool {
        let n = s.changes();
        std::mem::replace(&mut self.0, n) != n
    }
}

pub struct App {
    shared: Shared,
    pages: Vec<Box<dyn Page>>,
    current: usize,
    back: Vec<usize>,
    palette: palette::CommandPalette,
    background: bool,
    dark: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, page: Option<&str>) -> App {
        theme::install(ctx);
        let settings = Settings::load();
        settings.apply(ctx);
        let pages = pages::all();
        let shared = Shared {
            live: Live::start(settings.interval_ms),
            settings: RefCell::new(settings),
            changes: Default::default(),
            notices: Default::default(),
            confirm: Default::default(),
            go: Default::default(),
            job: Default::default(),
            exit: Cell::new(false),
        };
        let mut app = App { shared, pages, current: 0, back: Vec::new(), palette: Default::default(), background: false, dark: true };
        if let Some(p) = page {
            match app.pages.iter().position(|x| x.id() == p) {
                Some(i) => app.current = i,
                None => app.shared.fail(format!("There is no page \"{p}\".")),
            }
        }
        app
    }

    pub fn settings(&self) -> Settings {
        self.shared.settings.borrow().clone()
    }

    pub fn wants_exit(&self) -> bool {
        self.shared.exit.get()
    }

    pub fn is_dark(&self) -> bool {
        self.dark
    }

    pub fn background(&self) -> Color32 {
        if self.dark { theme::DARK.bg } else { theme::LIGHT.bg }
    }

    /// Samples slowly while nobody can see the window.
    pub fn set_background(&mut self, hidden: bool) {
        let ms = self.shared.settings.borrow().interval_ms;
        self.shared.live.set_interval(if hidden && ms > 0 { ms.max(5000) } else { ms });
        self.background = hidden;
    }

    /// Work that must go on while the window is hidden.
    pub fn poll(&mut self) {
        for p in &mut self.pages {
            p.poll();
        }
    }

    fn open(&mut self, i: usize) {
        if i != self.current {
            self.back.push(self.current);
            if self.back.len() > 50 {
                self.back.remove(0);
            }
            self.current = i;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.dark = ui.visuals().dark_mode;
        self.keys(ui);
        self.sidebar(ui);
        self.job_pane(ui);
        let p = pal(ui);
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin { left: 22, right: 18, top: 16, bottom: 12 }))
            .show(ui, |ui| {
                let page = &mut self.pages[self.current];
                ui.horizontal(|ui| {
                    ui.heading(page.title());
                    ui.add_space(6.0);
                    page.header(ui, &self.shared);
                });
                ui.add_space(8.0);
                ui.push_id(page.id(), |ui| page.ui(ui, &self.shared));
            });
        self.confirm_dialog(ui);
        if let Some(to) = self.palette.ui(ui, &self.pages, &self.shared) {
            self.shared.go(to);
        }
        self.notices(ui);
        let go = self.shared.go.borrow_mut().take();
        if let Some(g) = go
            && let Some(i) = self.pages.iter().position(|x| x.id() == g.page)
        {
            self.open(i);
            self.pages[i].navigate(&g);
            ui.ctx().request_repaint();
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        let (find, back) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::CTRL, Key::K),
                i.consume_key(Modifiers::ALT, Key::ArrowLeft) || i.pointer.button_pressed(egui::PointerButton::Extra1),
            )
        });
        if find {
            self.palette.open();
        }
        if back && let Some(i) = self.back.pop() {
            self.current = i;
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
            self.pages[self.current].refresh(&self.shared);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        let frame = egui::Frame::new().fill(p.side).inner_margin(egui::Margin { left: 10, right: 10, top: 14, bottom: 10 });
        egui::Panel::left("nav").exact_size(196.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(bold("Tiny Diag Tool").size(15.0));
            });
            ui.add_space(10.0);
            if self.search_button(ui).clicked() {
                self.palette.open();
            }
            ui.add_space(8.0);
            egui::Panel::bottom("nav-foot").show_separator_line(false).frame(egui::Frame::new()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                if let Some(i) = self.pages.iter().position(|x| x.id() == "settings")
                    && nav_item(ui, icon::GEAR, "Settings", self.current == i).clicked()
                {
                    self.open(i);
                }
                self.rights(ui);
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let mut group = "";
                for i in 0..self.pages.len() {
                    let x = &self.pages[i];
                    if x.id() == "settings" {
                        continue;
                    }
                    if x.group() != group {
                        group = x.group();
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(RichText::new(group).small().color(p.muted));
                        });
                        ui.add_space(2.0);
                    }
                    if nav_item(ui, x.icon(), x.title(), self.current == i).clicked() {
                        self.open(i);
                    }
                }
            });
        });
    }

    fn search_button(&self, ui: &mut Ui) -> egui::Response {
        let p = pal(ui);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        let line = if resp.hovered() { p.muted } else { p.line };
        ui.painter().rect(r, 4.0, p.bg, Stroke::new(1.0, line), egui::StrokeKind::Inside);
        let f = egui::FontId::new(12.0, egui::FontFamily::Name(theme::ICON.into()));
        ui.painter().text(r.left_center() + vec2(10.0, 0.0), egui::Align2::LEFT_CENTER, icon::SEARCH, f, p.muted);
        ui.painter().text(r.left_center() + vec2(30.0, 0.0), egui::Align2::LEFT_CENTER, "Find anything", egui::FontId::proportional(13.0), p.muted);
        ui.painter().text(r.right_center() - vec2(9.0, 0.0), egui::Align2::RIGHT_CENTER, "Ctrl+K", egui::FontId::proportional(11.0), p.muted);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Find anything"));
        resp
    }

    fn rights(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        if token::is_elevated() {
            let system = is_system();
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(if system { "Running as SYSTEM" } else { "Running as administrator" }).small().color(pal(ui).muted));
            });
            return;
        }
        let button = egui::Button::new("Restart as administrator").min_size(vec2(ui.available_width(), 28.0));
        if ui.add(button).on_hover_text("Some data and most changes need administrator rights").clicked() {
            let page = format!("--page {}", self.pages[self.current].id());
            match token::restart_as_admin(&page) {
                Ok(()) => self.shared.exit.set(true),
                Err(e) => self.shared.fail(e),
            }
        }
    }

    fn job_pane(&mut self, ui: &mut Ui) {
        let Some(job) = self.shared.job.borrow().clone() else { return };
        let p = pal(ui);
        let mut close = false;
        egui::Panel::bottom("job")
            .default_size(230.0)
            .size_range(110.0..=600.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(p.panel).inner_margin(egui::Margin::symmetric(18, 10)))
            .show(ui, |ui| {
                fixed(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(bold(&job.title));
                        let time = crate::fmt::duration(job.elapsed().as_secs());
                        if job.running() {
                            spinner(ui);
                            muted(ui, time);
                            ui.ctx().request_repaint_after(Duration::from_millis(500));
                        } else if job.cancelled() {
                            ui.colored_label(p.warn, "Stopped");
                        } else if job.exit_code() == 0 {
                            ui.colored_label(p.good, format!("Finished in {time}"));
                        } else {
                            ui.colored_label(p.bad, format!("Ended with code {} after {time}", job.exit_code()));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if job.running() {
                                if ui.button("Stop").clicked() {
                                    job.cancel();
                                }
                            } else if icon_button(ui, icon::CLOSE, "Close output").clicked() {
                                close = true;
                            }
                            if ui.button("Copy output").clicked() {
                                ui.ctx().copy_text(job.output().to_string());
                            }
                        });
                    });
                    let text = job.output();
                    if job.running() && text.trim().is_empty() {
                        muted(ui, "Working. Some tools show their output only at the end.");
                    } else {
                        output(ui, &text);
                    }
                });
            });
        if close {
            *self.shared.job.borrow_mut() = None;
        }
    }

    fn confirm_dialog(&mut self, ui: &mut Ui) {
        let Some(c) = self.shared.confirm.borrow_mut().take() else { return };
        let mut answer = None;
        let m = egui::Modal::new("confirm".into()).frame(egui::Frame::popup(ui.style()).inner_margin(20.0)).show(ui.ctx(), |ui| {
            ui.set_width(430.0);
            ui.label(bold(&c.title).size(16.0));
            ui.add_space(4.0);
            ui.add(egui::Label::new(&c.text).wrap());
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, &c.verb).clicked() {
                    answer = Some(true);
                }
                let cancel = ui.button("Cancel");
                // Enter must not trigger something destructive by accident.
                if ui.memory(|m| m.focused().is_none()) {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    answer = Some(false);
                }
            });
        });
        if m.should_close() {
            answer = Some(false);
        }
        match answer {
            Some(true) => (c.action)(&self.shared),
            Some(false) => {}
            None => {
                let mut slot = self.shared.confirm.borrow_mut();
                if slot.is_none() {
                    *slot = Some(c);
                }
            }
        }
    }

    fn notices(&mut self, ui: &mut Ui) {
        let p = pal(ui);
        let mut l = self.shared.notices.lock().unwrap();
        // Errors stay until read; confirmations go by themselves.
        l.retain(|n| n.kind == Kind::Bad || n.at.elapsed() < Duration::from_secs(4));
        let extra = l.len().saturating_sub(4);
        l.drain(..extra);
        if l.is_empty() {
            return;
        }
        if l.iter().any(|n| n.kind == Kind::Good) {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        let mut close = None;
        egui::Area::new("notices".into()).order(egui::Order::Foreground).anchor(egui::Align2::RIGHT_BOTTOM, vec2(-18.0, -18.0)).show(
            ui.ctx(),
            |ui| {
                for (i, n) in l.iter().enumerate() {
                    let (ic, c) = if n.kind == Kind::Good { (icon::CHECK, p.good) } else { (icon::ERROR, p.bad) };
                    egui::Frame::popup(ui.style()).fill(p.panel).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_max_width(420.0);
                            ui.label(icon_text(ic, 14.0).color(c));
                            ui.add(egui::Label::new(&n.text).wrap());
                            if n.kind == Kind::Bad && icon_button(ui, icon::CLOSE, "Dismiss").clicked() {
                                close = Some(i);
                            }
                        });
                    });
                }
            },
        );
        if let Some(i) = close {
            l.remove(i);
        }
    }
}

thread_local! {
    static SYSTEM: bool = token::current_user().to_uppercase().ends_with("\\SYSTEM");
}

fn nav_item(ui: &mut Ui, ic: &str, text: &str, selected: bool) -> egui::Response {
    let p = pal(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::click());
    if selected {
        ui.painter().rect_filled(r, 4.0, p.raised);
    } else if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 4.0, p.panel);
    }
    let (ci, ct) = if selected { (p.accent, p.text) } else { (p.muted, p.text) };
    let f = egui::FontId::new(14.0, egui::FontFamily::Name(theme::ICON.into()));
    ui.painter().text(r.left_center() + vec2(18.0, 0.0), egui::Align2::CENTER_CENTER, ic, f, ci);
    ui.painter().text(r.left_center() + vec2(36.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(13.5), ct);
    resp.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, text));
    resp
}

/// Command output: monospace, selectable, follows the end.
pub fn output(ui: &mut Ui, s: &str) {
    // Laying out megabytes of text on every frame is slow; show the end.
    let cut = s.char_indices().rev().nth(120_000).map(|(i, _)| i).unwrap_or(0);
    let start = if cut == 0 { 0 } else { s[cut..].find('\n').map(|i| cut + i + 1).unwrap_or(cut) };
    egui::ScrollArea::both().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
        if start > 0 {
            muted(ui, "Earlier output is hidden. Copy output to get everything.");
        }
        ui.add(egui::Label::new(RichText::new(&s[start..]).monospace()).extend());
    });
}

pub fn is_system() -> bool {
    SYSTEM.with(|s| *s)
}
