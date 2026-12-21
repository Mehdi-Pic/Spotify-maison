//! The track table: virtualised rows, sortable header, hover/selection, context menu.


use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Ui};
use mediadrop_core::model::Track;
use mediadrop_core::text::split_artists;
use mediadrop_core::view::SortMode;

use super::{probe, Action};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::theme::{self, fmt_time};
use crate::ui::widgets;

pub const ROW_H: f32 = 56.0;

/// Where the rows come from (what the context menu and play offer).
pub struct TableCtx<'a> {
    /// Page id the queue is started from ("" for search results).
    pub from: &'a str,
    /// Set on a page of an app playlist ("Remove from this playlist", drag to reorder).
    pub user_playlist: Option<&'a str>,
    pub sort: Option<SortMode>,
    pub show_album: bool,
}

fn date(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_default()
}

const NUM_W: f32 = 44.0;
const LIKE_W: f32 = 40.0;
const DUR_W: f32 = 64.0;
const DATE_W: f32 = 120.0;

/// Widths of the flexible columns; 0 when hidden.
#[derive(Debug, PartialEq)]
pub struct Columns {
    pub title_w: f32,
    pub album_w: f32,
    pub date_w: f32,
}

/// As the table narrows, Album goes first, then Date added; the title keeps at least ~260 px.
pub fn columns(width: f32, album_wanted: bool) -> Columns {
    let fixed = NUM_W + LIKE_W + DUR_W;
    let date_w = if width >= fixed + 260.0 + DATE_W { DATE_W } else { 0.0 };
    let flex = width - fixed - date_w;
    let album_w = if album_wanted && flex >= 440.0 { (flex * 0.4).round() } else { 0.0 };
    Columns { title_w: flex - album_w, album_w, date_w }
}

