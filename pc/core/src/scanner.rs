//! Walks the music folder and turns it into playlists with metadata
//! (port of `data/LibraryScanner.kt` and the cache of `data/LibraryRepository.kt`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use lofty::prelude::*;
use lofty::picture::PictureType;
use serde_json::{json, Value};

use crate::covers::CoverStore;
use crate::model::{Library, Playlist, ScanProblem, Track, UNSORTED_SUFFIX};

pub const AUDIO_EXT: [&str; 7] = ["mp3", "m4a", "aac", "ogg", "opus", "flac", "wav"];

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    size: i64,
    modified: i64,
}

#[derive(Debug)]
pub struct ScanResult {
    pub library: Library,
    pub problem: ScanProblem,
    /// Files whose tags could not be read (left out, like on Android).
    pub skipped: Vec<String>,
}

fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) => name[i + 1..].to_lowercase(),
        None => String::new(),
    }
}

pub fn is_audio(name: &str) -> bool {
    AUDIO_EXT.contains(&ext_of(name).as_str())
}

pub fn is_playlist_file(name: &str) -> bool {
    matches!(ext_of(name).as_str(), "m3u8" | "m3u")
}

/// "Artist - Title" -> (Some(Artist), Title); otherwise (None, name).
pub fn parse_file_name(name: &str) -> (Option<String>, String) {
    match name.find(" - ") {
        Some(idx) if idx > 0 => (Some(name[..idx].trim().to_string()), name[idx + 3..].trim().to_string()),
        _ => (None, name.to_string()),
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn modified_ms(m: &fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

struct Listing {
    audio: HashMap<String, Vec<Entry>>,
    playlist_files: HashMap<String, PathBuf>,
}

fn list_files(root: &Path) -> Option<Listing> {
    let top = fs::read_dir(root).ok()?;
    let mut listing = Listing { audio: HashMap::new(), playlist_files: HashMap::new() };
    fn visit(listing: &mut Listing, children: fs::ReadDir, folder: &str, depth: u32) {
        for c in children.flatten() {
            let name = c.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(ft) = c.file_type() else { continue };
            let path = c.path();
            if ft.is_dir() {
                if depth < 4 {
                    if let Ok(sub) = fs::read_dir(&path) {
                        let f = if folder.is_empty() { name.clone() } else { folder.to_string() };
                        visit(listing, sub, &f, depth + 1);
                    }
                }
            } else if is_audio(&name) {
                let Ok(m) = c.metadata() else { continue };
                listing.audio.entry(folder.to_string()).or_default().push(Entry {
                    path,
                    size: m.len() as i64,
                    modified: modified_ms(&m),
                });
            } else if is_playlist_file(&name) && depth <= 1 {
                let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                // Prefer a playlist file named like its folder.
                if !listing.playlist_files.contains_key(folder) || stem == folder {
                    listing.playlist_files.insert(folder.to_string(), path);
                }
            }
        }
    }
    visit(&mut listing, top, "", 0);
    Some(listing)
}

/// Scans `root`. Tracks of `cache` whose file did not change are reused as they are.
pub fn scan(
    root_path: &str,
    cache: &HashMap<String, Track>,
    covers: &CoverStore,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> ScanResult {
    let root = PathBuf::from(root_path);
    let listing = list_files(&root).filter(|l| !l.audio.is_empty());
    let Some(listing) = listing else {
        let problem = if !root.exists() {
            ScanProblem::FolderMissing
        } else if fs::read_dir(&root).is_err() {
            ScanProblem::FolderUnreadable
        } else {
            ScanProblem::None
        };
        return ScanResult { library: Library::new(root_path, HashMap::new(), Vec::new()), problem, skipped: Vec::new() };
    };

    let entries: Vec<&Entry> = listing.audio.values().flatten().collect();
    let (tracks, skipped) = read_metadata(&entries, cache, covers, progress);

    let mut folders: Vec<&String> = listing.audio.keys().collect();
    folders.sort_by_key(|f| (f.is_empty(), f.to_lowercase()));
    let playlists = folders
        .into_iter()
        .filter_map(|folder| {
            let files: Vec<&Entry> =
                listing.audio[folder].iter().filter(|e| tracks.contains_key(&path_str(&e.path))).collect();
            if files.is_empty() {
                return None;
            }
            let dir = if folder.is_empty() { root.clone() } else { root.join(folder) };
            let ordered = order(&dir, &files, listing.playlist_files.get(folder));
            Some(Playlist {
                id: if folder.is_empty() { format!("{root_path}{UNSORTED_SUFFIX}") } else { path_str(&root.join(folder)) },
                name: if folder.is_empty() { "Unsorted".into() } else { folder.clone() },
                track_paths: ordered,
            })
        })
        .collect();
    ScanResult { library: Library::new(root_path, tracks, playlists), problem: ScanProblem::None, skipped }
}

fn read_metadata(
    entries: &[&Entry],
    cache: &HashMap<String, Track>,
    covers: &CoverStore,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> (HashMap<String, Track>, Vec<String>) {
    let out = Mutex::new(HashMap::with_capacity(entries.len()));
    let skipped = Mutex::new(Vec::new());
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(e) = entries.get(i) else { break };
                let path = path_str(&e.path);
                let reused = cache.get(&path).filter(|c| {
                    c.size == e.size
                        && c.modified == e.modified
                        && c.cover_key.as_ref().is_none_or(|k| covers.file(k).exists())
                });
                let t = match reused {
                    Some(c) => Some(c.clone()),
                    None => extract(e, covers),
                };
                match t {
                    Some(t) => {
                        out.lock().unwrap().insert(path, t);
                    }
                    None => skipped.lock().unwrap().push(path),
                }
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d % 25 == 0 || d == entries.len() {
                    progress(d, entries.len());
                }
            });
        }
    });
    (out.into_inner().unwrap(), skipped.into_inner().unwrap())
}

