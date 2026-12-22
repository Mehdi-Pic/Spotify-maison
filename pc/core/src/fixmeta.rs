//! "Fix metadata": album, year, track number and front cover from MusicBrainz and the Cover Art
//! Archive. Title and artist tags are never written and files are never renamed: a song's key
//! (artist|title|seconds) and its file name stay the same, so likes, stats, app playlists and
//! the phone's matching are unaffected. Every write is checked against that rule before the file
//! is replaced, and the old tags go to an undo store first.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lofty::config::WriteOptions;
use lofty::file::TaggedFile;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, Tag};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::text::{bare_title, base_title, normalize, split_artists};

/// Sent to MusicBrainz and the Cover Art Archive: the app and its public project page (MusicBrainz
/// turns away requests without a contact), nothing about who uses it.
pub const USER_AGENT: &str = concat!("MediaDropMusic/0.1 ( ", contact!(), " )");
/// The contact MusicBrainz asks for, in one place (the project's public page; no personal data).
macro_rules! contact {
    () => {
        "https://github.com/Mehdi-Pic/Spotify-maison"
    };
}
use contact;
/// A match must be this close in length.
pub const MAX_LENGTH_GAP_MS: i64 = 3_000;
/// MusicBrainz allows one request per second.
const MB_GAP: Duration = Duration::from_millis(1_100);

/// Where the lookups go (the self-test points these at a local stand-in).
pub static MB_BASE: Mutex<Option<String>> = Mutex::new(None);
pub static CAA_BASE: Mutex<Option<String>> = Mutex::new(None);
static LAST_MB: Mutex<Option<Instant>> = Mutex::new(None);

fn mb_base() -> String {
    MB_BASE.lock().unwrap().clone().unwrap_or_else(|| "https://musicbrainz.org".into())
}
fn caa_base() -> String {
    CAA_BASE.lock().unwrap().clone().unwrap_or_else(|| "https://coverartarchive.org".into())
}

/// What the fix may change in a file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    pub album: String,
    pub year: Option<u16>,
    pub track_no: Option<u32>,
    /// The picture the app shows (front cover, else the first one).
    pub cover: Option<Vec<u8>>,
}

/// A release found for a song.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub album: String,
    pub year: Option<u16>,
    pub track_no: Option<u32>,
    pub release: String,
    pub group: String,
}

// ---- Reading ---------------------------------------------------------------------------------

fn read(path: &Path) -> Result<TaggedFile, String> {
    lofty::read_from_path(path).map_err(|e| format!("cannot read the tags: {e}"))
}

/// The album, year, track number and cover of `path`, as the app reads them.
pub fn read_info(path: &Path) -> Result<Info, String> {
    let file = read(path)?;
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { return Ok(Info::default()) };
    let pics = tag.pictures();
    let pic = pics.iter().find(|p| p.pic_type() == PictureType::CoverFront).or_else(|| pics.first());
    Ok(Info {
        album: tag.album().map(|a| a.trim().to_string()).unwrap_or_default(),
        year: tag.date().map(|d| d.year).filter(|y| *y > 0),
        track_no: tag.track(),
        cover: pic.map(|p| p.data().to_vec()),
    })
}

// ---- Matching --------------------------------------------------------------------------------

fn same_title(a: &str, b: &str) -> bool {
    let (a, b) = (base_title(a), base_title(b));
    !a.is_empty() && a == b
}

/// The file's first artist is one of the credited artists (or the whole credit reads the same).
fn same_artist(file_artist: &str, credit: &Value) -> bool {
    let names: Vec<String> = credit
        .as_array()
        .map(|a| a.iter().filter_map(|c| c["name"].as_str().or(c["artist"]["name"].as_str())).map(normalize).collect())
        .unwrap_or_default();
    let joined: String = credit
        .as_array()
        .map(|a| a.iter().map(|c| format!("{}{}", c["name"].as_str().unwrap_or(""), c["joinphrase"].as_str().unwrap_or(""))).collect())
        .unwrap_or_default();
    let Some(first) = split_artists(file_artist).first().map(|a| normalize(a)) else { return false };
    !first.is_empty() && (names.contains(&first) || normalize(&joined) == normalize(file_artist))
}

