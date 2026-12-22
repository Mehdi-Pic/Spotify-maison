//! Small persisted settings (port of `data/Prefs.kt`), saved as `prefs.json`.
//!
//! Liked and hidden songs are stored as song keys ([`crate::model::Track::key`]); lists from
//! older Android versions may hold file paths, turned into keys once the library is scanned.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::storage::{default_music_root, write_atomic};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub root: String,
    /// Liked songs (keys), most recently liked first.
    pub liked: Vec<String>,
    /// Hidden songs (keys): listed (dimmed) but never put in a queue the app builds.
    pub hidden: Vec<String>,
    /// Whether hidden songs are listed at all.
    pub show_hidden: bool,
    /// Recently played playlist ids, most recent first.
    pub recent: Vec<String>,
    /// Same loudness for every song.
    pub normalize: bool,
    /// Shuffle spreads artists and plays recently heard songs later; off: purely random.
    pub fewer_repeats: bool,
    /// Sort chosen on each playlist page (playlist id -> SortMode name).
    pub sorts: BTreeMap<String, String>,
    /// Player volume, 0..1.
    pub volume: f32,
    /// yt-dlp / ffmpeg executables; empty: looked up on PATH.
    pub ytdlp_path: String,
    pub ffmpeg_path: String,
    pub ui: UiPrefs,
    /// The phone this PC is paired with (a sync can then be started from the phone).
    pub pairing: Option<crate::sync::pair::Pairing>,
    /// Closing the window keeps the music playing, with an icon in the notification area.
    pub keep_playing_on_close: bool,
    /// The notification area's "still playing here" message was shown once.
    pub tray_hint_shown: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct UiPrefs {
    pub sidebar_width: f32,
    pub sidebar_collapsed: bool,
    pub right_width: f32,
    pub right_open: bool,
    /// Window position and size (x, y, w, h) in points.
    pub window: Option<[f32; 4]>,
    pub maximized: bool,
    /// The mini player's position on screen (x, y) in points.
    pub mini: Option<[f32; 2]>,
    /// The mini player was showing when the app was closed.
    pub mini_open: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        UiPrefs { sidebar_width: 300.0, sidebar_collapsed: false, right_width: 320.0, right_open: true, window: None, maximized: false, mini: None, mini_open: false }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            root: default_music_root(),
            liked: Vec::new(),
            hidden: Vec::new(),
            show_hidden: true,
            recent: Vec::new(),
            normalize: true,
            fewer_repeats: true,
            sorts: BTreeMap::new(),
            volume: 0.8,
            ytdlp_path: String::new(),
            ffmpeg_path: String::new(),
            ui: UiPrefs::default(),
            pairing: None,
            keep_playing_on_close: true,
            tray_hint_shown: false,
        }
    }
}

impl Prefs {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join("prefs.json")
    }

    pub fn load(dir: &Path) -> Prefs {
        std::fs::read_to_string(Self::file(dir))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomic(&Self::file(dir), serde_json::to_string_pretty(self)?.as_bytes())
    }

    pub fn set_root(&mut self, path: &str) {
        let trimmed = path.trim().trim_end_matches(['/', '\\']);
        self.root = if trimmed.is_empty() { default_music_root() } else { trimmed.to_string() };
    }

    pub fn set_liked(&mut self, list: Vec<String>) {
        self.liked = distinct(list);
    }

    pub fn set_hidden(&mut self, list: Vec<String>) {
        self.hidden = distinct(list);
    }

    pub fn set_sort(&mut self, playlist_id: &str, mode: &str) {
        self.sorts.insert(playlist_id.to_string(), mode.to_string());
    }

    pub fn mark_recent(&mut self, playlist_id: &str) {
        let mut next = vec![playlist_id.to_string()];
        next.extend(self.recent.iter().filter(|r| *r != playlist_id).cloned());
        next.truncate(12);
        self.recent = next;
    }
}

pub fn distinct(list: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_keeps_twelve_most_recent_first() {
        let mut p = Prefs::default();
        for i in 0..15 {
            p.mark_recent(&format!("p{i}"));
        }
        p.mark_recent("p10");
        assert_eq!(12, p.recent.len());
        assert_eq!("p10", p.recent[0]);
        assert_eq!("p14", p.recent[1]);
    }

    #[test]
    fn save_and_load() {
        let dir = std::env::temp_dir().join(format!("md-prefs-{}", std::process::id()));
        let mut p = Prefs::default();
        p.set_liked(vec!["a".into(), "b".into(), "a".into()]);
        p.set_sort("x", "Title");
        p.save(&dir).unwrap();
        let back = Prefs::load(&dir);
        assert_eq!(p, back);
        assert_eq!(vec!["a", "b"], back.liked);
        // Unknown or missing fields fall back to defaults.
        std::fs::write(Prefs::file(&dir), r#"{"liked":["k"],"future":1}"#).unwrap();
        let p = Prefs::load(&dir);
        assert_eq!(vec!["k"], p.liked);
        assert!(p.fewer_repeats);
        let _ = std::fs::remove_dir_all(dir);
    }
}