fn clean(s: Option<std::borrow::Cow<'_, str>>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// The song's identity as the scanner sees it ([`Track::key`]): title and artist from the tags,
/// else from the file name, and the length. None when the file cannot be read.
pub fn identity(path: &Path) -> Option<String> {
    identity_as(path, path)
}

/// [`identity`] of the file `read`, as if it were named like `named` (a copy being written).
pub fn identity_as(read: &Path, named: &Path) -> Option<String> {
    let file = lofty::read_from_path(read).ok()?;
    let (title, artist) = names(&file, named);
    Some(crate::text::track_key(&artist, &title, file.properties().duration().as_millis() as i64))
}

/// The song's length as the scanner sees it.
pub fn length_ms(path: &Path) -> Option<i64> {
    lofty::read_from_path(path).ok().map(|f| f.properties().duration().as_millis() as i64)
}

/// Title and artist: from the tag the scanner reads, else from "Artist - Title" in the file name.
fn names(file: &lofty::file::TaggedFile, path: &Path) -> (String, String) {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (fallback_artist, fallback_title) = parse_file_name(&stem);
    let (mut title, mut artist) = (None, None);
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        title = clean(tag.title());
        artist = clean(tag.artist()).or_else(|| {
            tag.get_string(ItemKey::AlbumArtist).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        });
    }
    (title.unwrap_or(fallback_title), artist.or(fallback_artist).unwrap_or_else(|| "Unknown artist".into()))
}