/// Release groups that are not the song's own record.
const NOT_ORIGINAL: [&str; 9] = ["Compilation", "Live", "DJ-mix", "Mixtape/Street", "Remix", "Demo", "Interview", "Audiobook", "Spokenword"];

/// Words that make another recording of a song; the file's title must have them too.
const OTHER_VERSION: [&str; 9] = ["instrumental", "karaoke", "acappella", "cappella", "sped", "slowed", "live", "remix", "dub"];

fn other_version(file_title: &str, found: &str) -> bool {
    let (file, found) = (normalize(file_title), normalize(found));
    OTHER_VERSION.iter().any(|w| found.split(' ').any(|x| x == *w) && !file.split(' ').any(|x| x == *w))
}

/// One of the song's artists is credited.
fn credits_any(file_artist: &str, credit: &Value) -> bool {
    split_artists(file_artist).iter().any(|a| same_artist(a, credit))
}

fn year_of(date: &str) -> Option<u16> {
    date.get(..4).and_then(|y| y.parse().ok()).filter(|y| *y > 1000)
}

/// The best release among MusicBrainz's answer to a recording search, or None when nothing is a
/// sure match: same title and first artist (normalised), length within [`MAX_LENGTH_GAP_MS`],
/// an official album (else EP, else single) that is not a compilation, live or remix record;
/// the earliest such release wins, and the year is the earliest of its release group.
pub fn choose(title: &str, artist: &str, duration_ms: i64, answer: &Value) -> Option<Found> {
    struct Cand {
        rank: u8,
        date: String,
        found: Found,
    }
    let mut cands: Vec<Cand> = Vec::new();
    let mut group_years: std::collections::HashMap<String, u16> = std::collections::HashMap::new();
    for rec in answer["recordings"].as_array().into_iter().flatten() {
        let Some(len) = rec["length"].as_i64() else { continue };
        if (len - duration_ms).abs() > MAX_LENGTH_GAP_MS
            || !same_title(rec["title"].as_str().unwrap_or(""), title)
            || !same_artist(artist, &rec["artist-credit"])
            || other_version(title, rec["title"].as_str().unwrap_or(""))
            || other_version(title, rec["disambiguation"].as_str().unwrap_or(""))
        {
            continue;
        }
        for rel in rec["releases"].as_array().into_iter().flatten() {
            let group = &rel["release-group"];
            let secondary: Vec<&str> = group["secondary-types"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).collect();
            if secondary.iter().any(|t| NOT_ORIGINAL.contains(t)) {
                continue;
            }
            let rank = match group["primary-type"].as_str() {
                Some("Album") => 0,
                Some("EP") => 1,
                Some("Single") => 2,
                _ => continue,
            };
            if rel["status"].as_str().is_some_and(|s| s != "Official") {
                continue;
            }
            let (Some(id), Some(album)) = (rel["id"].as_str(), rel["title"].as_str()) else { continue };
            if other_version(title, album) && !same_title(album, title) {
                continue;
            }
            let gid = group["id"].as_str().unwrap_or("").to_string();
            let date = rel["date"].as_str().unwrap_or("").to_string();
            // Someone else's record (a film's soundtrack, a set of hits) is the song's own only
            // when the song came out on it.
            let own = rel["artist-credit"].is_null() || credits_any(artist, &rel["artist-credit"]);
            if !own && (year_of(&date).is_none() || year_of(&date) != year_of(rec["first-release-date"].as_str().unwrap_or(""))) {
                continue;
            }
            if let Some(y) = year_of(&date) {
                let e = group_years.entry(gid.clone()).or_insert(y);
                *e = (*e).min(y);
            }
            let track_no = rel["media"]
                .as_array()
                .and_then(|m| m.first())
                .and_then(|m| m["track"].as_array().and_then(|t| t.first()).and_then(|t| t["number"].as_str()).and_then(|n| n.parse().ok()));
            cands.push(Cand {
                // The artist's own records first, whatever their kind.
                rank: if own { rank } else { rank + 3 },
                date: if date.is_empty() { "9999".into() } else { date },
                found: Found { album: album.trim().to_string(), year: None, track_no, release: id.into(), group: gid },
            });
        }
    }
    cands.sort_by(|a, b| (a.rank, &a.date).cmp(&(b.rank, &b.date)));
    let mut best = cands.first()?.found.clone();
    // The number most releases of the album give: an LP numbers its tracks "A3" or by side, a
    // deluxe edition may put the song elsewhere too.
    let mut votes: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
    for n in cands.iter().filter(|c| c.found.group == best.group).filter_map(|c| c.found.track_no) {
        *votes.entry(n).or_default() += 1;
    }
    let most = votes.values().max().copied().unwrap_or(0);
    if best.track_no.is_none_or(|n| votes[&n] < most) {
        best.track_no = votes.iter().find(|(_, v)| **v == most).map(|(n, _)| *n);
    }
    best.year = group_years.get(&best.group).copied();
    Some(best)
}