/// Shows the header and the rows. `rows` are what the page lists (hidden ones dimmed).
pub fn table(app: &mut App, ui: &mut Ui, rows: &[Track], tc: &TableCtx, actions: &mut Vec<Action>) {
    let width = ui.available_width();
    let Columns { title_w, album_w, date_w } = columns(width, tc.show_album);
    let (show_album, wide) = (album_w > 0.0, date_w > 0.0);
    let (num_w, like_w, dur_w) = (NUM_W, LIKE_W, DUR_W);
    let x0 = ui.cursor().min.x;
    let cols = [x0, x0 + num_w, x0 + num_w + title_w, x0 + num_w + title_w + album_w, x0 + num_w + title_w + album_w + date_w, x0 + width - dur_w];

    // Header.
    let (hrect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
    let hy = hrect.center().y;
    let head = |ui: &mut Ui, x: f32, w: f32, label: &str, mode: Option<SortMode>, right: bool, actions: &mut Vec<Action>| {
        let r = Rect::from_min_size(pos2(x, hrect.top()), vec2(w, hrect.height()));
        let resp = ui.interact(r, ui.scope_id().with(("head", label)), if mode.is_some() && tc.sort.is_some() { Sense::click() } else { Sense::hover() });
        let active = mode.is_some() && tc.sort == mode;
        let color = if active { theme::ACCENT } else if resp.hovered() && mode.is_some() { theme::TEXT } else { theme::TEXT_DIM };
        let anchor = if right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
        let px = if right { r.right() - 12.0 } else { r.left() + 8.0 };
        ui.painter().text(pos2(px, hy), anchor, label, theme::font(13.0), color);
        if resp.clicked()
            && let Some(m) = mode
        {
            actions.push(Action::Sort(if tc.sort == Some(m) { SortMode::Custom } else { m }));
        }
    };
    head(ui, cols[0], num_w, "#", Some(SortMode::Custom), false, actions);
    head(ui, cols[1], title_w, "Title", Some(SortMode::Title), false, actions);
    if show_album {
        head(ui, cols[2], album_w, "Album", Some(SortMode::Album), false, actions);
    }
    if wide {
        head(ui, cols[3], date_w, "Date added", Some(SortMode::Added), false, actions);
    }
    head(ui, cols[5], dur_w, "Time", None, true, actions);
    widgets::hline(ui, hrect.bottom() - 1.0, hrect.left(), hrect.right());
    ui.add_space(6.0);

    let current = app.player.current_path().map(str::to_string);
    let playing = app.player.playing;
    let hidden = app.d.hidden.clone();
    let liked = app.d.liked.clone();

    // Ctrl+A selects the page's rows, Escape clears (not while typing or under a dialog).
    let paths = || rows.iter().map(|t| t.path.clone()).collect::<Vec<_>>();
    if !ui.ctx().egui_wants_keyboard_input() && app.dialog.is_none() && !app.dl.open && !app.fix.open {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::A)) {
            actions.push(Action::SelectAll(paths()));
        }
        if !app.selected.is_empty() && !egui::Popup::is_any_open(ui.ctx()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            app.clear_selection();
        }
    }

    // Rows: drawn as one tall area; only the visible part is laid out by the parent scroll area.
    let total_h = rows.len() as f32 * ROW_H;
    let (area, _) = ui.allocate_exact_size(vec2(width, total_h), Sense::hover());
    let clip = ui.clip_rect();
    let first = (((clip.top() - area.top()) / ROW_H).floor().max(0.0)) as usize;
    let last = (((clip.bottom() - area.top()) / ROW_H).ceil().max(0.0) as usize).min(rows.len());
    for i in first..last {
        let t = &rows[i];
        let rect = Rect::from_min_size(pos2(area.left(), area.top() + i as f32 * ROW_H), vec2(width, ROW_H));
        let id = ui.scope_id().with(("row", i, &t.path));
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        probe::label(ui, &resp, egui::Role::Button, &format!("{} — {}", t.title, t.artist));
        let is_hidden = hidden.contains(&t.path);
        let is_current = current.as_deref() == Some(t.path.as_str());
        let selected = app.selected.contains(&t.path);
        // The pointer over the row (its play and like buttons sit on top and take the hover).
        let hovered = ui.rect_contains_pointer(rect) || resp.context_menu_opened();
        if selected {
            ui.painter().rect_filled(rect, 6.0, theme::SELECTED);
        } else if hovered {
            ui.painter().rect_filled(rect, 6.0, theme::HOVER.gamma_multiply(0.7));
        }
        let alpha = if is_hidden { 0.45 } else { 1.0 };
        let title_color = if is_current { theme::ACCENT } else { theme::TEXT }.gamma_multiply(alpha);
        let dim = theme::TEXT_DIM.gamma_multiply(alpha);
        let cy = rect.center().y;

        // # column: number, or play / playing indicator.
        let num_rect = Rect::from_center_size(pos2(cols[0] + num_w / 2.0, cy), vec2(18.0, 18.0));
        if hovered {
            let icon = if is_current && playing { Icon::Pause } else { Icon::Play };
            icons::paint(ui.painter(), num_rect, icon, theme::TEXT);
            let pr = ui.interact(num_rect.expand(6.0), id.with("play"), Sense::click());
            probe::label(ui, &pr, egui::Role::Button, &format!("Play {}", t.title));
            if pr.clicked() {
                if is_current {
                    actions.push(Action::TogglePlay);
                } else {
                    actions.push(Action::PlayRows(rows.to_vec(), i, tc.from.to_string()));
                }
            }
        } else if is_current && playing {
            icons::paint(ui.painter(), num_rect, Icon::NowPlaying, theme::ACCENT);
        } else {
            ui.painter().text(num_rect.center(), Align2::CENTER_CENTER, (i + 1).to_string(), theme::font(14.0), if is_current { theme::ACCENT } else { dim });
        }

        // Title column: cover, title, artist.
        let cover = Rect::from_min_size(pos2(cols[1] + 4.0, cy - 20.0), vec2(40.0, 40.0));
        widgets::cover_at(ui, &mut app.covers, cover, t.cover_key.as_deref(), &t.path, 4.0);
        if is_hidden {
            ui.painter().rect_filled(cover, 4.0, Color32::from_black_alpha(140));
        }
        let tx = cover.right() + 12.0;
        let tw = cols[1] + title_w - tx - 12.0;
        widgets::paint_fit(ui, pos2(tx, cy - 9.0), &t.title, theme::font(15.0), title_color, tw);
        // Artists: each one clickable.
        let mut ax = tx;
        let names = split_artists(&t.artist);
        let names = if names.is_empty() { vec![t.artist.clone()] } else { names };
        let font = theme::font(13.0);
        let width = |s: &str| ui.ctx().fonts_mut(|f| f.layout_no_wrap(s.to_string(), font.clone(), dim).size().x);
        for (k, name) in names.iter().enumerate() {
            let room = tx + tw - ax;
            if room < 20.0 {
                break;
            }
            // "A, B, C": when the next name has no room left, this one ends the line with "…"
            // instead of a comma.
            let more = k + 1 < names.len();
            let label = if !more {
                name.clone()
            } else if width(&format!("{name},")) + 5.0 + 30.0 <= room {
                format!("{name},")
            } else {
                format!("{name} …")
            };
            let r = widgets::paint_fit(ui, pos2(ax, cy + 11.0), &label, font.clone(), dim, room);
            let ar = ui.interact(r, id.with(("artist", k)), Sense::click());
            probe::label(ui, &ar, egui::Role::Link, &format!("Artist: {name}"));
            if ar.hovered() {
                ui.painter().line_segment([r.left_bottom(), r.right_bottom()], (1.0, dim));
            }
            if ar.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.push(Action::OpenArtist(name.clone()));
            }
            ax = r.right() + 5.0;
            if label.ends_with('…') {
                break;
            }
        }

        if show_album && !t.album.is_empty() {
            let r = widgets::paint_fit(ui, pos2(cols[2] + 8.0, cy), &t.album, theme::font(13.5), dim, album_w - 16.0);
            let ar = ui.interact(r, id.with("album"), Sense::click());
            probe::label(ui, &ar, egui::Role::Link, &format!("Album: {}", t.album));
            if ar.hovered() {
                ui.painter().line_segment([r.left_bottom(), r.right_bottom()], (1.0, dim));
            }
            if ar.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                actions.push(Action::OpenAlbum(t.album.clone()));
            }
        }
        if wide {
            ui.painter().text(pos2(cols[3] + 8.0, cy), Align2::LEFT_CENTER, date(t.modified), theme::font(13.0), dim);
        }
        // Like.
        let is_liked = liked.contains(&t.path);
        if is_liked || hovered {
            let lr = Rect::from_center_size(pos2(cols[4] + like_w / 2.0, cy), vec2(18.0, 18.0));
            let r = ui.interact(lr.expand(6.0), id.with("like"), Sense::click());
            probe::label(ui, &r, egui::Role::Button, &format!("{} {}", if is_liked { "Unlike" } else { "Like" }, t.title));
            let color = if is_liked { theme::ACCENT } else if r.hovered() { theme::TEXT } else { theme::TEXT_DIM };
            icons::paint(ui.painter(), lr, if is_liked { Icon::HeartFilled } else { Icon::Heart }, color);
            if r.on_hover_text(if is_liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }).clicked() {
                actions.push(Action::ToggleLike(t.path.clone()));
            }
        }
        ui.painter().text(pos2(cols[5] + dur_w - 12.0, cy), Align2::RIGHT_CENTER, fmt_time(t.duration_ms.max(0) as u64), theme::font(13.0), dim);
        if is_hidden {
            ui.painter().text(pos2(cols[5] - 4.0, cy), Align2::RIGHT_CENTER, "Hidden", theme::font(11.0), theme::TEXT_FAINT);
        }

        if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            actions.push(Action::Select(paths(), t.path.clone(), m.command, m.shift));
        }
        if resp.double_clicked() {
            actions.push(Action::PlayRows(rows.to_vec(), i, tc.from.to_string()));
        }
        // Drag to reorder (app playlists in custom order).
        if let Some(pid) = tc.user_playlist
            && tc.sort == Some(SortMode::Custom)
        {
            if resp.drag_started() {
                resp.dnd_set_drag_payload(t.key.clone());
            }
            if let Some(from) = resp.dnd_hover_payload::<String>()
                && *from != t.key
            {
                let above = ui.ctx().pointer_hover_pos().is_some_and(|p| p.y < cy);
                let y = if above { rect.top() } else { rect.bottom() };
                ui.painter().line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], (2.0, theme::ACCENT));
            }
            if let Some(from) = resp.dnd_release_payload::<String>()
                && *from != t.key
            {
                actions.push(Action::MoveInPlaylist(pid.to_string(), (*from).clone(), t.key.clone()));
            }
        }
        // A right-click outside the selection is about that row alone.
        if resp.secondary_clicked() && !selected {
            actions.push(Action::Select(vec![], t.path.clone(), false, false));
        }
        resp.context_menu(|ui| {
            if selected && app.selected.len() > 1 {
                let picked: Vec<&Track> = rows.iter().filter(|t| app.selected.contains(&t.path)).collect();
                if picked.len() > 1 {
                    selection_menu(app, ui, &picked, tc.user_playlist, actions);
                    return;
                }
            }
            track_menu(app, ui, t, is_liked, is_hidden, tc.user_playlist, actions);
        });
    }
}

