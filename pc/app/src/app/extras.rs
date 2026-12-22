//! Lyrics, loudness normalization, downloads and backups: the app's side.

use std::path::{Path, PathBuf};

use mediadrop_core::backup;
use mediadrop_core::download::queue::{self, DownloadTarget};
use mediadrop_core::download::ytdlp::Tools;

use super::*;
use crate::downloads::Preview;

/// What a file dialog was opened for.
pub enum FileTask {
    SaveBackup,
    Restore,
}

impl App {
    pub(super) fn tick_extras(&mut self) {
        self.lyrics.poll();
        self.tick_normalize();
        self.tick_downloads();
        self.late.hold.store(self.phone.busy() || self.fix.working(), std::sync::atomic::Ordering::Relaxed);
        for (p, l) in std::mem::take(&mut self.dl.late) {
            self.late.add(p, l);
        }
        self.look_up_arrivals();
        if !self.late.poll().is_empty() {
            self.rescan();
        }
        self.tick_sync();
        if let Some(news) = self.fix.poll(&self.dir) {
            // Files changed on disk: read them again (titles, keys and order stay the same).
            self.rescan();
            self.toast(news);
        }
        let picked: Vec<(FileTask, Option<PathBuf>)> = self.file_rx.try_iter().collect();
        for (task, path) in picked {
            if let Some(p) = path {
                match task {
                    FileTask::SaveBackup => self.save_backup_to(&p),
                    FileTask::Restore => self.restore_from(&p),
                }
            }
        }
    }

    // ---- Normalization ---------------------------------------------------------------------

    /// Loud songs are turned down; a song not measured yet keeps the level until it is.
    fn tick_normalize(&mut self) {
        let next = self.player.queue.auto_next_index().map(|i| self.player.queue.items()[i].path.clone());
        let next = next.and_then(|p| self.lib.tracks.get(&p).cloned());
        let cur = self.player.current_track().cloned();
        // The next one's gain is needed before it starts: it may overlap the end of this one.
        let mut gain = |t: &Option<Track>| match t {
            Some(t) if self.prefs.normalize => {
                let v = self.loud.volume(t);
                if v.is_none() && self.norm_asked.insert(t.key.clone()) {
                    self.loud.measure_now(t);
                }
                v
            }
            _ => Some(1.0),
        };
        let (c, n) = (gain(&cur), gain(&next));
        self.player.set_norms(c, n);
    }

    pub fn set_normalize(&mut self, on: bool) {
        self.prefs.normalize = on;
        self.prefs_changed();
        if on {
            self.loud.measure_library(self.lib.tracks.values());
        }
    }

    // ---- Downloads -------------------------------------------------------------------------

    /// yt-dlp (and ffmpeg) from Settings or PATH; None when yt-dlp can't be found.
    pub fn tools(&self) -> Option<Tools> {
        let ytdlp = crate::tools::find("yt-dlp", &self.prefs.ytdlp_path)?;
        Some(Tools { ytdlp, ffmpeg: crate::tools::find("ffmpeg", &self.prefs.ffmpeg_path) })
    }

    pub(crate) fn root(&self) -> String {
        if self.lib.root.is_empty() { self.prefs.root.clone() } else { self.lib.root.clone() }
    }

    pub fn download_targets(&self) -> Vec<DownloadTarget> {
        let new_name = match &self.dl.preview {
            Preview::Collection { name, .. } => Some(name.as_str()),
            _ => None,
        };
        queue::targets(&self.lib, &self.root(), &self.users.all, new_name)
    }

    pub fn chosen_target(&self, targets: &[DownloadTarget]) -> DownloadTarget {
        let key = self.dl.target.clone();
        targets.iter().find(|t| Some(t.key()) == key).unwrap_or(&targets[0]).clone()
    }

    pub fn already_in(&self, title: &str, artist: &str) -> Vec<String> {
        queue::already_in(&self.lib, &self.users.all, title, artist)
    }

    pub fn open_download(&mut self) {
        self.dl.open = true;
        self.dl.focus = true;
    }

    pub fn close_download(&mut self) {
        self.dl.open = false;
        self.dl.clear_finished();
    }

    /// The dialog's big button.
    pub fn start_download(&mut self) {
        let targets = self.download_targets();
        let mut target = self.chosen_target(&targets);
        let (items, force, label) = match self.dl.preview.clone() {
            Preview::Song { item, .. } => {
                // An app playlist takes the library's copy; elsewhere the user said "Download anyway".
                let force = !target.is_app_playlist() && !self.already_in(&item.title, &item.artist).is_empty();
                let label = format!("Downloading {}", item.title);
                (vec![item], force, label)
            }
            Preview::Collection { items, .. } => {
                let label = format!("Downloading {} songs", items.len());
                (items, false, label)
            }
            _ => return,
        };
        if let DownloadTarget::NewAppPlaylist { name } = &target {
            let id = self.users.create(name, &[]);
            let name = self.users.get(&id).map(|p| p.name.clone()).unwrap_or_else(|| name.clone());
            target = DownloadTarget::AppPlaylist { name, id };
            self.invalidate();
        }
        self.dl.enqueue(items, target, force);
        self.toast(label);
        // Ready for the next song; the downloads list shows the progress.
        self.dl.reset_search();
    }

