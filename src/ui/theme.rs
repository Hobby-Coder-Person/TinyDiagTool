//! Colours, fonts and spacing.

use egui::{Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    /// Text on an accent-filled control.
    pub on_accent: Color32,
    pub select: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub bad: Color32,
    /// Chart colours: receive/read and send/write.
    pub blue: Color32,
    pub orange: Color32,
}

const fn c(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const DARK: Palette = Palette {
    bg: c(0x15181C),
    side: c(0x101316),
    panel: c(0x1B1F24),
    raised: c(0x272C33),
    line: c(0x2C323A),
    text: c(0xE4E7EB),
    muted: c(0x98A2AE),
    accent: c(0x5AA9F5),
    on_accent: c(0x0A1420),
    select: c(0x213A54),
    good: c(0x62C48B),
    warn: c(0xE6AF45),
    bad: c(0xF27878),
    blue: c(0x5AA9F5),
    orange: c(0xE8925A),
};

pub const LIGHT: Palette = Palette {
    bg: c(0xF6F7F9),
    side: c(0xECEEF1),
    panel: c(0xFFFFFF),
    raised: c(0xE6E9ED),
    line: c(0xD9DDE3),
    text: c(0x1B1F24),
    muted: c(0x59636F),
    accent: c(0x0B62B8),
    on_accent: c(0xFFFFFF),
    select: c(0xD2E4F7),
    good: c(0x19743D),
    warn: c(0x8C5A00),
    bad: c(0xBC2A2A),
    blue: c(0x0B62B8),
    orange: c(0xB4521A),
};

pub fn palette(v: &Visuals) -> &'static Palette {
    if v.dark_mode { &DARK } else { &LIGHT }
}

pub fn pal(ui: &egui::Ui) -> &'static Palette {
    palette(ui.visuals())
}

pub const ICON: &str = "icons";
pub const BOLD: &str = "bold";

/// Glyphs of Segoe Fluent Icons / Segoe MDL2 Assets, which every supported Windows has.
pub mod icon {
    pub const HOME: &str = "\u{E80F}";
    pub const PULSE: &str = "\u{E9D9}";
    pub const GEAR: &str = "\u{E713}";
    pub const POWER: &str = "\u{E7E8}";
    pub const CHIP: &str = "\u{E950}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const NETWORK: &str = "\u{E968}";
    pub const PC: &str = "\u{E977}";
    pub const DRIVE: &str = "\u{EDA2}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const APPS: &str = "\u{E71D}";
    pub const PEOPLE: &str = "\u{E716}";
    pub const REPAIR: &str = "\u{E90F}";
    pub const TERMINAL: &str = "\u{E756}";
    pub const WINDOWS: &str = "\u{E7C4}";
    pub const LAB: &str = "\u{EA86}";
    pub const REPORT: &str = "\u{E9F9}";
    pub const SEARCH: &str = "\u{E721}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const CLOSE: &str = "\u{E711}";
    pub const CHECK: &str = "\u{E73E}";
    pub const INFO: &str = "\u{E946}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const ERROR: &str = "\u{E783}";
    pub const ADMIN: &str = "\u{E7EF}";
    pub const PAUSE: &str = "\u{E769}";
    pub const PLAY: &str = "\u{E768}";
    pub const STOP: &str = "\u{E71A}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const DOWN: &str = "\u{E70D}";
    pub const UP: &str = "\u{E70E}";
    pub const BACK: &str = "\u{E72B}";
    pub const DISCONNECT: &str = "\u{E8CD}";
    pub const RECORD: &str = "\u{E7C8}";
}

/// Maps a font file instead of reading it. Asian fallback fonts have 10 to
/// 20 MB each, of which usually nothing is ever touched.
fn map_font(name: &str) -> Option<&'static [u8]> {
    use crate::sys::{Handle, wide};
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Memory::*;
    let p = wide(&format!("{}\\Fonts\\{name}", crate::sys::windows_dir()));
    unsafe {
        let f = CreateFileW(
            windows::core::PCWSTR(p.as_ptr()),
            FILE_GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
        .ok()?;
        let f = Handle(f);
        let mut size = 0;
        GetFileSizeEx(f.raw(), &mut size).ok()?;
        let m = Handle(CreateFileMappingW(f.raw(), None, PAGE_READONLY, 0, 0, None).ok()?);
        let v = MapViewOfFile(m.raw(), FILE_MAP_READ, 0, 0, 0);
        // The view stays for the lifetime of the process.
        (!v.Value.is_null() && size > 0).then(|| std::slice::from_raw_parts(v.Value as *const u8, size as usize))
    }
}

