//! The mini player: a small borderless window on top of the others, in place of the big one.
//! Cover, title, artist, like, previous / play / next, seek bar; drag it anywhere (its place is
//! remembered); the arrow brings the big window back.

use egui::{pos2, vec2, Align, Color32, Frame, Layout, Rect, Sense, Ui, ViewportBuilder, ViewportCommand};

use super::{probe, widgets};
use crate::app::window::mini_id;
use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme;

pub const SIZE: [f32; 2] = [380.0, 112.0];

/// What the mini player's buttons ask for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MiniAct {
    Previous,
    PlayPause,
    Next,
    Like,
    Seek(f32),
    Expand,
}

/// The mini player's controls (everything but the cover), for one pass.
pub fn controls(ui: &mut Ui, title: &str, artist: &str, liked: bool, playing: bool, frac: f32) -> Option<MiniAct> {
    let mut act = None;
    let text_w = ui.available_width() - 34.0;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(text_w);
            let t = widgets::text_fit(ui, title, theme::font(14.0), theme::TEXT, text_w, Sense::hover());
            probe::record(ui, &format!("mini:{title}"), t.rect);
            widgets::text_fit(ui, artist, theme::font(12.0), theme::TEXT_DIM, text_w, Sense::hover());
        });
        if icons::button(ui, Icon::NowPlaying, 14.0, false, "Back to the full window").clicked() {
            act = Some(MiniAct::Expand);
        }
    });
    ui.horizontal(|ui| {
        if icons::button(ui, if liked { Icon::HeartFilled } else { Icon::Heart }, 16.0, liked, if liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }).clicked() {
            act = Some(MiniAct::Like);
        }
        ui.add_space(6.0);
        if icons::button(ui, Icon::Previous, 15.0, false, "Previous").clicked() {
            act = Some(MiniAct::Previous);
        }
        if icons::round_button(ui, if playing { Icon::Pause } else { Icon::Play }, 30.0, theme::TEXT, Color32::BLACK, if playing { "Pause" } else { "Play" }).clicked() {
            act = Some(MiniAct::PlayPause);
        }
        if icons::button(ui, Icon::Next, 15.0, false, "Next").clicked() {
            act = Some(MiniAct::Next);
        }
    });
    // Seek bar along the bottom.
    let (br, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::click_and_drag());
    probe::label(ui, &resp, egui::Role::Slider, "Mini seek bar");
    let y = br.center().y;
    let track = Rect::from_min_max(pos2(br.left(), y - 1.5), pos2(br.right(), y + 1.5));
    ui.painter().rect_filled(track, 2.0, Color32::from_rgb(0x4a, 0x4a, 0x56));
    let x = br.left() + br.width() * frac.clamp(0.0, 1.0);
    ui.painter().rect_filled(Rect::from_min_max(track.min, pos2(x, track.max.y)), 2.0, if resp.hovered() { theme::ACCENT } else { theme::TEXT });
    if (resp.clicked() || resp.drag_stopped())
        && let Some(p) = resp.interact_pointer_pos()
    {
        act = Some(MiniAct::Seek(((p.x - br.left()) / br.width()).clamp(0.0, 1.0)));
    }
    act
}

impl App {
    pub fn mini_viewport(&mut self, ctx: &egui::Context) {
        if !self.mini_open {
            return;
        }
        let mut builder = ViewportBuilder::default()
            .with_title("MediaDrop Music — mini player")
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_inner_size(SIZE);
        if let Some([x, y]) = self.prefs.ui.mini {
            builder = builder.with_position([x, y]);
        }
        let mut act = None;
        let mut moved = None;
        let mut closed = false;
        ctx.show_viewport_immediate(mini_id(), builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            if ctx.input(|i| i.viewport().close_requested()) {
                closed = true;
            }
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                moved = Some([r.min.x, r.min.y]);
            }
            Frame::new().fill(theme::PANEL_HI).inner_margin(10).show(ui, |ui| {
                // Dragging the background moves the window.
                let bg = ui.interact(ui.max_rect(), egui::Id::unique("mini-drag"), Sense::drag());
                if bg.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                let track = self.player.current_track().cloned();
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    let (cr, _) = ui.allocate_exact_size(vec2(92.0, 92.0), Sense::hover());
                    match &track {
                        Some(t) => widgets::cover_at(ui, &mut self.covers, cr, t.cover_key.as_deref(), &t.path, 6.0),
                        None => {
                            ui.painter().rect_filled(cr, 6.0, theme::PANEL);
                            icons::paint(ui.painter(), cr.shrink(30.0), Icon::Music, theme::TEXT_FAINT);
                        }
                    }
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        let (title, artist) = track.as_ref().map(|t| (t.title.clone(), t.artist.clone())).unwrap_or_else(|| ("Nothing playing".into(), "Pick a song in the full window".into()));
                        let liked = track.as_ref().is_some_and(|t| self.d.liked.contains(&t.path));
                        let dur = self.player.duration_ms();
                        let frac = if dur > 0 { self.player.position_ms() as f32 / dur as f32 } else { 0.0 };
                        act = controls(ui, &title, &artist, liked, self.player.playing, frac);
                    });
                });
            });
            if self.player.playing {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        });
        if let Some(p) = moved
            && self.prefs.ui.mini != Some(p)
        {
            self.prefs.ui.mini = Some(p);
            self.prefs_changed();
        }
        if closed {
            self.show_window(ctx);
            return;
        }
        match act {
            Some(MiniAct::Previous) => self.player.previous(),
            Some(MiniAct::PlayPause) => self.player.toggle_play(),
            Some(MiniAct::Next) => self.player.next(),
            Some(MiniAct::Like) => {
                if let Some(p) = self.player.current_path().map(str::to_string) {
                    self.toggle_like(&p);
                }
            }
            Some(MiniAct::Seek(f)) => {
                let d = self.player.duration_ms();
                self.player.seek((f * d as f32) as u64);
            }
            Some(MiniAct::Expand) => self.show_window(ctx),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    fn run(liked: bool, playing: bool, click: &str) -> Option<MiniAct> {
        let mut got = None;
        let mut h = egui_kittest::Harness::builder().with_size(vec2(SIZE[0] - 120.0, SIZE[1])).build_ui(|ui| {
            crate::theme::setup(ui.ctx());
            if let Some(a) = controls(ui, "Roxanne", "The Police", liked, playing, 0.25) {
                got = Some(a);
            }
        });
        h.run();
        h.get_by_label(click).click();
        h.run();
        drop(h);
        got
    }

    #[test]
    fn each_button_asks_for_its_action() {
        assert_eq!(Some(MiniAct::PlayPause), run(false, false, "Play"));
        assert_eq!(Some(MiniAct::PlayPause), run(false, true, "Pause"));
        assert_eq!(Some(MiniAct::Next), run(false, true, "Next"));
        assert_eq!(Some(MiniAct::Previous), run(false, true, "Previous"));
        assert_eq!(Some(MiniAct::Like), run(false, true, "Add to Liked Songs"));
        assert_eq!(Some(MiniAct::Like), run(true, true, "Remove from Liked Songs"));
        assert_eq!(Some(MiniAct::Expand), run(false, true, "Back to the full window"));
    }
}
