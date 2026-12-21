//! Icons drawn with vector shapes (no icon font, no bundled artwork).

use egui::{epaint::PathShape, pos2, vec2, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // More and Sync are used by later screens.
pub enum Icon {
    Play,
    Pause,
    Next,
    Previous,
    Shuffle,
    Repeat,
    RepeatOne,
    Heart,
    HeartFilled,
    Home,
    Search,
    Download,
    Settings,
    Queue,
    Lyrics,
    Volume,
    VolumeMute,
    Timer,
    Back,
    Forward,
    Plus,
    More,
    Library,
    Close,
    Sync,
    Stats,
    Music,
    Folder,
    NowPlaying,
    Phone,
    Expand,
}

fn line(p: &Painter, a: Pos2, b: Pos2, s: Stroke) {
    p.line_segment([a, b], s);
}

fn poly(p: &Painter, pts: Vec<Pos2>, fill: Color32) {
    p.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
}

fn open_path(p: &Painter, pts: Vec<Pos2>, s: Stroke) {
    p.add(Shape::Path(PathShape::line(pts, s)));
}

fn arc(c: Pos2, r: f32, a0: f32, a1: f32, n: usize) -> Vec<Pos2> {
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        c + vec2(a.cos(), a.sin()) * r
    }).collect()
}

