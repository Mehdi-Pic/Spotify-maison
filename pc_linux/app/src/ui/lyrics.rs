//! The "Lyrics" view of the right panel: synced lines follow the song and a click on a line
//! plays from there (port of the Android lyrics screen).

use egui::{Align, Color32, RichText, Sense, Ui};
use mediadrop_core::lyrics::{current_line, Lyrics};

use super::{probe, widgets};
use crate::app::App;
use crate::icons::Icon;
use crate::theme;

fn white(alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, (alpha * 255.0) as u8)
}

impl App {
    pub(super) fn lyrics_view(&mut self, ui: &mut Ui) {
        let Some(t) = self.player.current_track().cloned() else {
            widgets::empty_state(ui, Icon::Lyrics, "Lyrics", "Play a song to see its lyrics.");
            return;
        };
        self.lyrics.want(&t, &self.ctx);
        match self.lyrics.state.clone() {
            None => widgets::empty_state(ui, Icon::Lyrics, "Lyrics", "Looking for lyrics…"),
            Some(Lyrics::NotFound) => widgets::empty_state(ui, Icon::Lyrics, "Lyrics", "No lyrics found for this song"),
            Some(Lyrics::Instrumental) => widgets::empty_state(ui, Icon::Lyrics, "Instrumental", "This song has no words."),
            Some(Lyrics::Failed(why)) => {
                widgets::empty_state(ui, Icon::Lyrics, "Lyrics", &format!("Lyrics unavailable: {why}"));
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    if probe::button(ui, "Try again").clicked() {
                        self.lyrics.retry();
                    }
                });
            }
            Some(Lyrics::Plain(text)) => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(text).font(theme::bold(18.0)).color(theme::TEXT).line_height(Some(28.0)));
                    ui.add_space(16.0);
                    ui.label(RichText::new("These lyrics are not synced").color(theme::TEXT_FAINT));
                });
            }
            Some(Lyrics::Synced(lines)) => {
                let pos = self.player.position_ms() as i64;
                let cur = current_line(&lines, pos);
                // Keep the current line about two lines from the top, once per line change.
                let scroll_to = (cur != self.lyrics.scrolled).then(|| cur.unwrap_or(0).saturating_sub(2));
                let mut seek = None;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(8.0);
                    for (i, l) in lines.iter().enumerate() {
                        let color = match cur {
                            Some(c) if i == c => theme::TEXT,
                            Some(c) if i < c => white(0.45),
                            _ => white(0.35),
                        };
                        let text = if l.text.is_empty() { "♪" } else { &l.text };
                        let resp = ui.add(egui::Label::new(RichText::new(text).font(theme::bold(22.0)).color(color)).wrap().sense(Sense::click()));
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        probe::label(ui, &resp, egui::Role::Button, &format!("Lyric {}: {}", i + 1, text));
                        if resp.clicked() {
                            seek = Some(l.time_ms.max(0) as u64);
                        }
                        if scroll_to == Some(i) {
                            resp.scroll_to_me(Some(Align::TOP));
                        }
                        ui.add_space(10.0);
                    }
                    ui.add_space(ui.available_height().max(200.0));
                });
                if scroll_to.is_some() {
                    self.lyrics.scrolled = cur;
                }
                if let Some(ms) = seek {
                    // Like Android: a seek, playing or paused as it was.
                    self.player.seek(ms);
                }
                if self.player.playing {
                    self.ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }
    }
}
