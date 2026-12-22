//! Runs yt-dlp (and, through it, ffmpeg): the programs are the user's, found on PATH or set in
//! Settings; the app never downloads them.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, LazyLock};
use std::time::Duration;

use image::imageops::FilterType;
use regex::Regex;
use serde_json::Value;

use super::lookup::{self, Look, Lookup};
use super::{file_name, id3, ytmusic, DownloadItem};
use crate::{fixmeta, net};

#[derive(Debug, Clone)]
pub struct Tools {
    pub ytdlp: PathBuf,
    pub ffmpeg: Option<PathBuf>,
}

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up.
        c.creation_flags(0x0800_0000);
    }
    c
}

/// `yt-dlp -J --flat-playlist` for a link: what it holds, without downloading anything.
pub fn probe(tools: &Tools, url: &str) -> Result<Value, String> {
    let out = command(&tools.ytdlp)
        .args(["-J", "--flat-playlist", "--no-warnings", url])
        .output()
        .map_err(|e| format!("yt-dlp could not start: {e}"))?;
    if !out.status.success() {
        return Err(super::reason_of(&String::from_utf8_lossy(&out.stderr)));
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "yt-dlp gave an unreadable answer".to_string())
}

static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[download\]\s+(\d+(?:\.\d+)?)%").unwrap());

/// Downloads `item` as `Artist - Title.mp3` into `folder` and returns the saved file. `work` is
/// an empty scratch folder (removed afterwards); `progress` gets 0..1 and a stage label.
/// `look`: the album being looked up; taken once it is written (or known to be nothing), left
/// there when the song was saved without waiting for it any longer.
pub fn download(
    tools: &Tools,
    item: &DownloadItem,
    folder: &Path,
    work: &Path,
    cancel: &AtomicBool,
    look: &mut Option<Lookup>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<PathBuf, String> {
    progress(0.0, "Preparing…");
    let mut song = item.clone();
    if song.source.is_none() {
        progress(0.0, "Finding it on YouTube Music…");
        let m = ytmusic::best_match(&song)?.ok_or("not found on YouTube Music")?;
        song.source = Some(format!("https://music.youtube.com/watch?v={}", m.video_id));
        if song.cover_url.trim().is_empty() {
            song.cover_url = m.cover_url;
        }
        if song.album.trim().is_empty() {
            song.album = m.album;
        }
    }
    let mut tries = 0;
    loop {
        tries += 1;
        let _ = std::fs::remove_dir_all(work);
        std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
        let result = run(tools, &song, folder, work, cancel, look, progress);
        let _ = std::fs::remove_dir_all(work);
        match result {
            // YouTube now and then refuses one download link ("HTTP Error 403: Forbidden"); a
            // new attempt gets a new link and usually works.
            Err(e) if refused_by_youtube(&e) && tries < 3 && !cancel.load(Ordering::Relaxed) => {
                progress(0.0, "YouTube refused, trying again…");
                std::thread::sleep(Duration::from_secs(2 * tries));
            }
            Err(e) if refused_by_youtube(&e) => {
                return Err(format!("{e} (YouTube refused it {tries} times: try again later, or update yt-dlp)"));
            }
            other => return other,
        }
    }
}

fn refused_by_youtube(error: &str) -> bool {
    error.contains("HTTP Error 403")
}

fn run(
    tools: &Tools,
    song: &DownloadItem,
    folder: &Path,
    work: &Path,
    cancel: &AtomicBool,
    look: &mut Option<Lookup>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<PathBuf, String> {
    let mut c = command(&tools.ytdlp);
    c.args(["--no-playlist", "-f", "bestaudio/best", "-x", "--audio-format", "mp3", "--audio-quality", "0", "--no-mtime", "--newline"]);
    if let Some(ff) = &tools.ffmpeg {
        c.arg("--ffmpeg-location").arg(ff);
    }
    c.arg("-o").arg(work.join("audio.%(ext)s")).arg(song.source.as_deref().unwrap_or_default());
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("yt-dlp could not start: {e}"))?;
    progress(0.0, "Downloading…");

    let (tx, rx) = mpsc::channel::<String>();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut err_pipe = child.stderr.take().unwrap();
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err_pipe.read_to_string(&mut s);
        s
    });
    let mut tail = Vec::<String>::new();
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                if let Some(c) = PERCENT.captures(&line) {
                    let p: f32 = c[1].parse().unwrap_or(0.0);
                    progress(p / 100.0 * 0.9, if p >= 100.0 { "Converting…" } else { "Downloading…" });
                } else if line.contains("[ExtractAudio]") {
                    progress(0.9, "Converting…");
                }
                tail.push(line);
                if tail.len() > 20 {
                    tail.remove(0);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break child.wait().map_err(|e| e.to_string())?,
        }
    };
    let stderr = err_thread.join().unwrap_or_default();
    if !status.success() {
        let msg = format!("{}\n{stderr}", tail.join("\n"));
        return Err(super::reason_of(if stderr.contains("ERROR") { &stderr } else { &msg }));
    }
    let mp3 = std::fs::read_dir(work)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp3")))
        .ok_or("yt-dlp produced no MP3 (is ffmpeg installed?)")?;
    if let Some(l) = look
        && let Some(ms) = crate::scanner::length_ms(&mp3)
    {
        l.set_length(ms);
    }
    progress(0.92, "Adding cover…");
    let cover = square_cover(&song.cover_url);
    let bytes = std::fs::read(&mp3).map_err(|e| e.to_string())?;
    let mut tagged = id3::retag(&bytes, &song.title, &song.artist, &song.album, cover.as_deref());
    if let Some(l) = look
        && let Some(answer) = l.wait(lookup::SHORT_WAIT, &|| cancel.load(Ordering::Relaxed))
        && let Ok(m) = answer
    {
        let done = m.and_then(|m| Some((with_album(&tagged, &m, &work.join("album").join(file_name(song)))?, m)));
        l.status.set(done.as_ref().map_or(Look::Nothing, |(_, m)| Look::Written(lookup::describe(&m.found))));
        if let Some((b, _)) = done {
            tagged = b;
        }
        *look = None;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    progress(0.97, "Saving…");
    let path = save(&tagged, folder, &file_name(song))?;
    progress(1.0, "Done");
    Ok(path)
}

