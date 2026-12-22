//! Runs the scenarios, each in its own process on a throwaway data folder.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{out_dir, scenarios};

/// The scenarios' names, in order.
pub fn names() -> Vec<&'static str> {
    scenarios::ALL.iter().map(|s| s.name).collect()
}

/// Runs the scenarios (each in its own process, phases sharing a data folder). Returns the exit code.
pub fn drive(which: &[String]) -> i32 {
    let exe = std::env::current_exe().expect("own path");
    // `--selftest-monitor <index|primary>` among the names: which screen the windows go to.
    let mut which: Vec<String> = which.to_vec();
    let mut monitor_spec = None;
    if let Some(i) = which.iter().position(|w| w == "--selftest-monitor") {
        if i + 1 >= which.len() {
            println!("--selftest-monitor wants a screen number or \"primary\"");
            return 2;
        }
        monitor_spec = Some(which[i + 1].clone());
        which.drain(i..i + 2);
    }
    super::monitor::dpi_aware();
    let screens = super::monitor::monitors();
    match super::monitor::choose(monitor_spec.as_deref()) {
        Ok(Some(m)) => println!("Test windows open on screen {} (screens: {}).", m.describe(), screens.len()),
        Ok(None) => println!("One screen only: test windows open where Windows puts them."),
        Err(e) => {
            println!("{e}");
            return 2;
        }
    }
    let which = &which[..];
    let all = names();
    let wanted: Vec<&str> = if which.is_empty() || which.iter().any(|w| w == "all") {
        all.iter().copied().filter(|n| !n.ends_with("-2") && !n.ends_with("-live")).collect()
    } else {
        which.iter().map(String::as_str).collect()
    };
    let real = mediadrop_core::storage::data_dir_default();
    let mut results = Vec::new();
    for name in wanted {
        if !all.contains(&name) {
            println!("unknown scenario {name}; there are: {}", all.join(", "));
            return 2;
        }
        let data = std::env::temp_dir().join(format!("mediadrop-selftest-{name}"));
        let _ = std::fs::remove_dir_all(&data);
        prepare_data_dir(&real, &data);
        let prepared = match name {
            "download" => prepare_download(&data),
            "download-album" => prepare_download(&data).and_then(|()| with_album_lookup(&data)),
            "sync" => prepare_sync(&data),
            "sync-tags" => prepare_sync_tags(&data),
            "sync-send" => prepare_sync_send(&data),
            "sync-late-album" => prepare_sync_tags(&data).and_then(|()| with_album_lookup(&data)),
            "sync-from-phone" => prepare_sync(&data),
            "fix-metadata" => prepare_fix(&data),
            "multi-select" => prepare_select(&data),
            "crossfade" | "crossfade-live" => prepare_tones(&data),
            "empty" => prepare_empty(&data),
            "download-real-live" | "download-album-live" => prepare_real_download(&data).and_then(|()| with_album_lookup(&data)),
            "sync-from-phone-real-live" => prepare_full_copy(&real, &data),
            _ => Ok(()),
        };
        if let Err(e) = prepared {
            println!("=== {name}\nFAIL: {e}");
            results.push((name.to_string(), false));
            let _ = std::fs::remove_dir_all(&data);
            continue;
        }
        // A scenario "x-1" goes on in "x-2" (the app started again on the same data).
        let mut phases = vec![name.to_string()];
        if let Some(base) = name.strip_suffix("-1") {
            phases.push(format!("{base}-2"));
        }
        let mut ok = true;
        for phase in &phases {
            println!("=== {phase}");
            let mut cmd = std::process::Command::new(&exe);
            cmd.args(["--selftest-run", phase, "--data-dir"]).arg(&data);
            if let Some(m) = super::monitor::chosen() {
                cmd.args(["--selftest-monitor", &m.index.to_string()]);
            }
            let status = cmd.status();
            let pass = matches!(status, Ok(s) if s.success());
            ok &= pass;
            results.push((phase.clone(), pass));
            if !pass {
                break;
            }
        }
        let _ = std::fs::remove_dir_all(&data);
        let _ = ok;
    }
    println!();
    println!("Self-test results:");
    for (name, pass) in &results {
        println!("  {} {name}", if *pass { "PASS" } else { "FAIL" });
    }
    println!("Screenshots and logs: {}", out_dir("").display());
    if results.iter().all(|r| r.1) { 0 } else { 1 }
}

