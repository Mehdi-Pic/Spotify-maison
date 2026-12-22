//! The "Fix metadata" dialog: progress of the lookup, then old → new per song with a tick each;
//! nothing is written before "Apply".

use egui::{vec2, Align, Frame, Layout, RichText, Sense, Ui};

use super::{probe, widgets};
use crate::app::App;
use crate::fixmeta::{Row, Stage};
use crate::icons::{self, Icon};
use crate::theme;

const ABOUT: &str = "Album, year, track number and cover from MusicBrainz and the Cover Art Archive. Titles, artists and file names never change, so likes, playlists, stats and the phone still find every song. Only songs with the same title, artist and length are shown, and the doubtful ones are not ticked; nothing is written until you click Apply, and “Undo last fix” in Settings puts the old tags back.";

impl App {
    pub(super) fn fix_dialog(&mut self, ctx: &egui::Context) {
        if !self.fix.open {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("fix-metadata")).frame(Frame::popup(&ctx.global_style()).inner_margin(20).fill(theme::PANEL_HI));
        let max_h = (ctx.content_rect().height() - 120.0).clamp(320.0, 820.0);
        let mut close = false;
        let mut apply = false;
        let resp = modal.show(ctx, |ui| {
            ui.set_width(820.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Fix metadata: {}", self.fix.scope)).font(theme::bold(22.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !matches!(self.fix.stage, Stage::Writing { .. }) && icons::button(ui, Icon::Close, 16.0, false, "Close").clicked() {
                        close = true;
                    }
                });
            });
            ui.label(RichText::new(ABOUT).color(theme::TEXT_DIM).small());
            ui.add_space(10.0);
            let stage = self.fix.stage.clone();
            match &stage {
                Stage::Looking { done, total, current } => {
                    let t = ui.label(format!("Looking up {} of {total}: {current}", done + 1));
                    probe::record(ui, "Looking up", t.rect);
                    progress(ui, *done as f32 / (*total).max(1) as f32);
                    if let Some(n) = self.fix.busy {
                        ui.label(RichText::new(format!("MusicBrainz is overloaded: asking again (attempt {})…", n + 1)).color(theme::WARNING).small());
                    }
                    ui.label(RichText::new("A few songs at a time. When MusicBrainz is overloaded, this can take several minutes; you can stop at any time and review what was found.").color(theme::TEXT_FAINT).small());
                    if probe::button(ui, "Stop and review").clicked() {
                        self.fix.cancel();
                    }
                }
                Stage::Writing { done, total } => {
                    ui.label(format!("Writing {done} of {total}…"));
                    progress(ui, *done as f32 / (*total).max(1) as f32);
                }
                Stage::Finished(text) => {
                    let t = ui.label(RichText::new(text).strong());
                    probe::record(ui, "Fix finished", t.rect);
                }
                Stage::Review => {}
            }
            let counts = format!(
                "{} to change • {} without a sure match • {} already right{}",
                self.fix.rows.len(),
                self.fix.unmatched,
                self.fix.unchanged,
                if self.fix.errors.is_empty() { String::new() } else { format!(" • {} problem{}", self.fix.errors.len(), if self.fix.errors.len() == 1 { "" } else { "s" }) }
            );
            if !matches!(stage, Stage::Finished(_)) {
                let c = ui.label(RichText::new(counts).color(theme::TEXT_DIM));
                probe::record(ui, "Fix counts", c.rect);
            }
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(max_h - 220.0).auto_shrink([false, true]).show(ui, |ui| {
                let rows = std::mem::take(&mut self.fix.rows);
                let mut rows = rows;
                for r in rows.iter_mut() {
                    row_ui(ui, r, !matches!(stage, Stage::Writing { .. }));
                }
                self.fix.rows = rows;
                for e in &self.fix.errors {
                    ui.label(RichText::new(e).color(theme::DANGER).small());
                }
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                match stage {
                    Stage::Review if !self.fix.rows.is_empty() => {
                        let n = self.fix.rows.iter().filter(|r| r.keep).count();
                        let b = ui.add_enabled(n > 0, egui::Button::new(RichText::new(format!("Apply {n} change{}", if n == 1 { "" } else { "s" })).color(theme::BG)).fill(theme::ACCENT).corner_radius(16));
                        probe::record(ui, "Apply", b.rect);
                        if b.clicked() {
                            apply = true;
                        }
                        if probe::button(ui, "Tick all").clicked() {
                            self.fix.rows.iter_mut().for_each(|r| r.keep = true);
                        }
                        if probe::button(ui, "Untick all").clicked() {
                            self.fix.rows.iter_mut().for_each(|r| r.keep = false);
                        }
                        if probe::button(ui, "Cancel").clicked() {
                            close = true;
                        }
                    }
                    Stage::Writing { .. } => {}
                    _ => {
                        if widgets::accent_button(ui, "Done").clicked() {
                            close = true;
                        }
                    }
                }
            });
        });
        if apply {
            self.fix.apply(self.dir.clone());
        }
        if close || (resp.should_close() && !matches!(self.fix.stage, Stage::Writing { .. })) {
            self.fix.close();
        }
    }
}

