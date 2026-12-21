//! The window: top bar, library sidebar, page, "now playing" panel, player bar.

mod bar;
mod download;
mod fixmeta;
pub mod mini;
mod sync;
mod lyrics;
mod pages;
mod playlist;
mod side;
mod stats;
pub mod tracks;
pub mod probe;
pub mod widgets;
#[cfg(test)]
mod tests;

use egui::{vec2, Color32, CornerRadius, Frame, Key, Margin, Modifiers, Ui};
use mediadrop_core::model::Track;
use mediadrop_core::view::SortMode;

use crate::app::{App, Dialog, RightView, Route};
use crate::theme;

/// What a click asks for; applied once the frame is drawn.
pub enum Action {
    PlayRows(Vec<Track>, usize, String),
    PlayAll(String),
    TogglePlay,
    ToggleShuffleMode,
    /// A click on a row: the page's rows in order, the row, Ctrl, Shift.
    Select(Vec<String>, String, bool, bool),
    SelectAll(Vec<String>),
    SetLiked(Vec<String>, bool),
    ToggleLike(String),
    PlayNext(Vec<String>),
    AddToQueue(Vec<String>),
    AddTo(String, Vec<String>),
    NewPlaylistWith(Vec<String>),
    RemoveFrom(String, Vec<String>),
    SetHidden(Vec<String>, bool),
    AskDelete(Vec<String>),
    OpenArtist(String),
    OpenAlbum(String),
    Open(Route),
    Sort(SortMode),
    MoveInPlaylist(String, String, String),
    Reveal(String),
    JumpTo(usize),
    RemoveUpcoming(usize),
    MoveUpcoming(usize, usize),
    ClearUpcoming,
    Rename(String),
    AskDeletePlaylist(String),
    /// Fix metadata of these songs (paths), described as the second value.
    FixMeta(Vec<String>, String),
    /// Fix metadata of a playlist's songs.
    FixPlaylist(String),
}

