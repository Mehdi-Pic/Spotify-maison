//! Listening stats and the recap of a period (port of `StatsScreen` in ExtraScreens.kt).

use chrono::{Datelike, Local, NaiveDate};
use egui::{vec2, Align, Color32, CornerRadius, Layout, Rect, Sense, Ui};
use mediadrop_core::stats::month_key;
use mediadrop_core::storage::now_ms;
use mediadrop_core::wrapped::Wrapped;

use super::{widgets, Action};
use crate::app::App;
use crate::theme;

/// "45 s", "12 min", "3 h 05", "214 h".
pub fn hours(ms: i64) -> String {
    let min = ms / 60_000;
    if (1..60_000).contains(&ms) {
        format!("{} s", ms / 1000)
    } else if min < 60 {
        format!("{min} min")
    } else if min < 600 {
        format!("{} h {:02}", min / 60, min % 60)
    } else {
        format!("{} h", min / 60)
    }
}

/// "1 play", "3 plays".
fn n(count: i64, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

const DAY_PARTS: [&str; 4] = ["at night", "in the morning", "in the afternoon", "in the evening"];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(theme::PANEL_HI)
        .corner_radius(10)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// One figure with its caption, as a tile.
fn fact(ui: &mut Ui, value: &str, label: &str) {
    card(ui, |ui| {
        ui.label(egui::RichText::new(value).font(theme::bold(22.0)).color(theme::TEXT));
        ui.label(egui::RichText::new(label).font(theme::font(13.0)).color(theme::TEXT_DIM));
    });
}

/// A row of tiles sharing the width.
fn facts(ui: &mut Ui, items: &[(String, String)]) {
    let gap = 12.0;
    let w = (ui.available_width() - gap * (items.len() as f32 - 1.0)) / items.len() as f32;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (v, l) in items {
            ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| fact(ui, v, l));
        }
    });
}

/// Bars of the same width, the tallest value filling the height; hover shows the value.
fn bars(ui: &mut Ui, values: &[i64], labels: &[String], height: f32) {
    let max = values.iter().copied().max().unwrap_or(0).max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height + 20.0), Sense::hover());
    let slot = rect.width() / values.len() as f32;
    let p = ui.painter();
    for (i, &v) in values.iter().enumerate() {
        let x0 = rect.left() + slot * i as f32 + 2.0;
        let h = (v as f32 / max).max(0.02) * height;
        let bar = Rect::from_min_max(egui::pos2(x0, rect.top() + height - h), egui::pos2(x0 + slot - 4.0, rect.top() + height));
        let color = if v > 0 { theme::ACCENT } else { Color32::from_white_alpha(38) };
        p.rect_filled(bar, CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, color);
        if let Some(l) = labels.get(i).filter(|l| !l.is_empty()) {
            p.text(
                egui::pos2(x0 + (slot - 4.0) / 2.0, rect.top() + height + 4.0),
                egui::Align2::CENTER_TOP,
                l,
                theme::font(11.0),
                theme::TEXT_DIM,
            );
        }
        let hit = Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x0 + slot - 4.0, rect.top() + height));
        ui.interact(hit, ui.scope_id().with(("bar", i)), Sense::hover()).on_hover_text(hours(v));
    }
}

fn day_label(d: NaiveDate, with_year: bool) -> String {
    let m = MONTHS[d.month0() as usize];
    if with_year { format!("{} {m} {}", d.day(), d.year()) } else { format!("{} {m}", d.day()) }
}