fn extract(e: &Entry, covers: &CoverStore) -> Option<Track> {
    let file = lofty::read_from_path(&e.path).ok()?;
    let (title, artist) = names(&file, &e.path);
    let tag = file.primary_tag().or_else(|| file.first_tag());
    let (mut album, mut cover) = (None, None);
    if let Some(tag) = tag {
        album = clean(tag.album());
        let pics = tag.pictures();
        let pic = pics.iter().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| pics.first());
        cover = pic.and_then(|p| covers.save(p.data()));
    }
    if cover.is_none() {
        // A picture kept in another tag of the file (e.g. ID3v2 next to APE).
        for t in file.tags() {
            if let Some(p) = t.pictures().first() {
                cover = covers.save(p.data());
                if cover.is_some() {
                    break;
                }
            }
        }
    }
    let duration = file.properties().duration().as_millis() as i64;
    Some(Track::new(
        path_str(&e.path),
        title,
        artist,
        album.unwrap_or_default(),
        duration,
        cover,
        e.size,
        e.modified,
    ))
}

/// Path of `p` relative to `dir` with '/' separators, or the whole path.
fn relative(dir: &Path, p: &Path) -> String {
    let rel = p.strip_prefix(dir).unwrap_or(p);
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Playlist file order first, then the rest by modification time (oldest first).
fn order(folder: &Path, files: &[&Entry], playlist_file: Option<&PathBuf>) -> Vec<String> {
    let mut by_key: HashMap<String, &Entry> = HashMap::new();
    for e in files {
        by_key.insert(relative(folder, &e.path).to_lowercase(), e);
    }
    for e in files {
        let name = e.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        by_key.entry(name).or_insert(e);
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    if let Some(pf) = playlist_file {
        for line in read_playlist(pf) {
            let norm = line.replace('\\', "/");
            let last = norm.rsplit('/').next().unwrap_or(&norm).to_lowercase();
            let hit = by_key.get(&norm.to_lowercase()).or_else(|| by_key.get(&last));
            if let Some(hit) = hit {
                let p = path_str(&hit.path);
                if seen.insert(p.clone()) {
                    result.push(p);
                }
            }
        }
    }
    let mut rest: Vec<&&Entry> = files.iter().collect();
    rest.sort_by_key(|e| (e.modified, path_str(&e.path).to_lowercase()));
    for e in rest {
        let p = path_str(&e.path);
        if seen.insert(p.clone()) {
            result.push(p);
        }
    }
    result
}

fn read_playlist(file: &Path) -> Vec<String> {
    match fs::read(file) {
        Ok(bytes) => String::from_utf8_lossy(&bytes)
            .lines()
            .map(|l| l.trim().trim_start_matches('\u{feff}').to_string())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect(),
        Err(_) => Vec::new(),
    }
}

// ---- Cache (same JSON as Android's library.json) ---------------------------------------------

pub fn encode_library(lib: &Library) -> Value {
    let mut tracks: Vec<&Track> = lib.tracks.values().collect();
    tracks.sort_by(|a, b| a.path.cmp(&b.path));
    json!({
        "root": lib.root,
        "tracks": tracks.iter().map(|t| json!({
            "p": t.path, "t": t.title, "a": t.artist, "al": t.album, "d": t.duration_ms,
            "c": t.cover_key.clone().unwrap_or_default(), "s": t.size, "m": t.modified,
        })).collect::<Vec<_>>(),
        "playlists": lib.playlists.iter().map(|p| json!({"id": p.id, "n": p.name, "t": p.track_paths})).collect::<Vec<_>>(),
    })
}

pub fn decode_library(v: &Value) -> Option<Library> {
    let mut tracks = HashMap::new();
    for t in v.get("tracks")?.as_array()? {
        let s = |k: &str| t.get(k).and_then(Value::as_str).map(str::to_string);
        let n = |k: &str| t.get(k).and_then(Value::as_i64);
        let track = Track::new(
            s("p")?,
            s("t")?,
            s("a")?,
            s("al").unwrap_or_default(),
            n("d")?,
            s("c").filter(|c| !c.is_empty()),
            n("s")?,
            n("m")?,
        );
        tracks.insert(track.path.clone(), track);
    }
    let mut playlists = Vec::new();
    for p in v.get("playlists")?.as_array()? {
        playlists.push(Playlist {
            id: p.get("id")?.as_str()?.to_string(),
            name: p.get("n")?.as_str()?.to_string(),
            track_paths: p.get("t")?.as_array()?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        });
    }
    Some(Library::new(v.get("root")?.as_str()?, tracks, playlists))
}

pub fn load_cache(file: &Path) -> Option<Library> {
    let text = fs::read_to_string(file).ok()?;
    decode_library(&serde_json::from_str(&text).ok()?)
}

pub fn write_cache(file: &Path, lib: &Library) -> std::io::Result<()> {
    crate::storage::write_atomic(file, encode_library(lib).to_string().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("md-scan-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn file_names() {
        assert_eq!((Some("Daft Punk".into()), "One More Time".into()), parse_file_name("Daft Punk - One More Time"));
        assert_eq!((None, "Solo".into()), parse_file_name("Solo"));
        assert_eq!((None, " - x".into()), parse_file_name(" - x"));
        assert!(is_audio("A.MP3") && is_audio("b.opus") && !is_audio("c.txt") && !is_audio("noext"));
        assert!(is_playlist_file("x.M3U8"));
    }

    #[test]
    fn missing_folder_is_reported() {
        let covers = crate::storage::TempDir::new("scan-covers0");
        let r = scan("Z:/definitely/not/here", &HashMap::new(), &CoverStore::new(covers.to_path_buf()), &|_, _| {});
        assert_eq!(ScanProblem::FolderMissing, r.problem);
    }

    #[test]
    fn playlist_file_order_then_mtime() {
        let root = tmp("order");
        let dir = root.join("Mix");
        fs::create_dir_all(dir.join("sub")).unwrap();
        let mk = |p: PathBuf, m: i64| Entry { path: p, size: 1, modified: m };
        let a = mk(dir.join("A - One.mp3"), 3);
        let b = mk(dir.join("sub").join("B - Two.mp3"), 1);
        let c = mk(dir.join("C - Three.mp3"), 2);
        let pl = dir.join("Mix.m3u8");
        fs::write(&pl, "\u{feff}#EXTM3U\nsub\\B - Two.mp3\n\n# comment\nmissing.mp3\nA - ONE.mp3\n").unwrap();
        let files = vec![&a, &b, &c];
        let got = order(&dir, &files, Some(&pl));
        assert_eq!(vec![path_str(&b.path), path_str(&a.path), path_str(&c.path)], got);
        let got = order(&dir, &files, None);
        assert_eq!(vec![path_str(&b.path), path_str(&c.path), path_str(&a.path)], got);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cache_round_trip() {
        let t = Track::new("C:\\m\\a.mp3", "T", "A", "Al", 1234, Some("abc".into()), 5, 6);
        let u = Track::new("C:\\m\\b.mp3", "U", "B", "", 99, None, 7, 8);
        let lib = Library::new(
            "C:\\m",
            [(t.path.clone(), t.clone()), (u.path.clone(), u.clone())].into(),
            vec![Playlist { id: "C:\\m#unsorted".into(), name: "Unsorted".into(), track_paths: vec![u.path.clone(), t.path.clone()] }],
        );
        let back = decode_library(&encode_library(&lib)).unwrap();
        assert_eq!(lib.tracks, back.tracks);
        assert_eq!(lib.playlists, back.playlists);
        assert_eq!(lib.root, back.root);
    }

    #[test]
    fn scans_folders_with_fallback_names() {
        let root = tmp("lib");
        fs::create_dir_all(root.join("Road")).unwrap();
        // Not real audio: tags can't be read, so the files are skipped like on Android.
        fs::write(root.join("Road").join("X - Y.mp3"), b"junk").unwrap();
        fs::write(root.join(".hidden.mp3"), b"junk").unwrap();
        let r = scan(&path_str(&root), &HashMap::new(), &CoverStore::new(root.join("covers")), &|_, _| {});
        assert_eq!(1, r.skipped.len());
        assert!(r.library.tracks.is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
