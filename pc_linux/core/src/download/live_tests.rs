//! Opt-in tests against the real services (network, yt-dlp and ffmpeg on PATH):
//! `cargo test -p mediadrop-core -- --ignored live_ --nocapture`. Only metadata is read, except
//! one download of a Creative Commons video (checked in its metadata first) into a temp folder.

use std::sync::atomic::AtomicBool;

use super::links::{self, LinkContent};
use super::ytdlp::{self, Tools};

fn tools() -> Tools {
    let which = |n: &str| {
        let exe = if cfg!(windows) { format!("{n}.exe") } else { n.to_string() };
        std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|d| d.join(&exe)).find(|p| p.is_file())
    };
    Tools { ytdlp: which("yt-dlp").expect("yt-dlp on PATH"), ffmpeg: which("ffmpeg") }
}

fn no_probe(_: &str) -> Result<serde_json::Value, String> {
    Err("not used".into())
}

#[test]
#[ignore]
fn live_spotify_track_link() {
    let got = links::resolve("https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8?si=test", &no_probe).unwrap();
    println!("{got:?}");
    let LinkContent::Single(item) = got else { panic!("not one song") };
    assert!(item.title.contains("Never Gonna Give You Up"), "{item:?}");
    assert!(item.artist.contains("Rick Astley"), "{item:?}");
    assert!(item.duration_ms > 200_000 && item.source.is_none() && item.cover_url.starts_with("https://"));
}

#[test]
#[ignore]
fn live_youtube_link() {
    let got = links::resolve("https://youtu.be/dQw4w9WgXcQ", &no_probe).unwrap();
    println!("{got:?}");
    let LinkContent::Single(item) = got else { panic!("not one song") };
    assert_eq!(("Rick Astley", "Never Gonna Give You Up"), (item.artist.as_str(), item.title.as_str()));
    assert_eq!("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg", item.cover_url);
}

/// "Caminandes 3: Llamigos" by the Blender Foundation (CC BY, 2.5 min).
#[test]
#[ignore]
fn live_youtube_download_of_a_creative_commons_video() {
    let t = tools();
    let url = "https://www.youtube.com/watch?v=SkVqJ1SGeL0";
    let meta = ytdlp::probe(&t, url).unwrap();
    let license = meta["license"].as_str().unwrap_or_default();
    assert!(license.contains("Creative Commons"), "not freely licensed: {license:?}");
    let mut item = match links::generic(&meta).unwrap() {
        LinkContent::Single(i) => i,
        other => panic!("{other:?}"),
    };
    // What the app does for a YouTube link: the maxresdefault thumbnail.
    item.cover_url = "https://i.ytimg.com/vi/SkVqJ1SGeL0/maxresdefault.jpg".into();
    let dir = std::env::temp_dir().join(format!("mediadrop-live-dl-{}", crate::storage::now_ms()));
    let mut last = String::new();
    let saved = ytdlp::download(&t, &item, &dir, &dir.join("work"), &AtomicBool::new(false), &mut |_, s| last = s.to_string()).unwrap();
    println!("{item:?}\n-> {} ({} bytes)", saved.display(), std::fs::metadata(&saved).unwrap().len());
    assert_eq!("Done", last);
    use lofty::file::TaggedFileExt;
    let f = lofty::read_from_path(&saved).unwrap();
    let pic = f.primary_tag().unwrap().pictures().first().expect("a cover").data().to_vec();
    let img = image::load_from_memory(&pic).unwrap().to_rgb8();
    let (w, h) = img.dimensions();
    // Square, at most 600 px, and no black bar along the top or bottom edge.
    let row_mean = |y: u32| (0..w).map(|x| img.get_pixel(x, y).0.iter().map(|&c| c as u32).sum::<u32>()).sum::<u32>() as f32 / (w * 3) as f32;
    println!("cover {w}x{h}, top row mean {:.0}, bottom row mean {:.0}", row_mean(0), row_mean(h - 1));
    assert!(w == h && w <= 600 && w >= 300, "{w}x{h}");
    assert!(row_mean(0) > 12.0 && row_mean(h - 1) > 12.0, "a black bar is left");
    let keep = std::env::temp_dir().join("mediadrop-live-cover.jpg");
    std::fs::write(&keep, &pic).unwrap();
    println!("cover kept for a look: {}", keep.display());
    let _ = std::fs::remove_dir_all(dir);
}
