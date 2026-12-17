//! Song search on YouTube Music (its web client API, filter "Songs").

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use super::{DownloadItem, SongResult};
use crate::net;

/// YouTube Music search filter "Songs" (official audio with album covers, no videos).
const SONGS_FILTER: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA==";

/// Songs matching `query`, best match first (at most 8). Blocking.
pub fn search(query: &str) -> Result<Vec<SongResult>, String> {
    let body = json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20251124.01.00", "hl": "en" } },
        "query": query,
        "params": SONGS_FILTER,
    });
    let (code, text) = net::post_json(
        "https://music.youtube.com/youtubei/v1/search?prettyPrint=false",
        &[("User-Agent", net::BROWSER_AGENT), ("Origin", "https://music.youtube.com")],
        &body,
    )?;
    if code != 200 {
        return Err(format!("search answered {code}"));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(parse(&v))
}

/// Every song of a search answer, without repeats, at most 8.
pub fn parse(v: &Value) -> Vec<SongResult> {
    let mut out = Vec::new();
    collect(v, &mut out);
    let mut seen = std::collections::HashSet::new();
    out.retain(|s| seen.insert(s.video_id.clone()));
    out.truncate(8);
    out
}

fn collect(node: &Value, out: &mut Vec<SongResult>) {
    match node {
        Value::Object(o) => {
            if let Some(r) = o.get("musicResponsiveListItemRenderer") {
                if let Some(s) = parse_song(r) {
                    out.push(s);
                }
                return;
            }
            for v in o.values() {
                collect(v, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|v| collect(v, out)),
        _ => {}
    }
}

static THUMB_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"=w\d+-h\d+.*$").unwrap());

fn parse_song(r: &Value) -> Option<SongResult> {
    let video_id = r["playlistItemData"]["videoId"].as_str().filter(|s| !s.is_empty())?.to_string();
    let cols = r["flexColumns"].as_array()?;
    let runs = |i: usize| -> String {
        cols.get(i)
            .and_then(|c| c["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array())
            .map(|a| a.iter().filter_map(|x| x["text"].as_str()).collect::<String>())
            .unwrap_or_default()
    };
    let title = runs(0);
    // "Artist[, Artist & Artist] • Album • 3:28"
    let second = runs(1);
    let parts: Vec<&str> = second.split(" • ").collect();
    let thumbs = r["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].as_array()?;
    let thumb = thumbs.last()?["url"].as_str()?;
    Some(SongResult {
        video_id,
        title,
        artist: parts.first().unwrap_or(&"").to_string(),
        album: if parts.len() >= 3 { parts[1].to_string() } else { String::new() },
        duration: if parts.len() >= 2 { parts.last().unwrap().to_string() } else { String::new() },
        cover_url: THUMB_SIZE.replace(thumb, "=w544-h544-l90-rj").into_owned(),
    })
}

/// The YouTube Music song for a Spotify track: the best ranked result whose length is within
/// 7 seconds, else the first result.
pub fn best_match(item: &DownloadItem) -> Result<Option<SongResult>, String> {
    let results = search(format!("{} {}", item.artist, item.title).trim())?;
    Ok(pick(&results, item.duration_ms))
}

pub fn pick(results: &[SongResult], want_ms: i64) -> Option<SongResult> {
    let close = if want_ms > 0 { results.iter().find(|r| (r.duration_ms() - want_ms).abs() <= 7_000) } else { None };
    close.or(results.first()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, title: &str, second: &str) -> Value {
        json!({ "musicResponsiveListItemRenderer": {
            "playlistItemData": { "videoId": id },
            "flexColumns": [
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": title }] } } },
                { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": second }] } } },
            ],
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                { "url": "https://lh3.googleusercontent.com/x=w60-h60-l90-rj" },
                { "url": "https://lh3.googleusercontent.com/x=w120-h120-l90-rj" },
            ] } } },
        } })
    }

    #[test]
    fn songs_are_read_from_a_search_answer() {
        let answer = json!({ "contents": { "tabs": [{ "sections": [
            song("aaaaaaaaaaa", "Roxanne", "The Police • Outlandos d'Amour • 3:12"),
            { "other": [song("bbbbbbbbbbb", "Roxanne (Live)", "The Police • 4:01"), song("aaaaaaaaaaa", "dup", "x")] },
            { "musicResponsiveListItemRenderer": { "flexColumns": [] } },
        ] }] } });
        let r = parse(&answer);
        assert_eq!(2, r.len());
        assert_eq!("Outlandos d'Amour", r[0].album);
        assert_eq!(192_000, r[0].duration_ms());
        assert_eq!("https://lh3.googleusercontent.com/x=w544-h544-l90-rj", r[0].cover_url);
        assert_eq!(("", "4:01"), (r[1].album.as_str(), r[1].duration.as_str()));
        assert_eq!("https://music.youtube.com/watch?v=aaaaaaaaaaa", r[0].to_item().source.unwrap());
        // Within 7 s wins over rank; else the first.
        assert_eq!("bbbbbbbbbbb", pick(&r, 243_000).unwrap().video_id);
        assert_eq!("aaaaaaaaaaa", pick(&r, 100_000).unwrap().video_id);
    }

    /// `cargo test -p mediadrop-core -- --ignored youtube_music`.
    #[test]
    #[ignore]
    fn youtube_music_search_works() {
        let r = search("Roxanne The Police").unwrap();
        assert!(!r.is_empty() && r[0].title.contains("Roxanne"), "{r:?}");
    }
}