// ---- Network ---------------------------------------------------------------------------------

fn wait_turn() {
    let mut last = LAST_MB.lock().unwrap();
    if let Some(t) = *last {
        let since = t.elapsed();
        if since < MB_GAP {
            std::thread::sleep(MB_GAP - since);
        }
    }
    *last = Some(Instant::now());
}

fn quoted(s: &str) -> String {
    // Lucene phrase: drop what would end it or escape it.
    format!("\"{}\"", s.replace(['"', '\\'], " ").trim())
}

/// A song to look up.
#[derive(Debug, Clone)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
}

/// Songs asked about in one request. MusicBrainz is often overloaded and then turns away most
/// requests, whoever asks: the fewer, the better for everyone.
pub const BATCH: usize = 10;
/// The most recordings MusicBrainz gives at once.
const LIMIT: usize = 100;
/// "Busy" answers in a row before giving up (about two and a half minutes).
const MAX_BUSY: u32 = 40;
/// Failed connections in a row before giving up.
const MAX_DOWN: u32 = 5;

/// How long to wait after the `n`th refusal in a row. MusicBrainz says "Retry-After: 1".
fn pause(n: u32) -> Duration {
    Duration::from_millis((1_000 + 500 * n as u64).min(4_000))
}

/// What to ask about one song, or None when it cannot be searched. The length is part of the
/// question: a hit has hundreds of recordings, and only the ones this long can match.
fn clause(s: &Song) -> Option<String> {
    let first = split_artists(&s.artist).into_iter().next().unwrap_or_default();
    // As written: MusicBrainz reads "can't" as one word, and would not find "can t".
    let title = bare_title(&s.title);
    if base_title(&title).is_empty() || first.trim().is_empty() || first == "Unknown artist" {
        return None;
    }
    let (from, to) = ((s.duration_ms - MAX_LENGTH_GAP_MS).max(0), s.duration_ms + MAX_LENGTH_GAP_MS);
    Some(format!("(recording:{} AND artist:{} AND dur:[{from} TO {to}])", quoted(&title), quoted(&first)))
}

