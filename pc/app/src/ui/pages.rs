//! The centre pages: home, search, settings (playlist pages: playlist.rs, stats: stats.rs).

use egui::{pos2, vec2, Color32, Rect, Sense, Ui};
use mediadrop_core::model::*;
use mediadrop_core::view::{self, ViewKind};

use super::tracks::{self, TableCtx};
use super::{probe, widgets, Action};
use crate::app::{App, Route};
use crate::icons::{self, Icon};
use crate::theme;

impl App {
    pub(super) fn page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // Shrunk to its middle: rows and cards drawn first take the same name otherwise.
        probe::record(ui, "Page", ui.max_rect().shrink2(egui::vec2(ui.max_rect().width() * 0.45, ui.max_rect().height() * 0.45)));
        match self.route().clone() {
            Route::Home => self.home(ui, actions),
            Route::Playlist(id) => self.playlist_page(ui, &id, actions),
            Route::Search => self.search_page(ui, actions),
            Route::Settings => self.settings_page(ui),
            Route::Stats => self.stats_page(ui, actions),
            Route::Sync => self.sync_page(ui),
        }
    }

    // ---- Home -----------------------------------------------------------------------------------

    fn home(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
                if !self.ready || self.lib.tracks.is_empty() {
                    self.no_music(ui);
                    return;
                }
                let hour = chrono::Timelike::hour(&chrono::Local::now());
                let hello = match hour {
                    5..=11 => "Good morning",
                    12..=17 => "Good afternoon",
                    _ => "Good evening",
                };
                ui.label(egui::RichText::new(hello).font(theme::bold(30.0)));
                ui.add_space(14.0);

                // Quick access: recent playlists, then Liked / All songs, as a grid of tiles.
                let mut quick: Vec<String> = self.prefs.recent.iter().filter(|id| self.find(id).is_some()).cloned().collect();
                for id in [LIKED_ID, ALL_SONGS_ID].into_iter().chain(self.d.playlists.iter().filter(|p| matches!(p.kind, ViewKind::Folder | ViewKind::User)).map(|p| p.id.as_str())) {
                    if quick.len() >= 8 {
                        break;
                    }
                    if !quick.iter().any(|q| q == id) && self.find(id).is_some_and(|v| !v.tracks.is_empty()) {
                        quick.push(id.to_string());
                    }
                }
                quick.truncate(8);
                let w = ui.available_width();
                let cols = if w > 900.0 { 4 } else { 2 };
                let tile_w = (w - (cols as f32 - 1.0) * 10.0) / cols as f32;
                for row in quick.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        for id in row {
                            self.quick_tile(ui, id, tile_w, actions);
                        }
                    });
                    ui.add_space(4.0);
                }
                ui.add_space(24.0);

                // Shelves.
                let recent: Vec<String> = self.prefs.recent.iter().filter(|id| self.find(id).is_some()).cloned().collect();
                if !recent.is_empty() {
                    widgets::section_title(ui, "Recently played", None);
                    ui.add_space(8.0);
                    self.shelf_playlists(ui, &recent, actions);
                    ui.add_space(24.0);
                }
                for (id, title) in [(RECENT_ADDED_ID, "Latest songs"), (MOST_PLAYED_ID, "Most played")] {
                    let Some(v) = self.find(id) else { continue };
                    if v.tracks.is_empty() {
                        continue;
                    }
                    let rows = v.rows();
                    if widgets::section_title(ui, title, Some("Show all")) {
                        actions.push(Action::Open(Route::Playlist(id.to_string())));
                    }
                    ui.add_space(8.0);
                    self.shelf_tracks(ui, id, &rows, actions);
                    ui.add_space(24.0);
                }
            });
        });
    }

    fn no_music(&mut self, ui: &mut Ui) {
        if self.scanning || !self.ready {
            widgets::empty_state(ui, Icon::Music, "Reading your music…", &format!("Looking in {}", self.prefs.root));
            return;
        }
        let body = match self.scan_problem {
            ScanProblem::FolderMissing => format!("The folder {} doesn't exist. Choose your music folder in Settings.", self.prefs.root),
            ScanProblem::FolderUnreadable => format!("The folder {} can't be read.", self.prefs.root),
            ScanProblem::None => format!("Put audio files in {} (each subfolder becomes a playlist), then Rescan.", self.prefs.root),
        };
        widgets::empty_state(ui, Icon::Folder, "No music yet", &body);
        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            if widgets::accent_button(ui, "Open Settings").clicked() {
                self.open(Route::Settings);
            }
        });
    }

    fn quick_tile(&mut self, ui: &mut Ui, id: &str, w: f32, actions: &mut Vec<Action>) {
        let Some(v) = self.find(id) else { return };
        let (name, kind, keys) = (v.name.clone(), v.kind, v.cover_keys());
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 56.0), Sense::click());
        probe::label(ui, &resp, egui::Role::Button, &name);
        // Its play button sits on top and takes the hover: test the pointer instead.
        let hovered = ui.rect_contains_pointer(rect);
        ui.painter().rect_filled(rect, 6.0, if hovered { theme::HOVER } else { theme::PANEL_HI });
        let img = Rect::from_min_size(rect.min, vec2(56.0, 56.0));
        if kind == ViewKind::Liked {
            widgets::liked_tile(ui, img, 6.0);
        } else {
            widgets::mosaic_at(ui, &mut self.covers, img, &keys, id, 6.0);
        }
        widgets::paint_fit(ui, pos2(img.right() + 12.0, rect.center().y), &name, theme::bold(14.0), theme::TEXT, w - 56.0 - 64.0);
        let playing = self.is_playing_from(id) && self.player.playing;
        if hovered || playing {
            let c = pos2(rect.right() - 26.0, rect.center().y);
            let pr = Rect::from_center_size(c, vec2(36.0, 36.0));
            let p = ui.interact(pr, resp.id.with("play"), Sense::click());
            ui.painter().circle_filled(c, 18.0, theme::ACCENT);
            icons::paint(ui.painter(), Rect::from_center_size(c + vec2(if playing { 0.0 } else { 1.0 }, 0.0), vec2(16.0, 16.0)), if playing { Icon::Pause } else { Icon::Play }, Color32::BLACK);
            if p.clicked() {
                actions.push(Action::PlayAll(id.to_string()));
                return;
            }
        }
        if resp.clicked() {
            actions.push(Action::Open(Route::Playlist(id.to_string())));
        }
    }

    fn card_frame(&mut self, ui: &mut Ui, w: f32) -> (Rect, egui::Response) {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, w + 56.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, theme::HOVER.gamma_multiply(0.6));
        }
        (rect, resp)
    }

    pub(super) fn shelf_playlists(&mut self, ui: &mut Ui, ids: &[String], actions: &mut Vec<Action>) {
        let card_w = 170.0;
        egui::ScrollArea::horizontal().id_salt("shelf-recent").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                for id in ids {
                    let Some(v) = self.find(id) else { continue };
                    let (name, kind, keys, n) = (v.name.clone(), v.kind, v.cover_keys(), v.playable().len());
                    let (rect, resp) = self.card_frame(ui, card_w);
                    probe::label(ui, &resp, egui::Role::Button, &format!("Card: {name}"));
                    let img = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(card_w - 20.0, card_w - 20.0));
                    if kind == ViewKind::Liked {
                        widgets::liked_tile(ui, img, 6.0);
                    } else {
                        widgets::mosaic_at(ui, &mut self.covers, img, &keys, id, 6.0);
                    }
                    widgets::paint_fit(ui, pos2(img.left(), img.bottom() + 16.0), &name, theme::bold(14.0), theme::TEXT, img.width());
                    widgets::paint_fit(ui, pos2(img.left(), img.bottom() + 36.0), &format!("{n} song{}", if n == 1 { "" } else { "s" }), theme::font(12.5), theme::TEXT_DIM, img.width());
                    if self.play_overlay(ui, img, &resp, self.is_playing_from(id)) {
                        actions.push(Action::PlayAll(id.clone()));
                    } else if resp.clicked() {
                        actions.push(Action::Open(Route::Playlist(id.clone())));
                    }
                }
            });
        });
    }

    fn shelf_tracks(&mut self, ui: &mut Ui, from: &str, rows: &[Track], actions: &mut Vec<Action>) {
        let card_w = 170.0;
        egui::ScrollArea::horizontal().id_salt(("shelf", from)).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, t) in rows.iter().take(20).enumerate() {
                    let (rect, resp) = self.card_frame(ui, card_w);
                    let img = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(card_w - 20.0, card_w - 20.0));
                    widgets::cover_at(ui, &mut self.covers, img, t.cover_key.as_deref(), &t.path, 6.0);
                    let current = self.player.current_path() == Some(t.path.as_str());
                    widgets::paint_fit(ui, pos2(img.left(), img.bottom() + 16.0), &t.title, theme::bold(14.0), if current { theme::ACCENT } else { theme::TEXT }, img.width());
                    widgets::paint_fit(ui, pos2(img.left(), img.bottom() + 36.0), &t.artist, theme::font(12.5), theme::TEXT_DIM, img.width());
                    let clicked_play = self.play_overlay(ui, img, &resp, current);
                    if clicked_play && current {
                        actions.push(Action::TogglePlay);
                    } else if clicked_play || resp.double_clicked() {
                        actions.push(Action::PlayRows(rows.to_vec(), i, from.to_string()));
                    }
                    let liked = self.d.liked.contains(&t.path);
                    let hidden = self.d.hidden.contains(&t.path);
                    resp.context_menu(|ui| tracks::track_menu(self, ui, t, liked, hidden, None, actions));
                }
            });
        });
    }

    /// The round play button on a hovered card. Returns true when it was clicked.
    fn play_overlay(&self, ui: &Ui, img: Rect, card: &egui::Response, playing: bool) -> bool {
        let show_pause = playing && self.player.playing;
        // The play button sits on top of the card and takes the hover: test the pointer.
        if !(ui.rect_contains_pointer(card.rect) || show_pause) {
            return false;
        }
        let c = pos2(img.right() - 28.0, img.bottom() - 28.0);
        let r = Rect::from_center_size(c, vec2(44.0, 44.0));
        let resp = ui.interact(r, card.id.with("play"), Sense::click());
        ui.painter().circle_filled(c + vec2(0.0, 2.0), 23.0, Color32::from_black_alpha(90));
        ui.painter().circle_filled(c, 22.0, if resp.hovered() { theme::ACCENT.gamma_multiply(1.1) } else { theme::ACCENT });
        icons::paint(ui.painter(), Rect::from_center_size(c + vec2(if show_pause { 0.0 } else { 1.5 }, 0.0), vec2(20.0, 20.0)), if show_pause { Icon::Pause } else { Icon::Play }, Color32::BLACK);
        resp.clicked()
    }

    // ---- Playlist / artist / album page ------------------------------------------------------------

    // ---- Search ---------------------------------------------------------------------------------

    fn search_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let q = self.search.clone();
        let songs = view::search_tracks(&self.lib, &q, &self.d.hidden, self.prefs.show_hidden);
        let artists: Vec<(String, String, Vec<String>)> = view::search_artists(&self.d.artists, &q)
            .into_iter()
            .map(|a| (a.id.clone(), a.name.clone(), a.cover_keys()))
            .collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(20, 18)).show(ui, |ui| {
                if songs.is_empty() && artists.is_empty() {
                    widgets::empty_state(ui, Icon::Search, &format!("No results for “{}”", q.trim()), "Check the spelling, or try fewer words.");
                    return;
                }
                if !artists.is_empty() {
                    widgets::section_title(ui, "Artists", None);
                    ui.add_space(8.0);
                    egui::ScrollArea::horizontal().id_salt("artists").auto_shrink([false, true]).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (id, name, keys) in &artists {
                                let (rect, resp) = self.card_frame(ui, 150.0);
                                probe::label(ui, &resp, egui::Role::Button, &format!("Artist card: {name}"));
                                let img = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(130.0, 130.0));
                                widgets::cover_at(ui, &mut self.covers, img, keys.first().map(String::as_str), id, 65.0);
                                widgets::paint_fit(ui, pos2(img.left(), img.bottom() + 16.0), name, theme::bold(14.0), theme::TEXT, img.width());
                                widgets::paint_fit(ui, pos2(img.left(), img.bottom() + 36.0), "Artist", theme::font(12.5), theme::TEXT_DIM, img.width());
                                if resp.clicked() {
                                    actions.push(Action::Open(Route::Playlist(id.clone())));
                                }
                            }
                        });
                    });
                    ui.add_space(20.0);
                }
                if !songs.is_empty() {
                    widgets::section_title(ui, "Songs", None);
                    ui.add_space(8.0);
                    let tc = TableCtx { from: "", user_playlist: None, sort: None, show_album: true };
                    tracks::table(self, ui, &songs, &tc, actions);
                }
            });
        });
    }

    // ---- Settings -------------------------------------------------------------------------------

    fn settings_page(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 22)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(720.0));
                ui.label(egui::RichText::new("Settings").font(theme::bold(30.0)));
                ui.add_space(18.0);

                section(ui, "Music folder");
                ui.label(egui::RichText::new("Each subfolder is a playlist; a .m3u8 file inside sets its order. Files at the top go to “Unsorted”.").color(theme::TEXT_DIM));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut self.settings_root).desired_width(ui.available_width() - 190.0));
                    probe::label(ui, &r, egui::Role::TextInput, "Music folder path");
                    if probe::button(ui, "Apply").clicked() {
                        let r = self.settings_root.clone();
                        self.set_root(&r);
                    }
                    if probe::button(ui, "Default").clicked() {
                        self.set_root("");
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.scanning, egui::Button::new("Rescan")).clicked() {
                        self.rescan();
                    }
                    let status = if self.scanning {
                        let (d, n) = self.scan_progress;
                        format!("Scanning… {d}/{n}")
                    } else {
                        let mut s = format!("{} songs in {} folders", self.lib.tracks.len(), self.lib.playlists.len());
                        if self.scan_skipped > 0 {
                            s.push_str(&format!(" • {} unreadable files skipped", self.scan_skipped));
                        }
                        match self.scan_problem {
                            ScanProblem::FolderMissing => s = "This folder doesn't exist".into(),
                            ScanProblem::FolderUnreadable => s = "This folder can't be read".into(),
                            ScanProblem::None => {}
                        }
                        s
                    };
                    ui.label(egui::RichText::new(status).color(theme::TEXT_DIM));
                });
                ui.add_space(22.0);

                section(ui, "Playback");
                let mut keep = self.prefs.keep_playing_on_close;
                let r = ui.checkbox(&mut keep, "Keep playing when the window is closed").on_hover_text("The music goes on with an icon in the notification area (bottom right of the screen): click it to open the window again, right-click it for play / pause, next, the mini player or Quit.");
                probe::record(ui, "Keep playing when the window is closed", r.rect);
                if r.changed() {
                    self.prefs.keep_playing_on_close = keep;
                    self.prefs_changed();
                }
                ui.horizontal(|ui| {
                    if probe::button(ui, "Open the mini player").on_hover_text("A small window on top of the others, in place of this one").clicked() {
                        self.open_mini(&ui.ctx().clone());
                    }
                });
                let mut norm = self.prefs.normalize;
                let r = ui.checkbox(&mut norm, "Same volume for every song").on_hover_text("Loud songs are turned down to match the others (measured once per song, on this computer).");
                probe::record(ui, "Same volume for every song", r.rect);
                if r.changed() {
                    self.set_normalize(norm);
                }
                if self.prefs.normalize && !self.lib.tracks.is_empty() {
                    let (measured, total) = {
                        let s = self.loud.store.lock().unwrap();
                        (self.lib.tracks.values().filter(|t| s.values.contains_key(&t.key)).count(), self.lib.tracks.len())
                    };
                    let text = if measured < total { format!("Measuring loudness… {measured} of {total} songs") } else { format!("All {total} songs measured") };
                    ui.label(egui::RichText::new(text).small().color(theme::TEXT_DIM));
                    if measured < total {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                    }
                }
                ui.horizontal(|ui| {
                    ui.label("Crossfade");
                    let mut secs = self.prefs.crossfade_secs;
                    let r = ui
                        .add(egui::Slider::new(&mut secs, 0..=mediadrop_core::crossfade::MAX_SECS).custom_formatter(|v, _| if v < 0.5 { "Off".into() } else { format!("{v:.0} s") }))
                        .on_hover_text("The end of a song overlaps the start of the next one. Off: songs follow each other without a gap. Songs that follow each other on an album never overlap, nor does a song on repeat; Next and Previous change songs at once.");
                    probe::record(ui, "Crossfade", r.rect);
                    if r.changed() {
                        self.prefs.crossfade_secs = secs;
                        self.player.set_crossfade(secs);
                        self.prefs_changed();
                    }
                });
                let mut fr = self.prefs.fewer_repeats;
                if ui.checkbox(&mut fr, "Fewer repeats in shuffle").on_hover_text("Spreads each artist's songs over the queue and plays recently heard songs later. Off: purely random.").changed() {
                    self.prefs.fewer_repeats = fr;
                    self.prefs_changed();
                }
                let mut sh = self.prefs.show_hidden;
                if ui.checkbox(&mut sh, "Show hidden songs (dimmed)").changed() {
                    self.prefs.show_hidden = sh;
                    self.prefs_changed();
                    self.invalidate();
                }
                ui.add_space(22.0);

                section(ui, "Downloads");
                ui.label(egui::RichText::new("Downloads use yt-dlp and ffmpeg, found on PATH. Give their full path here if they are elsewhere.").color(theme::TEXT_DIM));
                ui.add_space(6.0);
                for (name, which) in [("yt-dlp", 0), ("ffmpeg", 1)] {
                    ui.horizontal(|ui| {
                        ui.add_sized(egui::vec2(60.0, 20.0), egui::Label::new(name));
                        let field = if which == 0 { &mut self.prefs.ytdlp_path } else { &mut self.prefs.ffmpeg_path };
                        let r = ui.add(egui::TextEdit::singleline(field).hint_text("From PATH").desired_width((ui.available_width() - 90.0).clamp(160.0, 420.0)));
                        probe::label(ui, &r, egui::Role::TextInput, &format!("{name} path"));
                        let changed = r.changed();
                        let configured = field.clone();
                        if changed {
                            self.prefs_changed();
                        }
                        let (text, color, path) = match crate::tools::find(name, &configured) {
                            Some(p) => ("Found", theme::TEXT_DIM, p.display().to_string()),
                            None => ("Not found", theme::DANGER, String::new()),
                        };
                        let mut l = ui.label(egui::RichText::new(text).small().color(color));
                        if !path.is_empty() {
                            l = l.on_hover_text(path);
                        }
                        probe::record(ui, &format!("{name}: {text}"), l.rect);
                    });
                }
                let mut al = self.prefs.album_lookup;
                let r = ui.checkbox(&mut al, "Find the album and cover of downloaded songs").on_hover_text("While a song downloads, its album, year, track number and cover are looked up on MusicBrainz. Only a sure match is written; otherwise the song keeps the album and picture of its source. Title, artist and file name never change.");
                probe::record(ui, "Album lookup", r.rect);
                if r.changed() {
                    self.prefs.album_lookup = al;
                    self.prefs_changed();
                }
                if crate::tools::find("yt-dlp", &self.prefs.ytdlp_path).is_none() {
                    ui.label(egui::RichText::new(crate::tools::YTDLP_MISSING).small().color(theme::DANGER));
                }
                ui.add_space(22.0);

                section(ui, "Metadata");
                ui.label(egui::RichText::new("Album, year, track number and cover from MusicBrainz, checked by you before anything is written. Titles, artists and file names never change. Also on a song's or a playlist's right-click menu.").color(theme::TEXT_DIM));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if probe::button(ui, "Fix metadata of the whole library…").clicked() {
                        let mut tracks: Vec<_> = self.lib.tracks.values().cloned().collect();
                        tracks.sort_by(|a, b| (a.artist.to_lowercase(), a.title.to_lowercase()).cmp(&(b.artist.to_lowercase(), b.title.to_lowercase())));
                        self.fix.start("the whole library".into(), tracks);
                    }
                    let n = self.fix.undo_size;
                    if n > 0 && !self.fix.working() && probe::button(ui, format!("Undo last fix ({n} song{})", if n == 1 { "" } else { "s" })).clicked() {
                        self.fix.undo(self.dir.clone());
                    }
                });
                ui.add_space(22.0);

                section(ui, "Backup");
                ui.label(egui::RichText::new("Liked and hidden songs, your playlists and listening stats, in one file (the phone app reads it too). Restoring adds them to what is here; songs are matched by artist, title and length.").color(theme::TEXT_DIM));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if widgets::accent_button(ui, "Save backup").clicked() {
                        self.ask_save_backup();
                    }
                    if probe::button(ui, "Restore").clicked() {
                        self.ask_restore();
                    }
                });
                ui.add_space(22.0);

                section(ui, "Sync with phone");
                ui.label(egui::RichText::new("Songs, likes, playlists and stats, with the phone app over Wi-Fi (Settings → Sync with PC over Wi-Fi on the phone).").color(theme::TEXT_DIM));
                ui.add_space(6.0);
                if probe::button(ui, "Open Sync with phone").clicked() {
                    self.open(Route::Sync);
                }
                ui.add_space(8.0);
                match self.prefs.pairing.clone() {
                    Some(p) => {
                        ui.horizontal(|ui| {
                            let t = ui.label(egui::RichText::new(format!("Paired with {}", p.phone_name)).color(theme::TEXT));
                            probe::record(ui, &format!("Paired with {}", p.phone_name), t.rect);
                            if probe::button(ui, "Forget").clicked() {
                                self.prefs.pairing = None;
                                self.phone.forget();
                                self.prefs_changed();
                                self.toast(format!("{} forgotten: sync once with the code to pair again", p.phone_name));
                            }
                        });
                        ui.label(egui::RichText::new("While this app is open, “Sync with PC now” on the phone starts a sync: nothing to do here.").color(theme::TEXT_DIM));
                    }
                    None => {
                        let t = ui.label(egui::RichText::new("Not paired: after a sync with the code, the phone can start the next ones itself.").color(theme::TEXT_DIM));
                        probe::record(ui, "Not paired", t.rect);
                    }
                }
                ui.add_space(22.0);

                section(ui, "Data");
                ui.label(egui::RichText::new(format!("Likes, playlists, stats and settings are kept in {}", self.dir.display())).color(theme::TEXT_DIM));
                if probe::button(ui, "Open data folder").clicked() {
                    let _ = std::process::Command::new("explorer").arg(&self.dir).spawn();
                }
                ui.add_space(22.0);
                section(ui, "About");
                ui.label(egui::RichText::new(format!("MediaDrop Music for Windows {}", env!("CARGO_PKG_VERSION"))).color(theme::TEXT_DIM));
                ui.label(egui::RichText::new("Shortcuts: Space play/pause • Ctrl+←/→ previous/next • Ctrl+F or Ctrl+K search • Alt+←/→ back/forward").color(theme::TEXT_DIM));
            });
        });
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.label(egui::RichText::new(title).font(theme::bold(17.0)));
    ui.add_space(4.0);
}
