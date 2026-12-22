//! Small drawing helpers: covers, mosaics, text that fits.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Response, Sense, Ui};

use crate::covers::Covers;
use crate::icons::{self, Icon};
use crate::theme;

/// A colour picked from a string, for covers without artwork.
pub fn seed_color(seed: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in seed.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    let c: Color32 = egui::ecolor::Hsva::new(hue, 0.45, 0.42, 1.0).into();
    c
}

/// Paints a cover (or a placeholder) in `rect`.
pub fn cover_at(ui: &Ui, covers: &mut Covers, rect: Rect, key: Option<&str>, seed: &str, radius: f32) {
    let size = crate::covers::size_for(rect.width() * ui.ctx().pixels_per_point());
    match covers.get(key, size) {
        Some(tex) => {
            // Centre crop, like Android's ContentScale.Crop: video thumbnails are 16:9.
            let [w, h] = tex.resolution();
            egui::Image::from_texture(&tex).uv(crop_uv(w as f32 / h.max(1) as f32, rect.aspect_ratio())).corner_radius(radius).paint_at(ui, rect);
        }
        None => {
            let c = seed_color(seed);
            ui.painter().rect_filled(rect, radius, c);
            let inner = Rect::from_center_size(rect.center(), rect.size() * 0.42);
            icons::paint(ui.painter(), inner, Icon::Music, Color32::from_white_alpha(140));
        }
    }
}

/// The part of an image (aspect `img` = w / h) that fills a box of aspect `target`, centred.
pub fn crop_uv(img: f32, target: f32) -> Rect {
    if !(img > 0.0 && target > 0.0) {
        return Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    if img > target {
        // Wider than the box: cut the sides.
        let f = target / img;
        Rect::from_min_max(egui::pos2((1.0 - f) / 2.0, 0.0), egui::pos2((1.0 + f) / 2.0, 1.0))
    } else {
        let f = img / target;
        Rect::from_min_max(egui::pos2(0.0, (1.0 - f) / 2.0), egui::pos2(1.0, (1.0 + f) / 2.0))
    }
}

/// Up to four covers in a 2×2 grid (one cover fills the square).
pub fn mosaic_at(ui: &Ui, covers: &mut Covers, rect: Rect, keys: &[String], seed: &str, radius: f32) {
    if keys.len() < 4 {
        cover_at(ui, covers, rect, keys.first().map(String::as_str), seed, radius);
        return;
    }
    let h = rect.size() / 2.0;
    for (i, k) in keys.iter().take(4).enumerate() {
        let min = rect.min + vec2((i % 2) as f32 * h.x, (i / 2) as f32 * h.y);
        cover_at(ui, covers, Rect::from_min_size(min, h), Some(k), seed, 0.0);
    }
}

/// The gradient heart tile of Liked Songs.
pub fn liked_tile(ui: &Ui, rect: Rect, radius: f32) {
    ui.painter().rect_filled(rect, radius, theme::ACCENT_DARK);
    let mut mesh = egui::Mesh::default();
    let top = Color32::from_rgb(0x4c, 0x2c, 0xc4);
    let bottom = Color32::from_rgb(0xb9, 0xa6, 0xff);
    let r = rect.shrink(radius * 0.3);
    mesh.colored_vertex(r.left_top(), top);
    mesh.colored_vertex(r.right_top(), top);
    mesh.colored_vertex(r.right_bottom(), bottom);
    mesh.colored_vertex(r.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), rect.size() * 0.45), Icon::HeartFilled, Color32::WHITE);
}

/// Text clipped to `max_w` with an ellipsis. Returns the response of the text area.
pub fn text_fit(ui: &mut Ui, text: &str, font: FontId, color: Color32, max_w: f32, sense: Sense) -> Response {
    let galley = fit_galley(ui, text, font, color, max_w);
    let (rect, resp) = ui.allocate_exact_size(galley.size(), sense);
    ui.painter().galley(rect.min, galley, color);
    resp
}

pub fn fit_galley(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(10.0));
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// Paints text clipped to `max_w` at `pos` (left-centre anchor).
pub fn paint_fit(ui: &Ui, pos: egui::Pos2, text: &str, font: FontId, color: Color32, max_w: f32) -> Rect {
    let g = fit_galley(ui, text, font, color, max_w);
    let rect = Align2::LEFT_CENTER.anchor_size(pos, g.size());
    ui.painter().galley(rect.min, g, color);
    rect
}

/// A pill-shaped button.
pub fn pill(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let font = theme::font(13.0);
    let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, if selected { Color32::BLACK } else { theme::TEXT }));
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(24.0, 12.0), Sense::click());
    let fill = if selected {
        theme::TEXT
    } else if resp.hovered() {
        theme::HOVER
    } else {
        theme::PANEL_HI
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, theme::TEXT);
    super::probe::label(ui, &resp, egui::Role::Button, &format!("pill:{text}"));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A primary action button in the accent colour.
pub fn accent_button(ui: &mut Ui, text: &str) -> Response {
    let font = theme::bold(14.0);
    let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, Color32::BLACK));
    let (rect, resp) = ui.allocate_exact_size(g.size() + vec2(32.0, 16.0), Sense::click());
    let fill = if resp.hovered() { theme::ACCENT.gamma_multiply(1.1) } else { theme::ACCENT };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, Color32::BLACK);
    super::probe::label(ui, &resp, egui::Role::Button, text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A section title with an optional "Show all" link on the right.
pub fn section_title(ui: &mut Ui, title: &str, link: Option<&str>) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        let t = ui.label(egui::RichText::new(title).font(theme::bold(22.0)).color(theme::TEXT));
        super::probe::record(ui, &format!("Section: {title}"), t.rect);
        if let Some(l) = link {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui.add(egui::Label::new(egui::RichText::new(l).font(theme::bold(13.0)).color(theme::TEXT_DIM)).sense(Sense::click()));
                if r.hovered() {
                    ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], (1.0, theme::TEXT_DIM));
                }
                super::probe::record(ui, &format!("{l}: {title}"), r.rect);
                clicked = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            });
        }
    });
    clicked
}

pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, body: &str) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
        icons::paint(ui.painter(), r, icon, theme::TEXT_FAINT);
        ui.add_space(8.0);
        ui.label(egui::RichText::new(title).font(theme::bold(20.0)));
        ui.add_space(4.0);
        ui.label(egui::RichText::new(body).color(theme::TEXT_DIM));
    });
}

pub fn hline(ui: &Ui, y: f32, x0: f32, x1: f32) {
    ui.painter().line_segment([pos2(x0, y), pos2(x1, y)], (1.0, Color32::from_rgb(0x2a, 0x2a, 0x34)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_are_centre_cropped() {
        // 16:9 into a square: keep the middle 9/16 of the width, all the height.
        let uv = crop_uv(16.0 / 9.0, 1.0);
        assert!((uv.min.x - 0.21875).abs() < 1e-4 && (uv.max.x - 0.78125).abs() < 1e-4);
        assert_eq!((0.0, 1.0), (uv.min.y, uv.max.y));
        // Portrait into a square: keep the middle of the height.
        let uv = crop_uv(0.5, 1.0);
        assert_eq!((0.25, 0.75), (uv.min.y, uv.max.y));
        // Square: everything.
        assert_eq!(Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), crop_uv(1.0, 1.0));
    }
}
