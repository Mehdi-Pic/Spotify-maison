//! "Fix metadata" on the phone too: the songs fixed on this PC (`fixmeta`), or put back by its
//! Undo, get the same album, year, track number and cover on the phone. Only the tags travel
//! (`POST /tags`), never the audio; the phone writes them with the PC's own rules
//! (`sync/TagFixer.kt`) and says which fix each of its songs has (`GET /tags`), so nothing is
//! sent twice, and a phone that lost its records just gets them again.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{key, FileEntry, PhoneList};
use crate::fixmeta;

/// The fix one song has on this PC.
#[derive(Debug, Clone, PartialEq)]
pub struct Revision {
    /// Relative to the music folder, with '/'.
    pub path: String,
    /// When it was fixed (or put back): any other value on the phone is out of date.
    pub rev: String,
    /// The fix was undone here: the phone goes back to its own old tags.
    pub undo: bool,
}

/// One song to update on the phone.
#[derive(Debug, Clone, PartialEq)]
pub struct TagUpdate {
    /// Its path on the phone.
    pub path: String,
    pub local: PathBuf,
    pub rev: String,
    pub undo: bool,
    /// "Violator, 1990", for the preview.
    pub what: String,
}

/// What a sync does about fixed songs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TagPlan {
    pub updates: Vec<TagUpdate>,
    /// Already on the phone, which waits (for the user's permission, or for the song to end).
    pub waiting: usize,
    /// Fixed songs a phone app from before this feature cannot update.
    pub old_app: usize,
    /// The fixes of songs sent whole in the same sync: the phone notes that it has them.
    pub known: Vec<Revision>,
}

/// The phone's answer to `GET /tags`: path (as [`key`]) -> fix, applied or waiting.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhoneTags {
    pub songs: HashMap<String, String>,
    pub waiting: HashMap<String, String>,
}

pub fn parse_tags(v: &Value) -> PhoneTags {
    let map = |name: &str| -> HashMap<String, String> {
        v[name].as_object().into_iter().flatten().filter_map(|(p, r)| Some((key(p), r.as_str()?.to_string()))).collect()
    };
    PhoneTags { songs: map("songs"), waiting: map("waiting") }
}

/// The songs under `root` fixed or put back on this PC.
pub fn revisions(data_dir: &Path, root: &Path) -> Vec<Revision> {
    fixmeta::history(data_dir)
        .into_iter()
        .filter_map(|(path, rev, undo)| {
            let rel = Path::new(&path).strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
            Some(Revision { path: rel, rev, undo })
        })
        .collect()
}

/// `phone_tags`: None for a phone app without `/tags`.
pub fn plan_tags(revs: Vec<Revision>, root: &Path, local: &[FileEntry], phone: &PhoneList, phone_tags: Option<&PhoneTags>) -> TagPlan {
    let here: HashSet<String> = local.iter().map(|f| key(&f.path)).collect();
    let there: HashMap<String, &str> = phone.files.iter().map(|f| (key(&f.path), f.path.as_str())).collect();
    let mut out = TagPlan::default();
    for r in revs {
        let k = key(&r.path);
        if !here.contains(&k) {
            continue;
        }
        let Some(on_phone) = there.get(&k) else {
            if !r.undo && phone_tags.is_some() {
                out.known.push(r);
            }
            continue;
        };
        let Some(tags) = phone_tags else {
            out.old_app += usize::from(!r.undo);
            continue;
        };
        let has = tags.waiting.get(&k).or_else(|| tags.songs.get(&k));
        // Undone here: only a phone that got the fix has something to put back.
        let wanted = if r.undo { has.is_some_and(|h| *h != r.rev) } else { has != Some(&r.rev) };
        if wanted {
            let local = root.join(&r.path);
            let what = fixmeta::read_info(&local).map(|i| describe(&i)).unwrap_or_default();
            out.updates.push(TagUpdate { path: on_phone.to_string(), local, rev: r.rev, undo: r.undo, what });
        } else if tags.waiting.contains_key(&k) {
            out.waiting += 1;
        }
    }
    out.updates.sort_by_key(|u| key(&u.path));
    out
}

fn describe(i: &fixmeta::Info) -> String {
    match (i.album.is_empty(), i.year) {
        (false, Some(y)) => format!("{}, {y}", i.album),
        (false, None) => i.album.clone(),
        (true, Some(y)) => y.to_string(),
        (true, None) => "no album".into(),
    }
}

/// The body of `POST /tags`: a line of JSON with what the file says here, then the front cover's
/// bytes. The key lets the phone refuse another song that has the same file name.
pub fn body(local: &Path, rev: &str, undo: bool) -> Result<Vec<u8>, String> {
    let t = fixmeta::raw_tags(local)?;
    let id = crate::scanner::identity(local).ok_or("cannot read the file")?;
    let mut v = json!({ "rev": rev, "undo": undo, "key": id, "album": t.album, "date": t.date, "track": t.track_no });
    let (mime, cover) = t.cover.unzip();
    v["cover_mime"] = json!(mime);
    let mut out = v.to_string().into_bytes();
    out.push(b'\n');
    out.extend(cover.unwrap_or_default());
    Ok(out)
}

/// What the phone did with one song's tags.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Applied {
    /// Written, or already so.
    Done,
    /// Kept by the phone until the user allows it, or the song is no longer playing.
    Waiting,
}
