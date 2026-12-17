//! A stand-in for yt-dlp in the download self-test: the app's own exe, copied as `yt-dlp.exe`
//! into the throwaway folder, answers like yt-dlp without the network.
//!
//! `-J <url>`: a playlist when the URL has "playlist", else one video. A download prints
//! progress lines and writes `fake-audio.mp3` (next to the exe) as the MP3; a URL with "fail"
//! fails like a removed video, one with "slow" takes ~20 s (to be cancelled).

use std::path::PathBuf;
use std::time::Duration;

/// True when this process was started as the fake yt-dlp.
pub fn is_fake() -> bool {
    std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().eq_ignore_ascii_case("yt-dlp"))).unwrap_or(false)
}

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let url = args.last().cloned().unwrap_or_default();
    if args.iter().any(|a| a == "--version") {
        println!("2099.01.01 (self-test stand-in)");
        return 0;
    }
    if args.iter().any(|a| a == "-J") {
        let json = if url.contains("playlist") {
            serde_json::json!({
                "_type": "playlist", "title": "Fake playlist",
                "entries": [
                    { "id": "a1", "title": "Selftest Band - First Fake", "webpage_url": "https://example.com/first", "duration": 61.0 },
                    { "id": "a2", "title": "Selftest Band - Broken Fake", "webpage_url": "https://example.com/fail", "duration": 62.0 },
                ],
            })
        } else if url.contains("slow") {
            serde_json::json!({ "id": "s1", "title": "Selftest Artist - Slow Fake", "webpage_url": url, "duration": 63.0 })
        } else {
            serde_json::json!({ "id": "f1", "title": "Selftest Artist - Fake Song (Official Video)", "uploader": "SelftestVEVO", "webpage_url": url, "duration": 64.0 })
        };
        println!("{json}");
        return 0;
    }
    if url.contains("fail") {
        eprintln!("ERROR: [generic] Video unavailable. This video has been removed");
        return 1;
    }
    let Some(out) = args.iter().position(|a| a == "-o").and_then(|i| args.get(i + 1)) else {
        eprintln!("ERROR: no -o");
        return 2;
    };
    let out = PathBuf::from(out.replace("%(ext)s", "mp3"));
    let step = if url.contains("slow") { Duration::from_millis(1000) } else { Duration::from_millis(120) };
    println!("[generic] Extracting URL: {url}");
    for p in (0..=100).step_by(5) {
        println!("[download] {p:>5.1}% of    3.00MiB at  1.00MiB/s ETA 00:01");
        std::thread::sleep(step);
    }
    println!("[ExtractAudio] Destination: {}", out.display());
    let src = std::env::current_exe().unwrap().with_file_name("fake-audio.mp3");
    match std::fs::copy(&src, &out) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("ERROR: can't write {}: {e}", out.display());
            1
        }
    }
}
