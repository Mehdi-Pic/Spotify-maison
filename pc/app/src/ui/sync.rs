//! The "Sync with phone" page: type the phone's code (the phone is found by itself), see what
//! will happen, run it.

use egui::{Color32, RichText, Ui};
use mediadrop_core::sync::{FileEntry, Report};

use super::{probe, widgets};
use crate::app::App;
use crate::icons::{self, Icon};
use crate::phone_sync::Stage;
use crate::theme;

fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else if mb >= 10.0 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

fn songs(n: usize) -> String {
    format!("{n} {}", if n == 1 { "song" } else { "songs" })
}

fn dim(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).color(theme::TEXT_DIM));
}

fn step_title(ui: &mut Ui, n: usize, title: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 12.0, theme::ACCENT);
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n.to_string(), theme::bold(13.0), Color32::BLACK);
        ui.label(RichText::new(title).font(theme::bold(17.0)));
    });
    ui.add_space(4.0);
}

/// A group of songs, each named: nothing happens to a song the page has not shown.
fn group(ui: &mut Ui, icon: Icon, color: Color32, title: &str, items: &[String], note: Option<&str>) {
    if items.is_empty() {
        return;
    }
    egui::Frame::new().fill(theme::PANEL_HI).corner_radius(10.0).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, icon, color);
            let t = ui.label(RichText::new(title).font(theme::bold(15.0)));
            probe::record(ui, &format!("Group: {title}"), t.rect);
        });
        if let Some(n) = note {
            ui.label(RichText::new(n).small().color(theme::TEXT_DIM));
        }
        ui.add_space(4.0);
        for it in items {
            let r = ui.label(RichText::new(it).color(theme::TEXT));
            probe::record(ui, &format!("{title}: {it}"), r.rect);
        }
    });
    ui.add_space(10.0);
}

fn paths(files: &[FileEntry]) -> Vec<String> {
    files.iter().map(|f| f.path.clone()).collect()
}