fn add_to_playlist(app: &App, ui: &mut Ui, paths: &[String], actions: &mut Vec<Action>) {
    let sub = ui.menu_button("Add to playlist", |ui| {
        if probe::button(ui, "+ New playlist…").clicked() {
            actions.push(Action::NewPlaylistWith(paths.to_vec()));
            ui.close();
        }
        ui.separator();
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for p in &app.users.all {
                let b = ui.button(&p.name);
                probe::record(ui, &format!("Add to {}", p.name), b.rect);
                if b.clicked() {
                    actions.push(Action::AddTo(p.id.clone(), paths.to_vec()));
                    ui.close();
                }
            }
        });
    });
    probe::record(ui, "Add to playlist", sub.response.rect);
}

/// The right-click menu of several selected rows (in the page's order).
fn selection_menu(app: &App, ui: &mut Ui, picked: &[&Track], user_playlist: Option<&str>, actions: &mut Vec<Action>) {
    let paths: Vec<String> = picked.iter().map(|t| t.path.clone()).collect();
    let n = paths.len();
    ui.set_min_width(220.0);
    probe::text(ui, egui::RichText::new(format!("{n} songs selected")).strong());
    ui.separator();
    let mut item = |ui: &mut Ui, text: egui::RichText, a: &dyn Fn() -> Action| {
        if probe::button(ui, text).clicked() {
            actions.push(a());
            ui.close();
        }
    };
    item(ui, "Play next".into(), &|| Action::PlayNext(paths.clone()));
    item(ui, "Add to queue".into(), &|| Action::AddToQueue(paths.clone()));
    let mut added = vec![];
    add_to_playlist(app, ui, &paths, &mut added);
    if let Some(pid) = user_playlist {
        item(ui, "Remove from this playlist".into(), &|| Action::RemoveFrom(pid.to_string(), paths.clone()));
    }
    let all_liked = paths.iter().all(|p| app.d.liked.contains(p));
    item(ui, if all_liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }.into(), &|| Action::SetLiked(paths.clone(), !all_liked));
    ui.separator();
    item(ui, "Fix metadata…".into(), &|| Action::FixMeta(paths.clone(), format!("{n} selected songs")));
    ui.separator();
    let all_hidden = paths.iter().all(|p| app.d.hidden.contains(p));
    item(ui, if all_hidden { "Show songs" } else { "Hide songs" }.into(), &|| Action::SetHidden(paths.clone(), !all_hidden));
    item(ui, egui::RichText::new(format!("Delete {n} files…")).color(theme::DANGER), &|| Action::AskDelete(paths.clone()));
    actions.append(&mut added);
}

