//! A playlist, artist or album page: header, play/shuffle, sort, and the songs.

use egui::{pos2, vec2, Align, Align2, Color32, Layout, Rect, Sense, Ui};
use mediadrop_core::model::*;
use mediadrop_core::text::normalize;
use mediadrop_core::view::{PlaylistView, SortMode, ViewKind};

use super::tracks::{self, TableCtx};
use super::{probe, widgets, Action};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme::{self, fmt_total};

impl App {
    pub(super) fn playlist_page(&mut self, ui: &mut Ui, id: &str, actions: &mut Vec<Action>) {
        let Some(v) = self.find(id).cloned() else {
            widgets::empty_state(ui, Icon::Music, "Not found", "This playlist is no longer in your library.");
            return;
        };
        let rows = v.rows();
        let user = (v.kind == ViewKind::User).then_some(v.id.as_str());
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Header with a tinted gradient from the cover colour.
            let seed_color = widgets::seed_color(&v.id);
            let full = ui.available_width();
            let (hrect, _) = ui.allocate_exact_size(vec2(full, 250.0), Sense::hover());
            let mut mesh = egui::Mesh::default();
            let top = seed_color.gamma_multiply(0.9);
            let bottom = theme::PANEL;
            mesh.colored_vertex(hrect.left_top(), top);
            mesh.colored_vertex(hrect.right_top(), top);
            mesh.colored_vertex(hrect.right_bottom(), bottom);
            mesh.colored_vertex(hrect.left_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(mesh);
            let img = Rect::from_min_size(hrect.min + vec2(24.0, 30.0), vec2(192.0, 192.0));
            ui.painter().rect_filled(img.translate(vec2(0.0, 6.0)), 8.0, Color32::from_black_alpha(60));
            if v.kind == ViewKind::Liked {
                widgets::liked_tile(ui, img, 8.0);
            } else if v.kind == ViewKind::Artist {
                widgets::cover_at(ui, &mut self.covers, img, v.cover_keys().first().map(String::as_str), &v.id, 96.0);
            } else {
                widgets::mosaic_at(ui, &mut self.covers, img, &v.cover_keys(), &v.id, 8.0);
            }
            let tx = img.right() + 24.0;
            let tw = hrect.right() - tx - 24.0;
            let kind = match v.kind {
                ViewKind::Folder => "Folder playlist".to_string(),
                ViewKind::User => "Playlist".to_string(),
                ViewKind::Artist | ViewKind::Album => v.subtitle.clone().unwrap_or_default(),
                _ => "Playlist".to_string(),
            };
            ui.painter().text(pos2(tx, img.top() + 54.0), Align2::LEFT_BOTTOM, kind, theme::font(13.0), theme::TEXT);
            // The biggest size the name fits in; the smallest one elides it.
            let size = [56.0, 46.0, 38.0, 30.0]
                .into_iter()
                .find(|&s| ui.ctx().fonts_mut(|f| f.layout_no_wrap(v.name.clone(), theme::bold(s), theme::TEXT).size().x) <= tw)
                .unwrap_or(28.0);
            widgets::paint_fit(ui, pos2(tx, img.top() + 100.0), &v.name, theme::bold(size), theme::TEXT, tw);
            let n = v.playable().len();
            let mut meta = format!("{} song{} • {}", n, if n == 1 { "" } else { "s" }, fmt_total(v.total_ms()));
            if v.hidden_count() > 0 {
                meta.push_str(&format!(" • {} hidden", v.hidden_count()));
            }
            ui.painter().text(pos2(tx, img.bottom() - 6.0), Align2::LEFT_BOTTOM, meta, theme::font(13.5), theme::TEXT_DIM);

            // Actions row.
            egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 12)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let playing = self.is_playing_from(&v.id) && self.player.playing;
                    if icons::round_button(ui, if playing { Icon::Pause } else { Icon::Play }, 54.0, theme::ACCENT, Color32::BLACK, if playing { "Pause" } else { "Play" }).clicked() && !rows.is_empty() {
                        actions.push(Action::PlayAll(v.id.clone()));
                    }
                    ui.add_space(8.0);
                    let sh = self.player.queue.shuffle;
                    if icons::button(ui, Icon::Shuffle, 26.0, sh, if sh { "Disable shuffle" } else { "Enable shuffle" }).clicked() {
                        actions.push(Action::ToggleShuffleMode);
                    }
                    if user.is_some() {
                        let id = v.id.clone();
                        let menu = ui.menu_button(egui::RichText::new("•••").font(theme::bold(18.0)).color(theme::TEXT_DIM), |ui| {
                            if probe::button(ui, "Rename…").clicked() {
                                actions.push(Action::Rename(id.clone()));
                                ui.close();
                            }
                            if probe::button(ui, egui::RichText::new("Delete…").color(theme::DANGER)).clicked() {
                                actions.push(Action::AskDeletePlaylist(id.clone()));
                                ui.close();
                            }
                        });
                        probe::label(ui, &menu.response, egui::Role::Button, "Playlist menu");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let current = v.sort;
                        let combo = egui::ComboBox::from_id_salt("sort")
                            .selected_text(current.label())
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for m in SortMode::ALL {
                                    if probe::selectable(ui, m == current, m.label()).clicked() {
                                        actions.push(Action::Sort(m));
                                    }
                                }
                            })
                            .response;
                        probe::label(ui, &combo, egui::Role::ComboBox, "Sort by");
                        ui.label(egui::RichText::new("Sort by").color(theme::TEXT_DIM));
                    });
                });
            });

            if v.kind == ViewKind::Artist {
                let albums = self.albums_of(&v);
                if !albums.is_empty() {
                    egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 24, top: 4, bottom: 8 }).show(ui, |ui| {
                        widgets::section_title(ui, "Albums", None);
                        self.shelf_playlists(ui, &albums, actions);
                        ui.add_space(8.0);
                        widgets::section_title(ui, "Songs", None);
                    });
                }
            }
            egui::Frame::new().inner_margin(egui::Margin { left: 16, right: 16, top: 0, bottom: 24 }).show(ui, |ui| {
                if rows.is_empty() {
                    let body = match v.kind {
                        ViewKind::Liked => "Songs you like show up here. Right-click a song or use the heart.",
                        ViewKind::User => "Right-click a song anywhere and choose “Add to playlist”.",
                        _ => "Nothing to show.",
                    };
                    widgets::empty_state(ui, Icon::Music, "No songs yet", body);
                    return;
                }
                let tc = TableCtx { from: &v.id, user_playlist: user, sort: Some(v.sort), show_album: v.kind != ViewKind::Album };
                tracks::table(self, ui, &rows, &tc, actions);
            });
        });
    }

    /// Album pages of an artist's songs (largest first), for the shelf on the artist page.
    fn albums_of(&self, artist: &PlaylistView) -> Vec<String> {
        let mut seen: Vec<(String, usize)> = Vec::new();
        for t in artist.rows() {
            if t.album.trim().is_empty() {
                continue;
            }
            let id = format!("{ALBUM_PREFIX}{}", normalize(&t.album));
            match seen.iter_mut().find(|(i, _)| *i == id) {
                Some((_, n)) => *n += 1,
                None => seen.push((id, 1)),
            }
        }
        seen.sort_by(|a, b| b.1.cmp(&a.1));
        seen.into_iter().map(|(id, _)| id).filter(|id| self.d.albums.iter().any(|v| v.id == *id)).collect()
    }
}