/// `mp3` with the album, year, track number and cover of `m`: None when they are not sure for this
/// file or could not be written (the song is then saved as it is). `tmp` has the final name: a
/// song without an artist tag is known by it.
fn with_album(mp3: &[u8], m: &lookup::Match, tmp: &Path) -> Option<Vec<u8>> {
    std::fs::create_dir_all(tmp.parent()?).ok()?;
    std::fs::write(tmp, mp3).ok()?;
    fixmeta::write(tmp, &lookup::edit_for(tmp, m).ok()??).ok()?;
    std::fs::read(tmp).ok()
}

/// Writes `bytes` into `folder` under `name`, or "name (2).mp3"… when taken.
pub fn save(bytes: &[u8], folder: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) if (2..=4).contains(&e.len()) => (b.to_string(), e.to_lowercase()),
        _ => (name.to_string(), "mp3".to_string()),
    };
    let target = (1..)
        .map(|i| folder.join(if i == 1 { format!("{base}.{ext}") } else { format!("{base} ({i}).{ext}") }))
        .find(|p| !p.exists())
        .unwrap();
    let tmp = target.with_extension("part");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// The cover as a square JPEG (YouTube thumbnails are 16:9 or letterboxed 4:3), ≤ 600 px.
pub fn square_cover(url: &str) -> Option<Vec<u8>> {
    if url.trim().is_empty() {
        return None;
    }
    let mut candidates = vec![url.to_string()];
    if url.contains("ytimg.com/vi/") && url.contains("maxresdefault") {
        candidates.push(url.replace("maxresdefault", "hqdefault"));
    }
    candidates.iter().find_map(|u| net::get_bytes(u, net::BROWSER_AGENT).ok().and_then(|b| square_jpeg(&b, u.contains("hqdefault"))))
}

