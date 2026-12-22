//! Top bar (history, home, search) and player bar.

use egui::{pos2, vec2, Align, Align2, Color32, Layout, Rect, Sense, Ui};
use mediadrop_core::queue::Repeat;
use mediadrop_core::text::split_artists;

use super::{probe, widgets, Action};
use crate::app::{App, RightView, Route};
use crate::icons::{self, Icon};
use crate::player::Sleep;
use crate::theme::{self, fmt_time};

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        ui.horizontal_centered(|ui| {
            ui.add_space(4.0);
            ui.add_enabled_ui(self.hist_pos > 0, |ui| {
                if icons::button(ui, Icon::Back, 18.0, false, "Go back").clicked() {
                    self.back();
                }
            });
            ui.add_enabled_ui(self.hist_pos + 1 < self.history.len(), |ui| {
                if icons::button(ui, Icon::Forward, 18.0, false, "Go forward").clicked() {
                    self.forward();
                }
            });
            let total = ui.available_width();
            let search_w = (total * 0.42).clamp(260.0, 520.0);
            ui.add_space(((total - search_w) / 2.0 - 120.0).max(8.0));
            // Home: a round button.
            let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
            probe::label(ui, &resp, egui::Role::Button, "Home");
            ui.painter().circle_filled(r.center(), 20.0, if resp.hovered() { theme::HOVER } else { theme::PANEL_HI });
            let home = *self.route() == Route::Home;
            icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(20.0, 20.0)), Icon::Home, if home { theme::TEXT } else { theme::TEXT_DIM });
            if resp.on_hover_text("Home").clicked() {
                actions.push(Action::Open(Route::Home));
            }
            ui.add_space(6.0);
            // Search field.
            let (sr, _) = ui.allocate_exact_size(vec2(search_w, 40.0), Sense::hover());
            ui.painter().rect_filled(sr, 20.0, theme::PANEL_HI);
            icons::paint(ui.painter(), Rect::from_center_size(pos2(sr.left() + 22.0, sr.center().y), vec2(18.0, 18.0)), Icon::Search, theme::TEXT_DIM);
            let edit_rect = Rect::from_min_max(pos2(sr.left() + 40.0, sr.top() + 9.0), pos2(sr.right() - 36.0, sr.bottom() - 9.0));
            let te = egui::TextEdit::singleline(&mut self.search)
                .hint_text("What do you want to play?")
                .frame(egui::Frame::NONE)
                .font(theme::font(15.0))
                .desired_width(edit_rect.width());
            let resp = ui.put(edit_rect, te);
            probe::label(ui, &resp, egui::Role::TextInput, "Search");
            if self.focus_search {
                resp.request_focus();
                self.focus_search = false;
            }
            if resp.changed() {
                if self.search.trim().is_empty() {
                    if *self.route() == Route::Search {
                        self.back();
                    }
                } else if *self.route() != Route::Search {
                    actions.push(Action::Open(Route::Search));
                }
            }
            if resp.has_focus() || resp.hovered() {
                ui.painter().rect_stroke(sr, 20.0, (1.0, theme::TEXT_FAINT), egui::StrokeKind::Inside);
            }
            if !self.search.is_empty() {
                let cr = Rect::from_center_size(pos2(sr.right() - 20.0, sr.center().y), vec2(14.0, 14.0));
                let c = ui.interact(cr.expand(6.0), ui.scope_id().with("clear-search"), Sense::click());
                icons::paint(ui.painter(), cr, Icon::Close, if c.hovered() { theme::TEXT } else { theme::TEXT_DIM });
                if c.clicked() {
                    self.search.clear();
                    if *self.route() == Route::Search {
                        self.back();
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if icons::button(ui, Icon::Settings, 20.0, *self.route() == Route::Settings, "Settings").clicked() {
                    actions.push(Action::Open(Route::Settings));
                }
                if icons::button(ui, Icon::Stats, 20.0, *self.route() == Route::Stats, "Listening stats").clicked() {
                    actions.push(Action::Open(Route::Stats));
                }
                if icons::button(ui, Icon::Phone, 20.0, *self.route() == Route::Sync, "Sync with phone").clicked() {
                    actions.push(Action::Open(Route::Sync));
                }
                if icons::button(ui, Icon::Download, 20.0, false, "Download music").clicked() {
                    self.open_download();
                }
                if self.scanning {
                    let (d, n) = self.scan_progress;
                    ui.add(egui::Spinner::new().size(16.0).color(theme::TEXT_DIM));
                    ui.label(egui::RichText::new(if n > 0 { format!("Scanning {d}/{n}") } else { "Scanning…".into() }).small().color(theme::TEXT_DIM));
                }
            });
        });
    }

    pub(super) fn player_bar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let full = ui.available_rect_before_wrap();
        let side_w = (full.width() * 0.3).min(380.0);
        let left = Rect::from_min_size(full.min, vec2(side_w, full.height()));
        let right = Rect::from_min_max(pos2(full.right() - side_w, full.top()), full.max);
        let center = Rect::from_min_max(pos2(left.right() + 12.0, full.top()), pos2(right.left() - 12.0, full.bottom()));

        // Left: cover, title, artist, like.
        let track = self.player.current_track().cloned();
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left).layout(Layout::left_to_right(Align::Center)));
        if let Some(t) = &track {
            let (cr, cresp) = lui.allocate_exact_size(vec2(56.0, 56.0), Sense::click());
            widgets::cover_at(&lui, &mut self.covers, cr, t.cover_key.as_deref(), &t.path, 4.0);
            if cresp.on_hover_text("Now playing").clicked() {
                self.right_toggle(RightView::NowPlaying);
            }
            lui.add_space(6.0);
            let text_w = (left.width() - 56.0 - 60.0).max(40.0);
            lui.vertical(|ui| {
                ui.add_space(10.0);
                let r = widgets::text_fit(ui, &t.title, theme::font(14.5), theme::TEXT, text_w, Sense::click());
                if r.hovered() {
                    ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], (1.0, theme::TEXT));
                }
                if r.clicked()
                    && let Some(from) = Some(self.player.queue.from.clone()).filter(|f| !f.is_empty())
                {
                    actions.push(Action::Open(Route::Playlist(from)));
                }
                let r = widgets::text_fit(ui, &t.artist, theme::font(12.5), theme::TEXT_DIM, text_w, Sense::click());
                if r.hovered() {
                    ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], (1.0, theme::TEXT_DIM));
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                    && let Some(a) = split_artists(&t.artist).into_iter().next()
                {
                    actions.push(Action::OpenArtist(a));
                }
            });
            let liked = self.d.liked.contains(&t.path);
            if icons::button(&mut lui, if liked { Icon::HeartFilled } else { Icon::Heart }, 18.0, liked, if liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }).clicked() {
                actions.push(Action::ToggleLike(t.path.clone()));
            }
        }

        // Centre: controls and seek bar.
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(center).layout(Layout::top_down(Align::Center)));
        cui.add_space(2.0);
        cui.horizontal(|ui| {
            let w = 5.0 * 36.0 + 40.0;
            ui.add_space((ui.available_width() - w) / 2.0);
            if icons::button(ui, Icon::Shuffle, 18.0, self.player.queue.shuffle, if self.player.queue.shuffle { "Disable shuffle" } else { "Enable shuffle" }).clicked() {
                actions.push(Action::ToggleShuffleMode);
            }
            if icons::button(ui, Icon::Previous, 16.0, false, "Previous (Ctrl+Left)").clicked() {
                self.player.previous();
            }
            let playing = self.player.playing;
            if icons::round_button(ui, if playing { Icon::Pause } else { Icon::Play }, 36.0, theme::TEXT, Color32::BLACK, if playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
                actions.push(Action::TogglePlay);
            }
            if icons::button(ui, Icon::Next, 16.0, false, "Next (Ctrl+Right)").clicked() {
                self.player.next();
            }
            let rep = self.player.queue.repeat;
            let (icon, tip) = match rep {
                Repeat::Off => (Icon::Repeat, "Enable repeat"),
                Repeat::All => (Icon::Repeat, "Enable repeat one"),
                Repeat::One => (Icon::RepeatOne, "Disable repeat"),
            };
            if icons::button(ui, icon, 18.0, rep != Repeat::Off, tip).clicked() {
                self.player.cycle_repeat();
            }
        });
        cui.add_space(2.0);
        self.seek_bar(&mut cui);

        // Right: lyrics, queue, volume.
        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right).layout(Layout::right_to_left(Align::Center)));
        rui.add_space(4.0);
        let vol_w = 96.0;
        let (vr, vresp) = rui.allocate_exact_size(vec2(vol_w, 20.0), Sense::click_and_drag());
        probe::label(&rui, &vresp, egui::Role::Slider, "Volume");
        let mut v = self.player.volume;
        if (vresp.dragged() || vresp.clicked())
            && let Some(p) = vresp.interact_pointer_pos()
        {
            v = ((p.x - vr.left()) / vr.width()).clamp(0.0, 1.0);
        }
        if vresp.hovered() {
            let scroll = rui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                v = (v + scroll / 600.0).clamp(0.0, 1.0);
            }
        }
        if v != self.player.volume {
            self.player.set_volume(v);
            self.prefs_changed();
        }
        draw_slider(&rui, vr, self.player.volume, vresp.hovered() || vresp.dragged());
        let muted = self.player.volume <= 0.001;
        if icons::button(&mut rui, if muted { Icon::VolumeMute } else { Icon::Volume }, 18.0, false, if muted { "Unmute" } else { "Mute" }).clicked() {
            let id = egui::Id::unique("unmute-volume");
            if muted {
                let back: f32 = rui.data(|d| d.get_temp(id)).unwrap_or(0.7);
                self.player.set_volume(back);
            } else {
                rui.data_mut(|d| d.insert_temp(id, self.player.volume));
                self.player.set_volume(0.0);
            }
            self.prefs_changed();
        }
        rui.add_space(4.0);
        let open = self.prefs.ui.right_open;
        if icons::button(&mut rui, Icon::Queue, 18.0, open && self.right == RightView::Queue, "Queue").clicked() {
            self.right_toggle(RightView::Queue);
        }
        if icons::button(&mut rui, Icon::Lyrics, 18.0, open && self.right == RightView::Lyrics, "Lyrics").clicked() {
            self.right_toggle(RightView::Lyrics);
        }
        if icons::button(&mut rui, Icon::NowPlaying, 18.0, open && self.right == RightView::NowPlaying, "Now playing view").clicked() {
            self.right_toggle(RightView::NowPlaying);
        }
        self.sleep_button(&mut rui);
    }

    /// Sleep timer: a moon-like timer icon, lit while set, with the time left next to it.
    fn sleep_button(&mut self, ui: &mut Ui) {
        let sleep = self.player.sleep;
        let now = mediadrop_core::storage::now_ms();
        if let Some(s) = sleep {
            ui.label(egui::RichText::new(s.label(now)).font(theme::font(12.0)).color(theme::ACCENT));
            // The label counts down: repaint now and then.
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
        }
        let tip = match sleep {
            Some(s) => format!("Sleep timer: {}", s.label(now)),
            None => "Sleep timer".into(),
        };
        let resp = icons::button(ui, Icon::Timer, 18.0, sleep.is_some(), &tip);
        probe::record(ui, "Sleep timer", resp.rect);
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(170.0);
            ui.label(egui::RichText::new("Sleep timer").font(theme::bold(14.0)).color(theme::TEXT));
            if let Some(s) = sleep {
                ui.label(egui::RichText::new(format!("Stops in {}", s.label(now))).font(theme::font(12.0)).color(theme::TEXT_DIM));
            }
            ui.separator();
            for m in [5, 15, 30, 45, 60, 90] {
                let label = match m {
                    60 => "1 hour".to_string(),
                    90 => "1 h 30".to_string(),
                    _ => format!("{m} minutes"),
                };
                if probe::button(ui, label).clicked() {
                    self.player.set_sleep(Some(Sleep::At(now + m * 60_000)));
                }
            }
            if probe::button(ui, "End of song").clicked() {
                self.player.set_sleep(Some(Sleep::EndOfSong));
            }
            if sleep.is_some() && probe::button(ui, egui::RichText::new("Turn off").color(theme::DANGER)).clicked() {
                self.player.set_sleep(None);
            }
        });
    }

    fn seek_bar(&mut self, ui: &mut Ui) {
        let dur = self.player.duration_ms();
        let pos = self.player.position_ms().min(dur.max(1));
        let w = ui.available_width();
        let time_w = 44.0;
        let bar_w = (w - 2.0 * time_w - 24.0).clamp(60.0, 520.0);
        let row_w = bar_w + 2.0 * time_w + 16.0;
        ui.horizontal(|ui| {
            let pad = ((w - row_w) / 2.0).max(0.0);
            if pad > 0.0 {
                ui.add_space(pad);
            }
            let id = egui::Id::unique("seek-drag");
            let dragging: Option<f32> = ui.data(|d| d.get_temp(id));
            let shown = dragging.map(|f| (f * dur as f32) as u64).unwrap_or(pos);
            let (tr, _) = ui.allocate_exact_size(vec2(time_w, 16.0), Sense::hover());
            ui.painter().text(tr.right_center(), Align2::RIGHT_CENTER, fmt_time(shown), theme::font(11.5), theme::TEXT_DIM);
            let (br, resp) = ui.allocate_exact_size(vec2(bar_w, 16.0), Sense::click_and_drag());
            probe::label(ui, &resp, egui::Role::Slider, "Seek bar");
            let frac_at = |p: egui::Pos2| ((p.x - br.left()) / br.width()).clamp(0.0, 1.0);
            if resp.dragged()
                && let Some(p) = resp.interact_pointer_pos()
            {
                ui.data_mut(|d| d.insert_temp(id, frac_at(p)));
            }
            if (resp.drag_stopped() || resp.clicked()) && dur > 0 {
                let f = resp.interact_pointer_pos().map(frac_at).or(dragging).unwrap_or(0.0);
                self.player.seek((f * dur as f32) as u64);
                ui.data_mut(|d| d.remove::<f32>(id));
            }
            let frac = if dur > 0 { shown as f32 / dur as f32 } else { 0.0 };
            draw_slider(ui, br, frac, resp.hovered() || resp.dragged());
            if resp.hovered()
                && let Some(p) = resp.hover_pos()
                && dur > 0
            {
                resp.on_hover_text_at_pointer(fmt_time((frac_at(p) * dur as f32) as u64));
            }
            let (tr, _) = ui.allocate_exact_size(vec2(time_w, 16.0), Sense::hover());
            ui.painter().text(tr.left_center(), Align2::LEFT_CENTER, fmt_time(dur), theme::font(11.5), theme::TEXT_DIM);
        });
    }
}

/// A thin bar with a knob on hover (seek and volume).
fn draw_slider(ui: &Ui, r: Rect, frac: f32, active: bool) {
    let y = r.center().y;
    let track = Rect::from_min_max(pos2(r.left(), y - 2.0), pos2(r.right(), y + 2.0));
    ui.painter().rect_filled(track, 2.0, Color32::from_rgb(0x4a, 0x4a, 0x56));
    let x = r.left() + r.width() * frac.clamp(0.0, 1.0);
    let fill = Rect::from_min_max(track.min, pos2(x, track.max.y));
    ui.painter().rect_filled(fill, 2.0, if active { theme::ACCENT } else { theme::TEXT });
    if active {
        ui.painter().circle_filled(pos2(x, y), 6.0, theme::TEXT);
    }
}
