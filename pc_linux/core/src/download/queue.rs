//! Download jobs and where they go (port of `download/DownloadQueue.kt`; the thread that runs
//! them is the app's).

use std::path::Path;

use super::DownloadItem;
use crate::model::{Library, Track};
use crate::playlists::UserPlaylist;
use crate::text::same_song;

/// Where downloaded songs go.
#[derive(Debug, Clone, PartialEq)]
pub enum DownloadTarget {
    /// An existing folder: the music folder itself ("Unsorted") or a folder playlist.
    Folder { name: String, path: String },
    /// A playlist made in the app: the file goes in the music folder and joins the playlist.
    AppPlaylist { name: String, id: String },
    /// A playlist made in the app, created when the downloads are queued.
    NewAppPlaylist { name: String },
}

impl DownloadTarget {
    pub fn name(&self) -> &str {
        match self {
            DownloadTarget::Folder { name, .. } | DownloadTarget::AppPlaylist { name, .. } | DownloadTarget::NewAppPlaylist { name } => name,
        }
    }

    /// What the picker shows.
    pub fn label(&self) -> String {
        match self {
            DownloadTarget::NewAppPlaylist { name } => format!("New playlist: {name}"),
            t => t.name().to_string(),
        }
    }

    /// Stable id of the choice, kept while the dialog is open.
    pub fn key(&self) -> String {
        match self {
            DownloadTarget::Folder { path, .. } => format!("f:{path}"),
            DownloadTarget::AppPlaylist { id, .. } => id.clone(),
            DownloadTarget::NewAppPlaylist { .. } => "new".into(),
        }
    }

    pub fn is_app_playlist(&self) -> bool {
        !matches!(self, DownloadTarget::Folder { .. })
    }
}

/// "Unsorted", every app playlist, every folder playlist; for a list, first a new playlist
/// named after it.
pub fn targets(lib: &Library, root: &str, users: &[UserPlaylist], new_name: Option<&str>) -> Vec<DownloadTarget> {
    let mut out = Vec::new();
    if let Some(n) = new_name {
        out.push(DownloadTarget::NewAppPlaylist { name: n.to_string() });
    }
    out.push(DownloadTarget::Folder { name: "Unsorted".into(), path: root.to_string() });
    out.extend(users.iter().map(|p| DownloadTarget::AppPlaylist { name: p.name.clone(), id: p.id.clone() }));
    out.extend(
        lib.playlists
            .iter()
            .filter(|p| !p.id.ends_with("#unsorted"))
            .map(|p| DownloadTarget::Folder { name: p.name.clone(), path: p.id.clone() }),
    );
    out
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Queued,
    Running { progress: f32, stage: String },
    Done { path: String },
    /// Not downloaded because the library already has it (and maybe added to the playlist).
    Skipped { reason: String },
    Failed { reason: String },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DownloadJob {
    pub id: u64,
    pub item: DownloadItem,
    pub target: DownloadTarget,
    /// Download even when the library already has the song ("Download anyway").
    pub force: bool,
    pub state: JobState,
}

impl DownloadJob {
    pub fn finished(&self) -> bool {
        !matches!(self.state, JobState::Queued | JobState::Running { .. })
    }
}

/// The folder a job's file goes to.
pub fn folder_of(target: &DownloadTarget, root: &str) -> String {
    match target {
        DownloadTarget::Folder { path, .. } => path.clone(),
        _ => root.to_string(),
    }
}

/// The song the target already has: anywhere in the library for an app playlist, else in the
/// target folder.
pub fn already_there<'a>(lib: &'a Library, item: &DownloadItem, target: &DownloadTarget, folder: &str) -> Option<&'a Track> {
    let mut found: Vec<&Track> = lib
        .tracks
        .values()
        .filter(|t| same_song(&item.title, &item.artist, t))
        .filter(|t| target.is_app_playlist() || Path::new(&t.path).parent() == Some(Path::new(folder)))
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.into_iter().next()
}

