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
/// Keeps MusicBrainz's answers in this folder and reads them from it (the dry run: rules can
/// then be tried again without asking again).
pub static CACHE: Mutex<Option<PathBuf>> = Mutex::new(None);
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
    /// Why this may not be the song's own record; None when it surely is.
    pub doubt: Option<String>,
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
    let bare = |t: &str| {
        let t = base_title(t);
        t.strip_prefix("the ").map(str::to_string).unwrap_or(t)
    };
    let (a, b) = (bare(a), bare(b));
    !a.is_empty() && a == b
}

/// Normalised, without a leading "The": some files say "Black Eyed Peas".
fn artist_name(a: &str) -> String {
    let n = normalize(a);
    n.strip_prefix("the ").map(str::to_string).unwrap_or(n)
}

/// The file's first artist is one of the credited artists (or the whole credit reads the same).
/// A name with a comma ("Tyler, The Creator") is known by the start of the file's artists.
fn same_artist(file_artist: &str, credit: &Value) -> bool {
    let names: Vec<String> = credit
        .as_array()
        .map(|a| a.iter().filter_map(|c| c["name"].as_str().or(c["artist"]["name"].as_str())).map(artist_name).collect())
        .unwrap_or_default();
    let joined: String = credit
        .as_array()
        .map(|a| a.iter().map(|c| format!("{}{}", c["name"].as_str().unwrap_or(""), c["joinphrase"].as_str().unwrap_or(""))).collect())
        .unwrap_or_default();
    let Some(first) = split_artists(file_artist).first().map(|a| artist_name(a)) else { return false };
    let whole = artist_name(file_artist);
    let starts = |n: &String| n.len() > first.len() && whole.strip_prefix(n.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    !first.is_empty() && (names.iter().any(|n| *n == first || starts(n)) || artist_name(&joined) == whole)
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

/// A record of several artists, one of them not on the song.
fn shared(file_artist: &str, credit: &Value) -> bool {
    let whole = format!(" {} ", normalize(file_artist));
    let on_song = |c: &Value| c["name"].as_str().is_none_or(|n| whole.contains(&format!(" {} ", artist_name(n))));
    credit.as_array().is_some_and(|a| a.len() > 1 && !a.iter().all(on_song))
}

fn year_of(date: &str) -> Option<u16> {
    date.get(..4).and_then(|y| y.parse().ok()).filter(|y| *y > 1000)
}

/// A song this much later (years) than its first release is on a reissue or a later record.
const LATE_YEARS: u16 = 1;

/// A release group (an album in all its editions) holding the song.
struct Group {
    id: String,
    /// Title, id and date of its earliest edition; a date without its day or month comes last in
    /// its year ("2021-99-99").
    album: String,
    release: String,
    date: String,
    /// 0 album, 1 EP, 2 single, 3 soundtrack.
    kind: u8,
    /// 0: the song's artist; 1: another artist of the song; 2: someone else.
    credit: u8,
    by: String,
    official: bool,
    /// (title, id, date) of the editions seen.
    editions: Vec<(String, String, String)>,
    /// (release date, disc, track on the disc).
    tracks: Vec<(String, u64, u32)>,
}

fn names(credit: &Value) -> String {
    credit.as_array().map(|a| a.iter().filter_map(|c| c["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// The same song, whatever its length, and not another version of it.
fn same_song(title: &str, artist: &str, rec: &Value, medley: bool) -> bool {
    let mut name = rec["title"].as_str().unwrap_or("");
    // An album may run it into the next piece: "Enjoy the Silence / Interlude #2".
    if medley && !title.contains(" / ") {
        name = name.split(" / ").next().unwrap_or(name);
    }
    same_title(name, title)
        && same_artist(artist, &rec["artist-credit"])
        && !other_version(title, name)
        && !other_version(title, rec["disambiguation"].as_str().unwrap_or(""))
}

/// The records of `answer` that hold the song at this length, and the year it first came out.
fn groups(s: &Song, answer: &Value, details: &Value) -> (Vec<Group>, Option<u16>) {
    let recs = |v: &Value, medley: bool| v["recordings"].as_array().cloned().unwrap_or_default().into_iter().filter(|r| same_song(&s.title, &s.artist, r, medley)).collect::<Vec<Value>>();
    let (here, more) = (recs(answer, false), recs(details, true));
    let near = |r: &&Value| r["length"].as_i64().is_some_and(|l| (l - s.duration_ms).abs() <= MAX_LENGTH_GAP_MS);
    let first = here.iter().filter(near).chain(&more).filter_map(|r| year_of(r["first-release-date"].as_str().unwrap_or(""))).min();
    let mut all: Vec<Group> = Vec::new();
    // Only a recording of this length makes a record a candidate; its other editions (same album,
    // other lengths) then tell when it came out and where the song is on it.
    for (rec, new) in here.iter().filter(near).map(|r| (r, true)).chain(more.iter().map(|r| (r, false))) {
        for rel in rec["releases"].as_array().into_iter().flatten() {
            let g = &rel["release-group"];
            let (Some(gid), Some(id), Some(album)) = (g["id"].as_str(), rel["id"].as_str(), rel["title"].as_str()) else { continue };
            let secondary: Vec<&str> = g["secondary-types"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if secondary.iter().any(|t| NOT_ORIGINAL.contains(t))
                || rel["status"].as_str().is_some_and(|s| s != "Official")
                || (other_version(&s.title, album) && !same_title(album, &s.title))
            {
                continue;
            }
            let kind = match g["primary-type"].as_str() {
                _ if secondary.contains(&"Soundtrack") => 3,
                Some("Album") => 0,
                Some("EP") => 1,
                Some("Single") => 2,
                _ => continue,
            };
            let by = &rel["artist-credit"];
            let credit = if by.is_null() || (same_artist(&s.artist, by) && !shared(&s.artist, by)) { 0 } else if credits_any(&s.artist, by) { 1 } else { 2 };
            let date = rel["date"].as_str().filter(|d| year_of(d).is_some()).map_or("9999".to_string(), |d| format!("{d}{}", &"-99-99"[(d.len().min(10) - 4)..]));
            // Someone else's record (a film's soundtrack, a set of hits) counts only when the
            // song came out on it.
            if credit == 2 && (year_of(&date) != year_of(rec["first-release-date"].as_str().unwrap_or("")) || date == "9999") {
                continue;
            }
            let official = rel["status"].as_str().is_some();
            let at = match all.iter().position(|x| x.id == gid) {
                Some(i) => i,
                None if new => {
                    all.push(Group { id: gid.into(), album: album.trim().into(), release: id.into(), date: date.clone(), kind, credit, by: names(by), official, editions: Vec::new(), tracks: Vec::new() });
                    all.len() - 1
                }
                None => continue,
            };
            let x = &mut all[at];
            // The earliest edition names the album; one marked official before any other.
            if (official, std::cmp::Reverse(&date)) > (x.official, std::cmp::Reverse(&x.date)) {
                (x.album, x.release, x.official) = (album.trim().into(), id.into(), official);
                x.date = date.clone();
            }
            x.credit = x.credit.min(credit);
            if !x.editions.iter().any(|e| e.1 == id) {
                x.editions.push((album.trim().into(), id.into(), date.clone()));
            }
            if let Some(m) = rel["media"].as_array().and_then(|m| m.first())
                && let Some(n) = m["track-offset"].as_u64().map(|o| o as u32 + 1).or_else(|| m["track"][0]["number"].as_str().and_then(|n| n.parse().ok()))
            {
                x.tracks.push((date, m["position"].as_u64().unwrap_or(1), n));
            }
        }
    }
    // The name most editions have, not a "(special UK edition)" that happens to be the first.
    for g in &mut all {
        let uses = |t: &str| g.editions.iter().filter(|e| e.0 == t).count();
        if let Some(e) = g.editions.iter().max_by_key(|e| (uses(&e.0), std::cmp::Reverse(&e.2))) {
            (g.album, g.release) = (e.0.clone(), e.1.clone());
        }
    }
    let late = |g: &Group| first.is_some_and(|f| year_of(&g.date).is_some_and(|y| y < 9999 && y > f + LATE_YEARS));
    all.sort_by(|a, b| (!a.official, a.credit, late(a), a.kind, &a.date).cmp(&(!b.official, b.credit, late(b), b.kind, &b.date)));
    (all, first)
}

/// The song's track number on the original edition: what most first-disc editions of the earliest
/// year say. A second disc (an LP's, a reissue's bonus) counts only when there is nothing else.
fn original_track(tracks: &[(String, u64, u32)]) -> Option<u32> {
    let disc = tracks.iter().map(|t| t.1).min()?;
    let year = tracks.iter().filter(|t| t.1 == disc).map(|t| &t.0[..4]).min()?;
    let mut votes: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
    for t in tracks.iter().filter(|t| t.1 == disc && &t.0[..4] == year) {
        *votes.entry(t.2).or_default() += 1;
    }
    let most = *votes.values().max()?;
    votes.into_iter().find(|(_, v)| *v == most).map(|(n, _)| n)
}

/// The song's record from MusicBrainz's `answer`, or None when nothing matches: same title and
/// first artist (normalised), length within [`MAX_LENGTH_GAP_MS`], not a compilation, live or
/// remix record. The artist's own earliest album first (else EP, single, soundtrack). `details`
/// (see [`detail_clause`]) holds the other editions of the candidates, for the year and the track
/// number of the original one. What is not surely the song's own record says why in `doubt`.
pub fn choose(s: &Song, answer: &Value, details: &Value) -> Option<Found> {
    let (all, first) = groups(s, answer, details);
    let g = all.first()?;
    let year = year_of(&g.date).filter(|y| *y < 9999);
    let rival = all[1..].iter().find(|x| {
        let (a, b) = (normalize(&x.album), normalize(&g.album));
        g.kind == 0 && x.kind == 0 && x.official && x.credit == 0 && year.is_some() && year_of(&x.date) == year && !a.starts_with(&b) && !b.starts_with(&a)
    });
    let doubt = if !g.official {
        Some("not marked as an official release".to_string())
    } else if g.credit > 0 {
        Some(format!("a record by {}", if g.by.is_empty() { "someone else" } else { &g.by }))
    } else if g.kind == 3 {
        Some("a soundtrack".into())
    } else if let (Some(y), Some(f)) = (year, first)
        && y > f + LATE_YEARS
    {
        Some(format!("the song first came out in {f}"))
    } else if year.is_none() {
        Some("no release date".into())
    } else if g.kind == 2 && !normalize(&s.title).starts_with(&base_title(&g.album)) {
        Some("a single named after another song".into())
    } else if normalize(&s.title).split(' ').any(|w| w == "mix" || w == "remix") {
        Some("this file is a mix, the album may hold another version".into())
    } else {
        rival.map(|x| format!("also on “{}” the same year", x.album))
    };
    Some(Found { album: g.album.clone(), year, track_no: original_track(&g.tracks), release: g.release.clone(), group: g.id.clone(), doubt })
}

/// Sure enough to be written without asking: no doubt about the record, and no other album name
/// replaced.
pub fn sure(old_album: &str, found: &Found) -> bool {
    found.doubt.is_none() && (old_album.trim().is_empty() || normalize(old_album) == normalize(&found.album))
}

/// Asks for every edition of the song's likeliest records, whatever the song's length on them.
fn detail_clause(s: &Song, answer: &Value) -> Option<String> {
    let ids: Vec<String> = groups(s, answer, &Value::Null).0.into_iter().take(4).map(|g| g.id).collect();
    (!ids.is_empty()).then(|| format!("(recording:{} AND rgid:({}))", quoted(&bare_title(&s.title)), ids.join(" OR ")))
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
    clause_within(s, MAX_LENGTH_GAP_MS)
}

fn clause_within(s: &Song, gap: i64) -> Option<String> {
    let first = split_artists(&s.artist).into_iter().next().unwrap_or_default();
    // As written: MusicBrainz reads "can't" as one word, and would not find "can t".
    let title = bare_title(&s.title);
    if base_title(&title).is_empty() || first.trim().is_empty() || first == "Unknown artist" {
        return None;
    }
    let (from, to) = ((s.duration_ms - gap).max(0), s.duration_ms + gap);
    Some(format!("(recording:{} AND artist:{} AND dur:[{from} TO {to}])", quoted(&title), quoted(&first)))
}

/// Asks MusicBrainz about a few songs (two requests per [`BATCH`]: the songs, then the
/// editions of the records found; at most one per second over the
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
    let answer = search_all(&clauses, stop, waiting)?;
    let more: Vec<String> = songs.iter().filter_map(|s| detail_clause(s, &answer)).collect();
    let details = search_all(&more, stop, waiting)?;
    Ok(songs.iter().map(|s| choose(s, &answer, &details)).collect())
}

/// MusicBrainz's answers about one song whose length is only announced (a download going on).
pub struct Asked {
    pub answer: Value,
    pub details: Value,
    song: Song,
    more: Option<String>,
}

/// How far the real length may be from the announced one for [`Asked`] to still tell.
const ANNOUNCED_GAP_MS: i64 = 2_000;

/// Like [`lookup_many`] for one song, keeping the answers: [`settle`] then decides with the real
/// length, without asking again in most cases.
pub fn ask(s: &Song, stop: &dyn Fn() -> bool) -> Result<Asked, String> {
    let q: Vec<String> = clause_within(s, MAX_LENGTH_GAP_MS + ANNOUNCED_GAP_MS).into_iter().collect();
    let answer = search_all(&q, stop, &|_| {})?;
    let more = detail_clause(s, &answer);
    let details = search_all(more.as_slice(), stop, &|_| {})?;
    Ok(Asked { answer, details, song: s.clone(), more })
}

/// The song's record, now that its real length is known: what [`lookup_many`] would say of it.
pub fn settle(mut a: Asked, s: &Song, stop: &dyn Fn() -> bool) -> Result<Option<Found>, String> {
    let cut = a.answer["count"].as_u64().unwrap_or(0) > a.answer["recordings"].as_array().map_or(0, |r| r.len() as u64);
    if cut || (a.song.duration_ms - s.duration_ms).abs() > ANNOUNCED_GAP_MS {
        return Ok(lookup_many(std::slice::from_ref(s), stop, &|_| {})?.remove(0));
    }
    let more = detail_clause(s, &a.answer);
    if more != a.more {
        a.details = search_all(more.as_slice(), stop, &|_| {})?;
    }
    Ok(choose(s, &a.answer, &a.details))
}

/// One request for all the clauses, or halves of them when there are too many answers for one.
fn search_all(clauses: &[String], stop: &dyn Fn() -> bool, waiting: &dyn Fn(u32)) -> Result<Value, String> {
    if clauses.is_empty() {
        return Ok(Value::Null);
    }
    let mut answer = search(&clauses.join(" OR "), stop, waiting)?;
    let got = answer["recordings"].as_array().map_or(0, Vec::len);
    if clauses.len() > 1 && answer["count"].as_u64().unwrap_or(0) > got as u64 {
        let (a, b) = clauses.split_at(clauses.len() / 2);
        let mut all = Vec::new();
        for half in [a, b] {
            all.extend(search_all(half, stop, waiting)?["recordings"].as_array().cloned().unwrap_or_default());
        }
        answer = serde_json::json!({ "recordings": all });
    }
    Ok(answer)
}

fn search(query: &str, stop: &dyn Fn() -> bool, waiting: &dyn Fn(u32)) -> Result<Value, String> {
    let url = format!("{}/ws/2/recording/?fmt=json&limit={LIMIT}&query={}", mb_base(), crate::net::enc(query));
    let kept = CACHE.lock().unwrap().as_ref().map(|d| d.join(format!("{:016x}.json", {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        query.hash(&mut h);
        h.finish()
    })));
    if let Some(v) = kept.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()) {
        return Ok(v);
    }
    let (mut busy, mut down) = (0, 0);
    loop {
        if stop() {
            return Err("stopped".into());
        }
        wait_turn();
        match crate::net::get(&url, &[("User-Agent", USER_AGENT), ("Accept", "application/json")]) {
            Ok((200, body)) => {
                waiting(0);
                if let Some(f) = &kept {
                    let _ = std::fs::write(f, &body);
                }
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

/// What the tags say, as written (for the phone).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawTags {
    pub album: Option<String>,
    pub date: Option<String>,
    pub track_no: Option<u32>,
    /// The front cover: (MIME type, bytes).
    pub cover: Option<(String, Vec<u8>)>,
}

pub fn raw_tags(path: &Path) -> Result<RawTags, String> {
    let file = read(path)?;
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else { return Ok(RawTags::default()) };
    Ok(RawTags {
        album: tag.album().map(|a| a.to_string()),
        date: date_of(tag),
        track_no: tag.track(),
        cover: tag.pictures().iter().find(|p| p.pic_type() == PictureType::CoverFront).map(|p| (mime_of(p.data()).to_string(), p.data().to_vec())),
    })
}

fn date_of(tag: &Tag) -> Option<String> {
    tag.get_string(ItemKey::RecordingDate).or_else(|| tag.get_string(ItemKey::Year)).map(str::to_string)
}

// ---- Undo ------------------------------------------------------------------------------------

/// The undo store: one folder per fix, the newest last.
pub fn undo_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("fix-undo")
}

/// Corrections written after a download on their own: known to the phone sync like any fix, but
/// not what "Undo last fix" takes back.
const AUTO: &str = "auto";

fn batches(data_dir: &Path) -> Vec<PathBuf> {
    folders(data_dir, |x| x.is_none())
}

fn folders(data_dir: &Path, wanted: impl Fn(Option<&std::ffi::OsStr>) -> bool) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(undo_dir(data_dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("files.json").exists() && wanted(p.extension()))
        .collect();
    v.sort();
    v
}

fn undone_file(data_dir: &Path) -> PathBuf {
    undo_dir(data_dir).join("undone.json")
}

/// Songs put back by an undo -> when. The phone puts them back too at the next sync.
fn undone(data_dir: &Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read(undone_file(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Every song fixed here, with its latest fix, or put back: (path, revision, undone).
pub fn history(data_dir: &Path) -> Vec<(String, String, bool)> {
    let mut all: std::collections::BTreeMap<String, (String, bool)> = undone(data_dir).into_iter().map(|(p, t)| (p, (format!("undo-{t}"), true))).collect();
    // The newest fix still in place wins, over an older one and over an undo before it.
    for b in folders(data_dir, |x| x.is_none_or(|x| x == AUTO)) {
        let rev = b.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let saved: Vec<Saved> = std::fs::read(b.join("files.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for s in saved {
            all.insert(s.path, (rev.clone(), false));
        }
    }
    all.into_iter().map(|(p, (rev, undo))| (p, rev, undo)).collect()
}

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string()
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
        Self::start_in(undo_dir(data_dir).join(stamp()))
    }

    /// For a song just downloaded, corrected without the user.
    pub fn start_auto(data_dir: &Path) -> Result<Batch, String> {
        Self::start_in(undo_dir(data_dir).join(format!("{}.{AUTO}", stamp())))
    }

    fn start_in(dir: PathBuf) -> Result<Batch, String> {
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
            date: tag.and_then(date_of),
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
    let mut log = undone(data_dir);
    let now = stamp();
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
            Some(Ok(())) => {
                done += 1;
                log.insert(s.path.clone(), now.clone());
            }
            Some(Err(e)) => errors.push(format!("{}: {e}", s.path)),
            None => errors.push(format!("{}: no longer there", s.path)),
        }
    }
    // Before the fix leaves the store, so no moment has neither.
    serde_json::to_vec_pretty(&log).map_err(|e| e.to_string()).and_then(|b| crate::storage::write_atomic(&undone_file(data_dir), &b).map_err(|e| e.to_string()))?;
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
