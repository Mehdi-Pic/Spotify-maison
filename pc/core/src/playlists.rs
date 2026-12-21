//! Playlists made in the app (port of `data/UserPlaylists.kt`): ordered lists of song keys,
//! no files of their own. Saved as `playlists.json`, same JSON as Android.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::lww::{self, Lists, Times};
use crate::model::USER_PREFIX;
use crate::rng::Rng;
use crate::storage::{now_ms, write_atomic};

const DELETED: &str = "playlists_deleted.json";

#[derive(Debug, Clone, PartialEq)]
pub struct UserPlaylist {
    pub id: String,
    pub name: String,
    pub keys: Vec<String>,
    pub created: i64,
    /// When its name or songs last changed (ms); 0: not known (from before a sync used it).
    pub modified: i64,
}

#[derive(Debug, Clone, Default)]
pub struct UserPlaylists {
    file: Option<PathBuf>,
    pub all: Vec<UserPlaylist>,
    /// Deleted playlists (id -> ms), so that a sync deletes them on the other side too.
    pub deleted: Times,
}

impl UserPlaylists {
    /// Loaded from `dir/playlists.json`; changes are saved there.
    pub fn load(dir: &Path) -> Self {
        let file = dir.join("playlists.json");
        let all = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| decode(&v))
            .unwrap_or_default();
        let deleted = std::fs::read_to_string(dir.join(DELETED)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        UserPlaylists { file: Some(file), all, deleted }
    }

    /// Not saved anywhere (tests).
    pub fn in_memory() -> Self {
        UserPlaylists::default()
    }

    pub fn get(&self, id: &str) -> Option<&UserPlaylist> {
        self.all.iter().find(|p| p.id == id)
    }

    pub fn create(&mut self, name: &str, keys: &[String]) -> String {
        let mut rng = Rng::from_time();
        let hex: String = (0..11).map(|_| format!("{:x}", rng.below(16))).collect();
        // Same shape as UUID.toString().take(12): 8 hex digits, a dash, 3 hex digits.
        let id = format!("{USER_PREFIX}{}-{}", &hex[..8], &hex[8..]);
        let clean = if name.trim().is_empty() { "My playlist".to_string() } else { name.trim().to_string() };
        let keys = crate::prefs::distinct(keys.to_vec());
        self.update(|l| l.push(UserPlaylist { id: id.clone(), name: clean, keys, created: now_ms(), modified: 0 }));
        id
    }

    pub fn rename(&mut self, id: &str, name: &str) {
        let n = name.trim().to_string();
        self.edit(id, |p| {
            if !n.is_empty() {
                p.name = n;
            }
        });
    }

    pub fn delete(&mut self, id: &str) {
        self.update(|l| l.retain(|p| p.id != id));
    }

    /// Adds songs at the end; songs already in the playlist are left where they are.
    pub fn add(&mut self, id: &str, keys: &[String]) -> usize {
        let mut added = 0;
        self.edit(id, |p| {
            for k in crate::prefs::distinct(keys.to_vec()) {
                if !p.keys.contains(&k) {
                    p.keys.push(k);
                    added += 1;
                }
            }
        });
        added
    }

    pub fn remove(&mut self, id: &str, key: &str) {
        self.edit(id, |p| {
            if let Some(i) = p.keys.iter().position(|k| k == key) {
                p.keys.remove(i);
            }
        });
    }

    pub fn move_key(&mut self, id: &str, from: usize, to: usize) {
        self.edit(id, |p| {
            if from < p.keys.len() && to < p.keys.len() {
                let k = p.keys.remove(from);
                p.keys.insert(to, k);
            }
        });
    }

    /// Moves a playlist in the list (sidebar order).
    pub fn move_playlist(&mut self, from: usize, to: usize) {
        self.update(|l| {
            if from < l.len() && to < l.len() {
                let p = l.remove(from);
                l.insert(to, p);
            }
        });
    }

