//! Back / forward navigation between pages.

use super::*;

impl App {
    // ---- Navigation --------------------------------------------------------------------------------

    pub fn route(&self) -> &Route {
        &self.history[self.hist_pos]
    }

    pub fn open(&mut self, r: Route) {
        if *self.route() == r {
            return;
        }
        self.history.truncate(self.hist_pos + 1);
        self.history.push(r);
        self.hist_pos = self.history.len() - 1;
        self.clear_selection();
        if self.history.len() > 100 {
            self.history.remove(0);
            self.hist_pos -= 1;
        }
    }

    pub fn back(&mut self) {
        if self.hist_pos > 0 {
            self.hist_pos -= 1;
            self.clear_selection();
        }
    }

    pub fn forward(&mut self) {
        if self.hist_pos + 1 < self.history.len() {
            self.hist_pos += 1;
            self.clear_selection();
        }
    }

    pub fn open_artist(&mut self, name: &str) {
        let first = mediadrop_core::text::split_artists(name).into_iter().next().unwrap_or_else(|| name.to_string());
        self.open(Route::Playlist(format!("{ARTIST_PREFIX}{}", mediadrop_core::text::normalize(&first))));
    }

    pub fn open_album(&mut self, album: &str) {
        if album.trim().is_empty() {
            return;
        }
        self.open(Route::Playlist(format!("{ALBUM_PREFIX}{}", mediadrop_core::text::normalize(album))));
    }
}
