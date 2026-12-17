//! Lyrics from LRCLIB (lrclib.net, free, no account), kept once found so they show offline
//! afterwards; "not found" is remembered for a week (port of `data/Lyrics.kt`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};

use crate::model::Track;
use crate::net;
use crate::storage::now_ms;
use crate::text::split_artists;

#[derive(Debug, Clone, PartialEq)]
pub struct LyricLine {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lyrics {
    /// Lines with their time: the player highlights the current one.
    Synced(Vec<LyricLine>),
    Plain(String),
    Instrumental,
    NotFound,
    Failed(String),
}

const API: &str = "https://lrclib.net/api";
const RETRY_MS: i64 = 7 * 24 * 3600 * 1000;
const USER_AGENT: &str = "MediaDropMusic/1.0 (personal music player)";

static TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d+):(\d+(?:[.:]\d+)?)]").unwrap());
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*[(\[][^)\]]*(remaster|version|edit|live|mono|stereo)[^)\]]*[)\]]").unwrap());

/// "[01:02.34] text" lines (several times per line allowed), sorted by time.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for line in lrc.lines() {
        let times: Vec<_> = TIME.captures_iter(line).collect();
        let Some(last) = times.last() else { continue };
        let text = line[last.get(0).unwrap().end()..].trim().to_string();
        for m in &times {
            let min: i64 = m[1].parse().unwrap_or(0);
            let sec: f64 = m[2].replace(':', ".").parse().unwrap_or(0.0);
            out.push(LyricLine { time_ms: min * 60_000 + (sec * 1000.0) as i64, text: text.clone() });
        }
    }
    out.sort_by_key(|l| l.time_ms);
    out
}

/// What the cache file says.
pub fn parse(o: &Value) -> Lyrics {
    if o["none"].as_bool() == Some(true) {
        return Lyrics::NotFound;
    }
    let synced = o["synced"].as_str().unwrap_or_default();
    if !synced.trim().is_empty() {
        let lines = parse_lrc(synced);
        if !lines.is_empty() {
            return Lyrics::Synced(lines);
        }
    }
    let plain = o["plain"].as_str().unwrap_or_default();
    if !plain.trim().is_empty() {
        return Lyrics::Plain(plain.trim().to_string());
    }
    if o["instrumental"].as_bool() == Some(true) { Lyrics::Instrumental } else { Lyrics::NotFound }
}

/// Index of the line being sung at `position_ms` (a little ahead, like Android), if any.
pub fn current_line(lines: &[LyricLine], position_ms: i64) -> Option<usize> {
    lines.iter().rposition(|l| l.time_ms <= position_ms + 300)
}

/// The lyrics cache: `<data>/lyrics/<sha1 of the song key>.json`.
pub struct LyricsStore {
    dir: PathBuf,
}

impl LyricsStore {
    pub fn new(data_dir: &Path) -> Self {
        LyricsStore { dir: data_dir.join("lyrics") }
    }

    pub fn file(&self, key: &str) -> PathBuf {
        let d = Sha1::digest(key.as_bytes());
        let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join(format!("{}.json", &hex[..24]))
    }

    /// From the cache, without looking online.
    pub fn cached(&self, key: &str) -> Option<Lyrics> {
        let text = fs::read_to_string(self.file(key)).ok()?;
        let o: Value = serde_json::from_str(&text).ok()?;
        if o["none"].as_bool() == Some(true) && now_ms() - o["at"].as_i64().unwrap_or(0) > RETRY_MS {
            return None;
        }
        Some(parse(&o))
    }

    /// Writes what was found (a fetch, or a test fixture).
    pub fn put(&self, key: &str, found: Option<&Value>) {
        let mut o = json!({ "at": now_ms() });
        match found {
            None => o["none"] = json!(true),
            Some(f) => {
                let s = |k: &str| f[k].as_str().filter(|s| *s != "null").unwrap_or_default().to_string();
                o["synced"] = json!(s("syncedLyrics"));
                o["plain"] = json!(s("plainLyrics"));
                o["instrumental"] = json!(f["instrumental"].as_bool().unwrap_or(false));
            }
        }
        let _ = fs::create_dir_all(&self.dir);
        let _ = crate::storage::write_atomic(&self.file(key), o.to_string().as_bytes());
    }

    /// Cached, else looked up online (blocking: call from a worker thread).
    pub fn get(&self, t: &Track) -> Lyrics {
        if let Some(l) = self.cached(&t.key) {
            return l;
        }
        match fetch(t) {
            Ok(found) => {
                self.put(&t.key, found.as_ref());
                self.cached(&t.key).unwrap_or(Lyrics::NotFound)
            }
            Err(_) => Lyrics::Failed("No connection".into()),
        }
    }
}

/// The title without "(Remastered)", "[Live]"…
pub fn clean_title(title: &str) -> String {
    VERSION.replace_all(title, "").trim().to_string()
}

