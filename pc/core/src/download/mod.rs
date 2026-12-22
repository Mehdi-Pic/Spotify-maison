//! Downloading songs with yt-dlp and ffmpeg (port of `data/Downloader.kt` and `download/`):
//! search YouTube Music by name, read Spotify / YouTube / other links, download as a tagged MP3
//! named `Artist - Title.mp3`, one job after another.

pub mod id3;
pub mod links;
pub mod lookup;
pub mod queue;
pub mod ytdlp;
pub mod ytmusic;

#[cfg(test)]
mod live_tests;

use std::sync::LazyLock;

use regex::Regex;

/// A song found by [`ytmusic::search`].
#[derive(Debug, Clone, PartialEq)]
pub struct SongResult {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: String,
    /// Square cover, ~544 px.
    pub cover_url: String,
}

impl SongResult {
    pub fn duration_ms(&self) -> i64 {
        parse_duration(&self.duration)
    }

    pub fn to_item(&self) -> DownloadItem {
        DownloadItem {
            source: Some(format!("https://music.youtube.com/watch?v={}", self.video_id)),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            cover_url: self.cover_url.clone(),
            duration_ms: self.duration_ms(),
        }
    }
}

/// One song to download. `source` is what yt-dlp downloads; None means "find it on YouTube
/// Music" from the artist, title and length (Spotify links).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DownloadItem {
    pub source: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub duration_ms: i64,
}

/// "3:28" or "1:02:03" -> ms (0 when unreadable).
pub fn parse_duration(s: &str) -> i64 {
    let mut acc = 0i64;
    for part in s.trim().split(':') {
        match part.parse::<i64>() {
            Ok(v) => acc = acc * 60 + v,
            Err(_) => return 0,
        }
    }
    acc * 1000
}

static UNSAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[\\/:*?"<>|\p{Cc}]"#).unwrap());

/// "Artist - Title.mp3", without characters file systems refuse.
pub fn file_name(item: &DownloadItem) -> String {
    let raw = if item.artist.trim().is_empty() { item.title.clone() } else { format!("{} - {}", item.artist, item.title) };
    let clean: String = UNSAFE.replace_all(&raw, "_").trim().trim_end_matches('.').chars().take(150).collect();
    format!("{}.mp3", if clean.is_empty() { "Song".to_string() } else { clean })
}

/// A folder name without characters file systems refuse.
pub fn safe_name(name: &str) -> String {
    let clean: String = UNSAFE.replace_all(name, "_").trim().trim_end_matches('.').chars().take(100).collect();
    if clean.is_empty() { "Playlist".into() } else { clean }
}

/// The useful line of a yt-dlp error ("ERROR: … Video unavailable").
pub fn reason_of(message: &str) -> String {
    match message.lines().rev().find(|l| l.contains("ERROR")) {
        Some(l) => l.split_once("ERROR:").map(|(_, r)| r).unwrap_or(l).trim().chars().take(200).collect(),
        None => message.trim().chars().take(200).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_names_and_errors() {
        assert_eq!(208_000, parse_duration("3:28"));
        assert_eq!(3_723_000, parse_duration("1:02:03"));
        assert_eq!(0, parse_duration("live"));
        let item = |artist: &str, title: &str| DownloadItem { title: title.into(), artist: artist.into(), ..Default::default() };
        assert_eq!("AC_DC - Back In Black.mp3", file_name(&item("AC/DC", "Back In Black")));
        assert_eq!("Why_.mp3", file_name(&item("", "Why?")));
        assert_eq!("Song.mp3", file_name(&item("", "...")));
        assert_eq!("Road trip _2_", safe_name("Road trip <2>"));
        assert_eq!("Video unavailable", reason_of("WARNING: x\nERROR: [youtube] abc: Video unavailable".replace("[youtube] abc: ", "").as_str()));
        assert_eq!("plain failure", reason_of("plain failure"));
    }
}