/// A throwaway data folder: the real scan cache and covers (read only, to start fast), and
/// settings pointing at the real music folder.
fn prepare_data_dir(real: &Path, data: &Path) {
    let _ = std::fs::create_dir_all(data.join("covers").join("thumbs"));
    for f in ["library.json", "stats.json", "history.log", "history.open"] {
        let _ = std::fs::copy(real.join(f), data.join(f));
    }
    for sub in ["covers", "covers/thumbs"] {
        if let Ok(rd) = std::fs::read_dir(real.join(sub)) {
            for e in rd.flatten() {
                if e.path().is_file() {
                    let _ = std::fs::copy(e.path(), data.join(sub).join(e.file_name()));
                }
            }
        }
    }
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = mediadrop_core::storage::default_music_root();
    prefs.volume = 0.0;
    // Not paired: the copy must not answer the real phone's requests.
    prefs.pairing = None;
    // No question to the real MusicBrainz; "download-album" has a stand-in.
    prefs.album_lookup = false;
    let _ = prefs.save(data);
}

/// The download scenario writes songs: it gets its own music folder (copies of three songs of
/// the real one, in a "Rock" folder), and yt-dlp is the stand-in (this exe, copied as yt-dlp.exe).
fn prepare_download(data: &Path) -> Result<(), String> {
    let music = data.join("music");
    let rock = music.join("Rock");
    std::fs::create_dir_all(&rock).map_err(|e| e.to_string())?;
    let mp3 = smallest_mp3(3)?;
    // The three smallest: copies go to Rock, the smallest is also what the fake yt-dlp "downloads".
    for (_, p) in mp3.iter().take(3) {
        std::fs::copy(p, rock.join(p.file_name().unwrap())).map_err(|e| e.to_string())?;
    }
    let bin = data.join("bin");
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    std::fs::copy(&mp3[0].1, bin.join("fake-audio.mp3")).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::copy(&exe, bin.join("yt-dlp.exe")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(data.join("library.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = music.to_string_lossy().into_owned();
    prefs.ytdlp_path = bin.join("yt-dlp.exe").to_string_lossy().into_owned();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The `n` smallest MP3 files of the real music folder, with distinct names (only read).
fn smallest_mp3(n: usize) -> Result<Vec<(u64, PathBuf)>, String> {
    let mut mp3: Vec<(u64, PathBuf)> = Vec::new();
    let root = mediadrop_core::storage::default_music_root();
    collect_mp3(Path::new(&root), &mut mp3, 0);
    mp3.sort();
    // Distinct names (the same file name can sit in two folders).
    let mut seen = std::collections::HashSet::new();
    mp3.retain(|(_, p)| seen.insert(p.file_name().map(|n| n.to_ascii_lowercase())));
    if mp3.len() < n {
        return Err(format!("this scenario needs {n} MP3 files in {root}"));
    }
    mp3.truncate(n);
    Ok(mp3)
}

/// The sync scenario: a music folder of its own (three copied songs in "Rock") and a phone's
/// folder for the fake phone (one of those three, plus one song only the phone has, and a
/// deletion made in the phone app of another of the three).
fn prepare_sync(data: &Path) -> Result<(), String> {
    let mp3 = smallest_mp3(4)?;
    let name = |i: usize| mp3[i].1.file_name().unwrap().to_owned();
    let music = data.join("music");
    let phone = data.join("phone");
    for d in [music.join("Rock"), phone.join("Music").join("Rock"), phone.join("Music").join("Phone downloads"), phone.join("files")] {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    for i in 0..3 {
        std::fs::copy(&mp3[i].1, music.join("Rock").join(name(i))).map_err(|e| e.to_string())?;
    }
    std::fs::copy(&mp3[0].1, phone.join("Music").join("Rock").join(name(0))).map_err(|e| e.to_string())?;
    std::fs::copy(&mp3[3].1, phone.join("Music").join("Phone downloads").join(name(3))).map_err(|e| e.to_string())?;
    std::fs::write(phone.join("files").join("deleted.txt"), format!("Rock/{}\n", name(1).to_string_lossy())).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(data.join("library.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = music.to_string_lossy().into_owned();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The albums-and-covers sync: the same ten songs (copies of one, under made-up names) here and on
/// the fake phone, tagged like the downloader does, without an album.
fn prepare_sync_tags(data: &Path) -> Result<(), String> {
    let sound = std::fs::read(&smallest_mp3(1)?[0].1).map_err(|e| e.to_string())?;
    let mut grey = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 64, image::Rgb([60, 60, 60])))
        .write_to(&mut std::io::Cursor::new(&mut grey), image::ImageFormat::Jpeg)
        .map_err(|e| e.to_string())?;
    let music = data.join("music");
    let phone = data.join("phone");
    std::fs::create_dir_all(phone.join("files")).map_err(|e| e.to_string())?;
    for dir in [music.join("Rock"), phone.join("Music").join("Rock")] {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for i in 1..=10 {
            let title = format!("Test Song {i:02}");
            let bytes = mediadrop_core::download::id3::retag(&sound, &title, "Test Artist", "", Some(&grey));
            std::fs::write(dir.join(format!("Test Artist - {title}.mp3")), bytes).map_err(|e| e.to_string())?;
        }
    }
    let _ = std::fs::remove_file(data.join("library.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = music.to_string_lossy().into_owned();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The send-to-phone scenario: this PC and the fake phone have the same two songs in "Rock";
/// a third is kept aside to be dropped in later; yt-dlp is the stand-in.
fn prepare_sync_send(data: &Path) -> Result<(), String> {
    prepare_download(data)?;
    let mp3 = smallest_mp3(4)?;
    let rock = data.join("music").join("Rock");
    let phone_rock = data.join("phone").join("Music").join("Rock");
    std::fs::create_dir_all(&phone_rock).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(data.join("phone").join("files")).map_err(|e| e.to_string())?;
    // Two songs on both sides; the third copy prepare_download made is set aside.
    let name = |i: usize| mp3[i].1.file_name().unwrap().to_owned();
    std::fs::rename(rock.join(name(2)), data.join("new-song.mp3")).map_err(|e| e.to_string())?;
    for i in 0..2 {
        std::fs::copy(&mp3[i].1, phone_rock.join(name(i))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A copy of the whole real profile (likes, playlists, stats and settings: the real phone's merge
/// must find this PC as it is), with the real music folder and no pairing.
fn prepare_full_copy(real: &Path, data: &Path) -> Result<(), String> {
    for f in ["prefs.json", "playlists.json", "loudness.json", "queue.json"] {
        if real.join(f).exists() {
            std::fs::copy(real.join(f), data.join(f)).map_err(|e| format!("{f}: {e}"))?;
        }
    }
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = mediadrop_core::storage::default_music_root();
    prefs.volume = 0.0;
    prefs.pairing = None;
    prefs.save(data).map_err(|e| e.to_string())
}

/// The fix-metadata scenario: three copied songs in "Rock" of a music folder of its own, tagged
/// like the downloader does (a 16:9 video thumbnail as cover, no album): "Roxanne (Official
/// Video)" by The Police, "Halo" by Beyoncé with an album name already, and one MusicBrainz knows
/// nothing about.
fn prepare_fix(data: &Path) -> Result<(), String> {
    let mp3 = smallest_mp3(3)?;
    let rock = data.join("music").join("Rock");
    std::fs::create_dir_all(&rock).map_err(|e| e.to_string())?;
    let mut thumb = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 36, image::Rgb([40, 40, 40])))
        .write_to(&mut std::io::Cursor::new(&mut thumb), image::ImageFormat::Jpeg)
        .map_err(|e| e.to_string())?;
    let songs = [("Roxanne (Official Video).mp3", "Roxanne (Official Video)", "The Police", ""), ("Halo.mp3", "Halo", "Beyoncé", "My Album"), ("Mystery.mp3", "Mystery Song", "Nobody Known", "")];
    for (i, (file, title, artist, album)) in songs.iter().enumerate() {
        let bytes = std::fs::read(&mp3[i].1).map_err(|e| e.to_string())?;
        let out = mediadrop_core::download::id3::retag(&bytes, title, artist, album, Some(&thumb));
        std::fs::write(rock.join(file), out).map_err(|e| e.to_string())?;
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + i as u64 * 86_400);
        std::fs::File::options().write(true).open(rock.join(file)).and_then(|f| f.set_modified(t)).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(data.join("library.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = data.join("music").to_string_lossy().into_owned();
    prefs.liked.clear();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The crossfade scenarios: three made-up steady tones of 14 s, in their own music folder.
fn prepare_tones(data: &Path) -> Result<(), String> {
    let dir = data.join("music").join("Tones");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, hz, level) in [("A", 440.0, 0.8f32), ("B", 587.0, 0.5), ("C", 698.0, 0.6)] {
        const RATE: u32 = 44_100;
        let mut pcm = Vec::new();
        for i in 0..RATE * 14 {
            let s = (i as f32 / RATE as f32 * hz * std::f32::consts::TAU).sin() * level * 32_767.0;
            pcm.extend((s as i16).to_le_bytes().repeat(2));
        }
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + pcm.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        wav.extend(RATE.to_le_bytes());
        wav.extend((RATE * 4).to_le_bytes());
        wav.extend(b"\x04\0\x10\0data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);
        std::fs::write(dir.join(format!("Tester - Tone {name}.wav")), wav).map_err(|e| e.to_string())?;
    }
    for f in ["library.json", "queue.json", "stats.json", "history.log", "history.open"] {
        let _ = std::fs::remove_file(data.join(f));
    }
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = data.join("music").to_string_lossy().into_owned();
    prefs.liked.clear();
    prefs.hidden.clear();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The multi-select scenario deletes songs: five copies under made-up names, in its own folder.
fn prepare_select(data: &Path) -> Result<(), String> {
    let mp3 = smallest_mp3(3)?;
    let rock = data.join("music").join("Rock");
    std::fs::create_dir_all(&rock).map_err(|e| e.to_string())?;
    for (i, name) in ["One", "Two", "Three", "Four", "Five"].iter().enumerate() {
        let bytes = std::fs::read(&mp3[i % mp3.len()].1).map_err(|e| e.to_string())?;
        std::fs::write(rock.join(format!("{name}.mp3")), mediadrop_core::download::id3::retag(&bytes, name, "Tester", "", None)).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(data.join("library.json"));
    let _ = std::fs::remove_file(data.join("queue.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = data.join("music").to_string_lossy().into_owned();
    prefs.liked.clear();
    prefs.hidden.clear();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The empty-states scenario: the music folder is missing; an empty one is there to pick.
fn prepare_empty(data: &Path) -> Result<(), String> {
    std::fs::create_dir_all(data.join("Empty music")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(data.join("library.json"));
    let _ = std::fs::remove_file(data.join("queue.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = data.join("Missing music").to_string_lossy().into_owned();
    prefs.liked.clear();
    prefs.save(data).map_err(|e| e.to_string())
}

/// The real-download scenario: a music folder of its own (one copied song) and the real yt-dlp.
fn prepare_real_download(data: &Path) -> Result<(), String> {
    let rock = data.join("music").join("Rock");
    std::fs::create_dir_all(&rock).map_err(|e| e.to_string())?;
    let (_, p) = smallest_mp3(1)?.remove(0);
    std::fs::copy(&p, rock.join(p.file_name().unwrap())).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(data.join("library.json"));
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.root = data.join("music").to_string_lossy().into_owned();
    prefs.save(data).map_err(|e| e.to_string())
}

fn with_album_lookup(data: &Path) -> Result<(), String> {
    let mut prefs = mediadrop_core::prefs::Prefs::load(data);
    prefs.album_lookup = true;
    prefs.save(data).map_err(|e| e.to_string())
}

fn collect_mp3(dir: &Path, out: &mut Vec<(u64, PathBuf)>, depth: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && depth < 3 {
            collect_mp3(&p, out, depth + 1);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp3")) {
            out.push((e.metadata().map(|m| m.len()).unwrap_or(u64::MAX), p));
        }
    }
}

/// Stops a hung self-test.
pub fn watchdog(limit: Duration) {
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        println!("FAIL: the scenario took more than {} s", limit.as_secs());
        std::process::exit(3);
    });
}

