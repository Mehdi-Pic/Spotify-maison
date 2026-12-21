//! Liked and hidden songs as the app shows them (file paths), stored as song keys so they
//! survive moving or renaming files (port of `data/Marks.kt`).

use std::collections::HashSet;

use crate::model::Library;
use crate::prefs::{distinct, Prefs};

/// Old Android lists hold absolute paths; anything else is a song key.
pub fn is_path(r: &str) -> bool {
    r.starts_with('/') || (r.len() > 2 && r.as_bytes()[1] == b':' && (r.as_bytes()[2] == b'\\' || r.as_bytes()[2] == b'/'))
}

fn first_path(lib: &Library, r: &str) -> Option<String> {
    if is_path(r) {
        lib.tracks.contains_key(r).then(|| r.to_string())
    } else {
        lib.by_key(r).first().cloned()
    }
}

fn all_paths(lib: &Library, r: &str) -> Vec<String> {
    if is_path(r) {
        if lib.tracks.contains_key(r) { vec![r.to_string()] } else { vec![] }
    } else {
        lib.by_key(r).to_vec()
    }
}

/// One path per liked song, most recently liked first.
pub fn liked_list(lib: &Library, prefs: &Prefs) -> Vec<String> {
    let mut seen = HashSet::new();
    prefs.liked.iter().filter_map(|r| first_path(lib, r)).filter(|p| seen.insert(p.clone())).collect()
}

/// Every file of a liked song (a song copied in two folders is liked in both).
pub fn liked_paths(lib: &Library, prefs: &Prefs) -> HashSet<String> {
    prefs.liked.iter().flat_map(|r| all_paths(lib, r)).collect()
}

/// Every file of a hidden song.
pub fn hidden_paths(lib: &Library, prefs: &Prefs) -> HashSet<String> {
    prefs.hidden.iter().flat_map(|r| all_paths(lib, r)).collect()
}

fn key_of(lib: &Library, path: &str) -> String {
    lib.tracks.get(path).map(|t| t.key.clone()).unwrap_or_else(|| path.to_string())
}

/// Lists from older versions hold paths: store the song key instead. Returns true if changed.
pub fn migrate(lib: &Library, prefs: &mut Prefs) -> bool {
    if lib.tracks.is_empty() {
        return false;
    }
    let conv = |r: &String| if is_path(r) { lib.tracks.get(r).map(|t| t.key.clone()).unwrap_or_else(|| r.clone()) } else { r.clone() };
    let liked: Vec<String> = prefs.liked.iter().map(conv).collect();
    let hidden: Vec<String> = prefs.hidden.iter().map(conv).collect();
    let before = (prefs.liked.clone(), prefs.hidden.clone());
    // Not a change by the user: no time.
    prefs.liked = distinct(liked);
    prefs.hidden = distinct(hidden);
    before != (prefs.liked.clone(), prefs.hidden.clone())
}

pub fn toggle_like(lib: &Library, prefs: &mut Prefs, path: &str) {
    let key = key_of(lib, path);
    if liked_paths(lib, prefs).contains(path) {
        let next = prefs.liked.iter().filter(|r| **r != key && *r != path).cloned().collect();
        prefs.set_liked(next);
    } else {
        let mut next = vec![key];
        next.extend(prefs.liked.iter().cloned());
        prefs.set_liked(next);
    }
}

pub fn is_liked(lib: &Library, prefs: &Prefs, path: &str) -> bool {
    let key = key_of(lib, path);
    prefs.liked.iter().any(|r| *r == key || r == path)
}

pub fn like(prefs: &mut Prefs, keys: &[String]) {
    let mut next = keys.to_vec();
    next.extend(prefs.liked.iter().cloned());
    prefs.set_liked(next);
}

pub fn set_hidden(lib: &Library, prefs: &mut Prefs, path: &str, hide: bool) {
    let key = key_of(lib, path);
    let mut cur = prefs.hidden.clone();
    if hide {
        cur.push(key);
    } else {
        cur.retain(|r| *r != key && r != path);
    }
    prefs.set_hidden(cur);
}

/// A deleted file: forget its song unless another copy of it is still in the library.
pub fn forget(lib: &Library, prefs: &mut Prefs, path: &str, key: &str) {
    if lib.by_key(key).iter().any(|p| p != path) {
        return;
    }
    prefs.forget(|r| r == key || r == path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Playlist, Track};

    fn lib() -> Library {
        let a = Track::new("C:\\m\\x\\a.mp3", "Song", "Art", "", 5000, None, 1, 1);
        let b = Track::new("C:\\m\\y\\a.mp3", "Song", "Art", "", 5000, None, 1, 1);
        let c = Track::new("C:\\m\\y\\c.mp3", "Other", "Art", "", 7000, None, 1, 1);
        Library::new(
            "C:\\m",
            [(a.path.clone(), a.clone()), (b.path.clone(), b.clone()), (c.path.clone(), c.clone())].into(),
            vec![
                Playlist { id: "x".into(), name: "x".into(), track_paths: vec![a.path.clone()] },
                Playlist { id: "y".into(), name: "y".into(), track_paths: vec![b.path.clone(), c.path.clone()] },
            ],
        )
    }

    #[test]
    fn like_covers_every_copy_and_toggles() {
        let lib = lib();
        let mut p = Prefs::default();
        toggle_like(&lib, &mut p, "C:\\m\\y\\a.mp3");
        assert_eq!(vec!["art|song|5"], p.liked);
        assert_eq!(2, liked_paths(&lib, &p).len());
        assert_eq!(vec!["C:\\m\\x\\a.mp3"], liked_list(&lib, &p));
        toggle_like(&lib, &mut p, "C:\\m\\x\\a.mp3");
        assert!(p.liked.is_empty());
        // The un-like is remembered for the next sync; liking again forgets it.
        assert!(p.unliked_at["art|song|5"] > 0 && p.liked_at.is_empty());
        toggle_like(&lib, &mut p, "C:\\m\\x\\a.mp3");
        assert!(p.unliked_at.is_empty() && p.liked_at["art|song|5"] > 0);
    }

    #[test]
    fn hide_unhide_and_migrate_paths() {
        let lib = lib();
        let mut p = Prefs::default();
        p.liked = vec!["C:\\m\\y\\c.mp3".into(), "/storage/emulated/0/old.mp3".into()];
        assert!(migrate(&lib, &mut p));
        assert_eq!(vec!["art|other|7", "/storage/emulated/0/old.mp3"], p.liked);
        set_hidden(&lib, &mut p, "C:\\m\\y\\c.mp3", true);
        assert!(hidden_paths(&lib, &p).contains("C:\\m\\y\\c.mp3"));
        set_hidden(&lib, &mut p, "C:\\m\\y\\c.mp3", false);
        assert!(p.hidden.is_empty());
    }

    #[test]
    fn forget_keeps_a_song_with_another_copy() {
        let lib = lib();
        let mut p = Prefs::default();
        p.liked = vec!["art|song|5".into(), "art|other|7".into()];
        forget(&lib, &mut p, "C:\\m\\x\\a.mp3", "art|song|5");
        assert_eq!(2, p.liked.len());
        forget(&lib, &mut p, "C:\\m\\y\\c.mp3", "art|other|7");
        assert_eq!(vec!["art|song|5"], p.liked);
        assert!(p.unliked_at.is_empty(), "a deleted file is not an un-like");
    }
}
