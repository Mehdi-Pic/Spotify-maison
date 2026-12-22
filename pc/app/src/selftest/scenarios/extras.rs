//! Milestone 3: lyrics, loudness normalization, downloads and backups.

use std::path::{Path, PathBuf};

use mediadrop_core::download::queue::JobState;
use mediadrop_core::lyrics::{Lyrics, LyricsStore};
use mediadrop_core::model::ALL_SONGS_ID;
use serde_json::json;

use super::{open_all_songs, row, secs, songs, start};
use crate::app::{App, RightView, Route};
use crate::downloads::Preview;
use crate::selftest::{check, ensure, setup, shot, t, wait_for, Step};

fn last_toast(a: &App) -> String {
    a.toasts.last().map(|(s, _)| s.clone()).unwrap_or_default()
}

// ---- Lyrics -------------------------------------------------------------------------------------

/// Made-up synced lyrics, one line every 5 s (a fixture in the throwaway cache: no network).
fn fixture_lines() -> String {
    let mut s = String::new();
    for i in 0..14 {
        let text = match i {
            3 => String::new(),
            6 => "A longer fixture line that has to wrap over two lines in the panel".to_string(),
            _ => format!("Fixture line {}", i + 1),
        };
        s.push_str(&format!("[00:{:02}.00] {text}\n", i * 5));
    }
    s
}

pub(super) fn lyrics(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 3)?;
    let (k0, k1, k2) = (s[0].key.clone(), s[1].key.clone(), s[2].key.clone());
    let mut v = vec![setup("lyrics fixtures in the cache: synced, none, plain", move |a| {
        let store = LyricsStore::new(&a.dir);
        store.put(&k0, Some(&json!({ "syncedLyrics": fixture_lines(), "plainLyrics": "", "instrumental": false })));
        store.put(&k1, None);
        store.put(&k2, Some(&json!({ "syncedLyrics": "", "plainLyrics": "Plain fixture words\nwithout any timing\n\nSecond verse", "instrumental": false })));
    })];
    v.extend(open_all_songs());
    v.extend(start(&s[0]));
    v.push(Step::Click(t("pill:Lyrics")));
    v.push(wait_for("synced lyrics are shown", 5, |a| a.right == RightView::Lyrics && matches!(a.lyrics.state, Some(Lyrics::Synced(_)))));
    v.push(Step::Sees(t("Lyric 4: ♪")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("synced"));
    // Click line 9 (40 s): the song plays from there and the line is the current one.
    v.push(Step::Click(t("Lyric 9: Fixture line 9")));
    v.push(wait_for("the song jumped to 0:40", 5, |a| (40_000..43_000).contains(&a.player.position_ms())));
    v.push(check("still playing, same song", {
        let p = s[0].path.clone();
        move |a| ensure(a.player.playing && a.player.current_path() == Some(p.as_str()), || "the click changed more than the position".into())
    }));
    v.push(wait_for("the view followed: line 9 is current", 5, |a| a.lyrics.scrolled == Some(8)));
    v.push(Step::Wait(secs(1)));
    v.push(shot("after-click-line-9"));
    // Back up by hand, then an earlier line.
    v.push(Step::Scroll(t("Lyric 9: Fixture line 9"), -800.0));
    v.push(Step::Wait(secs(1)));
    v.push(Step::Click(t("Lyric 3: Fixture line 3")));
    v.push(wait_for("the song jumped back to 0:10", 5, |a| (10_000..13_000).contains(&a.player.position_ms())));
    v.push(wait_for("line 3 is current", 5, |a| a.lyrics.scrolled == Some(2)));
    v.push(shot("after-click-line-3"));
    v.extend(start(&s[1]));
    v.push(wait_for("no lyrics for this song", 5, |a| a.lyrics.state == Some(Lyrics::NotFound)));
    v.push(shot("not-found"));
    v.extend(start(&s[2]));
    v.push(wait_for("plain lyrics", 5, |a| matches!(a.lyrics.state, Some(Lyrics::Plain(_)))));
    v.push(shot("plain"));
    Ok(v)
}

// ---- Normalization ------------------------------------------------------------------------------

