//! Scanning the music folder, changing it, and deleting files.

use super::*;

impl App {
    // ---- Scanning ------------------------------------------------------------------------------

    pub fn rescan(&mut self) {
        if self.scanning {
            self.rescan_after = true;
            return;
        }
        self.scanning = true;
        self.scan_progress = (0, 0);
        let (tx, rx) = channel();
        self.scan_rx = Some(rx);
        let root = self.prefs.root.clone();
        let cache = if self.lib.root == root { self.lib.tracks.clone() } else { HashMap::new() };
        let store = self.covers.store.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("scan".into())
            .spawn(move || {
                let progress_tx = tx.clone();
                let pctx = ctx.clone();
                let progress = move |d: usize, n: usize| {
                    let _ = progress_tx.send(ScanMsg::Progress(d, n));
                    pctx.request_repaint();
                };
                let r = scanner::scan(&root, &cache, &store, &progress);
                let _ = tx.send(ScanMsg::Done(r));
                ctx.request_repaint();
            })
            .expect("scan thread");
    }

    pub(super) fn poll_scan(&mut self) {
        let Some(rx) = &self.scan_rx else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                ScanMsg::Progress(d, n) => self.scan_progress = (d, n),
                ScanMsg::Done(r) => done = Some(r),
            }
        }
        let Some(r) = done else { return };
        crate::tools::timing(&format!("scan_done songs={}", r.library.tracks.len()));
        self.scan_rx = None;
        self.scanning = false;
        // A file deleted meanwhile is gone even if the scan listed it.
        let gone: HashSet<String> = self.deleted.iter().filter(|p| !std::path::Path::new(p).exists()).cloned().collect();
        let lib = r.library.without(&gone);
        self.scan_problem = r.problem;
        self.scan_skipped = r.skipped.len();
        if r.problem == ScanProblem::None && !lib.tracks.is_empty() {
            let used: HashSet<String> = lib.tracks.values().filter_map(|t| t.cover_key.clone()).collect();
            self.covers.store.prune(&used);
            self.covers.retain(&used);
        }
        let _ = scanner::write_cache(&self.dir.join("library.json"), &lib);
        self.set_library(lib);
        self.update_sync_hint();
        if self.rescan_after {
            self.rescan_after = false;
            self.rescan();
        }
    }

    /// Songs added since the last sync (downloaded, or dropped in the music folder): from the
    /// list the phone had after it, no network needed.
    pub(crate) fn update_sync_hint(&mut self) {
        let root = std::path::PathBuf::from(self.root());
        let paths: Vec<String> = self
            .lib
            .tracks
            .values()
            .filter_map(|t| std::path::Path::new(&t.path).strip_prefix(&root).ok().map(|p| p.to_string_lossy().replace('\\', "/")))
            .collect();
        let n = crate::phone_sync::Memory::load(&self.dir).not_on_phone(paths.iter().map(|s| s.as_str())).unwrap_or(0);
        if n == 0 {
            self.sync_hint = None;
            self.sync_hint_seen = 0;
        } else if n > self.sync_hint_seen {
            self.sync_hint = Some(n);
            self.sync_hint_seen = n;
        } else if self.sync_hint.is_some() {
            self.sync_hint = Some(n);
        }
    }

    pub(crate) fn set_library(&mut self, lib: Library) {
        let first = !self.ready;
        self.lib = Arc::new(lib);
        self.player.lib = self.lib.clone();
        if marks::migrate(&self.lib, &mut self.prefs) {
            self.prefs_changed();
        }
        self.ready = true;
        self.invalidate();
        if self.prefs.normalize {
            self.loud.measure_library(self.lib.tracks.values());
        }
        if first && self.player.queue.is_empty() {
            self.restore_queue();
        }
    }

    pub fn set_root(&mut self, path: &str) {
        self.prefs.set_root(path);
        self.settings_root = self.prefs.root.clone();
        self.prefs_changed();
        self.rescan();
    }

    // ---- Deleting a file ---------------------------------------------------------------------------

    /// Moves the files to the recycle bin and forgets them.
    pub fn delete_files(&mut self, paths: &[String]) {
        let (mut done, mut failed): (Vec<(String, String, Option<String>)>, Vec<String>) = (vec![], vec![]);
        for path in paths {
            let title = self.track(path).map(|t| t.title.clone()).unwrap_or_else(|| path.clone());
            let file = std::path::Path::new(path);
            match if file.exists() { crate::tools::to_recycle_bin(file) } else { Ok(()) } {
                Ok(()) => done.push((path.clone(), title, self.track(path).map(|t| t.key.clone()))),
                Err(e) => failed.push(format!("{title}: {e}")),
            }
        }
        if !done.is_empty() {
            let gone: HashSet<String> = done.iter().map(|d| d.0.clone()).collect();
            let next = self.lib.without(&gone);
            for (path, _, key) in &done {
                self.player.remove_path(path);
                if let Some(k) = key {
                    // Against the library without them: two copies of a song may go together.
                    marks::forget(&next, &mut self.prefs, path, k);
                }
                self.selected.remove(path);
                crate::tools::record_deletion(&self.lib.root, path);
            }
            self.prefs_changed();
            self.deleted.extend(gone);
            let _ = scanner::write_cache(&self.dir.join("library.json"), &next);
            self.lib = Arc::new(next);
            self.player.lib = self.lib.clone();
            self.invalidate();
        }
        if !failed.is_empty() {
            let kept = if failed.len() > 1 { format!(" (and {} more)", failed.len() - 1) } else { String::new() };
            self.toast(format!("Couldn't delete {}{kept}", failed[0]));
        } else if let [(_, title, _)] = &done[..] {
            self.toast(format!("Deleted {title}"));
        } else {
            self.toast(format!("Deleted {} songs", done.len()));
        }
    }
}