/// Paints `icon` in `rect` (a square) with `color`.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let u = s / 24.0; // the icons are designed on a 24-unit grid
    let at = |x: f32, y: f32| pos2(c.x + (x - 12.0) * u, c.y + (y - 12.0) * u);
    let st = Stroke::new((2.0 * u).max(1.2), color);
    match icon {
        Icon::Play => poly(p, vec![at(7.0, 4.5), at(19.5, 12.0), at(7.0, 19.5)], color),
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(at(6.5, 4.5), at(10.0, 19.5)), u, color);
            p.rect_filled(Rect::from_min_max(at(14.0, 4.5), at(17.5, 19.5)), u, color);
        }
        Icon::Next => {
            poly(p, vec![at(5.0, 5.0), at(16.0, 12.0), at(5.0, 19.0)], color);
            p.rect_filled(Rect::from_min_max(at(16.5, 5.0), at(19.0, 19.0)), 0.0, color);
        }
        Icon::Previous => {
            poly(p, vec![at(19.0, 5.0), at(19.0, 19.0), at(8.0, 12.0)], color);
            p.rect_filled(Rect::from_min_max(at(5.0, 5.0), at(7.5, 19.0)), 0.0, color);
        }
        Icon::Shuffle => {
            open_path(p, vec![at(3.0, 7.0), at(7.0, 7.0), at(15.0, 17.0), at(20.0, 17.0)], st);
            open_path(p, vec![at(3.0, 17.0), at(7.0, 17.0), at(15.0, 7.0), at(20.0, 7.0)], st);
            open_path(p, vec![at(17.0, 4.0), at(20.5, 7.0), at(17.0, 10.0)], st);
            open_path(p, vec![at(17.0, 14.0), at(20.5, 17.0), at(17.0, 20.0)], st);
        }
        Icon::Repeat | Icon::RepeatOne => {
            open_path(p, vec![at(4.0, 13.0), at(4.0, 7.5), at(19.0, 7.5)], st);
            open_path(p, vec![at(16.0, 4.5), at(19.5, 7.5), at(16.0, 10.5)], st);
            open_path(p, vec![at(20.0, 11.0), at(20.0, 16.5), at(5.0, 16.5)], st);
            open_path(p, vec![at(8.0, 13.5), at(4.5, 16.5), at(8.0, 19.5)], st);
            if icon == Icon::RepeatOne {
                p.circle_filled(at(12.0, 12.0), 3.6 * u, color);
                p.text(at(12.0, 12.1), egui::Align2::CENTER_CENTER, "1", egui::FontId::proportional(5.5 * u), Color32::BLACK);
            }
        }
        Icon::Heart | Icon::HeartFilled => {
            let mut pts = arc(at(8.0, 9.0), 4.5 * u, std::f32::consts::PI * 0.75, std::f32::consts::PI * 2.0, 10);
            pts.extend(arc(at(16.0, 9.0), 4.5 * u, std::f32::consts::PI, std::f32::consts::PI * 2.25, 10));
            pts.push(at(12.0, 20.0));
            if icon == Icon::HeartFilled {
                // Two convex halves.
                let mut left = arc(at(8.0, 9.0), 4.5 * u, std::f32::consts::PI * 0.75, std::f32::consts::PI * 2.0, 10);
                left.push(at(12.0, 20.0));
                poly(p, left, color);
                let mut right = vec![at(12.0, 9.0)];
                right.extend(arc(at(16.0, 9.0), 4.5 * u, std::f32::consts::PI, std::f32::consts::PI * 2.25, 10));
                right.push(at(12.0, 20.0));
                poly(p, right, color);
                poly(p, vec![at(7.0, 12.0), at(12.0, 8.5), at(17.0, 12.0), at(12.0, 20.0)], color);
            } else {
                pts.push(pts[0]);
                open_path(p, pts, Stroke::new(st.width * 0.9, color));
            }
        }
        Icon::Home => {
            open_path(p, vec![at(3.5, 11.5), at(12.0, 4.0), at(20.5, 11.5)], st);
            open_path(p, vec![at(6.0, 10.0), at(6.0, 20.0), at(18.0, 20.0), at(18.0, 10.0)], st);
        }
        Icon::Search => {
            p.circle_stroke(at(10.5, 10.5), 6.0 * u, st);
            line(p, at(15.0, 15.0), at(20.0, 20.0), st);
        }
        Icon::Download => {
            line(p, at(12.0, 3.5), at(12.0, 15.0), st);
            open_path(p, vec![at(7.0, 10.5), at(12.0, 15.5), at(17.0, 10.5)], st);
            open_path(p, vec![at(4.5, 16.0), at(4.5, 20.0), at(19.5, 20.0), at(19.5, 16.0)], st);
        }
        Icon::Settings => {
            p.circle_stroke(at(12.0, 12.0), 3.0 * u, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                line(p, c + d * 6.5 * u, c + d * 9.5 * u, Stroke::new(st.width * 1.4, color));
            }
            p.circle_stroke(at(12.0, 12.0), 6.5 * u, st);
        }
        Icon::Queue => {
            for y in [6.0, 11.0, 16.0] {
                line(p, at(4.0, y), at(15.0, y), st);
            }
            poly(p, vec![at(17.0, 13.0), at(21.0, 16.0), at(17.0, 19.0)], color);
        }
        Icon::Lyrics => {
            let r = Rect::from_min_max(at(4.0, 4.5), at(20.0, 16.5));
            p.rect_stroke(r, 2.0 * u, st, egui::StrokeKind::Middle);
            open_path(p, vec![at(8.0, 16.5), at(8.0, 20.5), at(12.0, 16.5)], st);
            line(p, at(8.0, 9.0), at(16.0, 9.0), st);
            line(p, at(8.0, 12.5), at(13.5, 12.5), st);
        }
        Icon::Volume | Icon::VolumeMute => {
            poly(p, vec![at(3.5, 9.0), at(8.0, 9.0), at(13.0, 4.5), at(13.0, 19.5), at(8.0, 15.0), at(3.5, 15.0)], color);
            if icon == Icon::Volume {
                open_path(p, arc(at(13.0, 12.0), 4.0 * u, -0.9, 0.9, 8), st);
                open_path(p, arc(at(13.0, 12.0), 7.5 * u, -0.9, 0.9, 10), st);
            } else {
                line(p, at(16.0, 9.0), at(21.0, 15.0), st);
                line(p, at(21.0, 9.0), at(16.0, 15.0), st);
            }
        }
        Icon::Timer => {
            p.circle_stroke(at(12.0, 13.0), 7.5 * u, st);
            line(p, at(12.0, 13.0), at(12.0, 8.5), st);
            line(p, at(12.0, 13.0), at(15.0, 15.0), st);
            line(p, at(9.5, 3.0), at(14.5, 3.0), st);
        }
        Icon::Back => open_path(p, vec![at(15.0, 4.5), at(7.5, 12.0), at(15.0, 19.5)], st),
        Icon::Forward => open_path(p, vec![at(9.0, 4.5), at(16.5, 12.0), at(9.0, 19.5)], st),
        Icon::Plus => {
            line(p, at(12.0, 5.0), at(12.0, 19.0), st);
            line(p, at(5.0, 12.0), at(19.0, 12.0), st);
        }
        Icon::More => {
            for x in [5.5, 12.0, 18.5] {
                p.circle_filled(at(x, 12.0), 1.7 * u, color);
            }
        }
        Icon::Library => {
            line(p, at(5.0, 4.0), at(5.0, 20.0), st);
            line(p, at(10.0, 4.0), at(10.0, 20.0), st);
            line(p, at(14.0, 5.0), at(19.5, 19.5), st);
        }
        Icon::Close => {
            line(p, at(6.0, 6.0), at(18.0, 18.0), st);
            line(p, at(18.0, 6.0), at(6.0, 18.0), st);
        }
        Icon::Sync => {
            open_path(p, arc(at(12.0, 12.0), 7.5 * u, 3.6, 6.0, 12), st);
            open_path(p, arc(at(12.0, 12.0), 7.5 * u, 0.45, 2.85, 12), st);
            poly(p, vec![at(17.5, 4.0), at(21.0, 9.5), at(15.0, 9.5)], color);
            poly(p, vec![at(6.5, 20.0), at(3.0, 14.5), at(9.0, 14.5)], color);
        }
        Icon::Phone => {
            p.rect_stroke(Rect::from_min_max(at(7.0, 3.0), at(17.0, 21.0)), 2.5 * u, st, egui::StrokeKind::Middle);
            line(p, at(10.5, 17.5), at(13.5, 17.5), st);
        }
        Icon::Stats => {
            for (x, h) in [(6.0, 7.0), (12.0, 13.0), (18.0, 10.0)] {
                p.rect_filled(Rect::from_min_max(at(x - 2.0, 20.0 - h), at(x + 2.0, 20.0)), u, color);
            }
        }
        Icon::Music => {
            p.circle_filled(at(8.0, 17.0), 3.0 * u, color);
            p.circle_filled(at(17.0, 15.0), 3.0 * u, color);
            line(p, at(10.6, 17.0), at(10.6, 6.0), st);
            line(p, at(19.6, 15.0), at(19.6, 4.0), st);
            line(p, at(10.6, 6.5), at(19.6, 4.0), Stroke::new(st.width * 1.6, color));
        }
        Icon::Folder => {
            open_path(p, vec![at(3.5, 7.0), at(3.5, 19.0), at(20.5, 19.0), at(20.5, 8.5), at(11.0, 8.5), at(9.0, 6.0), at(3.5, 6.0), at(3.5, 7.0)], st);
        }
        Icon::Expand => {
            open_path(p, vec![at(13.5, 5.0), at(19.0, 5.0), at(19.0, 10.5)], st);
            line(p, at(19.0, 5.0), at(12.5, 11.5), st);
            open_path(p, vec![at(10.5, 19.0), at(5.0, 19.0), at(5.0, 13.5)], st);
            line(p, at(5.0, 19.0), at(11.5, 12.5), st);
        }
        Icon::NowPlaying => {
            for (x, h) in [(6.0, 10.0), (10.0, 15.0), (14.0, 7.0), (18.0, 12.0)] {
                p.rect_filled(Rect::from_min_max(at(x - 1.3, 19.0 - h), at(x + 1.3, 19.0)), u, color);
            }
        }
    }
}

