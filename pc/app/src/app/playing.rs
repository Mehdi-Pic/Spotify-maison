//! Starting playback, shuffle and the sleep timer.

use super::*;

impl App {
    // ---- Shuffle -------------------------------------------------------------------------------

    /// The order a queue of `paths` plays in with shuffle on, `first` played first
    /// (port of `MusicApp.shuffleOrder`).
    pub fn shuffle_order(&self, paths: &[String], first: Option<usize>) -> Vec<usize> {
        compute_order(&self.lib, &self.stats, self.prefs.fewer_repeats, paths, first)
    }

    pub(super) fn restore_queue(&mut self) {
        let (lib, stats, fewer) = (&self.lib, &self.stats, self.prefs.fewer_repeats);
        self.player.restore(&|p: &[String], s: usize| compute_order(lib, stats, fewer, p, Some(s)));
    }

    // ---- Playing -------------------------------------------------------------------------------

    pub(super) fn play_queue(&mut self, paths: Vec<String>, start: Option<usize>, from: &str) {
        if paths.is_empty() {
            return;
        }
        // No start given (shuffle play): the first song of a shuffle order.
        let start = start.unwrap_or_else(|| self.shuffle_order(&paths, None).first().copied().unwrap_or(0));
        let order = self.player.queue.shuffle.then(|| self.shuffle_order(&paths, Some(start)));
        let hidden = self.d.hidden.clone();
        self.player.play_paths(&paths, start, from, order, &hidden);
    }

    /// Play button of a page: the visible songs, from the top or (shuffle on) a random one.
    pub fn play_all(&mut self, id: &str) {
        let Some(v) = self.find(id) else { return };
        let paths: Vec<String> = v.playable().into_iter().map(|t| t.path).collect();
        let random = self.player.queue.shuffle;
        let id = v.id.clone();
        self.prefs.mark_recent(&id);
        self.prefs_changed();
        self.play_queue(paths, if random { None } else { Some(0) }, &id);
    }

    /// A row of a page was started (double click / Enter).
    pub fn play_row(&mut self, id: &str, rows: &[Track], index: usize) {
        if index >= rows.len() {
            return;
        }
        let (q, start) = view::queue_for(rows, index, &self.d.hidden);
        if !id.is_empty() {
            self.prefs.mark_recent(id);
            self.prefs_changed();
        }
        self.play_queue(q.into_iter().map(|t| t.path).collect(), Some(start), id);
    }

    pub fn toggle_shuffle(&mut self) {
        let on = !self.player.queue.shuffle;
        let order = if on {
            let paths = self.player.queue.paths();
            let cur = self.player.queue.current_index();
            (paths.len() >= 2).then(|| self.shuffle_order(&paths, cur))
        } else {
            None
        };
        self.player.set_shuffle(on, order);
    }

    pub fn is_playing_from(&self, id: &str) -> bool {
        !self.player.queue.is_empty() && self.player.queue.from == id
    }
}

pub fn compute_order(lib: &Library, stats: &Stats, fewer: bool, paths: &[String], first: Option<usize>) -> Vec<usize> {
    let mut rng = Rng::from_time();
    if !fewer {
        return shuffle::plain(paths.len(), first, &mut rng);
    }
    let songs: Vec<shuffle::Song> = paths
        .iter()
        .map(|p| {
            let t = lib.tracks.get(p);
            let last = t.and_then(|t| stats.data.songs.get(&t.key)).map(|s| s.last_played).unwrap_or(0);
            shuffle::Song::of(t, last)
        })
        .collect();
    shuffle::fewer_repeats(&songs, first, now_ms(), &mut rng, shuffle::CANDIDATES)
}