pub(super) fn normalize(app: &App) -> Result<Vec<Step>, String> {
    // A song loud enough to be turned down (most are louder than -14 LUFS).
    let view = app.find(ALL_SONGS_ID).ok_or("no All Songs")?;
    let ffmpeg = crate::tools::find("ffmpeg", &app.prefs.ffmpeg_path);
    let cache = app.dir.join("cache").join("audio");
    let mut pick = None;
    for t in view.tracks.iter().take(9).filter(|t| t.duration_ms >= 60_000) {
        let lufs = crate::loudness::measure(&t.path, t.duration_ms as u64, ffmpeg.as_deref(), &cache);
        if lufs > -13.0 {
            pick = Some((t.clone(), lufs));
            break;
        }
    }
    let (song, lufs) = pick.ok_or("no song louder than -13 LUFS in the first rows of All Songs")?;
    let want = mediadrop_core::loudness::volume_for(lufs);
    let key = song.key.clone();
    let mut v = vec![check("normalization is on by default", |a| ensure(a.prefs.normalize, || "off".into()))];
    v.extend(open_all_songs());
    v.extend(start(&song));
    v.push(wait_for(format!("“{}” measured ({lufs:.1} LUFS) and turned down to {want:.2}", song.title), 30, move |a| (a.player.norm_gain - want).abs() < 0.01));
    v.push(check("loudness.json has it, in the Android format", move |a| {
        let text = std::fs::read_to_string(a.dir.join("loudness.json")).map_err(|e| e.to_string())?;
        let o: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        ensure(o[&key].is_string(), || format!("no string entry for the song in {}", &text[..text.len().min(200)]))
    }));
    v.push(Step::Click(t("Settings")));
    v.push(wait_for("settings", 5, |a| *a.route() == Route::Settings));
    v.push(Step::Sees(t("Same volume for every song")));
    v.push(shot("settings-on"));
    v.push(Step::Click(t("Same volume for every song")));
    v.push(wait_for("off: full volume", 5, |a| !a.prefs.normalize && (a.player.norm_gain - 1.0).abs() < 1e-4));
    v.push(shot("settings-off"));
    v.push(Step::Click(t("Same volume for every song")));
    v.push(wait_for("on again: turned down again", 5, move |a| a.prefs.normalize && (a.player.norm_gain - want).abs() < 0.01));
    v.push(wait_for("the library is being measured in the background", 30, |a| a.loud.store.lock().unwrap().values.len() >= 3));
    Ok(v)
}

// ---- Downloads ----------------------------------------------------------------------------------

fn root(a: &App) -> PathBuf {
    PathBuf::from(&a.prefs.root)
}

fn jobs_where(a: &App, f: impl Fn(&mediadrop_core::download::queue::DownloadJob) -> bool) -> usize {
    a.dl.snapshot().iter().filter(|j| f(j)).count()
}

fn tag_title(path: &Path) -> Result<String, String> {
    use lofty::file::TaggedFileExt;
    use lofty::tag::Accessor;
    let f = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let tag = f.primary_tag().ok_or("no tag")?;
    Ok(format!("{} / {}", tag.title().unwrap_or_default(), tag.artist().unwrap_or_default()))
}

fn type_link(link: &str) -> Vec<Step> {
    vec![
        Step::Click(t("Download search")),
        Step::Key(egui::Key::A, egui::Modifiers::CTRL),
        Step::Type(link.to_string()),
    ]
}

