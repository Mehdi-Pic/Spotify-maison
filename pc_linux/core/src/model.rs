//! Library model, ported from `data/Models.kt`.

use std::collections::{HashMap, HashSet};

use crate::text::track_key;

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    /// Key of the cached cover file (content hash), or None when the file has no artwork.
    pub cover_key: Option<String>,
    pub size: i64,
    /// Last modification, ms since the epoch.
    pub modified: i64,
    /// Identity that survives moving or renaming the file (artist, title and length): likes,
    /// hidden songs, app playlists and play counts are stored with it.
    pub key: String,
}

impl Track {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        path: impl Into<String>,
        title: impl Into<String>,
        artist: impl Into<String>,
        album: impl Into<String>,
        duration_ms: i64,
        cover_key: Option<String>,
        size: i64,
        modified: i64,
    ) -> Self {
        let title = title.into();
        let artist = artist.into();
        let key = track_key(&artist, &title, duration_ms);
        Track {
            path: path.into(),
            title,
            artist,
            album: album.into(),
            duration_ms,
            cover_key,
            size,
            modified,
            key,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub track_paths: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Library {
    pub root: String,
    pub tracks: HashMap<String, Track>,
    pub playlists: Vec<Playlist>,
    /// Every file listed in a playlist, once, in playlist order.
    all_paths: Vec<String>,
    /// Paths of the files of each song key (a song copied in two folders has two paths).
    by_key: HashMap<String, Vec<String>>,
}

impl Library {
    pub fn new(root: impl Into<String>, tracks: HashMap<String, Track>, playlists: Vec<Playlist>) -> Self {
        let mut seen = HashSet::new();
        let mut all_paths = Vec::new();
        for p in &playlists {
            for path in &p.track_paths {
                if seen.insert(path.as_str()) && tracks.contains_key(path) {
                    all_paths.push(path.clone());
                }
            }
        }
        let mut by_key: HashMap<String, Vec<String>> = HashMap::new();
        for path in &all_paths {
            let t = &tracks[path];
            by_key.entry(t.key.clone()).or_default().push(path.clone());
        }
        let mut rest: Vec<&Track> = tracks.values().filter(|t| !seen.contains(t.path.as_str())).collect();
        rest.sort_by(|a, b| a.path.cmp(&b.path));
        for t in rest {
            let v = by_key.entry(t.key.clone()).or_default();
            if !v.contains(&t.path) {
                v.push(t.path.clone());
            }
        }
        Library { root: root.into(), tracks, playlists, all_paths, by_key }
    }

    pub fn empty() -> Self {
        Library::new("", HashMap::new(), Vec::new())
    }

    pub fn all_paths(&self) -> &[String] {
        &self.all_paths
    }

    pub fn all_tracks(&self) -> impl Iterator<Item = &Track> {
        self.all_paths.iter().filter_map(|p| self.tracks.get(p))
    }

    pub fn by_key(&self, key: &str) -> &[String] {
        self.by_key.get(key).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The first file of a song key.
    pub fn first_of(&self, key: &str) -> Option<&Track> {
        self.by_key(key).first().and_then(|p| self.tracks.get(p))
    }

    pub fn tracks_of<'a>(&'a self, playlist: &'a Playlist) -> impl Iterator<Item = &'a Track> + 'a {
        playlist.track_paths.iter().filter_map(|p| self.tracks.get(p))
    }

    /// This library without the given files (playlists left empty are dropped).
    pub fn without(&self, paths: &HashSet<String>) -> Library {
        if !paths.iter().any(|p| self.tracks.contains_key(p)) {
            return self.clone();
        }
        let tracks = self.tracks.iter().filter(|(p, _)| !paths.contains(*p)).map(|(p, t)| (p.clone(), t.clone())).collect();
        let playlists = self
            .playlists
            .iter()
            .filter_map(|p| {
                let left: Vec<String> = p.track_paths.iter().filter(|t| !paths.contains(*t)).cloned().collect();
                if left.is_empty() { None } else { Some(Playlist { id: p.id.clone(), name: p.name.clone(), track_paths: left }) }
            })
            .collect();
        Library::new(self.root.clone(), tracks, playlists)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanProblem {
    None,
    FolderMissing,
    FolderUnreadable,
}

pub const ALL_SONGS_ID: &str = "__all__";
pub const LIKED_ID: &str = "__liked__";
/// Prefix of the ids of playlists made in the app (not folders).
pub const USER_PREFIX: &str = "u:";
pub const RECENT_ADDED_ID: &str = "__recent_added__";
pub const MOST_PLAYED_ID: &str = "__most_played__";
pub const ARTIST_PREFIX: &str = "artist:";
pub const ALBUM_PREFIX: &str = "album:";
/// Suffix of the id of the folder playlist made of the root's own files.
pub const UNSORTED_SUFFIX: &str = "#unsorted";

#[cfg(test)]
mod tests {
    use super::*;

    fn t(n: i64) -> Track {
        Track::new(format!("/m/p/{n}.mp3"), format!("t{n}"), "a", "", 1000 * n, None, 1, 1)
    }

    // Ported from QueueTest.libraryWithoutDeletedFile
    #[test]
    fn library_without_deleted_file() {
        let rows: Vec<Track> = (0..6).map(t).collect();
        let lib = Library::new(
            "/m",
            rows.iter().map(|t| (t.path.clone(), t.clone())).collect(),
            vec![
                Playlist { id: "p".into(), name: "p".into(), track_paths: rows.iter().map(|t| t.path.clone()).collect() },
                Playlist { id: "q".into(), name: "q".into(), track_paths: vec![rows[2].path.clone()] },
            ],
        );
        let after = lib.without(&HashSet::from([rows[2].path.clone()]));
        assert_eq!(5, after.tracks.len());
        assert_eq!(vec!["p"], after.playlists.iter().map(|p| p.id.as_str()).collect::<Vec<_>>());
        assert_eq!(5, after.all_tracks().count());
    }

    #[test]
    fn by_key_lists_every_copy() {
        let a = Track::new("/m/x/a.mp3", "Song", "Art", "", 5000, None, 1, 1);
        let b = Track::new("/m/y/a.mp3", "Song", "Art", "", 5100, None, 1, 1);
        let lib = Library::new(
            "/m",
            [(a.path.clone(), a.clone()), (b.path.clone(), b.clone())].into(),
            vec![
                Playlist { id: "x".into(), name: "x".into(), track_paths: vec![a.path.clone()] },
                Playlist { id: "y".into(), name: "y".into(), track_paths: vec![b.path.clone()] },
            ],
        );
        assert_eq!(a.key, b.key);
        assert_eq!(&[a.path.clone(), b.path.clone()], lib.by_key(&a.key));
        assert_eq!(Some(&a), lib.first_of(&a.key));
    }
}