/// A clickable icon. `active` draws it in the accent colour.
pub fn button(ui: &mut Ui, icon: Icon, size: f32, active: bool, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size + 12.0), Sense::click());
    let color = if active {
        crate::theme::ACCENT
    } else if resp.hovered() {
        crate::theme::TEXT
    } else {
        crate::theme::TEXT_DIM
    };
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, crate::theme::HOVER.gamma_multiply(0.6));
    }
    paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(size)), icon, color);
    if active {
        ui.painter().circle_filled(pos2(rect.center().x, rect.bottom() - 2.0), 1.8, crate::theme::ACCENT);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::ui::probe::label(ui, &resp, egui::Role::Button, tooltip);
    if tooltip.is_empty() { resp } else { resp.on_hover_text(tooltip) }
}

/// A round filled button (play/pause).
pub fn round_button(ui: &mut Ui, icon: Icon, diameter: f32, fill: Color32, fg: Color32, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    let grow = if resp.hovered() { 1.04 } else { 1.0 };
    ui.painter().circle_filled(rect.center(), diameter / 2.0 * grow, fill);
    let inner = Rect::from_center_size(rect.center() + vec2(if icon == Icon::Play { diameter * 0.03 } else { 0.0 }, 0.0), Vec2::splat(diameter * 0.5));
    paint(ui.painter(), inner, icon, fg);
    crate::ui::probe::label(ui, &resp, egui::Role::Button, tooltip);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip)
}
