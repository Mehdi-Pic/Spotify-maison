//! Turns a pasted link into songs (port of `download/LinkResolver.kt`): Spotify (track, album,
//! playlist) through its public embed page, YouTube videos through oEmbed, anything else yt-dlp
//! knows (YouTube playlists, SoundCloud…) through `yt-dlp -J`.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::DownloadItem;
use crate::net;

/// What a link holds: one song, or a list (album, playlist).
#[derive(Debug, Clone, PartialEq)]
pub enum LinkContent {
    Single(DownloadItem),
    Collection {
        name: String,
        cover_url: String,
        items: Vec<DownloadItem>,
        /// Spotify gives at most 100 songs of a playlist: the real count, when larger.
        total: usize,
    },
}

static SPOTIFY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:open\.spotify\.com/(?:intl-[\w-]+/)?(?:embed/)?|spotify:)(track|album|playlist)[/:]([A-Za-z0-9]+)").unwrap()
});
static YT_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:youtube\.com/(?:watch\?(?:.*&)?v=|shorts/|live/|embed/)|youtu\.be/)([\w-]{11})").unwrap());
static URL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://\S+").unwrap());
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[(\[][^)\]]*(official|video|audio|lyrics?|clip|visuali[sz]er|hd|4k|hq|mv|m/v|paroles)[^)\]]*[)\]]").unwrap()
});
static DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s[-–—]\s").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static NEXT_DATA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap());

/// The first link in pasted text ("Listen to X on Spotify: https://…").
pub fn find_url(text: &str) -> Option<String> {
    if let Some(m) = URL_RE.find(text) {
        return Some(m.as_str().trim_end_matches(['.', ',', ')', '"']).to_string());
    }
    SPOTIFY.find(text).map(|m| m.as_str().to_string())
}

pub fn spotify_ref(url: &str) -> Option<(String, String)> {
    SPOTIFY.captures(url).map(|c| (c[1].to_string(), c[2].to_string()))
}

pub fn youtube_video_id(url: &str) -> Option<String> {
    YT_ID.captures(url).map(|c| c[1].to_string())
}

/// "Artist - Title (Official Video)" by "ArtistVEVO" -> ("Artist", "Title"). Without a dash the
/// channel is the artist ("Artist - Topic" channels give "Artist").
pub fn split_title(raw: &str, channel: &str) -> (String, String) {
    let clean = SPACES.replace_all(&NOISE.replace_all(raw, ""), " ").trim().to_string();
    if let Some(d) = DASH.find(&clean) {
        let a = clean[..d.start()].trim();
        let t = clean[d.end()..].trim();
        if !a.is_empty() && !t.is_empty() {
            return (a.to_string(), t.to_string());
        }
    }
    let mut artist = channel.strip_suffix(" - Topic").unwrap_or(channel).to_string();
    if let Some(a) = artist.strip_suffix("VEVO") {
        artist = a.to_string();
    }
    let lower = artist.to_lowercase();
    if lower.ends_with("official") {
        artist = artist[..artist.len() - "official".len()].trim_end().to_string();
    }
    (artist.trim().to_string(), if clean.is_empty() { raw.to_string() } else { clean })
}

/// Reads `url`. `probe` runs `yt-dlp -J --flat-playlist` (blocking).
pub fn resolve(url: &str, probe: &dyn Fn(&str) -> Result<Value, String>) -> Result<LinkContent, String> {
    if let Some((kind, id)) = spotify_ref(url) {
        let html = http(&format!("https://open.spotify.com/embed/{kind}/{id}"))?;
        return spotify(&kind, &html);
    }
    if let Some(id) = youtube_video_id(url) {
        if !url.contains("/playlist?") {
            let watch = format!("https://www.youtube.com/watch?v={id}");
            let o: Value = serde_json::from_str(&http(&format!("https://www.youtube.com/oembed?format=json&url={}", net::enc(&watch)))?)
                .map_err(|e| e.to_string())?;
            return Ok(youtube(&id, &o));
        }
    }
    generic(&probe(url)?)
}