impl App {
    pub fn apply(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::PlayRows(rows, i, from) => self.play_row(&from, &rows, i),
                Action::PlayAll(id) => {
                    if self.is_playing_from(&id) {
                        self.player.toggle_play();
                    } else {
                        self.play_all(&id);
                    }
                }
                Action::FixMeta(paths, scope) => {
                    let tracks = paths.iter().filter_map(|p| self.lib.tracks.get(p).cloned()).collect();
                    self.fix.start(scope, tracks);
                }
                Action::FixPlaylist(id) => {
                    if let Some(v) = self.find(&id) {
                        let (name, tracks) = (v.name.clone(), v.tracks.clone());
                        self.fix.start(name, tracks);
                    }
                }
                Action::TogglePlay => self.player.toggle_play(),
                Action::ToggleShuffleMode => self.toggle_shuffle(),
                Action::Select(rows, p, ctrl, shift) => self.select(&rows, &p, ctrl, shift),
                Action::SelectAll(rows) => self.selected = rows.into_iter().collect(),
                Action::SetLiked(p, like) => self.set_liked(&p, like),
                Action::ToggleLike(p) => self.toggle_like(&p),
                Action::PlayNext(p) => self.enqueue(&p, true),
                Action::AddToQueue(p) => self.enqueue(&p, false),
                Action::AddTo(id, paths) => self.add_to(&id, &paths),
                Action::NewPlaylistWith(paths) => self.dialog = Some(Dialog::CreatePlaylist { name: String::new(), add: paths }),
                Action::RemoveFrom(id, p) => self.remove_from(&id, &p),
                Action::SetHidden(p, h) => self.set_hidden(&p, h),
                Action::AskDelete(p) => self.dialog = Some(Dialog::DeleteFiles { paths: p }),
                Action::OpenArtist(n) => self.open_artist(&n),
                Action::OpenAlbum(a) => self.open_album(&a),
                Action::Open(r) => self.open(r),
                Action::Sort(m) => {
                    if let Route::Playlist(id) = self.route().clone() {
                        self.set_sort(&id, m);
                    }
                }
                Action::MoveInPlaylist(id, a, b) => self.move_in_playlist(&id, &a, &b),
                Action::Reveal(p) => {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,{p}")).spawn();
                }
                Action::JumpTo(i) => self.player.jump_to(i),
                Action::RemoveUpcoming(i) => self.player.remove_upcoming(i),
                Action::MoveUpcoming(a, b) => self.player.move_upcoming(a, b),
                Action::ClearUpcoming => self.player.clear_upcoming(),
                Action::Rename(id) => {
                    let name = self.users.get(&id).map(|p| p.name.clone()).unwrap_or_default();
                    self.dialog = Some(Dialog::RenamePlaylist { id, name });
                }
                Action::AskDeletePlaylist(id) => self.dialog = Some(Dialog::DeletePlaylist { id }),
            }
        }
    }

    fn keyboard(&mut self, ui: &Ui) {
        let ctx = ui.ctx().clone();
        let typing = ctx.egui_wants_keyboard_input();
        let (space, prev, next, find, back, fwd) = ctx.input_mut(|i| {
            (
                !typing && i.consume_key(Modifiers::NONE, Key::Space),
                i.consume_key(Modifiers::CTRL, Key::ArrowLeft),
                i.consume_key(Modifiers::CTRL, Key::ArrowRight),
                i.consume_key(Modifiers::CTRL, Key::F) || i.consume_key(Modifiers::CTRL, Key::K),
                i.consume_key(Modifiers::ALT, Key::ArrowLeft) || i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.consume_key(Modifiers::ALT, Key::ArrowRight) || i.pointer.button_pressed(egui::PointerButton::Extra2),
            )
        });
        if space {
            self.player.toggle_play();
        }
        if prev {
            self.player.previous();
        }
        if next {
            self.player.next();
        }
        if find {
            self.focus_search = true;
        }
        if back {
            self.back();
        }
        if fwd {
            self.forward();
        }
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.keyboard(ui);
        let mut actions = Vec::new();
        let gap = 8.0;
        let card = |m: Margin| Frame::new().fill(theme::PANEL).corner_radius(CornerRadius::same(theme::RADIUS)).inner_margin(m);

        egui::Panel::top("top")
            .exact_size(56.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(10, 8)))
            .show(ui, |ui| self.top_bar(ui, &mut actions));
        egui::Panel::bottom("player")
            .exact_size(84.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(12, 8)))
            .show(ui, |ui| self.player_bar(ui, &mut actions));

        // Below 1200 points the sidebar shows icons only and the right panel narrows, so the
        // page keeps room; the saved widths are those chosen in a wide window.
        let width = ui.ctx().content_rect().width();
        self.narrow = width < 1200.0;
        let collapsed = self.prefs.ui.sidebar_collapsed || self.narrow;
        let left = egui::Panel::left("library")
            .resizable(!collapsed)
            .default_size(if collapsed { 84.0 } else { self.prefs.ui.sidebar_width })
            .size_range(if collapsed { 84.0..=84.0 } else { 240.0..=520.0 })
            .show_separator_line(false)
            .frame(card(Margin::same(8)).outer_margin(Margin { left: gap as i8, right: 0, top: 0, bottom: 0 }))
            .show(ui, |ui| self.sidebar(ui, &mut actions));
        let left_w = left.response.rect.width();
        if !collapsed {
            let w = left_w;
            if (w - self.prefs.ui.sidebar_width).abs() > 1.0 {
                self.prefs.ui.sidebar_width = w;
                self.prefs_changed();
            }
        }
        if self.prefs.ui.right_open {
            // The page keeps at least 480 points.
            let right_max = (width - left_w - 4.0 * gap - 480.0).clamp(260.0, 520.0);
            let right = egui::Panel::right("now")
                .resizable(true)
                .default_size(self.prefs.ui.right_width.min(right_max))
                .size_range(260.0..=right_max)
                .show_separator_line(false)
                .frame(card(Margin::same(14)).outer_margin(Margin { left: 0, right: gap as i8, top: 0, bottom: 0 }))
                .show(ui, |ui| self.right_panel(ui, &mut actions));
            let w = right.response.rect.width();
            if !self.narrow && (w < right_max - 1.0 || right_max >= 520.0) && (w - self.prefs.ui.right_width).abs() > 1.0 {
                self.prefs.ui.right_width = w;
                self.prefs_changed();
            }
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::PANEL).corner_radius(CornerRadius::same(theme::RADIUS)).outer_margin(Margin::symmetric(gap as i8, 0)))
            .show(ui, |ui| self.page(ui, &mut actions));

        self.dialogs(ui.ctx(), &mut actions);
        self.download_dialog(ui.ctx());
        self.fix_dialog(ui.ctx());
        self.toasts_ui(ui.ctx());
        self.sync_hint_ui(ui.ctx());
        self.apply(actions);
    }

    /// "N new songs not on your phone yet — Sync": after a scan found songs the phone did not
    /// have at the last sync.
    fn sync_hint_ui(&mut self, ctx: &egui::Context) {
        let Some(n) = self.sync_hint else { return };
        // Not over the Sync page or a dialog.
        if *self.route() == crate::app::Route::Sync || self.dl.open || self.fix.open || self.dialog.is_some() {
            return;
        }
        let text = format!("{n} new {} not on your phone yet", if n == 1 { "song" } else { "songs" });
        egui::Area::new(egui::Id::unique("sync-hint"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-24.0, -110.0))
            .show(ctx, |ui| {
                Frame::new().fill(theme::PANEL_HI).stroke(egui::Stroke::new(1.0, theme::ACCENT)).corner_radius(10).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
                        crate::icons::paint(ui.painter(), r, crate::icons::Icon::Phone, theme::ACCENT);
                        let t = ui.label(egui::RichText::new(&text).color(theme::TEXT));
                        probe::record(ui, &format!("Sync hint: {text}"), t.rect);
                        ui.add_space(6.0);
                        if widgets::accent_button(ui, "Sync").clicked() {
                            self.sync_hint = None;
                            self.open(crate::app::Route::Sync);
                        }
                        let close = probe::button(ui, "Not now");
                        if close.clicked() {
                            self.sync_hint = None;
                        }
                    });
                });
            });
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        let Some((text, _)) = self.toasts.last() else { return };
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -110.0))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::new().fill(Color32::from_rgb(0xee, 0xee, 0xf4)).corner_radius(8).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                    ui.set_max_width(screen.width() * 0.6);
                    ui.label(egui::RichText::new(text).color(Color32::BLACK).font(theme::font(14.0)));
                });
            });
    }

    fn dialogs(&mut self, ctx: &egui::Context, _actions: &mut Vec<Action>) {
        let Some(dialog) = self.dialog.take() else { return };
        let mut keep = true;
        let mut next: Option<Dialog> = None;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).frame(Frame::popup(&ctx.global_style()).inner_margin(20).fill(theme::PANEL_HI));
        let resp = modal.show(ctx, |ui| {
            ui.set_width(380.0);
            match dialog {
                Dialog::CreatePlaylist { mut name, add } => {
                    ui.label(egui::RichText::new("New playlist").font(theme::bold(20.0)));
                    ui.add_space(10.0);
                    let r = ui.add(egui::TextEdit::singleline(&mut name).hint_text("My playlist").desired_width(f32::INFINITY));
                    probe::label(ui, &r, egui::Role::TextInput, "Playlist name");
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add_space(12.0);
                    let mut done = enter;
                    ui.horizontal(|ui| {
                        if widgets::accent_button(ui, "Create").clicked() {
                            done = true;
                        }
                        if probe::button(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                    if done {
                        let id = self.create_playlist(&name, &add);
                        if add.is_empty() {
                            self.open(Route::Playlist(id));
                        }
                        keep = false;
                    } else {
                        next = Some(Dialog::CreatePlaylist { name, add });
                    }
                }
                Dialog::RenamePlaylist { id, mut name } => {
                    ui.label(egui::RichText::new("Rename playlist").font(theme::bold(20.0)));
                    ui.add_space(10.0);
                    let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
                    probe::label(ui, &r, egui::Role::TextInput, "Playlist name");
                    r.request_focus();
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add_space(12.0);
                    let mut done = enter;
                    ui.horizontal(|ui| {
                        if widgets::accent_button(ui, "Save").clicked() {
                            done = true;
                        }
                        if probe::button(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                    if done {
                        self.rename_playlist(&id, &name);
                        keep = false;
                    } else {
                        next = Some(Dialog::RenamePlaylist { id, name });
                    }
                }
                Dialog::DeletePlaylist { id } => {
                    let name = self.users.get(&id).map(|p| p.name.clone()).unwrap_or_default();
                    ui.label(egui::RichText::new("Delete playlist?").font(theme::bold(20.0)));
                    ui.add_space(8.0);
                    ui.label(format!("“{name}” will be deleted. The songs stay in your library."));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::accent_button(ui, "Delete").clicked() {
                            self.delete_playlist(&id);
                            keep = false;
                        }
                        if probe::button(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                    if keep {
                        next = Some(Dialog::DeletePlaylist { id });
                    }
                }
                Dialog::DeleteFiles { paths } => {
                    let name = |path: &String| self.track(path).map(|t| format!("{} — {}", t.title, t.artist)).unwrap_or_else(|| path.clone());
                    let one = paths.len() == 1;
                    let head = if one { "Delete this file?".to_string() } else { format!("Delete {} files?", paths.len()) };
                    probe::text(ui, egui::RichText::new(head).font(theme::bold(20.0)));
                    ui.add_space(8.0);
                    const LISTED: usize = 8;
                    for p in paths.iter().take(LISTED) {
                        ui.label(name(p));
                    }
                    if one {
                        ui.label(egui::RichText::new(&paths[0]).small().color(theme::TEXT_DIM));
                    } else if paths.len() > LISTED {
                        ui.label(egui::RichText::new(format!("… and {} more", paths.len() - LISTED)).color(theme::TEXT_DIM));
                    }
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(if one { "It goes to the Recycle Bin." } else { "They go to the Recycle Bin." }).color(theme::TEXT_DIM));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        let b = egui::Button::new(egui::RichText::new("Delete").color(Color32::BLACK)).fill(theme::DANGER);
                        let b = ui.add(b);
                        probe::record(ui, "Confirm delete", b.rect);
                        if b.clicked() {
                            self.delete_files(&paths);
                            keep = false;
                        }
                        if probe::button(ui, "Cancel").clicked() {
                            keep = false;
                        }
                    });
                    if keep {
                        next = Some(Dialog::DeleteFiles { paths });
                    }
                }
            }
        });
        if resp.should_close() {
            keep = false;
        }
        if keep {
            self.dialog = next;
        }
    }

    pub fn right_toggle(&mut self, view: RightView) {
        if self.prefs.ui.right_open && self.right == view {
            self.prefs.ui.right_open = false;
        } else {
            self.prefs.ui.right_open = true;
            self.right = view;
        }
        self.prefs_changed();
    }
}
