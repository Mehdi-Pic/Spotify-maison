//! What the music files don't hold: likes, hidden songs, playlists made in the app, listening
//! stats and sorts, as one JSON file the user keeps and restores elsewhere (port of
//! `data/Backup.kt`; the same file works on the phone and here). Songs are identified by their
//! key (artist, title, length), so a backup works whatever the file names and folders are.

use serde_json::{json, Map, Value};

use crate::marks::is_path;
use crate::model::Library;
use crate::playlists::{self, UserPlaylists};
use crate::prefs::Prefs;
use crate::stats::{self, Stats};
use crate::storage::now_ms;

const FORMAT: &str = "mediadrop-music-backup";

pub fn export(prefs: &Prefs, lib: &Library, users: &UserPlaylists, stats: &Stats) -> Value {
    // Lists may still hold a few old path entries: store keys only.
    let key = |r: &String| if is_path(r) { lib.tracks.get(r).map(|t| t.key.clone()) } else { Some(r.clone()) };
    let sorts: Map<String, Value> = prefs.sorts.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    json!({
        "format": FORMAT,
        "version": 1,
        "created": now_ms(),
        "liked": prefs.liked.iter().filter_map(key).collect::<Vec<_>>(),
        "hidden": prefs.hidden.iter().filter_map(key).collect::<Vec<_>>(),
        "playlists": playlists::encode(&users.all),
        "stats": stats::encode(&stats.data),
        "history": stats.history_lines(),
        "sorts": sorts,
    })
}

#[derive(Debug, PartialEq)]
pub struct Restored {
    pub liked: usize,
    pub playlists: usize,
}

/// Adds the backup to what is here (nothing is removed).
pub fn restore(o: &Value, prefs: &mut Prefs, users: &mut UserPlaylists, stats: &mut Stats) -> Result<Restored, String> {
    if o["format"].as_str() != Some(FORMAT) {
        return Err("This file is not a MediaDrop Music backup".into());
    }
    let list = |name: &str| -> Vec<String> {
        o[name].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    let liked = list("liked");
    prefs.set_liked(prefs.liked.iter().cloned().chain(liked.iter().cloned()).collect());
    prefs.set_hidden(prefs.hidden.iter().cloned().chain(list("hidden")).collect());
    let lists = playlists::decode(&o["playlists"]);
    users.merge(&lists);
    if o["stats"].is_object() {
        stats.merge(&stats::decode(&o["stats"]));
    }
    stats.merge_history(&list("history"));
    if let Some(s) = o["sorts"].as_object() {
        for (k, v) in s {
            if let Some(v) = v.as_str() {
                prefs.set_sort(k, v);
            }
        }
    }
    Ok(Restored { liked: liked.len(), playlists: lists.len() })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::model::{Playlist, Track};

    #[test]
    fn round_trip_adds_and_restoring_twice_changes_nothing() {
        let t = Track::new("C:\\m\\Rock\\A.mp3".to_string(), "A", "X", "", 200_000, None, 1, 1);
        let key = t.key.clone();
        let lib = Library::new("C:\\m", HashMap::from([(t.path.clone(), t.clone())]), vec![Playlist { id: "C:\\m\\Rock".into(), name: "Rock".into(), track_paths: vec![t.path.clone()] }]);
        let mut prefs = Prefs::default();
        // An old path entry becomes a key.
        prefs.liked = vec![t.path.clone()];
        prefs.hidden = vec!["k-hidden".into()];
        prefs.set_sort("__all__", "title");
        let mut users = UserPlaylists::in_memory();
        users.create("Mix", std::slice::from_ref(&key));
        let mut stats = Stats::in_memory();
        stats.record(&key, 60_000, true, 1, 1_700_000_000_000);
        stats.close_open();

        let b = export(&prefs, &lib, &users, &stats);
        assert_eq!(json!([key]), b["liked"]);
        assert_eq!("mediadrop-music-backup", b["format"]);
        let text = b.to_string();

        // A new computer: nothing yet, plus one like of its own that must stay.
        let (mut p2, mut u2, mut s2) = (Prefs::default(), UserPlaylists::in_memory(), Stats::in_memory());
        p2.liked = vec!["k-own".into()];
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(Restored { liked: 1, playlists: 1 }, restore(&back, &mut p2, &mut u2, &mut s2).unwrap());
        assert_eq!(vec!["k-own".to_string(), key.clone()], p2.liked);
        assert_eq!(vec!["k-hidden".to_string()], p2.hidden);
        assert_eq!(Some(&"title".to_string()), p2.sorts.get("__all__"));
        assert_eq!(vec![key.clone()], u2.all[0].keys);
        assert_eq!(1, s2.data.songs[&key].plays);
        assert_eq!(1, s2.history_lines().len());

        // Again: no duplicates.
        restore(&back, &mut p2, &mut u2, &mut s2).unwrap();
        assert_eq!(2, p2.liked.len());
        assert_eq!(1, u2.all.len());
        assert_eq!(1, s2.data.songs[&key].plays);
        assert_eq!(1, s2.history_lines().len());

        assert!(restore(&json!({"format": "other"}), &mut p2, &mut u2, &mut s2).is_err());
    }
}