fn progress(ui: &mut Ui, f: f32) {
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    ui.painter().rect_filled(bar, 2.0, theme::PANEL);
    let mut done = bar;
    done.set_width(bar.width() * f.clamp(0.0, 1.0));
    ui.painter().rect_filled(done, 2.0, theme::ACCENT);
}

fn cover(ui: &mut Ui, r: &mut Row, i: usize) {
    if r.textures[i].is_none()
        && let Some(img) = r.thumbs[i].take()
    {
        r.textures[i] = Some(ui.ctx().load_texture(format!("fix-{}-{i}", r.path), img, egui::TextureOptions::LINEAR));
    }
    let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
    match &r.textures[i] {
        Some(t) => {
            egui::Image::new(t).corner_radius(4).paint_at(ui, rect);
        }
        None => {
            ui.painter().rect_filled(rect, 4.0, theme::PANEL);
            icons::paint(ui.painter(), rect.shrink(12.0), Icon::Music, theme::TEXT_FAINT);
        }
    }
}

fn change(ui: &mut Ui, label: &str, changed: bool, old: String, new: String) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(theme::TEXT_FAINT).small());
        if changed {
            ui.label(RichText::new(if old.is_empty() { "—".into() } else { old }).color(theme::TEXT_DIM).small().strikethrough());
            ui.label(RichText::new("→").color(theme::TEXT_FAINT).small());
            ui.label(RichText::new(new).color(theme::TEXT).small());
        } else {
            ui.label(RichText::new(if old.is_empty() { "—".into() } else { old }).color(theme::TEXT_FAINT).small());
        }
    });
}

fn row_ui(ui: &mut Ui, r: &mut Row, editable: bool) {
    Frame::new().fill(theme::PANEL).corner_radius(8).inner_margin(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let c = ui.add_enabled(editable, egui::Checkbox::without_text(&mut r.keep));
            probe::record(ui, &format!("keep:{}", r.title), c.rect);
            cover(ui, r, 0);
            let (a, _) = ui.allocate_exact_size(vec2(18.0, 44.0), Sense::hover());
            ui.painter().text(a.center(), egui::Align2::CENTER_CENTER, "→", theme::font(14.0), if r.cover { theme::ACCENT } else { theme::TEXT_FAINT });
            if r.cover {
                cover(ui, r, 1);
            } else {
                ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            }
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(&r.title).strong());
                ui.label(RichText::new(&r.artist).color(theme::TEXT_DIM).small());
            });
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.add_space(2.0);
                let year = |y: Option<u16>| y.map(|y| y.to_string()).unwrap_or_default();
                let track = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                change(ui, "Album", r.album, r.old.album.clone(), r.found.album.clone());
                change(ui, "Year", r.year, year(r.old.year), year(r.found.year));
                change(ui, "Track", r.track_no, track(r.old.track_no), track(r.found.track_no));
                if let Some(why) = &r.found.doubt {
                    let l = ui.label(RichText::new(format!("{} to check: {why}.", if r.keep { "Ticked," } else { "Not ticked," })).color(theme::WARNING).small());
                    probe::record(ui, &format!("doubt:{}", r.title), l.rect);
                } else if r.album && !r.old.album.trim().is_empty() && !r.keep {
                    ui.label(RichText::new("Not ticked: it would replace the album name the file has.").color(theme::WARNING).small());
                }
            });
        });
    });
    ui.add_space(4.0);
}
