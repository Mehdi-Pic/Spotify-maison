//! Left "Library" sidebar and right "Now playing" / queue / lyrics panel.

use egui::{pos2, vec2, Align, Layout, Rect, Sense, Ui};
use mediadrop_core::model::*;
use mediadrop_core::text::{normalize, split_artists};
use mediadrop_core::view::ViewKind;

use super::{probe, widgets, Action};
use crate::app::{App, Dialog, RightView, Route};
use crate::icons::{self, Icon};
use crate::theme;

impl App {
    pub(super) fn sidebar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let collapsed = self.prefs.ui.sidebar_collapsed || self.narrow;
        ui.horizontal(|ui| {
            let tip = if self.narrow {
                "Your Library (widen the window to expand it)"
            } else if collapsed {
                "Expand Your Library"
            } else {
                "Collapse Your Library"
            };
            if icons::button(ui, Icon::Library, 20.0, false, tip).clicked() && !self.narrow {
                self.prefs.ui.sidebar_collapsed = !collapsed;
                self.prefs_changed();
            }
            if !collapsed {
                ui.label(egui::RichText::new("Your Library").font(theme::bold(16.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::button(ui, Icon::Plus, 18.0, false, "Create playlist").clicked() {
                        self.dialog = Some(Dialog::CreatePlaylist { name: String::new(), add: Vec::new() });
                    }
                });
            }
        });
        if !collapsed {
            ui.add_space(4.0);
            ui.add(egui::TextEdit::singleline(&mut self.lib_filter).hint_text("Search in Your Library").desired_width(f32::INFINITY));
        }
        ui.add_space(6.0);

        let filter = normalize(&self.lib_filter);
        let ids: Vec<String> = self
            .d
            .playlists
            .iter()
            .filter(|p| !matches!(p.kind, ViewKind::Smart))
            .filter(|p| filter.is_empty() || normalize(&p.name).contains(&filter))
            .map(|p| p.id.clone())
            .collect();
        let current_route = self.route().clone();
        let playing_from = self.player.queue.from.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for id in ids {
                let Some(v) = self.find(&id) else { continue };
                let (name, kind, count, covers) = (v.name.clone(), v.kind, v.playable().len(), v.cover_keys());
                let h = if collapsed { 64.0 } else { 60.0 };
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                probe::label(ui, &resp, egui::Role::Button, &name);
                let selected = current_route == Route::Playlist(id.clone());
                if selected {
                    ui.painter().rect_filled(rect, 6.0, theme::SELECTED);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, 6.0, theme::HOVER.gamma_multiply(0.7));
                }
                let img = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 24.0), vec2(48.0, 48.0));
                if kind == ViewKind::Liked {
                    widgets::liked_tile(ui, img, 4.0);
                } else {
                    widgets::mosaic_at(ui, &mut self.covers, img, &covers, &id, 4.0);
                }
                if !collapsed {
                    let tx = img.right() + 12.0;
                    let w = rect.right() - tx - 8.0;
                    let playing = playing_from == id && !self.player.queue.is_empty();
                    let color = if playing { theme::ACCENT } else { theme::TEXT };
                    widgets::paint_fit(ui, pos2(tx, rect.center().y - 9.0), &name, theme::font(15.0), color, w);
                    let what = match kind {
                        ViewKind::Folder => "Folder",
                        ViewKind::User => "Playlist",
                        _ => "Playlist",
                    };
                    let songs = if count == 1 { "1 song".to_string() } else { format!("{count} songs") };
                    widgets::paint_fit(ui, pos2(tx, rect.center().y + 11.0), &format!("{what} • {songs}"), theme::font(12.5), theme::TEXT_DIM, w);
                }
                let resp = resp.on_hover_text_at_pointer(if collapsed { name.clone() } else { String::new() });
                if resp.clicked() {
                    actions.push(Action::Open(Route::Playlist(id.clone())));
                }
                if resp.double_clicked() {
                    actions.push(Action::PlayAll(id.clone()));
                }
                resp.context_menu(|ui| {
                    ui.set_min_width(200.0);
                    if probe::button(ui, "Play").clicked() {
                        actions.push(Action::PlayAll(id.clone()));
                        ui.close();
                    }
                    if probe::button(ui, "Open").clicked() {
                        actions.push(Action::Open(Route::Playlist(id.clone())));
                        ui.close();
                    }
                    if kind == ViewKind::User {
                        ui.separator();
                        if probe::button(ui, "Rename…").clicked() {
                            actions.push(Action::Rename(id.clone()));
                            ui.close();
                        }
                        if probe::button(ui, egui::RichText::new("Delete…").color(theme::DANGER)).clicked() {
                            actions.push(Action::AskDeletePlaylist(id.clone()));
                            ui.close();
                        }
                    }
                    if probe::button(ui, "Fix metadata…").clicked() {
                        actions.push(Action::FixPlaylist(id.clone()));
                        ui.close();
                    }
                    if kind == ViewKind::Folder && !id.ends_with(UNSORTED_SUFFIX) && probe::button(ui, "Show in folder").clicked() {
                        let _ = std::process::Command::new("explorer").arg(&id).spawn();
                        ui.close();
                    }
                });
            }
            if !self.ready || self.d.playlists.len() <= 4 {
                ui.add_space(12.0);
                if !collapsed {
                    ui.label(egui::RichText::new(if self.scanning { "Reading your music…" } else { "No music found yet." }).color(theme::TEXT_DIM));
                }
            }
        });
    }

    pub(super) fn right_panel(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            for (v, label) in [(RightView::NowPlaying, "Now playing"), (RightView::Queue, "Queue"), (RightView::Lyrics, "Lyrics")] {
                if widgets::pill(ui, label, self.right == v).clicked() {
                    self.right = v;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, Icon::Close, 14.0, false, "Close").clicked() {
                    self.prefs.ui.right_open = false;
                    self.prefs_changed();
                }
            });
        });
        ui.add_space(10.0);
        match self.right {
            RightView::NowPlaying => self.now_playing(ui, actions),
            RightView::Queue => self.queue_view(ui, actions),
            RightView::Lyrics => self.lyrics_view(ui),
        }
    }

    fn now_playing(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(t) = self.player.current_track().cloned() else {
            widgets::empty_state(ui, Icon::Music, "Nothing playing", "Pick a song to start.");
            return;
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if let Some(from) = self.find(&self.player.queue.from).map(|v| v.name.clone()) {
                let r = ui.add(egui::Label::new(egui::RichText::new(format!("Playing from {from}")).font(theme::bold(14.0))).sense(Sense::click()));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    actions.push(Action::Open(Route::Playlist(self.player.queue.from.clone())));
                }
                ui.add_space(8.0);
            }
            let w = ui.available_width();
            let (r, _) = ui.allocate_exact_size(vec2(w, w), Sense::hover());
            self.now_cover = Some((r, w));
            widgets::cover_at(ui, &mut self.covers, r, t.cover_key.as_deref(), &t.path, 8.0);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let text_w = w - 48.0;
                ui.vertical(|ui| {
                    ui.set_width(text_w);
                    widgets::text_fit(ui, &t.title, theme::bold(22.0), theme::TEXT, text_w, Sense::hover());
                    let r = widgets::text_fit(ui, &t.artist, theme::font(15.0), theme::TEXT_DIM, text_w, Sense::click());
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                        && let Some(a) = split_artists(&t.artist).into_iter().next()
                    {
                        actions.push(Action::OpenArtist(a));
                    }
                });
                let liked = self.d.liked.contains(&t.path);
                if icons::button(ui, if liked { Icon::HeartFilled } else { Icon::Heart }, 20.0, liked, "Like").clicked() {
                    actions.push(Action::ToggleLike(t.path.clone()));
                }
            });
            if !t.album.is_empty() {
                ui.add_space(4.0);
                let r = ui.add(egui::Label::new(egui::RichText::new(&t.album).color(theme::TEXT_DIM)).sense(Sense::click()));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    actions.push(Action::OpenAlbum(t.album.clone()));
                }
            }
            ui.add_space(16.0);
            // Next in queue.
            let next = self.player.queue.up_next(1).into_iter().next();
            egui::Frame::new().fill(theme::PANEL_HI).corner_radius(8).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Next in queue").font(theme::bold(14.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Label::new(egui::RichText::new("Open queue").small().color(theme::TEXT_DIM)).sense(Sense::click())).clicked() {
                            self.right = RightView::Queue;
                        }
                    });
                });
                ui.add_space(6.0);
                match next.and_then(|(i, p)| self.lib.tracks.get(&p).cloned().map(|t| (i, t))) {
                    Some((i, n)) => {
                        if self.queue_row(ui, &n, false, false).1 {
                            actions.push(Action::JumpTo(i));
                        }
                    }
                    None => {
                        ui.label(egui::RichText::new("Nothing after this song.").color(theme::TEXT_DIM));
                    }
                }
            });
        });
    }

    /// One song row of the queue views: (response, play clicked, remove clicked).
    fn queue_row(&mut self, ui: &mut Ui, t: &Track, removable: bool, current: bool) -> (egui::Response, bool, bool) {
        let w = ui.available_width();
        let sense = if removable { Sense::click_and_drag() } else { Sense::click() };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 52.0), sense);
        let label = if current { format!("Now playing: {}", t.title) } else { format!("Queued: {}", t.title) };
        probe::label(ui, &resp, egui::Role::Button, &label);
        if resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, theme::HOVER.gamma_multiply(0.7));
        }
        let img = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - 20.0), vec2(40.0, 40.0));
        widgets::cover_at(ui, &mut self.covers, img, t.cover_key.as_deref(), &t.path, 4.0);
        let tx = img.right() + 10.0;
        let tw = rect.right() - tx - if removable { 34.0 } else { 6.0 };
        widgets::paint_fit(ui, pos2(tx, rect.center().y - 9.0), &t.title, theme::font(14.5), if current { theme::ACCENT } else { theme::TEXT }, tw);
        widgets::paint_fit(ui, pos2(tx, rect.center().y + 10.0), &t.artist, theme::font(12.5), theme::TEXT_DIM, tw);
        let mut removed = false;
        let xr = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(12.0, 12.0));
        if removable {
            probe::record(ui, &format!("Remove {}", t.title), xr.expand(7.0));
        }
        if removable && resp.hovered() {
            let over = ui.ctx().pointer_hover_pos().is_some_and(|p| xr.expand(7.0).contains(p));
            icons::paint(ui.painter(), xr, Icon::Close, if over { theme::TEXT } else { theme::TEXT_DIM });
            if over && resp.clicked() {
                removed = true;
            }
        }
        let play = !removed && resp.clicked();
        (resp, play, removed)
    }

    fn queue_view(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(cur) = self.player.current_track().cloned() else {
            widgets::empty_state(ui, Icon::Queue, "Your queue is empty", "Songs you play show up here.");
            return;
        };
        ui.label(egui::RichText::new("Now playing").font(theme::bold(15.0)));
        ui.add_space(4.0);
        self.queue_row(ui, &cur, false, true);
        ui.add_space(10.0);
        let up = self.player.queue.up_next(5000);
        ui.horizontal(|ui| {
            let label = match self.find(&self.player.queue.from).map(|v| v.name.clone()) {
                Some(f) => format!("Next from {f}"),
                None => "Next up".to_string(),
            };
            ui.label(egui::RichText::new(label).font(theme::bold(15.0)));
            if !up.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::pill(ui, "Clear", false).on_hover_text("Remove every upcoming song").clicked() {
                        actions.push(Action::ClearUpcoming);
                    }
                });
            }
        });
        ui.add_space(4.0);
        if up.is_empty() {
            ui.label(egui::RichText::new("Nothing after this song.").color(theme::TEXT_DIM));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 52.0 + ui.spacing().item_spacing.y, up.len(), |ui, range| {
            for pos in range {
                let (idx, path) = &up[pos];
                let Some(t) = self.lib.tracks.get(path).cloned() else { continue };
                let (resp, play, removed) = self.queue_row(ui, &t, true, false);
                let rect = resp.rect;
                if resp.drag_started() {
                    resp.dnd_set_drag_payload(pos);
                }
                if let Some(from) = resp.dnd_hover_payload::<usize>()
                    && *from != pos
                {
                    let y = if *from > pos { rect.top() } else { rect.bottom() };
                    ui.painter().line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], (2.0, theme::ACCENT));
                }
                if let Some(from) = resp.dnd_release_payload::<usize>()
                    && *from != pos
                {
                    actions.push(Action::MoveUpcoming(*from, pos));
                }
                if removed {
                    actions.push(Action::RemoveUpcoming(pos));
                } else if play {
                    actions.push(Action::JumpTo(*idx));
                }
                let liked = self.d.liked.contains(&t.path);
                let hidden = self.d.hidden.contains(&t.path);
                resp.context_menu(|ui| super::tracks::track_menu(self, ui, &t, liked, hidden, None, actions));
            }
        });
    }
}