/// The right-click menu of a song (mirrors the phone's track menu).
pub fn track_menu(app: &App, ui: &mut Ui, t: &Track, liked: bool, hidden: bool, user_playlist: Option<&str>, actions: &mut Vec<Action>) {
    ui.set_min_width(220.0);
    ui.label(egui::RichText::new(&t.title).strong());
    ui.label(egui::RichText::new(&t.artist).color(theme::TEXT_DIM).small());
    ui.separator();
    if probe::button(ui, "Play next").clicked() {
        actions.push(Action::PlayNext(vec![t.path.clone()]));
        ui.close();
    }
    if probe::button(ui, "Add to queue").clicked() {
        actions.push(Action::AddToQueue(vec![t.path.clone()]));
        ui.close();
    }
    add_to_playlist(app, ui, std::slice::from_ref(&t.path), actions);
    if let Some(pid) = user_playlist
        && probe::button(ui, "Remove from this playlist").clicked()
    {
        actions.push(Action::RemoveFrom(pid.to_string(), vec![t.path.clone()]));
        ui.close();
    }
    if probe::button(ui, if liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }).clicked() {
        actions.push(Action::ToggleLike(t.path.clone()));
        ui.close();
    }
    ui.separator();
    if let Some(a) = split_artists(&t.artist).into_iter().next()
        && probe::button(ui, "Go to artist").clicked()
    {
        actions.push(Action::OpenArtist(a));
        ui.close();
    }
    if !t.album.trim().is_empty() && probe::button(ui, "Go to album").clicked() {
        actions.push(Action::OpenAlbum(t.album.clone()));
        ui.close();
    }
    if probe::button(ui, "Show in folder").clicked() {
        actions.push(Action::Reveal(t.path.clone()));
        ui.close();
    }
    if probe::button(ui, "Fix metadata…").on_hover_text("Album, year, track number and cover from MusicBrainz; you check them before anything is written").clicked() {
        actions.push(Action::FixMeta(vec![t.path.clone()], t.title.clone()));
        ui.close();
    }
    ui.separator();
    if probe::button(ui, if hidden { "Show song" } else { "Hide song" })
        .on_hover_text(if hidden { "Play and shuffle will pick it again" } else { "Play and shuffle will skip it" })
        .clicked()
    {
        actions.push(Action::SetHidden(vec![t.path.clone()], !hidden));
        ui.close();
    }
    if probe::button(ui, egui::RichText::new("Delete file…").color(theme::DANGER)).clicked() {
        actions.push(Action::AskDelete(vec![t.path.clone()]));
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_hides_first_then_date_added() {
        // The centre of a 1400 px window with both side panels: everything fits.
        let c = columns(732.0, true);
        assert!(c.album_w > 150.0 && c.date_w == DATE_W && c.title_w > 250.0, "{c:?}");
        // Narrower: no album, date still there.
        let c = columns(600.0, true);
        assert!(c.album_w == 0.0 && c.date_w == DATE_W, "{c:?}");
        // Narrower still: title only.
        let c = columns(400.0, true);
        assert_eq!((0.0, 0.0), (c.album_w, c.date_w));
        // Pages without an album column (album pages).
        assert_eq!(0.0, columns(1200.0, false).album_w);
    }
}