pub fn install_fonts(ctx: &Context) {
    // Starts empty of files: everything comes from Windows itself.
    let mut f = FontDefinitions::empty();
    let mut chain = |family: FontFamily, files: &[&str]| {
        let mut names = Vec::new();
        for file in files {
            if !f.font_data.contains_key(*file) {
                let Some(d) = map_font(file) else { continue };
                let mut font = FontData::from_static(d);
                if *file == "consola.ttf" {
                    // Consolas sits higher than Segoe UI in the same row.
                    font.tweak.y_offset_factor = 0.12;
                }
                f.font_data.insert(file.to_string(), Arc::new(font));
            }
            names.push(file.to_string());
        }
        f.families.insert(family, names);
    };
    const REST: [&str; 5] = ["segmdl2.ttf", "seguisym.ttf", "msyh.ttc", "malgun.ttf", "YuGothR.ttc"];
    let with = |first: &[&'static str]| -> Vec<&'static str> { first.iter().copied().chain(REST).collect() };
    chain(FontFamily::Proportional, &with(&["segoeui.ttf"]));
    chain(FontFamily::Name(BOLD.into()), &with(&["seguisb.ttf", "segoeui.ttf"]));
    chain(FontFamily::Monospace, &with(&["consola.ttf", "segoeui.ttf"]));
    chain(FontFamily::Name(ICON.into()), &["SegoeIcons.ttf", "segmdl2.ttf", "segoeui.ttf"]);
    ctx.set_fonts(f);
}

fn visuals(p: &Palette, dark: bool) -> Visuals {
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    let round = CornerRadius::same(4);
    v.override_text_color = None;
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.extreme_bg_color = if dark { p.side } else { p.panel };
    v.text_edit_bg_color = Some(if dark { p.side } else { p.panel });
    v.faint_bg_color = if dark { c(0x181C20) } else { c(0xF9FAFB) };
    v.code_bg_color = p.raised;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.bad;
    v.selection.bg_fill = p.select;
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.weak_text_color = Some(p.muted);
    v.striped = false;
    v.slider_trailing_fill = true;
    let w = &mut v.widgets;
    for (s, fill, line) in [
        (&mut w.noninteractive, p.bg, p.line),
        (&mut w.inactive, p.raised, p.raised),
        (&mut w.hovered, p.raised.lerp_to_gamma(p.text, 0.10), p.raised.lerp_to_gamma(p.text, 0.10)),
        (&mut w.active, p.raised.lerp_to_gamma(p.text, 0.18), p.accent),
        (&mut w.open, p.raised, p.line),
    ] {
        s.bg_fill = fill;
        s.weak_bg_fill = fill;
        s.bg_stroke = Stroke::new(1.0, line);
        s.fg_stroke = Stroke::new(1.0, p.text);
        s.corner_radius = round;
        s.expansion = 0.0;
    }
    // Text fields need a visible edge even when idle.
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.raised.lerp_to_gamma(p.muted, if dark { 0.18 } else { 0.35 }));
    v
}

pub fn install(ctx: &Context) {
    install_fonts(ctx);
    ctx.set_visuals_of(Theme::Dark, visuals(&DARK, true));
    ctx.set_visuals_of(Theme::Light, visuals(&LIGHT, false));
    ctx.all_styles_mut(|s| {
        let bold = FontFamily::Name(BOLD.into());
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(13.5)),
            (TextStyle::Button, FontId::proportional(13.5)),
            (TextStyle::Monospace, FontId::monospace(12.5)),
            (TextStyle::Heading, FontId::new(20.0, bold)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 9.0;
        s.interaction.tooltip_delay = 0.35;
        s.animation_time = 0.08;
        s.interaction.selectable_labels = true;
    });
}
