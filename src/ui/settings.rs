//! Preferences, kept beside the EXE (portable) or in the user profile.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Look {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    pub zoom: f32,
    /// Sampling interval; 0 pauses.
    pub interval_ms: u64,
    pub event_days: u32,
    pub tray: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { look: Look::System, zoom: 1.0, interval_ms: 1000, event_days: 7, tray: false }
    }
}

const FILE: &str = "TinyDiagTool.json";

fn portable() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(FILE))
}

fn profile() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("TinyDiagTool").join(FILE))
}

impl Settings {
    /// A file beside the EXE wins, so a USB stick carries its own settings.
    pub fn path() -> Option<PathBuf> {
        portable().filter(|p| p.exists()).or_else(profile)
    }

    pub fn load() -> Settings {
        let mut s: Settings = Self::path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        s.zoom = if s.zoom.is_finite() { s.zoom.clamp(0.75, 2.0) } else { 1.0 };
        s.event_days = s.event_days.clamp(1, 365);
        if s.interval_ms != 0 {
            s.interval_ms = s.interval_ms.clamp(500, 10_000);
        }
        s
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::path().ok_or("There is no place for settings.")?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, serde_json::to_vec_pretty(self).unwrap_or_default()).map_err(|e| format!("{}: {e}", p.display()))
    }

    pub fn is_portable() -> bool {
        portable().is_some_and(|p| p.exists())
    }

    pub fn set_portable(&self, on: bool) -> Result<(), String> {
        let p = portable().ok_or("The program folder is unknown.")?;
        if on {
            std::fs::write(&p, serde_json::to_vec_pretty(self).unwrap_or_default()).map_err(|e| format!("{}: {e}", p.display()))
        } else {
            std::fs::remove_file(&p).map_err(|e| e.to_string())?;
            self.save()
        }
    }

    pub fn apply(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.look {
            Look::System => egui::ThemePreference::System,
            Look::Light => egui::ThemePreference::Light,
            Look::Dark => egui::ThemePreference::Dark,
        });
        ctx.set_zoom_factor(self.zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_and_missing_fields() {
        let s: Settings = serde_json::from_str("{\"tray\":true,\"future\":1}").unwrap();
        assert_eq!(s, Settings { tray: true, ..Default::default() });
    }
}