    /// The playlists and the deleted ones, with their times (`lww`).
    pub fn lists(&self) -> Lists {
        Lists { on: self.all.clone(), off: self.deleted.clone() }
    }

    /// Replaces them all, times included (after a sync or a restored backup).
    pub fn set_lists(&mut self, l: Lists) {
        if l != self.lists() {
            (self.all, self.deleted) = (l.on, l.off);
            self.save();
        }
    }

    fn edit(&mut self, id: &str, f: impl FnOnce(&mut UserPlaylist)) {
        self.update(|l| {
            if let Some(p) = l.iter_mut().find(|p| p.id == id) {
                f(p);
            }
        });
    }

    fn update(&mut self, f: impl FnOnce(&mut Vec<UserPlaylist>)) {
        let before = self.lists();
        let mut next = before.on.clone();
        f(&mut next);
        if before.on != next {
            self.set_lists(lww::change_lists(&before, next, now_ms()));
        }
    }

    fn save(&self) {
        if let Some(file) = &self.file {
            let _ = write_atomic(&file.with_file_name(DELETED), json!(self.deleted).to_string().as_bytes());
            let _ = write_atomic(file, encode(&self.all).to_string().as_bytes());
        }
    }
}

pub fn encode(list: &[UserPlaylist]) -> Value {
    Value::Array(
        list.iter()
            .map(|p| json!({"id": p.id, "name": p.name, "created": p.created, "modified": p.modified, "keys": p.keys}))
            .collect(),
    )
}

pub fn decode(v: &Value) -> Vec<UserPlaylist> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|o| {
                    Some(UserPlaylist {
                        id: o.get("id")?.as_str()?.to_string(),
                        name: o.get("name")?.as_str()?.to_string(),
                        keys: o.get("keys")?.as_array()?.iter().filter_map(|k| k.as_str().map(str::to_string)).collect(),
                        created: o.get("created").and_then(Value::as_i64).unwrap_or(0),
                        modified: o.get("modified").and_then(Value::as_i64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn create_add_move_remove() {
        let mut u = UserPlaylists::in_memory();
        let id = u.create("  ", &k(&["a", "b", "a"]));
        assert!(id.starts_with("u:") && id.len() == 14, "{id}");
        assert_eq!("My playlist", u.get(&id).unwrap().name);
        assert_eq!(1, u.add(&id, &k(&["b", "c", "c"])));
        assert_eq!(k(&["a", "b", "c"]), u.get(&id).unwrap().keys);
        u.move_key(&id, 2, 0);
        assert_eq!(k(&["c", "a", "b"]), u.get(&id).unwrap().keys);
        u.remove(&id, "a");
        u.rename(&id, " Road ");
        assert_eq!("Road", u.get(&id).unwrap().name);
        assert_eq!(k(&["c", "b"]), u.get(&id).unwrap().keys);
        u.delete(&id);
        assert!(u.all.is_empty());
    }

    #[test]
    fn saved_with_their_times_and_the_deleted_ones() {
        let dir = std::env::temp_dir().join(format!("md-lists-{}", std::process::id()));
        let mut u = UserPlaylists::load(&dir);
        let (a, b) = (u.create("One", &k(&["a"])), u.create("Two", &[]));
        let t = u.get(&a).unwrap().modified;
        assert!(t > 0);
        u.rename(&a, "One!");
        assert!(u.get(&a).unwrap().modified > t);
        let two = u.get(&b).unwrap().modified;
        u.move_playlist(1, 0);
        assert_eq!(two, u.get(&b).unwrap().modified, "the sidebar's order is this PC's own");
        u.delete(&b);
        let back = UserPlaylists::load(&dir);
        assert_eq!(u.lists(), back.lists());
        assert_eq!(vec![&b], back.deleted.keys().collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(dir);
        // JSON from before the times.
        let parsed = decode(&serde_json::from_str(r#"[{"id":"u:abc","name":"N","keys":["k|t|1"]}]"#).unwrap());
        assert_eq!((0, 0), (parsed[0].created, parsed[0].modified));
    }
}
