//! What the music files don't hold: likes, hidden songs, playlists made in the app, listening
//! stats and sorts, as one JSON file the user keeps and restores elsewhere (port of
//! `data/Backup.kt`; the same file works on the phone and here). Songs are identified by their
//! key (artist, title, length), so a backup works whatever the file names and folders are.

use serde_json::{json, Map, Value};

use crate::lww::{self, Lists, Marks, Times};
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
        // 2: the times of likes and playlists, and what was removed. An app from before them
        // reads the rest and ignores these.
        "version": 2,
        "created": now_ms(),
        "liked_at": keys_only(&prefs.liked_at),
        "unliked_at": keys_only(&prefs.unliked_at),
        "hidden_at": keys_only(&prefs.hidden_at),
        "unhidden_at": keys_only(&prefs.unhidden_at),
        "deleted_playlists": users.deleted,
        "liked": prefs.liked.iter().filter_map(key).collect::<Vec<_>>(),
        "hidden": prefs.hidden.iter().filter_map(key).collect::<Vec<_>>(),
        "playlists": playlists::encode(&users.all),
        "stats": stats::encode(&stats.data),
        "history": stats.history_lines(),
        "sorts": sorts,
    })
}

fn keys_only(t: &Times) -> Times {
    t.iter().filter(|(k, _)| !is_path(k)).map(|(k, t)| (k.clone(), *t)).collect()
}

fn list(o: &Value, name: &str) -> Vec<String> {
    o[name].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn times(o: &Value, name: &str) -> Times {
    o[name].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_i64()?))).collect()).unwrap_or_default()
}

fn marks(o: &Value, name: &str, at: &str, off: &str) -> Marks {
    let at = times(o, at);
    Marks { on: list(o, name).into_iter().map(|k| (k.clone(), at.get(&k).copied().unwrap_or(0))).collect(), off: times(o, off) }
}

/// Likes, hidden songs and playlists of a state; without times (version 1) they count as older
/// than anything.
fn parts(o: &Value) -> (Marks, Marks, Lists) {
    (
        marks(o, "liked", "liked_at", "unliked_at"),
        marks(o, "hidden", "hidden_at", "unhidden_at"),
        Lists { on: playlists::decode(&o["playlists"]), off: times(o, "deleted_playlists") },
    )
}

#[derive(Debug, PartialEq)]
pub struct Restored {
    pub liked: usize,
    pub playlists: usize,
}

/// A backup file: adds it to what is here (nothing is removed). Its likes and playlists come back
/// even if they were removed here since.
pub fn restore(o: &Value, prefs: &mut Prefs, users: &mut UserPlaylists, stats: &mut Stats) -> Result<Restored, String> {
    check(o)?;
    let (liked, hidden, lists) = parts(o);
    let now = now_ms();
    prefs.set_liked_marks(lww::restore_marks(&prefs.liked_marks(), &liked, now));
    prefs.set_hidden_marks(lww::restore_marks(&prefs.hidden_marks(), &hidden, now));
    users.set_lists(lww::restore_lists(&users.lists(), &lists, now));
    add_the_rest(o, prefs, stats);
    Ok(Restored { liked: liked.on.len(), playlists: lists.on.len() })
}

/// The other device's state in a sync: of each like, hidden song and playlist, the newest change
/// of the two sides wins, removals included. Stats and history add up as before.
pub fn sync(o: &Value, prefs: &mut Prefs, users: &mut UserPlaylists, stats: &mut Stats) -> Result<Restored, String> {
    check(o)?;
    let (liked, hidden, lists) = parts(o);
    let by = lww::clock_shift(o["created"].as_i64().unwrap_or(0), now_ms());
    prefs.set_liked_marks(lww::merge_marks(&prefs.liked_marks(), &lww::shift_marks(&liked, by)));
    prefs.set_hidden_marks(lww::merge_marks(&prefs.hidden_marks(), &lww::shift_marks(&hidden, by)));
    users.set_lists(lww::merge_lists(&users.lists(), &lww::shift_lists(&lists, by)));
    add_the_rest(o, prefs, stats);
    Ok(Restored { liked: liked.on.len(), playlists: lists.on.len() })
}