/// Asks MusicBrainz about a few songs (one request per [`BATCH`], at most one per second over the
/// whole app). When it is overloaded, asks again until it answers; `waiting` gets the number of
/// refusals so far. An answer per song, or an error once it gave up (or `stop` said so).
pub fn lookup_many(songs: &[Song], stop: &dyn Fn() -> bool, waiting: &dyn Fn(u32)) -> Result<Vec<Option<Found>>, String> {
    if songs.len() > BATCH {
        let mut all = Vec::new();
        for part in songs.chunks(BATCH) {
            all.extend(lookup_many(part, stop, waiting)?);
        }
        return Ok(all);
    }
    let clauses: Vec<String> = songs.iter().filter_map(clause).collect();
    if clauses.is_empty() {
        return Ok(vec![None; songs.len()]);
    }
    let answer = search(&clauses.join(" OR "), stop, waiting)?;
    let got = answer["recordings"].as_array().map_or(0, Vec::len);
    // Too many answers for one request: some songs may be missing from it.
    if songs.len() > 1 && answer["count"].as_u64().unwrap_or(0) > got as u64 {
        let (a, b) = songs.split_at(songs.len() / 2);
        let mut all = lookup_many(a, stop, waiting)?;
        all.extend(lookup_many(b, stop, waiting)?);
        return Ok(all);
    }
    Ok(songs.iter().map(|s| choose(&s.title, &s.artist, s.duration_ms, &answer)).collect())
}

fn search(query: &str, stop: &dyn Fn() -> bool, waiting: &dyn Fn(u32)) -> Result<Value, String> {
    let url = format!("{}/ws/2/recording/?fmt=json&limit={LIMIT}&query={}", mb_base(), crate::net::enc(query));
    let (mut busy, mut down) = (0, 0);
    loop {
        if stop() {
            return Err("stopped".into());
        }
        wait_turn();
        match crate::net::get(&url, &[("User-Agent", USER_AGENT), ("Accept", "application/json")]) {
            Ok((200, body)) => {
                waiting(0);
                return serde_json::from_str(&body).map_err(|_| "MusicBrainz gave an unreadable answer".to_string());
            }
            Ok((429 | 500..=599, _)) => {
                (busy, down) = (busy + 1, 0);
                if busy >= MAX_BUSY {
                    return Err("MusicBrainz is overloaded right now: try again later".into());
                }
            }
            Ok((status, _)) => return Err(format!("MusicBrainz answered {status}")),
            Err(e) => {
                (busy, down) = (busy + 1, down + 1);
                if down >= MAX_DOWN {
                    return Err(format!("MusicBrainz cannot be reached: {e}"));
                }
            }
        }
        waiting(busy);
        let until = Instant::now() + pause(busy);
        while Instant::now() < until && !stop() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The front cover of the release (else of its release group), as JPEG or PNG bytes.
pub fn cover(found: &Found) -> Option<Vec<u8>> {
    let base = caa_base();
    let mut urls = vec![format!("{base}/release/{}/front-500", found.release)];
    if !found.group.is_empty() {
        urls.push(format!("{base}/release-group/{}/front-500", found.group));
    }
    for url in urls {
        let mut got = crate::net::get_bytes(&url, USER_AGENT);
        // Once more, unless it says there is no cover.
        if got.as_ref().is_err_and(|e| !e.ends_with("404")) {
            std::thread::sleep(Duration::from_secs(1));
            got = crate::net::get_bytes(&url, USER_AGENT);
        }
        if let Ok(bytes) = got
            && matches!(image::guess_format(&bytes), Ok(image::ImageFormat::Jpeg | image::ImageFormat::Png))
        {
            return Some(bytes);
        }
    }
    None
}

// ---- Writing ---------------------------------------------------------------------------------

/// A change to write; None leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct Edit {
    pub album: Option<Option<String>>,
    pub date: Option<Option<String>>,
    pub track_no: Option<Option<u32>>,
    /// Replaces the front cover pictures (an empty list removes them).
    pub fronts: Option<Vec<(String, Vec<u8>)>>,
}

impl Edit {
    /// From the found values, for the fields the user kept.
    pub fn from_found(album: Option<&str>, year: Option<u16>, track_no: Option<u32>, cover: Option<&[u8]>) -> Edit {
        Edit {
            album: album.map(|a| Some(a.to_string())),
            date: year.map(|y| Some(y.to_string())),
            track_no: track_no.map(Some),
            fronts: cover.map(|c| vec![(mime_of(c).to_string(), c.to_vec())]),
        }
    }
}

fn mime_of(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" } else { "image/jpeg" }
}

/// What a file had before a fix, to put it back.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Saved {
    pub path: String,
    pub album: Option<String>,
    pub date: Option<String>,
    pub track_no: Option<u32>,
    /// Front cover pictures: (MIME type, file name in the batch folder).
    pub fronts: Vec<(String, String)>,
    pub modified_ms: i64,
}

