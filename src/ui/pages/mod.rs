//! One module per page.

mod accounts;
mod console;
mod drivers;
mod events;
mod hardware;
#[cfg(feature = "lab")]
mod macros;
mod network;
mod overview;
mod process_detail;
mod processes;
mod repairs;
mod security;
mod services;
mod settings_page;
mod software;
mod startup;
mod storage;
#[cfg(feature = "lab")]
mod values;
mod windows;

pub(crate) use super::theme::{icon, pal};
pub(crate) use super::widgets::*;
pub(crate) use super::{Goto, Shared, Watch};
pub(crate) use crate::fmt;
pub(crate) use crate::sys::task::Loader;
pub(crate) use egui::Ui;
pub(crate) use std::sync::Arc;

pub trait Page {
    /// Used by `--page` and links between pages.
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn icon(&self) -> &'static str;
    fn group(&self) -> &'static str {
        ""
    }
    /// Extra words for the Ctrl+K search, lower case.
    fn keywords(&self) -> &'static str {
        ""
    }
    /// Controls beside the title.
    fn header(&mut self, _ui: &mut Ui, _s: &Shared) {}
    fn ui(&mut self, ui: &mut Ui, s: &Shared);
    /// F5
    fn refresh(&mut self, _s: &Shared) {}
    fn navigate(&mut self, _g: &Goto) {}
    /// Called on background events even when the page is not shown.
    fn poll(&mut self) {}
}

pub fn all() -> Vec<Box<dyn Page>> {
    vec![
        Box::new(overview::Overview::default()),
        Box::new(processes::Processes::default()),
        Box::new(services::Services::default()),
        Box::new(startup::Startup::default()),
        Box::new(drivers::Drivers::default()),
        Box::new(events::Events::default()),
        Box::new(hardware::Hardware::default()),
        Box::new(storage::Storage::default()),
        Box::new(network::Network::default()),
        Box::new(security::Security::default()),
        Box::new(software::Software::default()),
        Box::new(accounts::Accounts::default()),
        Box::new(repairs::Repairs),
        Box::new(console::Console::default()),
        Box::new(windows::Windows::default()),
        #[cfg(feature = "lab")]
        Box::new(macros::Macros::default()),
        Box::new(settings_page::SettingsPage),
    ]
}

/// Contents aligned to the right edge; the first one is outermost.
pub fn right<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), f).inner
}

/// True when Enter was pressed in this text field.
pub fn entered(ui: &Ui, r: &egui::Response) -> bool {
    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Reload button with a busy sign. True when clicked.
pub fn reload(ui: &mut Ui, busy: bool) -> bool {
    if busy {
        spinner(ui);
        false
    } else {
        icon_button(ui, icon::REFRESH, "Reload (F5)").clicked()
    }
}