impl App {
    pub(super) fn sync_page(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(28, 22)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(760.0));
                ui.label(RichText::new("Sync with phone").font(theme::bold(30.0)));
                ui.add_space(4.0);
                dim(ui, "Songs, likes, playlists and listening stats, between this PC and the MediaDrop Music app on your phone, over Wi-Fi.");
                ui.add_space(18.0);
                match &self.phone.stage {
                    Stage::Connect => self.sync_connect(ui),
                    Stage::Checking => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(18.0).color(theme::ACCENT));
                            let t = ui.label("Connecting to the phone with this code…");
                            probe::record(ui, "Connecting", t.rect);
                        });
                        ui.add_space(10.0);
                        if probe::button(ui, "Cancel").clicked() {
                            self.phone.cancel();
                        }
                    }
                    Stage::Preview { .. } => self.sync_preview(ui),
                    Stage::Running { text, done, total } => {
                        let (text, done, total) = (text.clone(), *done, *total);
                        ui.label(RichText::new("Syncing…").font(theme::bold(20.0)));
                        ui.add_space(8.0);
                        let frac = if total == 0 { 1.0 } else { done as f32 / total as f32 };
                        let bar = ui.add(egui::ProgressBar::new(frac).desired_height(8.0).fill(theme::ACCENT));
                        probe::record(ui, "Sync progress", bar.rect);
                        ui.add_space(6.0);
                        dim(ui, format!("{text}   •   {} of {}", size_text(done), size_text(total)));
                        ui.add_space(4.0);
                        dim(ui, "Keep the phone's sync screen open.");
                        ui.add_space(12.0);
                        if probe::button(ui, "Stop").clicked() {
                            self.phone.cancel();
                        }
                    }
                    Stage::Finished(r) => {
                        let r = r.clone();
                        self.sync_finished(ui, &r);
                    }
                }
            });
        });
    }

    fn sync_connect(&mut self, ui: &mut Ui) {
        step_title(ui, 1, "On the phone");
        dim(ui, "Open MediaDrop Music → Settings → Sync with PC over Wi-Fi. It shows a 6-digit code; keep that screen open. The phone and this PC must be on the same Wi-Fi.");
        ui.add_space(16.0);

        step_title(ui, 2, "Type the code");
        let before = self.phone.code.clone();
        let r = ui.add(
            egui::TextEdit::singleline(&mut self.phone.code)
                .hint_text("123456")
                .font(theme::bold(22.0))
                .char_limit(6)
                .desired_width(130.0),
        );
        probe::label(ui, &r, egui::Role::TextInput, "Code");
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // The sixth digit connects by itself.
        let sixth = r.changed() && self.phone.code != before && self.phone.code_ok();
        ui.add_space(8.0);

        // Where the search is: the phone is found by itself, nothing to choose.
        ui.horizontal(|ui| {
            let names: Vec<String> = self.phone.phones.iter().map(|p| p.name.clone()).collect();
            let (text, color) = if !names.is_empty() {
                (format!("Found {}", names.join(", ")), theme::TEXT)
            } else if self.phone.not_found() {
                (crate::phone_sync::NOT_FOUND.to_string(), theme::WARNING)
            } else {
                ui.add(egui::Spinner::new().size(14.0).color(theme::TEXT_DIM));
                ("Looking for your phone…".to_string(), theme::TEXT_DIM)
            };
            if !names.is_empty() {
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, Icon::Phone, theme::ACCENT);
            }
            let t = ui.label(RichText::new(&text).color(color));
            probe::record(ui, &format!("Phone status: {text}"), t.rect);
        });
        ui.add_space(12.0);
        if widgets::accent_button(ui, "Connect").clicked() || enter || sixth {
            self.phone.connect(self.root().into(), self.dir.clone());
        }
        if let Some(e) = &self.phone.error {
            ui.add_space(8.0);
            let t = ui.label(RichText::new(e).color(theme::DANGER));
            probe::record(ui, &format!("Sync error: {e}"), t.rect);
        }

        // The address, only when the search does not find the phone.
        if self.phone.not_found() || self.phone.manual_open || !self.phone.address.trim().is_empty() {
            ui.add_space(12.0);
            let link = ui.add(egui::Label::new(RichText::new("Phone not found? Enter its address").color(theme::TEXT_DIM).underline()).sense(egui::Sense::click()));
            probe::label(ui, &link, egui::Role::Link, "Phone not found? Enter its address");
            if link.clicked() {
                self.phone.manual_open = !self.phone.manual_open;
            }
            if self.phone.manual_open {
                ui.horizontal(|ui| {
                    ui.label("Address");
                    let r = ui.add(egui::TextEdit::singleline(&mut self.phone.address).hint_text("192.168.1.20").desired_width(200.0));
                    probe::label(ui, &r, egui::Role::TextInput, "Phone address");
                });
                dim(ui, "It is under the code on the phone's sync screen. Then press Connect.");
            }
        }
        ui.add_space(24.0);
        ui.label(RichText::new("What a sync does").font(theme::bold(15.0)));
        for line in [
            "Songs only on this PC are sent to the phone; songs only on the phone are copied here. Songs are matched by folder and file name.",
            "Songs deleted in the phone app go to this PC's recycle bin. You see the list before anything happens.",
            "A song you delete on this PC is not copied back from the phone (delete it there too).",
            "Likes, hidden songs, playlists and listening stats are merged: both sides end with the same.",
            "The last change wins, on either side: un-liking or showing a hidden song again, and deleting a playlist, carry over too. A playlist changed on both sides keeps the version changed last, whole.",
            "Likes and playlists from before this version have no date: they stay until you remove them on one side.",
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("•").color(theme::TEXT_DIM));
                dim(ui, line);
            });
        }
    }

    fn sync_preview(&mut self, ui: &mut Ui) {
        let Stage::Preview { phone, plan } = &self.phone.stage else { return };
        let (phone, plan) = (phone.clone(), plan.clone());
        let t = ui.label(RichText::new(format!("Connected to {phone}")).font(theme::bold(20.0)));
        probe::record(ui, "Connected", t.rect);
        ui.add_space(2.0);
        let moving = plan.send.len() + plan.fetch.len();
        dim(
            ui,
            if moving == 0 && plan.trash.is_empty() {
                format!("Songs: already the same on both sides ({}).", songs(plan.same))
            } else {
                format!("Here is what will happen. Already on both sides: {}.", songs(plan.same))
            },
        );
        ui.add_space(12.0);
        group(
            ui,
            Icon::Download,
            theme::ACCENT,
            &format!("Copy to this PC: {} ({})", songs(plan.fetch.len()), size_text(plan.fetch.iter().map(|f| f.size).sum())),
            &paths(&plan.fetch),
            None,
        );
        group(
            ui,
            Icon::Sync,
            theme::ACCENT,
            &format!("Send to the phone: {} ({})", songs(plan.send.len()), size_text(plan.send.iter().map(|f| f.size).sum())),
            &paths(&plan.send),
            None,
        );
        group(
            ui,
            Icon::Close,
            theme::WARNING,
            &format!("Move to this PC's recycle bin: {}", songs(plan.trash.len())),
            &plan.trash,
            Some("Deleted in the phone app. You can get them back from the recycle bin."),
        );
        group(
            ui,
            Icon::Folder,
            theme::TEXT_DIM,
            &format!("Not copied back: {}", songs(plan.kept_off.len())),
            &plan.kept_off,
            Some("You deleted these on this PC; they are still on the phone."),
        );
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
            icons::paint(ui.painter(), r, Icon::HeartFilled, theme::ACCENT);
            dim(ui, "Likes, playlists and listening stats: merged both ways.");
        });
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if widgets::accent_button(ui, "Start sync").clicked() {
                let work = self.dir.join("cache").join("sync");
                self.phone.start(self.root().into(), work);
            }
            ui.add_space(8.0);
            if probe::button(ui, "Cancel").clicked() {
                self.phone.cancel();
            }
        });
    }

    fn sync_finished(&mut self, ui: &mut Ui, r: &Report) {
        let (title, color) = match &r.error {
            None if r.failed.is_empty() => ("Sync finished", theme::TEXT),
            None => ("Sync finished, with problems", theme::WARNING),
            Some(_) => ("Sync stopped", theme::DANGER),
        };
        let t = ui.label(RichText::new(title).font(theme::bold(22.0)).color(color));
        probe::record(ui, title, t.rect);
        if let Some(e) = &r.error {
            let l = ui.label(RichText::new(e).color(theme::DANGER));
            probe::record(ui, &format!("Sync error: {e}"), l.rect);
        }
        ui.add_space(10.0);
        let mut line = |text: String| {
            let l = ui.label(RichText::new(&text).color(theme::TEXT));
            probe::record(ui, &format!("Result: {text}"), l.rect);
        };
        line(format!("Copied to this PC: {}", songs(r.fetched.len())));
        line(format!("Sent to the phone: {}", songs(r.sent.len())));
        line(format!("Moved to the recycle bin: {}", songs(r.trashed.len())));
        if let Some(a) = r.pc_gained {
            line(format!("This PC gained: {}", a.describe()));
        }
        if let Some(a) = r.phone_gained {
            line(format!("The phone gained: {}", a.describe()));
        }
        if let Some(n) = &r.state_note {
            ui.label(RichText::new(n).color(theme::WARNING));
        }
        if !r.failed.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new("Not done (try again later):").font(theme::bold(15.0)));
            for (path, why) in &r.failed {
                let l = ui.label(RichText::new(format!("{path}: {why}")).color(theme::DANGER));
                probe::record(ui, &format!("Failed: {path}"), l.rect);
            }
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if widgets::accent_button(ui, "Sync again").clicked() {
                self.phone.recheck(self.root().into(), self.dir.clone());
            }
            ui.add_space(8.0);
            if probe::button(ui, "Done").clicked() {
                self.phone.back_to_start();
            }
        });
    }
}
