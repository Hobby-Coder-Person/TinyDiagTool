//! TDT - Tiny Diag Tool.

pub mod cli;
pub mod collect;
pub mod fmt;
#[cfg(feature = "lab")]
pub mod lab;
pub mod live;
pub mod repair;
pub mod report;
pub mod serve;
pub mod shell;
pub mod sys;
pub mod tray;
pub mod ui;