/// Centre square of an image (inside the black bars of a 4:3 YouTube "hqdefault"), ≤ 600 px.
pub fn square_jpeg(bytes: &[u8], letterboxed: bool) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let (w, mut h) = (img.width(), img.height());
    let mut top = 0;
    if letterboxed && w * 3 == h * 4 {
        let inner = w * 9 / 16;
        top = (h - inner) / 2;
        h = inner;
    }
    let side = w.min(h);
    let mut sq = img.crop_imm((w - side) / 2, top + (h - side) / 2, side, side);
    if side > 600 {
        sq = sq.resize_exact(600, 600, FilterType::Triangle);
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&sq.to_rgb8()).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_become_centred_squares() {
        // 4:3 with black bars around a 16:9 red picture.
        let mut img = image::RgbImage::new(480, 360);
        for (_, y, p) in img.enumerate_pixels_mut() {
            *p = if (45..315).contains(&y) { image::Rgb([200, 0, 0]) } else { image::Rgb([0, 0, 0]) };
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let sq = image::load_from_memory(&square_jpeg(&png, true).unwrap()).unwrap().to_rgb8();
        assert_eq!((270, 270), sq.dimensions());
        assert!(sq.get_pixel(0, 0)[0] > 150 && sq.get_pixel(269, 269)[0] > 150, "no black bar left");
        let big = image::DynamicImage::new_rgb8(1280, 720);
        let mut b = Vec::new();
        big.write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png).unwrap();
        assert_eq!((600, 600), image::load_from_memory(&square_jpeg(&b, false).unwrap()).unwrap().to_rgb8().dimensions());
    }

    #[test]
    fn saving_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("mediadrop-save-{}", crate::storage::now_ms()));
        let a = save(b"1", &dir, "A - B.mp3").unwrap();
        let b = save(b"2", &dir, "A - B.mp3").unwrap();
        assert_eq!("A - B (2).mp3", b.file_name().unwrap().to_str().unwrap());
        assert_eq!(b"1".to_vec(), std::fs::read(a).unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The real yt-dlp and ffmpeg (from PATH) on a short public-domain file of Wikimedia Commons:
/// `cargo test -p mediadrop-core -- --ignored real_ytdlp`.
#[cfg(test)]
#[test]
#[ignore]
fn real_ytdlp_downloads_a_tagged_mp3() {
    let which = |n: &str| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|d| d.join(format!("{n}.exe"))).find(|p| p.is_file())
    };
    let tools = Tools { ytdlp: which("yt-dlp").expect("yt-dlp on PATH"), ffmpeg: which("ffmpeg") };
    let url = "https://upload.wikimedia.org/wikipedia/commons/c/c8/Example.ogg";
    let probe = probe(&tools, url).unwrap();
    let item = match super::links::generic(&probe).unwrap() {
        super::links::LinkContent::Single(i) => i,
        other => panic!("{other:?}"),
    };
    let dir = std::env::temp_dir().join(format!("mediadrop-real-dl-{}", crate::storage::now_ms()));
    let mut stages = Vec::new();
    let saved = download(&tools, &item, &dir, &dir.join("work"), &AtomicBool::new(false), &mut None, &mut |p, s| stages.push((p, s.to_string()))).unwrap();
    assert!(saved.extension().unwrap() == "mp3" && std::fs::metadata(&saved).unwrap().len() > 10_000, "{saved:?}");
    assert!(!dir.join("work").exists());
    assert!(stages.iter().any(|(_, s)| s == "Done"));
    println!("{item:?}\n-> {}", saved.display());
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
mod retry_tests {
    #[test]
    fn only_a_refusal_is_tried_again() {
        assert!(super::refused_by_youtube("unable to download video data: HTTP Error 403: Forbidden"));
        assert!(!super::refused_by_youtube("Video unavailable"));
        assert!(!super::refused_by_youtube("Cancelled"));
    }
}