/// Where a song already is: the names of the playlists (folders and app playlists) holding the
/// same song. Empty when the library doesn't have it.
pub fn already_in(lib: &Library, users: &[UserPlaylist], title: &str, artist: &str) -> Vec<String> {
    let matches: Vec<&Track> = lib.tracks.values().filter(|t| same_song(title, artist, t)).collect();
    if matches.is_empty() {
        return Vec::new();
    }
    let mut names: Vec<String> = users
        .iter()
        .filter(|p| p.keys.iter().any(|k| matches.iter().any(|t| &t.key == k)))
        .map(|p| p.name.clone())
        .collect();
    names.extend(
        lib.playlists.iter().filter(|p| p.track_paths.iter().any(|tp| matches.iter().any(|t| &t.path == tp))).map(|p| p.name.clone()),
    );
    let names = crate::prefs::distinct(names);
    if names.is_empty() { vec!["your library".into()] } else { names }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::model::Playlist;

    fn p(parts: &[&str]) -> String {
        let mut buf = std::path::PathBuf::from(if cfg!(windows) { "C:\\m" } else { "/m" });
        for part in parts {
            buf.push(part);
        }
        buf.to_string_lossy().into_owned()
    }

    fn lib() -> Library {
        let root = p(&[]);
        let rock_dir = p(&["Rock"]);
        let a_path = p(&["Rock", "Muse - Uprising.mp3"]);
        let b_path = p(&["Daft Punk - One More Time.mp3"]);
        let a = Track::new(a_path.clone(), "Uprising", "Muse", "", 300_000, None, 1, 1);
        let b = Track::new(b_path.clone(), "One More Time", "Daft Punk", "", 320_000, None, 1, 1);
        Library::new(
            &root,
            HashMap::from([(a.path.clone(), a.clone()), (b.path.clone(), b.clone())]),
            vec![
                Playlist { id: rock_dir, name: "Rock".into(), track_paths: vec![a.path.clone()] },
                Playlist { id: format!("{root}#unsorted"), name: "Unsorted".into(), track_paths: vec![b.path.clone()] },
            ],
        )
    }

    #[test]
    fn duplicates_are_found_where_they_matter() {
        let lib = lib();
        let root = p(&[]);
        let rock_dir = p(&["Rock"]);
        let b_path = p(&["Daft Punk - One More Time.mp3"]);
        let item = DownloadItem { title: "Uprising (Official Video)".into(), artist: "Muse".into(), ..Default::default() };
        let rock = DownloadTarget::Folder { name: "Rock".into(), path: rock_dir.clone() };
        let unsorted = DownloadTarget::Folder { name: "Unsorted".into(), path: root.clone() };
        let mix = DownloadTarget::AppPlaylist { name: "Mix".into(), id: "u1".into() };
        assert!(already_there(&lib, &item, &rock, &rock_dir).is_some());
        assert!(already_there(&lib, &item, &unsorted, &root).is_none(), "another folder may get a copy");
        assert!(already_there(&lib, &item, &mix, &root).is_some(), "an app playlist takes the library's copy");
        let users = vec![UserPlaylist { id: "u1".into(), name: "Mix".into(), keys: vec![lib.tracks[&b_path].key.clone()], created: 0 }];
        assert_eq!(vec!["Rock".to_string()], already_in(&lib, &users, "Uprising", "Muse"));
        assert_eq!(vec!["Mix".to_string(), "Unsorted".to_string()], already_in(&lib, &users, "One More Time", "Daft Punk"));
        assert!(already_in(&lib, &users, "Other", "Muse").is_empty());
        let t = targets(&lib, &root, &users, Some("Discovery"));
        let labels: Vec<String> = t.iter().map(DownloadTarget::label).collect();
        assert_eq!(vec!["New playlist: Discovery", "Unsorted", "Mix", "Rock"], labels);
    }
}