fn http(url: &str) -> Result<String, String> {
    let (code, body) = net::get(url, &[("User-Agent", net::BROWSER_AGENT), ("Accept-Language", "en")])?;
    if !(200..300).contains(&code) {
        return Err(format!("The site answered {code}"));
    }
    Ok(body)
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

/// The Spotify embed page of a track, album or playlist.
pub fn spotify(kind: &str, html: &str) -> Result<LinkContent, String> {
    let json = NEXT_DATA.captures(html).map(|c| c[1].to_string()).ok_or("Spotify link unreadable")?;
    let root: Value = serde_json::from_str(&json).map_err(|_| "Spotify link unreadable")?;
    let entity = &root["props"]["pageProps"]["state"]["data"]["entity"];
    if !entity.is_object() {
        return Err("Spotify link unreadable".into());
    }
    let name = if s(entity, "title").is_empty() { entity["name"].as_str().unwrap_or("Spotify") } else { s(entity, "title") }.to_string();
    let cover = spotify_cover(entity);
    if kind == "track" {
        let artist = entity["artists"].as_array().map(|a| a.iter().map(|x| s(x, "name")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        return Ok(LinkContent::Single(DownloadItem {
            source: None,
            title: name,
            artist,
            album: String::new(),
            cover_url: cover,
            duration_ms: entity["duration"].as_i64().unwrap_or(0),
        }));
    }
    let items: Vec<DownloadItem> = entity["trackList"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|t| DownloadItem {
                    source: None,
                    title: s(t, "title").to_string(),
                    artist: s(t, "subtitle").replace('\u{a0}', " "),
                    album: if kind == "album" { name.clone() } else { String::new() },
                    // A playlist's cover is not the song's: the YouTube Music match gives the right one.
                    cover_url: if kind == "album" { cover.clone() } else { String::new() },
                    duration_ms: t["duration"].as_i64().unwrap_or(0),
                })
                .filter(|i| !i.title.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let total = items.len();
    Ok(LinkContent::Collection { name, cover_url: cover, items, total })
}

fn spotify_cover(entity: &Value) -> String {
    let sources = entity["coverArt"]["sources"].as_array().or_else(|| entity["visualIdentity"]["image"].as_array());
    let mut best = String::new();
    let mut width = -1;
    for src in sources.into_iter().flatten() {
        let w = src["maxWidth"].as_i64().or_else(|| src["width"].as_i64()).unwrap_or(0);
        if !s(src, "url").is_empty() && w > width {
            best = s(src, "url").to_string();
            width = w;
        }
    }
    best
}

/// A YouTube video from its oEmbed answer.
pub fn youtube(id: &str, o: &Value) -> LinkContent {
    let (artist, title) = split_title(s(o, "title"), s(o, "author_name"));
    LinkContent::Single(DownloadItem {
        source: Some(format!("https://www.youtube.com/watch?v={id}")),
        title,
        artist,
        album: String::new(),
        cover_url: format!("https://i.ytimg.com/vi/{id}/maxresdefault.jpg"),
        duration_ms: 0,
    })
}

fn last_thumb(o: &Value) -> Option<String> {
    o["thumbnails"].as_array().and_then(|t| t.last()).map(|t| s(t, "url").to_string())
}

/// What `yt-dlp -J --flat-playlist` printed.
pub fn generic(o: &Value) -> Result<LinkContent, String> {
    if s(o, "_type") == "playlist" || o.get("entries").is_some() {
        let items: Vec<DownloadItem> = o["entries"].as_array().into_iter().flatten().filter_map(entry_item).collect();
        if items.is_empty() {
            return Err("No songs found at this link".into());
        }
        let cover = last_thumb(o).filter(|c| !c.is_empty()).unwrap_or_else(|| items[0].cover_url.clone());
        let total = items.len();
        return Ok(LinkContent::Collection { name: o["title"].as_str().unwrap_or("Playlist").to_string(), cover_url: cover, items, total });
    }
    entry_item(o).map(LinkContent::Single).ok_or_else(|| "Nothing to download at this link".into())
}

fn entry_item(e: &Value) -> Option<DownloadItem> {
    let id = s(e, "id");
    let ie = if e.get("ie_key").and_then(Value::as_str).is_some() { s(e, "ie_key") } else { s(e, "extractor_key") };
    let yt_id = (ie.starts_with("Youtube") && id.len() == 11).then_some(id);
    let source = [s(e, "webpage_url"), s(e, "url")]
        .into_iter()
        .find(|x| !x.is_empty())
        .map(str::to_string)
        .or_else(|| yt_id.map(|i| format!("https://www.youtube.com/watch?v={i}")))?;
    let uploader = if s(e, "channel").is_empty() { s(e, "uploader") } else { s(e, "channel") };
    let explicit = if s(e, "artist").is_empty() { s(e, "creator") } else { s(e, "artist") };
    let raw_title = if s(e, "track").is_empty() { s(e, "title") } else { s(e, "track") };
    let (artist, title) = if explicit.is_empty() { split_title(raw_title, uploader) } else { (explicit.to_string(), raw_title.to_string()) };
    let thumb = match yt_id {
        Some(i) => format!("https://i.ytimg.com/vi/{i}/maxresdefault.jpg"),
        None if !s(e, "thumbnail").is_empty() => s(e, "thumbnail").to_string(),
        None => last_thumb(e).unwrap_or_default(),
    };
    Some(DownloadItem {
        source: Some(source),
        title,
        artist,
        album: s(e, "album").to_string(),
        cover_url: thumb,
        duration_ms: (e["duration"].as_f64().unwrap_or(0.0) * 1000.0) as i64,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn links_are_recognised() {
        assert_eq!(Some("https://youtu.be/dQw4w9WgXcQ".into()), find_url("Watch this: https://youtu.be/dQw4w9WgXcQ."));
        assert_eq!(Some("spotify:track:abc123".into()), find_url("spotify:track:abc123"));
        assert_eq!(None, find_url("just a song name"));
        assert_eq!(Some(("album".into(), "4aawyAB9vmqN3uQ7FjRGTy".into())), spotify_ref("https://open.spotify.com/intl-fr/album/4aawyAB9vmqN3uQ7FjRGTy?si=x"));
        assert_eq!(Some("dQw4w9WgXcQ".into()), youtube_video_id("https://www.youtube.com/watch?list=x&v=dQw4w9WgXcQ"));
        assert_eq!(Some("dQw4w9WgXcQ".into()), youtube_video_id("https://youtube.com/shorts/dQw4w9WgXcQ"));
    }

    #[test]
    fn video_titles_are_split() {
        let st = |a: &str, b: &str| split_title(a, b);
        assert_eq!(("Daft Punk".into(), "One More Time".into()), st("Daft Punk - One More Time (Official Video)", "DaftPunkVEVO"));
        assert_eq!(("Stromae".into(), "Alors on danse".into()), st("Alors on danse [Clip officiel]", "Stromae - Topic"));
        assert_eq!(("Muse".into(), "Uprising".into()), st("Uprising (Official Music Video)", "MuseOfficial"));
    }

    #[test]
    fn spotify_embed_pages_are_read() {
        let page = |entity: Value| format!(r#"<html><script id="__NEXT_DATA__" type="application/json">{}</script></html>"#, json!({"props": {"pageProps": {"state": {"data": {"entity": entity}}}}}));
        let track = spotify("track", &page(json!({"name": "Roxanne", "artists": [{"name": "The Police"}], "duration": 192000,
            "visualIdentity": {"image": [{"url": "s", "maxWidth": 64}, {"url": "big", "maxWidth": 640}]}}))).unwrap();
        assert_eq!(LinkContent::Single(DownloadItem { source: None, title: "Roxanne".into(), artist: "The Police".into(), album: "".into(), cover_url: "big".into(), duration_ms: 192000 }), track);
        let album = spotify("album", &page(json!({"title": "Discovery", "coverArt": {"sources": [{"url": "c", "width": 300}]},
            "trackList": [{"title": "One More Time", "subtitle": "Daft\u{a0}Punk", "duration": 320000}, {"title": " "}]}))).unwrap();
        let LinkContent::Collection { name, items, .. } = album else { panic!() };
        assert_eq!(("Discovery", 1), (name.as_str(), items.len()));
        assert_eq!(("Daft Punk", "Discovery", "c"), (items[0].artist.as_str(), items[0].album.as_str(), items[0].cover_url.as_str()));
        assert!(spotify("track", "<html>nothing</html>").is_err());
    }

    #[test]
    fn yt_dlp_answers_are_read() {
        let single = generic(&json!({"id": "x1", "title": "Artist - Song", "uploader": "chan", "webpage_url": "https://soundcloud.com/a/b", "duration": 61.5, "thumbnail": "t"})).unwrap();
        assert_eq!(LinkContent::Single(DownloadItem { source: Some("https://soundcloud.com/a/b".into()), title: "Song".into(), artist: "Artist".into(), album: "".into(), cover_url: "t".into(), duration_ms: 61500 }), single);
        let list = generic(&json!({"_type": "playlist", "title": "Mix", "entries": [
            {"id": "dQw4w9WgXcQ", "ie_key": "Youtube", "title": "Song A", "channel": "Band - Topic"},
            {"title": "no source"},
        ]})).unwrap();
        let LinkContent::Collection { name, cover_url, items, .. } = list else { panic!() };
        assert_eq!("Mix", name);
        assert_eq!(1, items.len());
        assert_eq!(Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ"), items[0].source.as_deref());
        assert_eq!(("Band", "Song A"), (items[0].artist.as_str(), items[0].title.as_str()));
        assert_eq!("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg", cover_url);
        assert!(generic(&json!({"_type": "playlist", "entries": []})).is_err());
    }
}