fn check(o: &Value) -> Result<(), String> {
    if o["format"].as_str() == Some(FORMAT) { Ok(()) } else { Err("This file is not a MediaDrop Music backup".into()) }
}

fn add_the_rest(o: &Value, prefs: &mut Prefs, stats: &mut Stats) {
    if o["stats"].is_object() {
        stats.merge(&stats::decode(&o["stats"]));
    }
    stats.merge_history(&list(o, "history"));
    if let Some(s) = o["sorts"].as_object() {
        for (k, v) in s {
            if let Some(v) = v.as_str() {
                prefs.set_sort(k, v);
            }
        }
    }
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

    #[test]
    fn a_file_only_adds_while_a_sync_carries_removals() {
        let mut p = Prefs::default();
        let (mut u, s) = (UserPlaylists::in_memory(), Stats::in_memory());
        p.liked = vec!["old".into()];
        p.set_liked(vec!["new".into(), "old".into()]);
        let id = u.create("Mix", &["old".into()]);
        let before = export(&p, &Library::default(), &u, &s);
        p.set_liked(vec!["new".into()]);
        u.delete(&id);
        let after = export(&p, &Library::default(), &u, &s);

        // The other device had it all: the sync removes there what was removed here.
        let (mut p2, mut u2, mut s2) = (Prefs::default(), UserPlaylists::in_memory(), Stats::in_memory());
        sync(&before, &mut p2, &mut u2, &mut s2).unwrap();
        assert_eq!((vec!["new".to_string(), "old".into()], 1), (p2.liked.clone(), u2.all.len()));
        // As a file, the later state removes nothing…
        let (mut p3, mut u3) = (p2.clone(), u2.clone());
        restore(&after, &mut p3, &mut u3, &mut s2).unwrap();
        assert_eq!((2, 1), (p3.liked.len(), u3.all.len()));
        // …as a sync it does.
        sync(&after, &mut p2, &mut u2, &mut s2).unwrap();
        assert_eq!((vec!["new".to_string()], 0), (p2.liked.clone(), u2.all.len()));

        // A version 1 state (no times) does not bring them back, nor remove anything.
        let mut v1 = before.clone();
        for k in ["liked_at", "unliked_at", "hidden_at", "unhidden_at", "deleted_playlists"] {
            v1.as_object_mut().unwrap().remove(k);
        }
        v1["playlists"][0].as_object_mut().unwrap().remove("modified");
        v1["version"] = json!(1);
        sync(&v1, &mut p2, &mut u2, &mut s2).unwrap();
        assert_eq!((vec!["new".to_string()], 0), (p2.liked.clone(), u2.all.len()));
        // Restored by the user, the same file does, and the next sync leaves them.
        restore(&v1, &mut p2, &mut u2, &mut s2).unwrap();
        sync(&after, &mut p2, &mut u2, &mut s2).unwrap();
        assert_eq!((2, 1), (p2.liked.len(), u2.all.len()));
    }

    #[test]
    fn a_clock_an_hour_ahead_does_not_win_by_it() {
        let (mut p, mut u, mut s) = (Prefs::default(), UserPlaylists::in_memory(), Stats::in_memory());
        let hour = 3_600_000;
        let now = now_ms();
        // Liked on the phone ten minutes ago (by its clock, an hour ahead), un-liked here since.
        p.unliked_at.insert("k".into(), now - 60_000);
        let phone = json!({"format": FORMAT, "version": 2, "created": now + hour, "liked": ["k"], "liked_at": {"k": now + hour - 600_000}});
        sync(&phone, &mut p, &mut u, &mut s).unwrap();
        assert!(p.liked.is_empty());
    }
}