fn modified(path: &Path) -> Result<std::time::SystemTime, String> {
    std::fs::metadata(path).and_then(|m| m.modified()).map_err(|e| e.to_string())
}

/// The tag the scanner reads, created when the file has none. A new tag over an older one (an
/// ID3v1 tag only, say) copies its title and artist, which keeps the values the same.
fn tag_for_writing(file: &mut TaggedFile) -> &mut Tag {
    if file.primary_tag().is_none() {
        let mut tag = Tag::new(file.primary_tag_type());
        if let Some(old) = file.first_tag() {
            if let Some(t) = old.title() {
                tag.set_title(t.to_string());
            }
            if let Some(a) = old.artist() {
                tag.set_artist(a.to_string());
            }
            if let Some(a) = old.get_string(ItemKey::AlbumArtist) {
                tag.insert_text(ItemKey::AlbumArtist, a.to_string());
            }
        }
        file.insert_tag(tag);
    }
    file.primary_tag_mut().expect("just inserted")
}

/// Writes `edit` into `path`: on a copy next to it (hidden from the scanner), checked to keep
/// the song's key, given the original modification time ("date added" and folder order stay),
/// then moved over the original. The original is untouched on any error.
pub fn write(path: &Path, edit: &Edit) -> Result<(), String> {
    let key_before = crate::scanner::identity(path).ok_or("cannot read the file")?;
    let mtime = modified(path)?;
    let name = path.file_name().ok_or("no file name")?.to_string_lossy();
    let tmp = path.with_file_name(format!(".fixing-{name}"));
    std::fs::copy(path, &tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        let mut file = read(&tmp)?;
        let tag = tag_for_writing(&mut file);
        match &edit.album {
            Some(Some(a)) => tag.set_album(a.clone()),
            Some(None) => tag.remove_album(),
            None => {}
        }
        match &edit.date {
            Some(Some(d)) => {
                tag.remove_key(ItemKey::Year);
                tag.insert_text(ItemKey::RecordingDate, d.clone());
            }
            Some(None) => tag.remove_date(),
            None => {}
        }
        match edit.track_no {
            Some(Some(n)) => tag.set_track(n),
            Some(None) => tag.remove_track(),
            None => {}
        }
        if let Some(fronts) = &edit.fronts {
            tag.remove_picture_type(PictureType::CoverFront);
            for (mime, data) in fronts {
                tag.push_picture(Picture::unchecked(data.clone()).pic_type(PictureType::CoverFront).mime_type(MimeType::from_str(mime)).build());
            }
        }
        file.save_to_path(&tmp, WriteOptions::default().use_id3v23(true)).map_err(|e| format!("cannot write the tags: {e}"))?;
        let key_after = crate::scanner::identity_as(&tmp, path).ok_or("the written file cannot be read")?;
        if key_after != key_before {
            return Err(format!("left alone: the song would change identity ({key_before} → {key_after})"));
        }
        std::fs::File::options().write(true).open(&tmp).and_then(|f| f.set_modified(mtime)).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace the file: {e}"))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

// ---- Undo ------------------------------------------------------------------------------------

/// The undo store: one folder per fix, the newest last.
pub fn undo_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("fix-undo")
}

fn batches(data_dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(undo_dir(data_dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("files.json").exists() && p.extension().is_none())
        .collect();
    v.sort();
    v
}

/// How many files the last fix changed (0: nothing to undo).
pub fn last_fix_size(data_dir: &Path) -> usize {
    batches(data_dir)
        .last()
        .and_then(|b| std::fs::read(b.join("files.json")).ok())
        .and_then(|b| serde_json::from_slice::<Vec<Saved>>(&b).ok())
        .map(|v| v.len())
        .unwrap_or(0)
}

/// A fix in progress: saves each file's old tags before it is written.
pub struct Batch {
    dir: PathBuf,
    saved: Vec<Saved>,
}

impl Batch {
    pub fn start(data_dir: &Path) -> Result<Batch, String> {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        let dir = undo_dir(data_dir).join(stamp);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Batch { dir, saved: Vec::new() })
    }

    /// Saves the old tags of `path`, then writes `edit` into it.
    pub fn apply(&mut self, path: &Path, edit: &Edit) -> Result<(), String> {
        let file = read(path)?;
        let tag = file.primary_tag().or_else(|| file.first_tag());
        let n = self.saved.len();
        let mut fronts = Vec::new();
        for (i, p) in tag.map(|t| t.pictures()).unwrap_or_default().iter().filter(|p| p.pic_type() == PictureType::CoverFront).enumerate() {
            let f = format!("{n}-{i}.img");
            std::fs::write(self.dir.join(&f), p.data()).map_err(|e| e.to_string())?;
            fronts.push((p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| mime_of(p.data()).into()), f));
        }
        let saved = Saved {
            path: path.to_string_lossy().into_owned(),
            album: tag.and_then(|t| t.album()).map(|a| a.to_string()),
            date: tag.and_then(|t| t.get_string(ItemKey::RecordingDate).or_else(|| t.get_string(ItemKey::Year))).map(str::to_string),
            track_no: tag.and_then(|t| t.track()),
            fronts,
            modified_ms: modified(path)?.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0),
        };
        self.saved.push(saved);
        // Saved before writing: a crash leaves an undo entry for a file maybe not changed, which
        // undo writes back harmlessly.
        self.save()?;
        let r = write(path, edit);
        if r.is_err() {
            self.saved.pop();
            self.save()?;
        }
        r
    }

    fn save(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.saved).map_err(|e| e.to_string())?;
        crate::storage::write_atomic(&self.dir.join("files.json"), &json).map_err(|e| e.to_string())
    }

    /// Ends the fix; an empty one leaves nothing to undo.
    pub fn finish(self) -> usize {
        if self.saved.is_empty() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
        self.saved.len()
    }
}