impl App {
    pub(super) fn stats_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(1100.0));
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(egui::RichText::new("Listening stats").font(theme::bold(30.0)).color(theme::TEXT));
                ui.add_space(6.0);
                self.totals(ui);
                ui.add_space(14.0);
                self.recap_section(ui, actions);
            });
        });
    }

    fn totals(&mut self, ui: &mut Ui) {
        let months = &self.stats.data.months;
        let total: i64 = months.values().sum();
        let this_month = months.get(&month_key(now_ms())).copied().unwrap_or(0);
        facts(ui, &[(hours(this_month), "This month".into()), (hours(total), "All time".into())]);
        // The last 12 months, oldest first.
        let today = Local::now().date_naive().with_day(1).unwrap();
        let (mut values, mut labels) = (vec![], vec![]);
        for back in (0..12).rev() {
            let d = today.checked_sub_months(chrono::Months::new(back)).unwrap();
            let at = d.and_hms_opt(12, 0, 0).unwrap().and_local_timezone(Local).earliest().map(|t| t.timestamp_millis());
            values.push(at.and_then(|t| months.get(&month_key(t)).copied()).unwrap_or(0));
            labels.push(MONTHS[d.month0() as usize].to_string());
        }
        card(ui, |ui| {
            ui.label(egui::RichText::new("Listening time per month").font(theme::bold(15.0)).color(theme::TEXT));
            ui.add_space(8.0);
            bars(ui, &values, &labels, 120.0);
        });
    }

    fn recap_section(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(r) = self.recap() else { return };
        let w = r.wrapped.clone();
        let periods: Vec<(String, String)> = r.periods.iter().map(|p| (p.id.clone(), p.label.clone())).collect();

        ui.label(egui::RichText::new("Your recap").font(theme::bold(22.0)).color(theme::TEXT));
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for (id, label) in &periods {
                if widgets::pill(ui, label, *id == w.period.id).clicked() {
                    pick = Some(id.clone());
                }
            }
        });
        if let Some(id) = pick {
            self.select_stats_period(&id);
            ui.ctx().request_repaint();
        }
        if w.empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(
                        "Nothing listened in this period yet. A song counts once you have listened to 30 seconds of it.",
                    )
                    .color(theme::TEXT_DIM),
                );
            });
            return;
        }
        let all = w.period.all_time();

        card(ui, |ui| {
            ui.label(egui::RichText::new("Minutes listened").font(theme::font(13.0)).color(theme::TEXT_DIM));
            ui.label(
                egui::RichText::new(format_thousands(w.total_ms / 60_000)).font(theme::bold(44.0)).color(theme::ACCENT),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} · {} · {} · {}",
                    hours(w.total_ms),
                    n(w.plays, "play"),
                    n(w.songs, "song"),
                    n(w.artists, "artist")
                ))
                .color(theme::TEXT_DIM),
            );
        });
        if w.active_days > 0 {
            let fourth = match w.discoveries {
                Some(d) => (d.to_string(), format!("{} played for the first time", if d == 1 { "song" } else { "songs" })),
                None => (w.albums.to_string(), if w.albums == 1 { "album" } else { "albums" }.to_string()),
            };
            facts(
                ui,
                &[
                    (
                        w.active_days.to_string(),
                        format!(
                            "{} with music · {} a day",
                            if w.active_days == 1 { "day" } else { "days" },
                            hours(w.total_ms / w.active_days)
                        ),
                    ),
                    (w.streak.to_string(), format!("{} in a row, longest streak", if w.streak == 1 { "day" } else { "days" })),
                    (
                        w.best_day.map(|d| day_label(d, all)).unwrap_or_else(|| "–".into()),
                        format!("biggest day · {}", hours(w.best_day_ms)),
                    ),
                    fourth,
                ],
            );
        }
        ui.add_space(8.0);
        self.top_song(ui, &w, all, actions);
        ui.add_space(8.0);
        // Songs and artists side by side.
        let half = (ui.available_width() - 24.0) / 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            ui.allocate_ui_with_layout(vec2(half, 0.0), Layout::top_down(Align::Min), |ui| {
                self.top_songs(ui, &w, actions);
            });
            ui.allocate_ui_with_layout(vec2(half, 0.0), Layout::top_down(Align::Min), |ui| {
                self.top_artists(ui, &w, actions);
            });
        });
        if !w.top_albums.is_empty() {
            ui.add_space(8.0);
            widgets::section_title(ui, "Top albums", None);
            let mut open = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for a in w.top_albums.iter().take(5) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(160.0, 220.0), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, 8.0, theme::HOVER);
                    }
                    let img = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(144.0, 144.0));
                    let seed = a.track.as_ref().map(|t| t.path.clone()).unwrap_or_else(|| a.name.clone());
                    widgets::cover_at(ui, &mut self.covers, img, a.track.as_ref().and_then(|t| t.cover_key.as_deref()), &seed, 6.0);
                    let x = rect.left() + 8.0;
                    widgets::paint_fit(ui, egui::pos2(x, img.bottom() + 8.0), &a.name, theme::bold(14.0), theme::TEXT, 144.0);
                    widgets::paint_fit(ui, egui::pos2(x, img.bottom() + 28.0), &a.artist, theme::font(13.0), theme::TEXT_DIM, 144.0);
                    widgets::paint_fit(ui, egui::pos2(x, img.bottom() + 46.0), &hours(a.ms), theme::font(12.0), theme::TEXT_FAINT, 144.0);
                    if resp.clicked() {
                        open = Some(a.name.clone());
                    }
                }
            });
            if let Some(name) = open {
                actions.push(Action::OpenAlbum(name));
            }
        }
        if w.active_days > 0 {
            ui.add_space(8.0);
            widgets::section_title(ui, "When you listen", None);
            card(ui, |ui| {
                let title = w.day_part().map(|p| format!("Mostly {}", DAY_PARTS[p])).unwrap_or_else(|| "By hour of the day".into());
                ui.label(egui::RichText::new(title).font(theme::bold(15.0)).color(theme::TEXT));
                ui.add_space(8.0);
                let labels: Vec<String> = (0..24).map(|h| if h % 3 == 0 { format!("{h}h") } else { String::new() }).collect();
                bars(ui, &w.hours, &labels, 90.0);
                ui.add_space(14.0);
                ui.label(egui::RichText::new("By day of the week").font(theme::bold(15.0)).color(theme::TEXT));
                ui.add_space(8.0);
                let labels: Vec<String> = WEEKDAYS.iter().map(|s| s.to_string()).collect();
                bars(ui, &w.weekdays, &labels, 70.0);
            });
        }
        if w.months.len() > 1 {
            ui.add_space(8.0);
            widgets::section_title(ui, "Month by month", None);
            for m in &w.months {
                ui.horizontal(|ui| {
                    let label = format!("{}{}", MONTHS[m.month as usize - 1], if all { format!(" {:02}", m.year % 100) } else { String::new() });
                    ui.add_sized(vec2(70.0, 20.0), egui::Label::new(egui::RichText::new(label).color(theme::TEXT_DIM)));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(egui::RichText::new(m.top_artist.as_deref().unwrap_or("–")).color(theme::TEXT));
                        if let Some(s) = &m.top_song {
                            ui.label(egui::RichText::new(s).font(theme::font(13.0)).color(theme::TEXT_DIM));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(egui::RichText::new(hours(m.ms)).color(theme::TEXT_DIM));
                    });
                });
            }
        }
        ui.add_space(10.0);
        let mut note = "A play counts after 30 seconds of a song; artists and albums are ranked by listening time.".to_string();
        if let Some(since) = w.since
            && let Some(d) = chrono::DateTime::from_timestamp_millis(since)
        {
            let d = d.with_timezone(&Local).date_naive();
            note += &format!(
                " Dated history since {}: what was listened before only shows in All time.",
                day_label(d, true)
            );
        }
        ui.label(egui::RichText::new(note).font(theme::font(13.0)).color(theme::TEXT_DIM));
    }

    fn top_song(&mut self, ui: &mut Ui, w: &Wrapped, all: bool, actions: &mut Vec<Action>) {
        let Some(s) = w.top_songs.first() else { return };
        widgets::section_title(ui, "Top song", None);
        let resp = card(ui, |ui| {
            ui.horizontal(|ui| {
                let (img, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
                let seed = s.track.as_ref().map(|t| t.path.clone()).unwrap_or_else(|| s.key.clone());
                widgets::cover_at(ui, &mut self.covers, img, s.track.as_ref().and_then(|t| t.cover_key.as_deref()), &seed, 6.0);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&s.title).font(theme::bold(20.0)).color(theme::TEXT));
                    ui.label(egui::RichText::new(&s.artist).color(theme::TEXT_DIM));
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(format!("{} · {}", n(s.plays, "play"), hours(s.ms))).color(theme::TEXT));
                    let mut facts = vec![];
                    if let Some(d) = s.first_day {
                        facts.push(format!("first played {}", day_label(d, all)));
                    }
                    if let Some(d) = s.peak_day.filter(|_| s.peak_plays > 1) {
                        facts.push(format!("{} times on {}", s.peak_plays, day_label(d, all)));
                    }
                    if !facts.is_empty() {
                        ui.label(egui::RichText::new(facts.join(" · ")).font(theme::font(13.0)).color(theme::TEXT_DIM));
                    }
                });
            })
            .response
        });
        if let Some(t) = &s.track
            && ui.interact(resp.rect, ui.scope_id().with("top-song"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
        {
            actions.push(Action::PlayRows(vec![t.clone()], 0, String::new()));
        }
    }

    fn top_songs(&mut self, ui: &mut Ui, w: &Wrapped, actions: &mut Vec<Action>) {
        if w.top_songs.is_empty() {
            return;
        }
        let id = ui.scope_id().with(("all-songs", &w.period.id));
        let show_all = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        widgets::section_title(ui, "Top songs", None);
        let shown = if show_all { w.top_songs.len() } else { 10.min(w.top_songs.len()) };
        for (i, s) in w.top_songs.iter().take(shown).enumerate() {
            let cover = Some((s.track.as_ref().and_then(|t| t.cover_key.clone()), s.track.as_ref().map(|t| t.path.clone()).unwrap_or_else(|| s.key.clone())));
            let clicked = self.rank_row(ui, i + 1, &s.title, Some(&s.artist), &s.plays.to_string(), cover, s.track.is_some());
            if clicked && let Some(t) = &s.track {
                actions.push(Action::PlayRows(vec![t.clone()], 0, String::new()));
            }
        }
        if !show_all
            && w.top_songs.len() > 10
            && ui.add(egui::Label::new(egui::RichText::new(format!("Show the top {}", w.top_songs.len())).color(theme::ACCENT)).sense(Sense::click())).clicked()
        {
            ui.data_mut(|d| d.insert_temp(id, true));
        }
    }

    fn top_artists(&mut self, ui: &mut Ui, w: &Wrapped, actions: &mut Vec<Action>) {
        if w.top_artists.is_empty() {
            return;
        }
        widgets::section_title(ui, "Top artists", None);
        for (i, a) in w.top_artists.iter().take(10).enumerate() {
            let sub = format!("{} · {}", n(a.plays, "play"), n(a.songs, "song"));
            // Only artists with a page (a deleted song's artist may have none).
            let id = format!("{}{}", mediadrop_core::model::ARTIST_PREFIX, mediadrop_core::text::normalize(&a.name));
            let has_page = self.d.artists.iter().any(|v| v.id == id);
            if self.rank_row(ui, i + 1, &a.name, Some(&sub), &hours(a.ms), None, has_page) {
                actions.push(Action::OpenArtist(a.name.clone()));
            }
        }
        if w.top_artists.len() >= 5 {
            ui.label(
                egui::RichText::new(format!(
                    "Your five top artists make {} % of your listening time.",
                    (w.top5_share * 100.0) as i32
                ))
                .font(theme::font(13.0))
                .color(theme::TEXT_DIM),
            );
        }
    }

    /// One ranked line; returns true when clicked (only if `clickable`).
    #[allow(clippy::too_many_arguments)]
    fn rank_row(
        &mut self,
        ui: &mut Ui,
        rank: usize,
        title: &str,
        subtitle: Option<&str>,
        value: &str,
        cover: Option<(Option<String>, String)>,
        clickable: bool,
    ) -> bool {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), if clickable { Sense::click() } else { Sense::hover() });
        if clickable && resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, theme::HOVER);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let p = ui.painter();
        p.text(egui::pos2(rect.left() + 18.0, rect.center().y), egui::Align2::CENTER_CENTER, rank.to_string(), theme::font(14.0), theme::TEXT_DIM);
        let mut x = rect.left() + 38.0;
        if let Some((key, seed)) = cover {
            let img = Rect::from_min_size(egui::pos2(x, rect.top() + 6.0), vec2(40.0, 40.0));
            widgets::cover_at(ui, &mut self.covers, img, key.as_deref(), &seed, 4.0);
            x += 52.0;
        }
        let vg = widgets::fit_galley(ui, value, theme::font(13.0), theme::TEXT_DIM, 120.0);
        let vx = rect.right() - 10.0 - vg.size().x;
        ui.painter().galley(egui::pos2(vx, rect.center().y - vg.size().y / 2.0), vg, theme::TEXT_DIM);
        let max = (vx - x - 10.0).max(20.0);
        match subtitle {
            Some(s) => {
                widgets::paint_fit(ui, egui::pos2(x, rect.top() + 7.0), title, theme::font(15.0), theme::TEXT, max);
                widgets::paint_fit(ui, egui::pos2(x, rect.top() + 28.0), s, theme::font(13.0), theme::TEXT_DIM, max);
            }
            None => {
                widgets::paint_fit(ui, egui::pos2(x, rect.center().y - 9.0), title, theme::font(15.0), theme::TEXT, max);
            }
        }
        clickable && resp.clicked()
    }
}

/// 12345 → "12,345".
fn format_thousands(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_numbers() {
        assert_eq!("45 s", hours(45_000));
        assert_eq!("0 min", hours(0));
        assert_eq!("12 min", hours(12 * 60_000));
        assert_eq!("3 h 05", hours(185 * 60_000));
        assert_eq!("214 h", hours(214 * 3_600_000));
        assert_eq!("1 play", n(1, "play"));
        assert_eq!("3 plays", n(3, "play"));
        assert_eq!("12,345", format_thousands(12_345));
        assert_eq!("999", format_thousands(999));
    }
}
