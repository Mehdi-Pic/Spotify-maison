//! Likes, hidden songs, sorting and app playlists.

use super::*;

impl App {
    // ---- Marks ---------------------------------------------------------------------------------

    pub fn toggle_like(&mut self, path: &str) {
        let was = self.d.liked.contains(path);
        marks::toggle_like(&self.lib, &mut self.prefs, path);
        self.prefs_changed();
        self.invalidate();
        self.toast(if was { "Removed from Liked Songs" } else { "Added to Liked Songs" });
    }

    pub fn set_hidden(&mut self, path: &str, hide: bool) {
        marks::set_hidden(&self.lib, &mut self.prefs, path, hide);
        self.prefs_changed();
        self.invalidate();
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

    pub fn remove_from(&mut self, id: &str, path: &str) {
        let Some(key) = self.track(path).map(|t| t.key.clone()) else { return };
        self.users.remove(id, &key);
        let name = self.users.get(id).map(|p| p.name.clone()).unwrap_or_default();
        self.toast(format!("Removed from {name}"));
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