/// Puts back the tags of the last fix and removes it from the store. Returns the files restored
/// and the errors (a file moved or deleted since is skipped).
pub fn undo_last(data_dir: &Path) -> Result<(usize, Vec<String>), String> {
    let Some(dir) = batches(data_dir).pop() else { return Err("nothing to undo".into()) };
    let saved: Vec<Saved> = serde_json::from_slice(&std::fs::read(dir.join("files.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let (mut done, mut errors) = (0, Vec::new());
    for s in &saved {
        let path = Path::new(&s.path);
        let mut fronts = Vec::new();
        for (mime, f) in &s.fronts {
            match std::fs::read(dir.join(f)) {
                Ok(b) => fronts.push((mime.clone(), b)),
                Err(e) => errors.push(format!("{}: {e}", s.path)),
            }
        }
        let edit = Edit { album: Some(s.album.clone()), date: Some(s.date.clone()), track_no: Some(s.track_no), fronts: Some(fronts) };
        match path.exists().then(|| write(path, &edit)) {
            Some(Ok(())) => done += 1,
            Some(Err(e)) => errors.push(format!("{}: {e}", s.path)),
            None => errors.push(format!("{}: no longer there", s.path)),
        }
    }
    if errors.is_empty() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    } else {
        // Keep it for another try, but not as the "last fix" twice: mark it done.
        let _ = std::fs::rename(&dir, dir.with_extension("undone"));
    }
    Ok((done, errors))
}

#[cfg(test)]
mod tests;
