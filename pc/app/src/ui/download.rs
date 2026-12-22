//! "Download music": type a name or paste a link (Spotify, YouTube…), check the title, artist
//! and cover (or the list of an album / playlist), choose where it goes, download. Downloads run
//! in the background and are listed at the bottom (port of `DownloadDialog.kt`).

use egui::{vec2, Align, Color32, CornerRadius, Frame, Key, Layout, Margin, Rect, RichText, Sense, Ui};
use mediadrop_core::download::queue::{DownloadJob, DownloadTarget, JobState};
use mediadrop_core::download::{DownloadItem, SongResult};

use super::{probe, widgets};
use crate::app::App;
use crate::downloads::Preview;
use crate::icons::{self, Icon};
use crate::theme;

const HELP: &str = "Type the name of a song: the best match shows here with its cover, so you can check it before downloading.\n\nOr paste a link: a Spotify song, album or playlist, a YouTube video or playlist.";

impl App {
    pub(super) fn download_dialog(&mut self, ctx: &egui::Context) {
        if !self.dl.open {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("download")).frame(Frame::popup(&ctx.global_style()).inner_margin(20).fill(theme::PANEL_HI));
        let max_h = (ctx.content_rect().height() - 120.0).clamp(300.0, 760.0);
        let resp = modal.show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Download music").font(theme::bold(22.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::button(ui, Icon::Close, 16.0, false, "Close downloads").clicked() {
                        self.close_download();
                    }
                });
            });
            ui.add_space(8.0);
            self.download_search_field(ui);
            // Thin "working" line under the field.
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.0), Sense::hover());
            if self.dl.searching {
                let t = ui.input(|i| i.time) as f32;
                let w = bar.width() * 0.3;
                let x = bar.left() + (t * 0.8).fract() * (bar.width() + w) - w;
                let seg = Rect::from_min_max(egui::pos2(x.max(bar.left()), bar.top()), egui::pos2((x + w).min(bar.right()), bar.bottom()));
                ui.painter().rect_filled(bar, 1.0, theme::PANEL);
                ui.painter().rect_filled(seg, 1.0, theme::ACCENT);
                ui.ctx().request_repaint();
            }
            let jobs = self.dl.snapshot();
            // Short help text: a small dialog; a result or downloads: all the room there is.
            let full = !jobs.is_empty() || matches!(self.dl.preview, Preview::Song { .. } | Preview::Collection { .. });
            egui::ScrollArea::vertical().max_height(max_h - 120.0).min_scrolled_height(if full { max_h - 120.0 } else { 0.0 }).auto_shrink([false, !full]).show(ui, |ui| {
                match self.dl.preview.clone() {
                    Preview::None => {
                        if jobs.is_empty() || self.dl.search_error.is_some() {
                            let text = self.dl.search_error.clone().unwrap_or_else(|| HELP.to_string());
                            centred_text(ui, &text, theme::TEXT_DIM);
                        }
                    }
                    Preview::Reading(_) => centred_text(ui, "Reading the link…", theme::TEXT_DIM),
                    Preview::LinkFailed(why) => centred_text(ui, &format!("Couldn't read this link: {why}"), theme::DANGER),
                    Preview::Song { item, from_link } => self.song_preview(ui, &item, from_link),
                    Preview::Collection { name, cover_url, items, total } => self.collection_preview(ui, &name, &cover_url, &items, total),
                }
                if !jobs.is_empty() {
                    self.downloads_list(ui, &jobs);
                }
            });
        });
        if resp.should_close() {
            self.close_download();
        }
    }

    fn download_search_field(&mut self, ui: &mut Ui) {
        Frame::new().fill(theme::PANEL).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Search, theme::TEXT_DIM);
                let mut q = self.dl.query.clone();
                let clear_w = if q.is_empty() { 0.0 } else { 26.0 };
                let edit = egui::TextEdit::singleline(&mut q)
                    .hint_text("Song name, or a Spotify / YouTube link")
                    .frame(egui::Frame::NONE)
                    .font(theme::font(15.0))
                    .desired_width(ui.available_width() - clear_w);
                let r = ui.add(edit);
                probe::label(ui, &r, egui::Role::TextInput, "Download search");
                if std::mem::take(&mut self.dl.focus) {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if q != self.dl.query {
                    self.dl.set_query(&q, false);
                }
                if enter {
                    let q = self.dl.query.clone();
                    self.dl.set_query(&q, true);
                }
                if !self.dl.query.is_empty() && icons::button(ui, Icon::Close, 14.0, false, "Clear search").clicked() {
                    self.dl.set_query("", false);
                    self.dl.focus = true;
                }
            });
        });
    }

    fn web_cover(&mut self, ui: &mut Ui, url: &str, seed: &str, size: f32, radius: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        match self.dl.covers.get(ui.ctx(), url) {
            Some(tex) => {
                let [w, h] = tex.resolution();
                let uv = widgets::crop_uv(w as f32 / h as f32, 1.0);
                egui::Image::new(&tex).uv(uv).corner_radius(radius).paint_at(ui, rect);
            }
            None => {
                ui.painter().rect_filled(rect, radius, widgets::seed_color(seed));
                icons::paint(ui.painter(), rect.shrink(size * 0.3), Icon::Music, Color32::from_white_alpha(170));
            }
        }
    }

    fn song_preview(&mut self, ui: &mut Ui, item: &DownloadItem, from_link: bool) {
        let where_ = self.already_in(&item.title, &item.artist);
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            self.web_cover(ui, &item.cover_url, &item.title, 200.0, 8.0);
            ui.add_space(10.0);
            ui.label(RichText::new(&item.title).font(theme::bold(22.0)));
            ui.label(RichText::new(&item.artist).font(theme::font(16.0)).color(theme::TEXT_DIM));
            let dur = if item.duration_ms > 0 { theme::fmt_time(item.duration_ms as u64) } else { String::new() };
            let extra: Vec<&str> = [item.album.as_str(), dur.as_str()].into_iter().filter(|s| !s.trim().is_empty()).collect();
            if !extra.is_empty() {
                ui.label(RichText::new(extra.join(" • ")).small().color(theme::TEXT_DIM));
            }
            if !where_.is_empty() {
                ui.add_space(10.0);
                warning_box(ui, &format!("Already in {}", where_.join(", ")));
            }
        });
        // Where it goes and the button, right under what they apply to.
        self.download_footer(ui);
        let source_id = item.source.as_deref().and_then(|s| s.split_once("v=")).map(|(_, v)| v.to_string()).unwrap_or_default();
        let others: Vec<SongResult> = if from_link { Vec::new() } else { self.dl.results.iter().filter(|r| r.video_id != source_id).cloned().collect() };
        if others.is_empty() {
            return;
        }
        ui.add_space(16.0);
        ui.label(RichText::new("Not this one?").font(theme::bold(14.0)).color(theme::TEXT_DIM));
        ui.add_space(4.0);
        for s in others {
            let have = !self.already_in(&s.title, &s.artist).is_empty();
            let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if have { 70.0 } else { 56.0 }), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(row, 6.0, theme::HOVER);
            }
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(row.shrink2(vec2(6.0, 6.0))).layout(Layout::left_to_right(Align::Center)));
            self.web_cover(&mut child, &s.cover_url, &s.title, 44.0, 4.0);
            child.add_space(12.0);
            child.vertical(|ui| {
                let w = ui.available_width();
                widgets::text_fit(ui, &s.title, theme::font(14.0), theme::TEXT, w, Sense::hover());
                let details: Vec<&str> = [s.artist.as_str(), s.album.as_str(), s.duration.as_str()].into_iter().filter(|x| !x.trim().is_empty()).collect();
                widgets::text_fit(ui, &details.join(" • "), theme::font(12.0), theme::TEXT_DIM, w, Sense::hover());
                if have {
                    ui.label(RichText::new("Already in your library").small().color(theme::WARNING));
                }
            });
            probe::label(ui, &resp, egui::Role::Button, &format!("Result: {}", s.title));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.dl.select(&s);
            }
        }
    }

    fn collection_preview(&mut self, ui: &mut Ui, name: &str, cover: &str, items: &[DownloadItem], total: usize) {
        let have: Vec<bool> = items.iter().map(|i| !self.already_in(&i.title, &i.artist).is_empty()).collect();
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            self.web_cover(ui, cover, name, 96.0, 6.0);
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                ui.label(RichText::new(name).font(theme::bold(22.0)));
                ui.label(RichText::new(format!("{} songs", items.len())).color(theme::TEXT_DIM));
                let n = have.iter().filter(|h| **h).count();
                if n > 0 {
                    let t = if n == items.len() { "All already in your library".to_string() } else { format!("{n} already in your library") };
                    ui.label(RichText::new(t).small().color(theme::WARNING));
                }
            });
        });
        if total > items.len() {
            ui.label(RichText::new(format!("Spotify only shows the first {} of {total} songs of a playlist.", items.len())).small().color(theme::TEXT_DIM));
        }
        self.download_footer(ui);
        ui.add_space(14.0);
        for (i, it) in items.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized(vec2(28.0, 34.0), egui::Label::new(RichText::new(format!("{}", i + 1)).small().color(theme::TEXT_DIM)));
                let w = ui.available_width() - 24.0;
                ui.vertical(|ui| {
                    widgets::text_fit(ui, &it.title, theme::font(14.0), theme::TEXT, w, Sense::hover());
                    widgets::text_fit(ui, &it.artist, theme::font(12.0), theme::TEXT_DIM, w, Sense::hover());
                });
                if have[i] {
                    let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Library, theme::WARNING);
                    resp.on_hover_text("In your library");
                }
            });
        }
    }

    fn downloads_list(&mut self, ui: &mut Ui, jobs: &[DownloadJob]) {
        ui.add_space(18.0);
        let left = jobs.iter().filter(|j| !j.finished()).count();
        ui.horizontal(|ui| {
            let title = if left > 0 { format!("Downloads • {left} left") } else { "Downloads".to_string() };
            ui.label(RichText::new(title).font(theme::bold(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if jobs.iter().any(DownloadJob::finished) && probe::button(ui, "Clear").clicked() {
                    self.dl.clear_finished();
                }
                if left > 1 && probe::button(ui, RichText::new("Cancel all").color(theme::DANGER)).clicked() {
                    self.dl.cancel_all();
                }
            });
        });
        for job in jobs.iter().rev() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (icon, tint) = match job.state {
                    JobState::Done { .. } => (Icon::Download, theme::ACCENT),
                    JobState::Skipped { .. } => (Icon::Library, theme::WARNING),
                    JobState::Failed { .. } => (Icon::Close, theme::DANGER),
                    JobState::Cancelled => (Icon::Close, theme::TEXT_FAINT),
                    JobState::Queued => (Icon::Timer, theme::TEXT_DIM),
                    JobState::Running { .. } => (Icon::Download, theme::ACCENT),
                };
                let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                icons::paint(ui.painter(), r, icon, tint);
                ui.add_space(8.0);
                let w = ui.available_width() - 40.0;
                ui.vertical(|ui| {
                    ui.set_width(w);
                    let name: Vec<&str> = [job.item.title.as_str(), job.item.artist.as_str()].into_iter().filter(|s| !s.trim().is_empty()).collect();
                    widgets::text_fit(ui, &name.join(" • "), theme::font(14.0), theme::TEXT, w, Sense::hover());
                    match &job.state {
                        JobState::Running { progress, stage } => {
                            let text = match self.dl.look(job.id).text() {
                                Some(l) => format!("{stage} • {l}"),
                                None => stage.clone(),
                            };
                            ui.label(RichText::new(text).small().color(theme::TEXT_DIM));
                            let (bar, _) = ui.allocate_exact_size(vec2(w, 4.0), Sense::hover());
                            ui.painter().rect_filled(bar, 2.0, theme::PANEL);
                            let mut fill = bar;
                            fill.set_width(bar.width() * progress.clamp(0.02, 1.0));
                            ui.painter().rect_filled(fill, 2.0, theme::ACCENT);
                            probe::record(ui, &format!("Job running: {}", job.item.title), bar);
                        }
                        st => {
                            let (text, color) = match st {
                                JobState::Queued => (format!("Waiting • {}", job.target.name()), theme::TEXT_DIM),
                                JobState::Done { .. } => {
                                    let l = self.dl.look(job.id).text().map(|l| format!(" • {l}")).unwrap_or_default();
                                    (format!("Added to {}{l}", job.target.name()), theme::TEXT_DIM)
                                }
                                JobState::Skipped { reason } => (reason.clone(), theme::TEXT_DIM),
                                JobState::Failed { reason } => (reason.clone(), theme::DANGER),
                                _ => ("Cancelled".to_string(), theme::TEXT_DIM),
                            };
                            let r = ui.add(egui::Label::new(RichText::new(&text).small().color(color)).wrap());
                            probe::record(ui, &format!("Job: {} — {text}", job.item.title), r.rect);
                        }
                    }
                });
                if matches!(job.state, JobState::Failed { .. }) {
                    if icons::button(ui, Icon::Sync, 16.0, false, &format!("Retry {}", job.item.title)).clicked() {
                        self.dl.retry(job.id);
                    }
                } else if !job.finished() && icons::button(ui, Icon::Close, 14.0, false, &format!("Cancel {}", job.item.title)).clicked() {
                    self.dl.cancel(job.id);
                }
            });
        }
    }

    fn download_footer(&mut self, ui: &mut Ui) {
        let targets = self.download_targets();
        let target = self.chosen_target(&targets);
        ui.add_space(12.0);
        // An inline list that opens inside the dialog, under the choice.
        ui.horizontal(|ui| {
            ui.label(RichText::new("Save to").color(theme::TEXT_DIM));
            let icon = if target.is_app_playlist() { Icon::Library } else { Icon::Folder };
            ui.add_space(6.0);
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), ir, icon, theme::ACCENT);
            let text = format!("{}  {}", target.label(), if self.dl.picking { "▴" } else { "▾" });
            let r = ui.add(egui::Button::new(RichText::new(text).font(theme::bold(14.0)).color(theme::TEXT)).frame(false));
            probe::label(ui, &r, egui::Role::ComboBox, "Save to");
            if r.clicked() {
                self.dl.picking = !self.dl.picking;
            }
        });
        if self.dl.picking {
            Frame::new().fill(theme::PANEL).corner_radius(8).inner_margin(Margin::same(6)).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("targets").max_height(180.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for t in &targets {
                        let color = if *t == target { theme::ACCENT } else { theme::TEXT };
                        let r = ui.add(egui::Button::selectable(*t == target, RichText::new(t.label()).color(color)).min_size(vec2(ui.available_width(), 26.0)));
                        probe::label(ui, &r, egui::Role::Button, &format!("Save to: {}", t.label()));
                        if r.clicked() {
                            self.dl.target = Some(t.key());
                            self.dl.picking = false;
                        }
                    }
                });
            });
        }
        ui.add_space(8.0);
        let label = match &self.dl.preview {
            Preview::Collection { items, .. } => {
                if target.is_app_playlist() { format!("Get {} songs", items.len()) } else { format!("Download {} songs", items.len()) }
            }
            Preview::Song { item, .. } => {
                if self.already_in(&item.title, &item.artist).is_empty() {
                    "Download".to_string()
                } else if let DownloadTarget::AppPlaylist { name, .. } = &target {
                    format!("Add to {name}")
                } else {
                    "Download anyway".to_string()
                }
            }
            _ => return,
        };
        let enabled = !matches!(&self.dl.preview, Preview::Collection { items, .. } if items.is_empty());
        ui.vertical_centered_justified(|ui| {
            let b = egui::Button::new(RichText::new(&label).font(theme::bold(15.0)).color(Color32::BLACK)).fill(theme::ACCENT).corner_radius(24).min_size(vec2(0.0, 44.0));
            let r = ui.add_enabled(enabled, b);
            probe::label(ui, &r, egui::Role::Button, &label);
            if r.clicked() {
                self.start_download();
            }
        });
    }
}

fn centred_text(ui: &mut Ui, text: &str, color: Color32) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    });
    ui.add_space(28.0);
}

fn warning_box(ui: &mut Ui, text: &str) {
    Frame::new().fill(theme::WARNING.gamma_multiply(0.15)).corner_radius(8).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::Library, theme::WARNING);
            ui.add_space(6.0);
            let l = ui.label(RichText::new(text).color(theme::WARNING));
            probe::record(ui, text, l.rect);
        });
    });
}
