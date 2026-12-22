//! MediaDrop Music's own dark look: near-black panels and a violet accent.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x0b, 0x0b, 0x0f);
pub const PANEL: Color32 = Color32::from_rgb(0x15, 0x15, 0x1b);
pub const PANEL_HI: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x28);
pub const HOVER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x35);
pub const SELECTED: Color32 = Color32::from_rgb(0x33, 0x30, 0x48);
pub const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf5);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xa4, 0xa4, 0xb2);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6c, 0x6c, 0x7a);
pub const ACCENT: Color32 = Color32::from_rgb(0xa7, 0x8b, 0xfa);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x6d, 0x4f, 0xd8);
pub const DANGER: Color32 = Color32::from_rgb(0xf8, 0x71, 0x71);
pub const WARNING: Color32 = Color32::from_rgb(0xf5, 0xb9, 0x4a);

pub const RADIUS: u8 = 8;

pub fn setup(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL_HI;
    v.extreme_bg_color = Color32::from_rgb(0x24, 0x24, 0x2e);
    v.faint_bg_color = PANEL;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = ACCENT_DARK;
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x30, 0x30, 0x3c));
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = PANEL;
    w.noninteractive.weak_bg_fill = PANEL;
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
    w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(0x26, 0x26, 0x30));
    for (s, bg) in [(&mut w.inactive, PANEL_HI), (&mut w.hovered, HOVER), (&mut w.active, SELECTED), (&mut w.open, HOVER)] {
        s.bg_fill = bg;
        s.weak_bg_fill = bg;
        s.corner_radius = CornerRadius::same(6);
        s.bg_stroke = Stroke::NONE;
    }
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.fg_stroke = Stroke::new(1.5, TEXT);
    w.active.fg_stroke = Stroke::new(1.5, TEXT);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating = true;
        s.interaction.selectable_labels = false;
    });
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Strong text (headers, titles) uses the bundled bold-looking font when available.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Loads Segoe UI (regular, semibold, bold) from Windows when present.
pub fn fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut load = |name: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                defs.font_data.insert(name.to_string(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = load("ui", "segoeui.ttf");
    let bold = load("ui-bold", "segoeuib.ttf") || load("ui-bold", "seguisb.ttf");
    let symbols = load("ui-symbols", "seguisym.ttf");
    let emoji = load("ui-emoji", "seguiemj.ttf");
    let cjk = load("ui-cjk", "msyh.ttc") || load("ui-cjk", "YuGothM.ttc");
    let prop = defs.families.entry(FontFamily::Proportional).or_default();
    let mut fallbacks = Vec::new();
    if symbols {
        fallbacks.push("ui-symbols".to_string());
    }
    if emoji {
        fallbacks.push("ui-emoji".to_string());
    }
    if cjk {
        fallbacks.push("ui-cjk".to_string());
    }
    if regular {
        prop.insert(0, "ui".into());
    }
    prop.extend(fallbacks.clone());
    let mut bold_fam: Vec<String> = Vec::new();
    if bold {
        bold_fam.push("ui-bold".into());
    }
    bold_fam.extend(defs.families[&FontFamily::Proportional].iter().cloned());
    defs.families.insert(FontFamily::Name("bold".into()), bold_fam);
    ctx.set_fonts(defs);
}

pub fn fmt_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// "1 h 23 min", "12 min".
pub fn fmt_total(ms: i64) -> String {
    let min = (ms.max(0) + 30_000) / 60_000;
    if min >= 60 { format!("{} h {} min", min / 60, min % 60) } else { format!("{min} min") }
}