/// Exact match first (artist, title, album, length), then a search close to the length.
fn fetch(t: &Track) -> Result<Option<Value>, String> {
    let artist = split_artists(&t.artist).into_iter().next().unwrap_or_else(|| t.artist.clone());
    let title = clean_title(&t.title);
    let secs = t.duration_ms / 1000;
    let mut exact = format!("{API}/get?artist_name={}&track_name={}", net::enc(&artist), net::enc(&title));
    if !t.album.trim().is_empty() {
        exact.push_str(&format!("&album_name={}", net::enc(&t.album)));
    }
    if secs > 0 {
        exact.push_str(&format!("&duration={secs}"));
    }
    let headers = [("User-Agent", USER_AGENT)];
    let (code, body) = net::get(&exact, &headers)?;
    if (200..300).contains(&code) {
        return serde_json::from_str(&body).map(Some).map_err(|e| e.to_string());
    }
    if code != 404 {
        return Err(format!("LRCLIB answered {code}"));
    }
    let (code, body) = net::get(&format!("{API}/search?track_name={}&artist_name={}", net::enc(&title), net::enc(&artist)), &headers)?;
    if code == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&code) {
        return Err(format!("LRCLIB answered {code}"));
    }
    let arr: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(best_of(arr.as_array().map(Vec::as_slice).unwrap_or_default(), secs))
}

/// Synced lyrics first, then the closest length (within 8 s).
pub fn best_of(results: &[Value], secs: i64) -> Option<Value> {
    let mut best: Option<(&Value, f64)> = None;
    for o in results {
        let diff = if secs > 0 { (o["duration"].as_f64().unwrap_or(0.0) - secs as f64).abs() } else { 0.0 };
        if diff > 8.0 {
            continue;
        }
        let synced = o["syncedLyrics"].as_str().is_some_and(|s| !s.trim().is_empty() && s != "null");
        let score = diff + if synced { 0.0 } else { 100.0 };
        if best.is_none_or(|(_, b)| score < b) {
            best = Some((o, score));
        }
    }
    best.map(|(o, _)| o.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_lines_are_timed_and_sorted() {
        let l = parse_lrc("[ar: x]\n[00:12.50] Second\n[00:01.00][01:00.00] Twice\nno time\n[00:05:25]Third");
        let got: Vec<(i64, &str)> = l.iter().map(|x| (x.time_ms, x.text.as_str())).collect();
        assert_eq!(vec![(1000, "Twice"), (5250, "Third"), (12500, "Second"), (60000, "Twice")], got);
        assert_eq!(None, current_line(&l, 0));
        assert_eq!(Some(0), current_line(&l, 800), "300 ms ahead");
        assert_eq!(Some(2), current_line(&l, 20_000));
    }

    #[test]
    fn cache_entries_read_back() {
        let dir = std::env::temp_dir().join(format!("mediadrop-lyrics-{}", now_ms()));
        let s = LyricsStore::new(&dir);
        assert_eq!(None, s.cached("k"));
        s.put("k", Some(&json!({ "syncedLyrics": "[00:01.00] Hi", "plainLyrics": "Hi", "instrumental": false })));
        assert_eq!(Some(Lyrics::Synced(vec![LyricLine { time_ms: 1000, text: "Hi".into() }])), s.cached("k"));
        s.put("p", Some(&json!({ "syncedLyrics": null, "plainLyrics": " Words \n", "instrumental": false })));
        assert_eq!(Some(Lyrics::Plain("Words".into())), s.cached("p"));
        s.put("i", Some(&json!({ "instrumental": true })));
        assert_eq!(Some(Lyrics::Instrumental), s.cached("i"));
        s.put("n", None);
        assert_eq!(Some(Lyrics::NotFound), s.cached("n"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn search_prefers_synced_then_closest_length() {
        let r = vec![
            json!({ "id": 1, "duration": 200.0, "syncedLyrics": null }),
            json!({ "id": 2, "duration": 206.0, "syncedLyrics": "[00:01.00] a" }),
            json!({ "id": 3, "duration": 230.0, "syncedLyrics": "[00:01.00] a" }),
        ];
        assert_eq!(2, best_of(&r, 200).unwrap()["id"]);
        assert_eq!(None, best_of(&r[2..], 200), "more than 8 s off");
        assert_eq!("Roxanne", clean_title("Roxanne (Remastered 2003)"));
        assert_eq!("Song (feat. X)", clean_title("Song (feat. X) [Live Version]"));
    }

    /// Real lookup on lrclib.net: `cargo test -p mediadrop-core -- --ignored lrclib`.
    #[test]
    #[ignore]
    fn lrclib_finds_a_known_song() {
        let t = Track::new("C:\\x\\Roxanne.mp3".to_string(), "Roxanne", "The Police", "", 192_000, None, 1, 1);
        let dir = crate::storage::TempDir::new("lyrics-net");
        let got = LyricsStore::new(&dir).get(&t);
        assert!(matches!(got, Lyrics::Synced(ref l) if l.len() > 10), "{got:?}");
    }
}