pub(super) fn download(app: &App) -> Result<Vec<Step>, String> {
    if app.lib.tracks.len() != 3 {
        return Err(format!("expected the 3 copied songs, the library has {}", app.lib.tracks.len()));
    }
    let rock: Vec<String> = app.lib.tracks.keys().cloned().collect();
    let mut v = vec![check("the music folder is the temp copy, yt-dlp the stand-in", |a| {
        ensure(a.prefs.root.contains("mediadrop-selftest-download") && a.tools().is_some_and(|t| t.ytdlp.ends_with("bin\\yt-dlp.exe")), || format!("root {} tools {:?}", a.prefs.root, a.tools()))
    })];
    v.push(Step::Click(t("Download music")));
    v.push(wait_for("the download dialog", 5, |a| a.dl.open));
    v.push(Step::Wait(secs(1)));
    v.push(shot("empty"));

    // A link: read by (fake) yt-dlp, title split from "Artist - Title (Official Video)".
    v.extend(type_link("https://example.com/fake-song"));
    v.push(wait_for("the link is read", 10, |a| matches!(&a.dl.preview, Preview::Song { item, from_link: true } if item.title == "Fake Song" && item.artist == "Selftest Artist")));
    v.push(Step::Sees(t("Download")));
    v.push(Step::Sees(t("Save to")));
    v.push(shot("link-preview"));
    v.push(Step::Click(t("Download")));
    v.push(Step::Sees(t("Job running: Fake Song")));
    v.push(shot("downloading"));
    v.push(wait_for("downloaded", 30, |a| jobs_where(a, |j| matches!(j.state, JobState::Done { .. })) == 1));
    v.push(check("saved as “Selftest Artist - Fake Song.mp3”, tagged", |a| {
        let f = root(a).join("Selftest Artist - Fake Song.mp3");
        ensure(f.exists(), || format!("{} missing", f.display()))?;
        let tags = tag_title(&f)?;
        ensure(tags == "Fake Song / Selftest Artist", || format!("tags: {tags}"))
    }));
    v.push(wait_for("in the library after the rescan", 15, |a| a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.push(Step::Sees(t("Job: Fake Song — Added to Unsorted")));
    v.push(shot("downloaded"));

    // The same link again: the dialog warns, the button says so.
    v.extend(type_link("https://example.com/fake-song"));
    v.push(wait_for("the link is read again", 10, |a| matches!(a.dl.preview, Preview::Song { .. })));
    v.push(Step::Sees(t("Already in Unsorted")));
    v.push(Step::Sees(t("Download anyway")));
    v.push(shot("duplicate-warning"));
    // To an app playlist: the library's copy is added instead of a new download.
    v.push(setup("an app playlist “Selftest mix”", |a| {
        a.users.create("Selftest mix", &[]);
        a.invalidate();
    }));
    v.push(Step::Click(t("Save to")));
    v.push(Step::Click(t("Save to: Selftest mix")));
    v.push(Step::Sees(t("Add to Selftest mix")));
    v.push(shot("target-app-playlist"));
    v.push(Step::Click(t("Add to Selftest mix")));
    v.push(wait_for("skipped and added from the library", 10, |a| {
        a.dl.snapshot().iter().any(|j| matches!(&j.state, JobState::Skipped { reason } if reason == "Already in your library: added to Selftest mix"))
    }));
    v.push(check("“Selftest mix” has the song, one file only", |a| {
        let p = a.users.all.iter().find(|p| p.name == "Selftest mix").ok_or("no playlist")?;
        let n = std::fs::read_dir(root(a)).map_err(|e| e.to_string())?.flatten().filter(|e| e.file_name().to_string_lossy().contains("Fake Song")).count();
        ensure(p.keys.len() == 1 && n == 1, || format!("{} keys, {n} files", p.keys.len()))
    }));

    // A playlist link: a new app playlist; one song fails (removed video) and can be retried.
    v.extend(type_link("https://example.com/playlist/fake"));
    v.push(wait_for("the playlist is read", 10, |a| matches!(&a.dl.preview, Preview::Collection { items, .. } if items.len() == 2)));
    v.push(Step::Sees(t("Get 2 songs")));
    v.push(shot("playlist-preview"));
    v.push(Step::Click(t("Get 2 songs")));
    v.push(wait_for("one done, one failed", 40, |a| {
        a.dl.snapshot().iter().any(|j| j.item.title == "First Fake" && matches!(j.state, JobState::Done { .. }))
            && a.dl.snapshot().iter().any(|j| j.item.title == "Broken Fake" && matches!(&j.state, JobState::Failed { reason } if reason.contains("Video unavailable")))
    }));
    v.push(wait_for("“Fake playlist” holds the downloaded song", 15, |a| {
        a.users.all.iter().find(|p| p.name == "Fake playlist").is_some_and(|p| p.keys.len() == 1)
    }));
    v.push(Step::Sees(t("Retry Broken Fake")));
    v.push(shot("one-failed"));
    v.push(Step::Click(t("Retry Broken Fake")));
    v.push(wait_for("retried: failed again (the video is gone)", 15, |a| {
        a.dl.snapshot().iter().any(|j| j.item.title == "Broken Fake" && matches!(j.state, JobState::Failed { .. }))
    }));

    // Cancel a download that takes long: nothing is left behind.
    v.extend(type_link("https://example.com/slow"));
    v.push(wait_for("the slow link is read", 10, |a| matches!(&a.dl.preview, Preview::Song { item, .. } if item.title == "Slow Fake")));
    v.push(Step::Sees(t("Download")));
    v.push(Step::Wait(std::time::Duration::from_millis(400)));
    v.push(Step::Click(t("Download")));
    v.push(wait_for("it runs", 10, |a| a.dl.snapshot().iter().any(|j| j.item.title == "Slow Fake" && matches!(j.state, JobState::Running { progress, .. } if progress > 0.05))));
    v.push(shot("slow-running"));
    v.push(Step::Click(t("Cancel Slow Fake")));
    v.push(wait_for("cancelled", 10, |a| a.dl.snapshot().iter().any(|j| j.item.title == "Slow Fake" && j.state == JobState::Cancelled)));
    v.push(Step::Wait(secs(2)));
    v.push(check("no file left for the cancelled song", |a| {
        let left: Vec<String> = std::fs::read_dir(root(a)).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("Slow")).collect();
        ensure(left.is_empty(), || format!("left: {left:?}"))
    }));
    v.push(Step::Sees(t("Clear")));
    v.push(shot("cancelled"));
    v.push(Step::Click(t("Clear")));
    v.push(wait_for("finished jobs cleared", 5, |a| a.dl.snapshot().is_empty()));

    // yt-dlp missing: a clear message, in the dialog and in Settings.
    v.push(setup("yt-dlp set to a file that does not exist", |a| {
        a.prefs.ytdlp_path = a.dir.join("bin").join("missing").join("yt-dlp.exe").to_string_lossy().into_owned();
    }));
    v.extend(type_link("https://example.com/fake-song"));
    v.push(wait_for("the link can't be read", 10, |a| matches!(&a.dl.preview, Preview::LinkFailed(r) if r.contains("yt-dlp"))));
    v.push(shot("ytdlp-missing"));
    v.push(Step::Click(t("Close downloads")));
    v.push(wait_for("the dialog closed", 5, |a| !a.dl.open));
    v.push(Step::Click(t("Settings")));
    v.push(wait_for("settings", 5, |a| *a.route() == Route::Settings));
    v.push(Step::Scroll(t("Page"), 300.0));
    v.push(Step::Sees(t("yt-dlp: Not found")));
    v.push(shot("settings-ytdlp-missing"));
    v.push(check("the three original songs are untouched", move |a| {
        ensure(rock.iter().all(|p| Path::new(p).exists()), || "a copied song is gone".into())?;
        ensure(a.lib.tracks.len() == 5, || format!("{} songs, expected 3 + 2 downloads", a.lib.tracks.len()))
    }));
    Ok(v)
}

// ---- Backup -------------------------------------------------------------------------------------

pub(super) fn backup(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 1)?;
    let (path, key, label) = (s[0].path.clone(), s[0].key.clone(), row(&s[0]));
    let mut v = vec![];
    let (p1, k1) = (path.clone(), key.clone());
    v.push(setup(format!("“{}” liked, in a playlist “Backup mix”; file dialogs answer with a file in the data folder", s[0].title), move |a| {
        if !mediadrop_core::marks::is_liked(&a.lib, &a.prefs, &p1) {
            mediadrop_core::marks::toggle_like(&a.lib, &mut a.prefs, &p1);
        }
        a.users.create("Backup mix", std::slice::from_ref(&k1));
        a.invalidate();
        *crate::tools::PICK_OVERRIDE.lock().unwrap() = Some(a.dir.join("backup-test.json"));
    }));
    v.push(Step::Click(t("Settings")));
    v.push(wait_for("settings", 5, |a| *a.route() == Route::Settings));
    v.push(Step::Scroll(t("Page"), 500.0));
    v.push(Step::Sees(t("Save backup")));
    v.push(Step::Click(t("Save backup")));
    v.push(wait_for("“Backup saved”", 5, |a| last_toast(a) == "Backup saved"));
    let k2 = key.clone();
    v.push(check("the file is a backup with the like and the playlist", move |a| {
        let o: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(a.dir.join("backup-test.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        ensure(o["format"] == "mediadrop-music-backup" && o["version"] == 2 && o["liked_at"][&k2].as_i64().is_some_and(|t| t > 0), || "wrong format".into())?;
        ensure(o["liked"].as_array().is_some_and(|l| l.iter().any(|x| x == k2.as_str())), || "like missing".into())?;
        ensure(o["playlists"].as_array().is_some_and(|l| l.iter().any(|p| p["name"] == "Backup mix")), || "playlist missing".into())
    }));
    v.push(shot("saved"));
    let p3 = path.clone();
    v.push(setup("the like and the playlist are removed (dated, as by the user)", move |a| {
        a.prefs.set_liked(vec![]);
        let ids: Vec<String> = a.users.all.iter().map(|p| p.id.clone()).collect();
        ids.iter().for_each(|id| a.users.delete(id));
        a.invalidate();
        let _ = &p3;
    }));
    v.push(Step::Click(t("Restore")));
    v.push(wait_for("restored", 5, |a| last_toast(a) == "Restored 1 liked songs and 1 playlists"));
    let (p4, k4) = (path.clone(), key.clone());
    v.push(check("the like and the playlist are back", move |a| {
        ensure(mediadrop_core::marks::is_liked(&a.lib, &a.prefs, &p4), || "not liked".into())?;
        ensure(a.users.all.iter().any(|p| p.name == "Backup mix" && p.keys == vec![k4.clone()]), || "no playlist".into())
    }));
    v.push(shot("restored"));
    v.push(Step::Click(t("Restore")));
    v.push(Step::Wait(secs(1)));
    v.push(check("restoring twice adds nothing", |a| {
        ensure(a.users.all.len() == 1 && a.prefs.liked.len() == 1, || format!("{} playlists, {} likes", a.users.all.len(), a.prefs.liked.len()))
    }));
    v.push(setup("the file dialog answers with a file that is not a backup", |a| {
        *crate::tools::PICK_OVERRIDE.lock().unwrap() = Some(a.dir.join("prefs.json"));
    }));
    v.push(Step::Click(t("Restore")));
    v.push(wait_for("refused", 5, |a| last_toast(a) == "Restore failed: This file is not a MediaDrop Music backup"));
    v.push(shot("not-a-backup"));
    v.push(Step::Click(t("Liked Songs")));
    v.push(Step::Sees(t(label)));
    Ok(v)
}

/// Needs the internet (YouTube Music search); not part of `all`. Nothing is downloaded.
pub(super) fn download_live(_app: &App) -> Result<Vec<Step>, String> {
    let mut v = vec![Step::Click(t("Download music")), wait_for("the download dialog", 5, |a| a.dl.open)];
    v.push(Step::Click(t("Download search")));
    v.push(Step::Type("Roxanne The Police".into()));
    v.push(wait_for("YouTube Music answered", 20, |a| a.dl.results.len() >= 3 && matches!(a.dl.preview, Preview::Song { .. })));
    v.push(Step::Wait(secs(3)));
    v.push(shot("search-results"));
    let second = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let s2 = second.clone();
    v.push(setup("remember the second result", move |a| *s2.borrow_mut() = a.dl.results[1].title.clone()));
    let s3 = second.clone();
    v.push(Step::Click(crate::selftest::dynamic(move |_| format!("Result: {}", s3.borrow()))));
    let s4 = second.clone();
    v.push(wait_for("the second result is the one shown", 5, move |a| matches!(&a.dl.preview, Preview::Song { item, .. } if item.title == *s4.borrow())));
    v.push(Step::Wait(secs(2)));
    v.push(shot("other-result-chosen"));
    Ok(v)
}

// ---- Empty and error states ---------------------------------------------------------------------

/// The driver points the music folder at one that does not exist (see `prepare_empty`).
pub(super) fn empty(app: &App) -> Result<Vec<Step>, String> {
    let empty_dir = app.dir.join("Empty music");
    ensure(app.lib.tracks.is_empty() && empty_dir.is_dir(), || "run through the driver: it prepares the folders".into())?;
    let mut v = vec![];
    v.push(Step::Sees(t("Open Settings")));
    v.push(check("the missing folder is reported", |a| {
        ensure(a.scan_problem == mediadrop_core::model::ScanProblem::FolderMissing, || format!("{:?}", a.scan_problem))
    }));
    v.push(shot("folder-missing"));
    v.push(Step::Click(t("Open Settings")));
    v.push(wait_for("settings", 5, |a| *a.route() == Route::Settings));
    v.push(shot("settings-folder-missing"));
    v.push(Step::Click(t("Music folder path")));
    v.push(Step::Key(egui::Key::A, egui::Modifiers::CTRL));
    v.push(Step::Type(empty_dir.to_string_lossy().into_owned()));
    v.push(Step::Click(t("Apply")));
    let d = empty_dir.to_string_lossy().into_owned();
    v.push(wait_for("the empty folder scanned", 10, move |a| !a.scanning && a.prefs.root == d && a.scan_problem == mediadrop_core::model::ScanProblem::None));
    v.push(Step::Click(t("Home")));
    v.push(Step::Sees(t("Open Settings")));
    v.push(shot("folder-empty"));
    v.push(Step::Click(t("Liked Songs")));
    v.push(wait_for("Liked Songs", 5, |a| *a.route() == Route::Playlist(mediadrop_core::model::LIKED_ID.into())));
    v.push(shot("liked-empty"));
    v.push(Step::Click(t("Create playlist")));
    v.push(wait_for("the new playlist dialog", 5, |a| a.dialog.is_some()));
    v.push(Step::Click(t("Playlist name")));
    v.push(Step::Type("Road trip".into()));
    v.push(Step::Click(t("Create")));
    v.push(wait_for("the new playlist page", 5, |a| a.users.all.iter().any(|p| p.name == "Road trip") && matches!(a.route(), Route::Playlist(_))));
    v.push(Step::Wait(secs(1)));
    v.push(shot("playlist-empty"));
    v.push(Step::Click(t("Search")));
    v.push(Step::Type("zzqx".into()));
    v.push(wait_for("search", 5, |a| *a.route() == Route::Search));
    v.push(Step::Wait(secs(1)));
    v.push(shot("no-results"));
    v.push(Step::Click(t("pill:Queue")));
    v.push(wait_for("the queue panel", 5, |a| a.right == RightView::Queue));
    v.push(shot("queue-empty"));
    v.push(Step::Click(t("pill:Lyrics")));
    v.push(wait_for("the lyrics panel", 5, |a| a.right == RightView::Lyrics));
    v.push(shot("lyrics-nothing-playing"));
    Ok(v)
}

// ---- Sound reaching the output device -----------------------------------------------------------

static PEAKS: std::sync::Mutex<Vec<f32>> = std::sync::Mutex::new(Vec::new());

/// Measures the peak level of the app's audio session for 2 s from `at_ms` in the song
/// (meter.ps1 in PowerShell; the song is put back at `at_ms` when the meter is ready).
fn measure_peak(label: &'static str, at_ms: u64) -> Vec<Step> {
    let dir = std::env::temp_dir().join(format!("mediadrop-meter-{}", std::process::id()));
    let (d1, d2, d3) = (dir.clone(), dir.clone(), dir.clone());
    vec![
        setup(format!("start the audio meter ({label})"), move |a| {
            let _ = std::fs::remove_dir_all(&d1);
            let _ = std::fs::create_dir_all(&d1);
            let script = a.dir.join("meter.ps1");
            let _ = std::fs::write(&script, include_str!("../meter.ps1"));
            let dir = d1.clone();
            std::thread::spawn(move || {
                let _ = std::process::Command::new("powershell")
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(&script)
                    .arg(std::process::id().to_string())
                    .arg("2")
                    .arg(&dir)
                    .status();
            });
        }),
        wait_for(format!("the meter is ready ({label})"), 30, move |_| d2.join("ready").exists() || d2.join("peak.json").exists()),
        setup(format!("back to {:.0} s, measure 2 s ({label})", at_ms as f32 / 1000.0), move |a| {
            a.player.seek(at_ms);
            let _ = std::fs::write(d3.join("go"), "go");
        }),
        wait_for(format!("the meter's reading ({label})"), 15, {
            let d = dir.clone();
            move |_| d.join("peak.json").exists()
        }),
        check(format!("non-silent samples reached the device ({label})"), move |_| {
            let text = std::fs::read_to_string(dir.join("peak.json")).map_err(|e| e.to_string())?;
            let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("{e}: {text}"))?;
            println!("    audio meter ({label}): {v}");
            let _ = std::fs::remove_dir_all(&dir);
            ensure(v["error"].is_null(), || format!("meter: {}", v["error"]))?;
            let peak = v["peak"].as_f64().unwrap_or(0.0) as f32;
            let loud = v["loud"].as_f64().unwrap_or(0.0);
            ensure(peak > 0.002 && loud > 20.0, || format!("silence: peak {peak}, {loud} loud readings"))?;
            PEAKS.lock().unwrap().push(peak);
            Ok(())
        }),
    ]
}

/// Plays a loud song at about 3 % for 2 s with "Same volume" off, then on, and reads the peak
/// level Windows sees for the app: sound reaches the device, and normalization scales it by the
/// song's gain.
pub(super) fn audio_live(app: &App) -> Result<Vec<Step>, String> {
    let view = app.find(ALL_SONGS_ID).ok_or("no All Songs")?;
    let ffmpeg = crate::tools::find("ffmpeg", &app.prefs.ffmpeg_path);
    let cache = app.dir.join("cache").join("audio");
    let mut pick = None;
    for t in view.tracks.iter().take(20).filter(|t| t.duration_ms >= 90_000) {
        let lufs = crate::loudness::measure(&t.path, t.duration_ms as u64, ffmpeg.as_deref(), &cache);
        if lufs > -11.0 {
            pick = Some((t.clone(), lufs));
            break;
        }
    }
    let (song, lufs) = pick.ok_or("no song louder than -11 LUFS in the first rows of All Songs")?;
    let want = mediadrop_core::loudness::volume_for(lufs);
    const LEVEL: f32 = 0.03;
    let at = 45_000;
    let mut v = vec![setup("“Same volume” off", |a| a.set_normalize(false))];
    v.extend(open_all_songs());
    v.extend(start(&song));
    v.push(setup(format!("volume at {:.0} %", LEVEL * 100.0), |a| a.player.set_volume(LEVEL.sqrt())));
    v.push(wait_for("full gain", 5, |a| (a.player.norm_gain - 1.0).abs() < 1e-4));
    v.extend(measure_peak("off", at));
    v.push(setup("“Same volume” on", |a| a.set_normalize(true)));
    v.push(wait_for(format!("“{}” ({lufs:.1} LUFS) turned down to {want:.3}", song.title), 30, move |a| (a.player.norm_gain - want).abs() < 0.01));
    v.extend(measure_peak("on", at));
    v.push(setup("volume back to 0", |a| a.player.set_volume(0.0)));
    v.push(check(format!("the peak ratio matches the gain {want:.3}"), move |_| {
        let p = PEAKS.lock().unwrap().clone();
        ensure(p.len() == 2, || format!("{} readings", p.len()))?;
        let ratio = p[1] / p[0];
        println!("    peak off {:.4}, on {:.4}: ratio {ratio:.3}, gain {want:.3}", p[0], p[1]);
        ensure((ratio / want - 1.0).abs() < 0.2, || format!("ratio {ratio:.3} vs gain {want:.3}"))
    }));
    Ok(v)
}

// ---- A real download through the dialog ---------------------------------------------------------

/// Caminandes 3 (Blender Foundation), Creative Commons Attribution: the licence is checked in
/// yt-dlp's metadata by the core live test of the same video.
const CC_VIDEO: &str = "https://www.youtube.com/watch?v=SkVqJ1SGeL0";

/// "Monkeys Spinning Monkeys" by Kevin MacLeod (incompetech.com), Creative Commons Attribution 4.0,
/// from his own channel.
const CC_SONG: &str = "https://music.youtube.com/watch?v=2eZVbrO6Z1M";

/// The downloaded file (kept: closing the dialog clears finished jobs).
static GOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn downloaded(a: &App) -> Option<PathBuf> {
    let found = a.dl.snapshot().iter().find_map(|j| match &j.state {
        JobState::Done { path } => Some(PathBuf::from(path)),
        _ => None,
    });
    let mut got = GOT.lock().unwrap();
    if found.is_some() {
        *got = found;
    }
    got.clone()
}

/// The real yt-dlp and ffmpeg, driven through the download dialog, into the scenario's own
/// music folder: the file, its tags and square cover, the library, and playback.
pub(super) fn download_real_live(app: &App) -> Result<Vec<Step>, String> {
    real_download(app, CC_VIDEO, false)
}

/// The same with the real MusicBrainz and Cover Art Archive.
pub(super) fn download_album_live(app: &App) -> Result<Vec<Step>, String> {
    real_download(app, CC_SONG, true)
}

fn real_download(app: &App, link: &str, album: bool) -> Result<Vec<Step>, String> {
    let tools = app.tools().ok_or("yt-dlp or ffmpeg is missing (this scenario uses the real ones)")?;
    ensure(app.prefs.root.contains("mediadrop-selftest-download-") && app.lib.tracks.len() == 1, || {
        format!("run through the driver: root {}, {} songs", app.prefs.root, app.lib.tracks.len())
    })?;
    let mut v = vec![check(format!("the real yt-dlp: {}", tools.ytdlp.display()), |a| {
        ensure(a.tools().is_some_and(|t| !t.ytdlp.to_string_lossy().contains("mediadrop-selftest")), || "a stand-in".into())
    })];
    v.push(Step::Click(t("Download music")));
    v.push(wait_for("the download dialog", 5, |a| a.dl.open));
    v.extend(type_link(link));
    v.push(wait_for("the link is read by yt-dlp", 60, |a| matches!(&a.dl.preview, Preview::Song { from_link: true, .. })));
    v.push(Step::Wait(secs(2)));
    v.push(shot("link-preview"));
    v.push(Step::Click(t("Download")));
    v.push(wait_for("downloaded", 300, |a| downloaded(a).is_some() || jobs_where(a, |j| matches!(j.state, JobState::Failed { .. })) > 0));
    v.push(check("the download worked", |a| ensure(downloaded(a).is_some(), || format!("{:?}", a.dl.snapshot().iter().map(|j| format!("{:?}", j.state)).collect::<Vec<_>>()))));
    v.push(shot("downloaded"));
    v.push(check("an MP3 in the music folder, tagged, with a square cover", |a| {
        let f = downloaded(a).ok_or("no file")?;
        ensure(f.starts_with(root(a)) && f.extension().is_some_and(|e| e == "mp3"), || format!("{}", f.display()))?;
        let size = std::fs::metadata(&f).map_err(|e| e.to_string())?.len();
        ensure(size > 500_000, || format!("only {size} bytes"))?;
        let tags = tag_title(&f)?;
        ensure(!tags.starts_with(" /") && !tags.ends_with("/ "), || format!("tags: {tags}"))?;
        use lofty::file::TaggedFileExt;
        let tf = lofty::read_from_path(&f).map_err(|e| e.to_string())?;
        let pic = tf.primary_tag().and_then(|t| t.pictures().first().cloned()).ok_or("no cover in the file")?;
        let img = image::load_from_memory(pic.data()).map_err(|e| e.to_string())?;
        println!("    {}: {size} bytes, {tags}, cover {}×{}", f.display(), img.width(), img.height());
        ensure(img.width() == img.height() && img.width() >= 300, || format!("cover {}×{}", img.width(), img.height()))
    }));
    if album {
        v.push(wait_for("the album is in the file, at once or a little later", 200, |a| {
            downloaded(a).is_some_and(|f| mediadrop_core::fixmeta::read_info(&f).is_ok_and(|i| !i.album.is_empty()))
        }));
        v.push(check("album, year and cover from MusicBrainz", |a| {
            let f = downloaded(a).ok_or("no file")?;
            let i = mediadrop_core::fixmeta::read_info(&f).map_err(|e| e.to_string())?;
            println!("    album {:?}, {:?}, track {:?}, cover {:?} bytes", i.album, i.year, i.track_no, i.cover.as_ref().map(|c| c.len()));
            ensure(i.year.is_some() && i.cover.is_some(), || "no year or no cover".into())
        }));
        v.push(shot("album"));
    }
    v.push(wait_for("in the library after the rescan", 30, |a| {
        downloaded(a).is_some_and(|f| a.lib.tracks.values().any(|t| std::path::Path::new(&t.path) == f))
    }));
    v.push(Step::Click(t("Close downloads")));
    v.push(setup("play the downloaded song from All Songs", |a| {
        let Some(f) = downloaded(a) else { return };
        let Some(view) = a.find(ALL_SONGS_ID) else { return };
        let Some(i) = view.tracks.iter().position(|t| std::path::Path::new(&t.path) == f) else { return };
        let rows = view.tracks.clone();
        a.play_row(ALL_SONGS_ID, &rows, i);
    }));
    v.push(wait_for("it plays", 15, |a| {
        a.player.playing && a.player.position_ms() > 1_000 && downloaded(a).is_some_and(|f| a.player.current_path().is_some_and(|p| std::path::Path::new(p) == f))
    }));
    v.push(shot("playing"));
    Ok(v)
}