    /// The phone sync: searches once when its page opens, merges the phone's likes, playlists
    /// and stats when the worker asks, and rescans when songs came or went.
    fn tick_sync(&mut self) {
        let on_page = *self.route() == Route::Sync;
        let root = self.root();
        let pairing = self.prefs.pairing.clone();
        self.phone.tick(on_page, &self.dir, &root, pairing.as_ref());
        for ev in self.phone.poll() {
            match ev {
                crate::phone_sync::Event::Merge(state, reply) => {
                    let lib = self.lib.clone();
                    let r = mediadrop_core::sync::merge_into(&state, &mut self.prefs, &lib, &mut self.users, &mut self.stats);
                    if r.is_ok() {
                        self.prefs_changed();
                        self.stats_version += 1;
                        self.invalidate();
                    }
                    let _ = reply.send(r);
                }
                crate::phone_sync::Event::Paired(p) => {
                    let first = self.prefs.pairing.as_ref().is_none_or(|q| q.phone_id != p.phone_id);
                    if first {
                        self.toast(format!("Paired with {}: you can now start a sync from the phone", p.phone_name));
                    }
                    self.prefs.pairing = Some(p);
                    self.prefs_changed();
                }
                crate::phone_sync::Event::Started(name) => {
                    self.toast(format!("{name} asked for a sync: syncing…"));
                }
                crate::phone_sync::Event::Finished(report) => {
                    if self.phone.unattended {
                        self.toast(report.summary());
                    }
                    if self.prefs.album_lookup {
                        let root = std::path::Path::new(&self.prefs.root);
                        self.arrived = report.fetched.iter().map(|f| root.join(f).to_string_lossy().into_owned()).collect();
                    }
                    if report.changed_files() {
                        self.rescan();
                    } else {
                        // The phone now has what was sent: the hint goes.
                        self.update_sync_hint();
                    }
                }
            }
        }
    }

    /// Songs that came from the phone without an album: looked up here, like a download, once
    /// they are in the library.
    fn look_up_arrivals(&mut self) {
        if self.arrived.is_empty() || self.scanning {
            return;
        }
        for path in std::mem::take(&mut self.arrived) {
            let same = |t: &&mediadrop_core::model::Track| std::path::Path::new(&t.path) == std::path::Path::new(&path);
            let Some(t) = self.lib.tracks.values().find(same) else { continue };
            if t.album.trim().is_empty() {
                self.late.arrived(mediadrop_core::download::lookup::Pending { path: t.path.clone(), title: t.title.clone(), artist: t.artist.clone(), duration_ms: t.duration_ms });
            }
        }
    }

    fn tick_downloads(&mut self) {
        if self.dl.open {
            let tools = self.tools();
            self.dl.poll_dialog(tools.as_ref());
        }
        for (job, saved) in self.dl.poll_queue() {
            if let Some(path) = saved {
                if let DownloadTarget::AppPlaylist { id, .. } = &job.target {
                    self.pending_adds.push((path.clone(), id.clone()));
                }
                self.rescan();
            }
        }
        if let Some(job) = self.dl.next_queued() {
            let root = self.root();
            let folder = queue::folder_of(&job.target, &root);
            if !job.force
                && let Some(m) = queue::already_there(&self.lib, &job.item, &job.target, &folder)
            {
                let reason = match &job.target {
                    DownloadTarget::AppPlaylist { name, id } => {
                        self.users.add(id, std::slice::from_ref(&m.key));
                        self.invalidate();
                        format!("Already in your library: added to {name}")
                    }
                    t => format!("Already in {}", t.name()),
                };
                self.dl.skip(job.id, reason);
            } else {
                match self.tools() {
                    None => self.dl.fail(job.id, crate::tools::YTDLP_MISSING.into()),
                    Some(tools) => self.dl.start(&job, tools, PathBuf::from(folder), self.prefs.album_lookup),
                }
            }
        }
        // Finished downloads join their playlist once the scan lists them.
        if !self.pending_adds.is_empty() {
            let pending = std::mem::take(&mut self.pending_adds);
            for (path, id) in pending {
                match self.lib.tracks.get(&path).map(|t| t.key.clone()) {
                    Some(key) => {
                        self.users.add(&id, &[key]);
                        self.invalidate();
                    }
                    None if self.scanning => self.pending_adds.push((path, id)),
                    None => {}
                }
            }
        }
    }

    // ---- Backup ----------------------------------------------------------------------------

    pub fn ask_save_backup(&mut self) {
        let day = chrono::Local::now().format("%Y-%m-%d");
        crate::tools::pick_file(true, &format!("mediadrop-music-backup-{day}.json"), FileTask::SaveBackup, self.file_tx.clone(), self.ctx.clone());
    }

    pub fn ask_restore(&mut self) {
        crate::tools::pick_file(false, "", FileTask::Restore, self.file_tx.clone(), self.ctx.clone());
    }

    pub fn save_backup_to(&mut self, path: &Path) {
        let b = backup::export(&self.prefs, &self.lib, &self.users, &self.stats);
        let text = serde_json::to_string_pretty(&b).unwrap_or_default();
        match mediadrop_core::storage::write_atomic(path, text.as_bytes()) {
            Ok(()) => self.toast("Backup saved"),
            Err(e) => self.toast(format!("Backup failed: {e}")),
        }
    }

    pub fn restore_from(&mut self, path: &Path) {
        let read = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| {
            serde_json::from_str::<serde_json::Value>(&t).map_err(|_| "This file is not a MediaDrop Music backup".to_string())
        });
        let r = read.and_then(|o| backup::restore(&o, &mut self.prefs, &mut self.users, &mut self.stats));
        match r {
            Ok(r) => {
                self.prefs_changed();
                self.stats_version += 1;
                self.invalidate();
                self.toast(format!("Restored {} liked songs and {} playlists", r.liked, r.playlists));
            }
            Err(e) => self.toast(format!("Restore failed: {e}")),
        }
    }
}
