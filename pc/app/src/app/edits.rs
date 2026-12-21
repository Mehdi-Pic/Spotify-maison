//! Likes, hidden songs, sorting and app playlists.

use super::*;

pub fn songs(n: usize) -> String {
    format!("{n} {}", if n == 1 { "song" } else { "songs" })
}

impl App {
    // ---- Marks ---------------------------------------------------------------------------------

    pub fn toggle_like(&mut self, path: &str) {
        let was = self.d.liked.contains(path);
        marks::toggle_like(&self.lib, &mut self.prefs, path);
        self.prefs_changed();
        self.invalidate();
        self.toast(if was { "Removed from Liked Songs" } else { "Added to Liked Songs" });
    }

    /// Likes or unlikes all of them (the ones already so stay as they are).
    pub fn set_liked(&mut self, paths: &[String], like: bool) {
        // The last one toggled is the most recent like: from the end, so the page's order stays.
        let change: Vec<String> = paths.iter().rev().filter(|p| self.d.liked.contains(*p) != like).cloned().collect();
        for p in &change {
            if marks::is_liked(&self.lib, &self.prefs, p) != like {
                marks::toggle_like(&self.lib, &mut self.prefs, p);
            }
        }
        self.prefs_changed();
        self.invalidate();
        let n = songs(change.len());
        self.toast(if like { format!("{n} added to Liked Songs") } else { format!("{n} removed from Liked Songs") });
    }

    pub fn set_hidden(&mut self, paths: &[String], hide: bool) {
        for p in paths {
            marks::set_hidden(&self.lib, &mut self.prefs, p, hide);
        }
        self.prefs_changed();
        self.invalidate();
    }

    /// Queues them in the page's order, right after the current song or at the end.
    pub fn enqueue(&mut self, paths: &[String], next: bool) {
        let what = if next { "playing next" } else { "added to queue" };
        self.toast(match paths {
            [_] => if next { "Playing next" } else { "Added to queue" }.to_string(),
            _ => format!("{} {what}", songs(paths.len())),
        });
        let mut rest = paths;
        // An empty queue starts with the first of them.
        if self.player.current_path().is_none()
            && let Some((first, others)) = paths.split_first()
        {
            self.player.enqueue(first, next);
            rest = others;
        }
        if next {
            rest.iter().rev().for_each(|p| self.player.enqueue(p, true));
        } else {
            rest.iter().for_each(|p| self.player.enqueue(p, false));
        }
    }

    // ---- Selected rows ---------------------------------------------------------------------------

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// A click on row `path` of `rows`: alone, added / removed (Ctrl), or up to it (Shift).
    pub fn select(&mut self, rows: &[String], path: &str, ctrl: bool, shift: bool) {
        let at = |p: &str| rows.iter().position(|r| r == p);
        if shift
            && let (Some(a), Some(b)) = (self.anchor.as_deref().and_then(at), at(path))
        {
            if !ctrl {
                self.selected.clear();
            }
            self.selected.extend(rows[a.min(b)..=a.max(b)].iter().cloned());
            return;
        }
        if ctrl {
            if !self.selected.remove(path) {
                self.selected.insert(path.to_string());
            }
        } else {
            self.selected = HashSet::from([path.to_string()]);
        }
        self.anchor = Some(path.to_string());
    }

    pub fn set_sort(&mut self, id: &str, mode: SortMode) {
        self.prefs.set_sort(id, mode.name());
        self.prefs_changed();
        self.invalidate();
    }

    // ---- App playlists ---------------------------------------------------------------------------

    pub fn create_playlist(&mut self, name: &str, add: &[String]) -> String {
        let keys: Vec<String> = add.iter().filter_map(|p| self.track(p).map(|t| t.key.clone())).collect();
        let id = self.users.create(name, &keys);
        let name = self.users.get(&id).map(|p| p.name.clone()).unwrap_or_default();
        self.toast(if keys.is_empty() { "Playlist created".to_string() } else { format!("Added to {name}") });
        self.invalidate();
        id
    }

    pub fn add_to(&mut self, id: &str, paths: &[String]) {
        let Some(name) = self.users.get(id).map(|p| p.name.clone()) else { return };
        let keys: Vec<String> = paths.iter().filter_map(|p| self.track(p).map(|t| t.key.clone())).collect();
        let added = self.users.add(id, &keys);
        self.toast(match (added, keys.len()) {
            (0, _) => format!("Already in {name}"),
            (_, 1) => format!("Added to {name}"),
            (n, _) => format!("{n} songs added to {name}"),
        });
        self.invalidate();
    }

    pub fn remove_from(&mut self, id: &str, paths: &[String]) {
        let keys: Vec<String> = paths.iter().filter_map(|p| self.track(p).map(|t| t.key.clone())).collect();
        for k in &keys {
            self.users.remove(id, k);
        }
        let name = self.users.get(id).map(|p| p.name.clone()).unwrap_or_default();
        self.toast(if keys.len() == 1 { format!("Removed from {name}") } else { format!("{} removed from {name}", songs(keys.len())) });
        self.invalidate();
    }

    pub fn rename_playlist(&mut self, id: &str, name: &str) {
        self.users.rename(id, name);
        self.invalidate();
    }

    pub fn delete_playlist(&mut self, id: &str) {
        let name = self.users.get(id).map(|p| p.name.clone()).unwrap_or_default();
        self.users.delete(id);
        self.history.retain(|r| *r != Route::Playlist(id.to_string()));
        if self.history.is_empty() {
            self.history.push(Route::Home);
        }
        self.hist_pos = self.hist_pos.min(self.history.len() - 1);
        self.toast(format!("Deleted {name}"));
        self.invalidate();
    }

    /// Drag and drop on an app playlist page (by song key: the page may hide some songs).
    pub fn move_in_playlist(&mut self, id: &str, from_key: &str, to_key: &str) {
        let Some(p) = self.users.get(id) else { return };
        let (Some(a), Some(b)) = (p.keys.iter().position(|k| k == from_key), p.keys.iter().position(|k| k == to_key)) else { return };
        self.users.move_key(id, a, b);
        self.invalidate();
    }
}
