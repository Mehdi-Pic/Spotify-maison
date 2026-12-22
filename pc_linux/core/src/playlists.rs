//! Playlists made in the app (port of `data/UserPlaylists.kt`): ordered lists of song keys,
//! no files of their own. Saved as `playlists.json`, same JSON as Android.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::model::USER_PREFIX;
use crate::rng::Rng;
use crate::storage::{now_ms, write_atomic};

#[derive(Debug, Clone, PartialEq)]
pub struct UserPlaylist {
    pub id: String,
    pub name: String,
    pub keys: Vec<String>,
    pub created: i64,
}

#[derive(Debug, Clone, Default)]
pub struct UserPlaylists {
    file: Option<PathBuf>,
    pub all: Vec<UserPlaylist>,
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
        UserPlaylists { file: Some(file), all }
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
        self.update(|l| l.push(UserPlaylist { id: id.clone(), name: clean, keys, created: now_ms() }));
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

    /// A backup being restored: its playlists replace those with the same id.
    pub fn merge(&mut self, list: &[UserPlaylist]) {
        self.update(|cur| {
            for p in cur.iter_mut() {
                if let Some(o) = list.iter().find(|o| o.id == p.id) {
                    *p = o.clone();
                }
            }
            let new: Vec<UserPlaylist> = list.iter().filter(|p| !cur.iter().any(|c| c.id == p.id)).cloned().collect();
            cur.extend(new);
        });
    }

    fn edit(&mut self, id: &str, f: impl FnOnce(&mut UserPlaylist)) {
        self.update(|l| {
            if let Some(p) = l.iter_mut().find(|p| p.id == id) {
                f(p);
            }
        });
    }

    fn update(&mut self, f: impl FnOnce(&mut Vec<UserPlaylist>)) {
        let before = self.all.clone();
        f(&mut self.all);
        if before == self.all {
            return;
        }
        if let Some(file) = &self.file {
            let _ = write_atomic(file, encode(&self.all).to_string().as_bytes());
        }
    }
}

pub fn encode(list: &[UserPlaylist]) -> Value {
    Value::Array(
        list.iter()
            .map(|p| json!({"id": p.id, "name": p.name, "created": p.created, "keys": p.keys}))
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
    fn merge_replaces_by_id_and_round_trips() {
        let mut u = UserPlaylists::in_memory();
        u.all = vec![
            UserPlaylist { id: "u:1".into(), name: "One".into(), keys: k(&["a"]), created: 1 },
            UserPlaylist { id: "u:2".into(), name: "Two".into(), keys: k(&[]), created: 2 },
        ];
        let other = vec![
            UserPlaylist { id: "u:2".into(), name: "Two!".into(), keys: k(&["x"]), created: 2 },
            UserPlaylist { id: "u:3".into(), name: "Three".into(), keys: k(&[]), created: 3 },
        ];
        u.merge(&other);
        assert_eq!(vec!["One", "Two!", "Three"], u.all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>());
        assert_eq!(u.all, decode(&encode(&u.all)));
        // The Android JSON: "created" may be missing.
        let parsed = decode(&serde_json::from_str(r#"[{"id":"u:abc","name":"N","keys":["k|t|1"]}]"#).unwrap());
        assert_eq!(0, parsed[0].created);
    }
}
