//! Labels of widgets: their accessible name and, while a self-test runs, where they are on
//! screen, so the self-test clicks real widgets by name instead of hard-coded pixels.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use egui::{Rect, Response, Role, Ui, WidgetInfo, WidgetText};

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Labelled widgets of the frame being drawn (cleared when a frame starts).
static WIDGETS: Mutex<Vec<(String, Rect)>> = Mutex::new(Vec::new());

/// Turns recording on (self-test mode).
pub fn enable() {
    ENABLED.store(true, Ordering::SeqCst);
}

pub fn begin_frame() {
    if ENABLED.load(Ordering::Relaxed) {
        WIDGETS.lock().unwrap().clear();
    }
}

/// Records where a widget is (its visible part), when recording is on.
pub fn record(ui: &Ui, text: &str, rect: Rect) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let visible = rect.intersect(ui.clip_rect());
    if visible.is_positive() {
        WIDGETS.lock().unwrap().push((text.to_string(), visible));
    }
}

/// Gives the widget an accessible name and records it.
pub fn label(ui: &Ui, resp: &Response, role: Role, text: &str) {
    resp.widget_info(|| WidgetInfo::labeled(role, ui.is_enabled(), text));
    record(ui, text, resp.rect);
}

/// `ui.button`, recorded under its text.
pub fn button(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    let text = text.into();
    let name = text.text().to_string();
    let resp = ui.button(text);
    record(ui, &name, resp.rect);
    resp
}

/// `ui.label`, recorded under its text.
pub fn text(ui: &mut Ui, text: egui::RichText) -> Response {
    let name = text.text().to_string();
    let resp = ui.label(text);
    record(ui, &name, resp.rect);
    resp
}

/// `ui.selectable_label`, recorded under its text.
pub fn selectable(ui: &mut Ui, selected: bool, text: &str) -> Response {
    let resp = ui.selectable_label(selected, text);
    record(ui, text, resp.rect);
    resp
}

/// Where the last frame drew the widget named `text` (the first one if several).
pub fn find(text: &str) -> Option<Rect> {
    WIDGETS.lock().unwrap().iter().find(|(t, _)| t == text).map(|(_, r)| *r)
}

/// Names of the widgets drawn last frame (for error messages).
pub fn names() -> Vec<String> {
    WIDGETS.lock().unwrap().iter().map(|(t, _)| t.clone()).collect()
}
