//! F1: "Fix metadata", against a stand-in MusicBrainz / Cover Art Archive on 127.0.0.1. The
//! driver gave this scenario its own music folder (`prepare_fix`): copies, never the real files.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use mediadrop_core::fixmeta;
use mediadrop_core::model::Track;
use serde_json::json;

use super::{row, secs};
use crate::app::{App, Route};
use crate::fixmeta::Stage;
use crate::selftest::fake_mb::FakeMb;
use crate::selftest::{check, ensure, setup, shot, t, wait_for, Step};

static MB: Mutex<Option<FakeMb>> = Mutex::new(None);

pub(super) fn jpeg(r: u8, g: u8, b: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([r, g.wrapping_add((x / 30) as u8 * 8), b.wrapping_add((y / 30) as u8 * 8)])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}

pub(super) fn answer(title: &str, artist: &str, len: i64, release: &str, album: &str, date: &str, track: &str) -> serde_json::Value {
    json!({"recordings": [{"title": title, "length": len, "artist-credit": [{"name": artist, "joinphrase": ""}], "releases": [
        {"id": "comp", "title": "Greatest Hits", "date": "1999", "status": "Official", "release-group": {"id": "g-comp", "primary-type": "Album", "secondary-types": ["Compilation"]}, "media": [{"track": [{"number": "1"}]}]},
        {"id": release, "title": album, "date": date, "status": "Official", "release-group": {"id": format!("g-{release}"), "primary-type": "Album", "secondary-types": []}, "media": [{"track": [{"number": track}]}]}
    ]}]})
}

struct Before {
    key: String,
    modified: i64,
}

fn track<'a>(a: &'a App, file: &str) -> &'a Track {
    a.lib.tracks.values().find(|t| t.path.ends_with(file)).expect(file)
}

fn info(path: &str) -> fixmeta::Info {
    fixmeta::read_info(Path::new(path)).unwrap()
}

fn mtime(p: &str) -> SystemTime {
    std::fs::metadata(p).unwrap().modified().unwrap()
}

pub(super) fn fix_metadata(app: &App) -> Result<Vec<Step>, String> {
    ensure(app.prefs.root.contains("mediadrop-selftest"), || "run through the driver: it prepares the music folder".into())?;
    let rox = track(app, "Roxanne (Official Video).mp3").clone();
    let halo = track(app, "Halo.mp3").clone();
    let mystery = track(app, "Mystery.mp3").clone();
    let keys: Vec<(String, Before, SystemTime)> = [&rox, &halo, &mystery].iter().map(|t| (t.path.clone(), Before { key: t.key.clone(), modified: t.modified }, mtime(&t.path))).collect();
    let thumb_before = info(&rox.path).cover;
    let mystery_bytes = std::fs::read(&mystery.path).unwrap();
    let rox_cover = jpeg(200, 30, 60);
    let halo_cover = jpeg(30, 120, 200);
    let mut v = Vec::new();

    let (r, h, rc, hc) = (rox.clone(), halo.clone(), rox_cover.clone(), halo_cover.clone());
    v.push(setup("a stand-in MusicBrainz knows Roxanne and Halo (with a compilation each); Roxanne is liked", move |a| {
        let mb = FakeMb::start(
            vec![
                ("roxanne".into(), answer("Roxanne", "The Police", r.duration_ms + 1200, "rox", "Outlandos d'Amour", "1978-11-02", "7")),
                ("halo".into(), answer("Halo", "Beyonce", h.duration_ms - 900, "halo", "I Am... Sasha Fierce", "2008-11-12", "3")),
            ],
            vec![("rox".into(), rc.clone()), ("halo".into(), hc.clone())],
        );
        *fixmeta::MB_BASE.lock().unwrap() = Some(mb.base.clone());
        *fixmeta::CAA_BASE.lock().unwrap() = Some(mb.base.clone());
        *MB.lock().unwrap() = Some(mb);
        a.toggle_like(&r.path);
    }));
    v.push(setup("the Rock folder", |a| {
        let id = a.d.playlists.iter().find(|p| p.name == "Rock").map(|p| p.id.clone()).unwrap();
        a.open(Route::Playlist(id));
    }));

    // One song, from its menu.
    v.push(Step::RightClick(t(row(&rox))));
    v.push(Step::Click(t("Fix metadata…")));
    v.push(wait_for("one song to review", 20, |a| a.fix.stage == Stage::Review && a.fix.rows.len() == 1));
    v.push(check("the original album, not the compilation; nothing written yet", {
        let p = rox.path.clone();
        let before = thumb_before.clone();
        move |a| {
            let r = &a.fix.rows[0];
            ensure(r.found.album == "Outlandos d'Amour" && r.found.year == Some(1978) && r.found.track_no == Some(7) && r.keep && r.cover, || format!("{:?}", r.found))?;
            ensure(info(&p).album.is_empty() && info(&p).cover == before, || "written before Apply".into())
        }
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("one-song-review"));
    v.push(Step::Click(t("Apply")));
    v.push(wait_for("written", 20, |a| matches!(a.fix.stage, Stage::Finished(_))));
    v.push(Step::Wait(secs(1)));
    v.push(shot("one-song-done"));
    v.push(Step::Click(t("Done")));
    v.push(wait_for("library read again", 20, {
        let p = rox.path.clone();
        move |a| !a.scanning && a.lib.tracks.get(&p).is_some_and(|t| t.album == "Outlandos d'Amour")
    }));
    v.push(check("same song: key, title, path, date added, still liked; new album, year, track, cover", {
        let (p, k, rc) = (rox.path.clone(), keys[0].1.key.clone(), rox_cover.clone());
        let (m, mt) = (keys[0].1.modified, keys[0].2);
        move |a| {
            let t = a.lib.tracks.get(&p).ok_or("the file is gone")?;
            ensure(t.key == k && t.title == "Roxanne (Official Video)" && t.artist == "The Police" && t.modified == m && mtime(&p) == mt, || format!("{t:?}"))?;
            ensure(a.d.liked.contains(&p), || "no longer liked".into())?;
            let i = info(&p);
            ensure((i.album.as_str(), i.year, i.track_no) == ("Outlandos d'Amour", Some(1978), Some(7)) && i.cover.as_ref() == Some(&rc), || format!("{:?}", (i.album, i.year, i.track_no)))
        }
    }));
    v.push(shot("rock-after-one-fix"));

    // The whole library, from Settings.
    v.push(setup("Settings", |a| a.open(Route::Settings)));
    v.push(Step::Scroll(t("Page"), 500.0));
    v.push(Step::Wait(secs(1)));
    v.push(Step::Click(t("Fix metadata of the whole library…")));
    v.push(wait_for("the whole library looked up", 30, |a| a.fix.stage == Stage::Review));
    v.push(check("Halo to review (not ticked: it has an album), Roxanne already right, Mystery without a sure match", |a| {
        ensure(a.fix.rows.len() == 1 && a.fix.unchanged == 1 && a.fix.unmatched == 1, || format!("rows {} unchanged {} unmatched {}", a.fix.rows.len(), a.fix.unchanged, a.fix.unmatched))?;
        let r = &a.fix.rows[0];
        ensure(r.title == "Halo" && !r.keep && r.album && r.old.album == "My Album", || format!("{} keep {}", r.title, r.keep))
    }));
    v.push(check("MusicBrainz asked at most once a second", |_| {
        let s = MB.lock().unwrap().as_ref().unwrap().searches();
        ensure(s.len() >= 4, || format!("{} searches", s.len()))?;
        let gaps: Vec<u128> = s.windows(2).map(|w| w[1].duration_since(w[0]).as_millis()).collect();
        ensure(gaps.iter().all(|g| *g >= 1000), || format!("gaps {gaps:?} ms"))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("library-review"));
    v.push(Step::Click(t("keep:Halo")));
    v.push(Step::Click(t("Apply")));
    v.push(wait_for("written", 20, |a| matches!(a.fix.stage, Stage::Finished(_))));
    v.push(Step::Click(t("Done")));
    v.push(wait_for("library read again", 20, {
        let p = halo.path.clone();
        move |a| !a.scanning && a.lib.tracks.get(&p).is_some_and(|t| t.album == "I Am... Sasha Fierce")
    }));
    v.push(check("Halo: same key and date; Mystery untouched byte for byte", {
        let (p, k, mt) = (halo.path.clone(), keys[1].1.key.clone(), keys[1].2);
        let (mp, mb) = (mystery.path.clone(), mystery_bytes.clone());
        move |a| {
            ensure(a.lib.tracks.get(&p).is_some_and(|t| t.key == k) && mtime(&p) == mt, || "Halo changed identity or date".into())?;
            ensure(std::fs::read(&mp).unwrap() == mb, || "Mystery was written".into())
        }
    }));
    v.push(Step::Sees(t("Undo last fix (1 song)")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("settings-undo"));

    // Undo both fixes, newest first.
    v.push(Step::Click(t("Undo last fix (1 song)")));
    v.push(wait_for("Halo back as it was", 20, {
        let p = halo.path.clone();
        move |a| !a.fix.undoing && !a.scanning && a.lib.tracks.get(&p).is_some_and(|t| t.album == "My Album")
    }));
    v.push(Step::Click(t("Undo last fix (1 song)")));
    v.push(wait_for("Roxanne back as it was", 20, {
        let p = rox.path.clone();
        move |a| !a.fix.undoing && !a.scanning && a.lib.tracks.get(&p).is_some_and(|t| t.album.is_empty())
    }));
    v.push(check("old tags and the thumbnail back, keys and dates as at the start, nothing left to undo", {
        let all: Vec<(String, String, SystemTime)> = keys.iter().map(|(p, b, m)| (p.clone(), b.key.clone(), *m)).collect();
        let (p, before) = (rox.path.clone(), thumb_before.clone());
        move |a| {
            for (path, key, m) in &all {
                ensure(a.lib.tracks.get(path).is_some_and(|t| &t.key == key) && mtime(path) == *m, || format!("{path} changed"))?;
            }
            ensure(info(&p).cover == before && info(&p).track_no.is_none() && info(&p).year.is_none(), || "Roxanne's old tags not back".into())?;
            ensure(a.fix.undo_size == 0, || format!("{} to undo", a.fix.undo_size))
        }
    }));

    // A playlist from the side bar, with a doubtful record, then Cancel: nothing written.
    v.push(setup("a stand-in that knows Roxanne, and Mystery from a soundtrack only", {
        let (r, m) = (rox.clone(), mystery.clone());
        move |_| {
            let mut ost = answer(&m.title, &m.artist, m.duration_ms, "ost", "A Film", "2005", "4");
            ost["recordings"][0]["releases"][1]["release-group"]["secondary-types"] = json!(["Soundtrack"]);
            let mb = FakeMb::start(
                vec![
                    ("roxanne".into(), answer("Roxanne", "The Police", r.duration_ms + 1200, "rox", "Outlandos d'Amour", "1978-11-02", "7")),
                    ("mystery".into(), ost),
                ],
                Vec::new(),
            );
            *fixmeta::MB_BASE.lock().unwrap() = Some(mb.base.clone());
            *fixmeta::CAA_BASE.lock().unwrap() = Some(mb.base.clone());
            *MB.lock().unwrap() = Some(mb);
        }
    }));
    let bytes_now: PathBuf = PathBuf::from(&rox.path);
    v.push(Step::RightClick(t("Rock")));
    v.push(Step::Click(t("Fix metadata…")));
    v.push(wait_for("Rock looked up", 30, |a| a.fix.stage == Stage::Review && a.fix.rows.len() == 2));
    v.push(check("Roxanne ticked, the soundtrack not", |a| {
        let kept: Vec<(&str, bool)> = a.fix.rows.iter().map(|r| (r.title.as_str(), r.keep)).collect();
        ensure(kept.iter().all(|(t, k)| *k == t.starts_with("Roxanne")), || format!("{kept:?}"))
    }));
    v.push(Step::Sees(t("doubt:Mystery Song")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("doubtful-row"));
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let s2 = snapshot.clone();
    let b2 = bytes_now.clone();
    v.push(setup("(the file as it is now)", move |_| *s2.borrow_mut() = std::fs::read(&b2).unwrap()));
    v.push(Step::Click(t("Cancel")));
    v.push(Step::Wait(Duration::from_millis(500)));
    v.push(check("cancelled: the dialog is closed and no file changed", move |a| {
        ensure(!a.fix.open && std::fs::read(&bytes_now).unwrap() == *snapshot.borrow(), || "written or still open".into())
    }));
    v.push(setup("the stand-in stops", |_| {
        *fixmeta::MB_BASE.lock().unwrap() = None;
        *fixmeta::CAA_BASE.lock().unwrap() = None;
        MB.lock().unwrap().take();
    }));
    Ok(v)
}

/// The first file of the music folder's top level whose name has `part`.
fn saved(a: &App, part: &str) -> Option<PathBuf> {
    std::fs::read_dir(&a.prefs.root).ok()?.flatten().map(|e| e.path()).find(|p| p.is_file() && p.to_string_lossy().contains(part))
}

fn get(link: &str, title: &'static str) -> Vec<Step> {
    vec![
        Step::Click(t("Download search")),
        Step::Key(egui::Key::A, egui::Modifiers::CTRL),
        Step::Type(link.to_string()),
        wait_for("the link is read", 10, move |a| matches!(&a.dl.preview, crate::downloads::Preview::Song { item, .. } if item.title == title)),
        Step::Sees(t("Save to")),
        Step::Wait(Duration::from_millis(500)),
        Step::Click(t("Download")),
    ]
}

/// The album lookup during downloads. The stand-in yt-dlp "downloads" a copy of a real song, so
/// its length is not the announced one: the match must be confirmed against the file.
pub(super) fn download_album(app: &App) -> Result<Vec<Step>, String> {
    use mediadrop_core::download::lookup::Look;
    ensure(app.prefs.root.contains("mediadrop-selftest-download-album") && app.prefs.album_lookup, || "run through the driver".into())?;
    let mp3 = app.dir.join("bin").join("fake-audio.mp3");
    let len = mediadrop_core::scanner::length_ms(&mp3).ok_or("no stand-in audio")?;
    let cover = jpeg(120, 40, 200);
    let mb = move |busy: usize, cover: Vec<u8>, soundtrack: bool| {
        let mut a = answer("Fake Song", "Selftest Artist", len + 800, "fake", "The Fake Album", "1999-05-01", "4");
        if soundtrack {
            a["recordings"][0]["releases"][1]["release-group"]["secondary-types"] = json!(["Soundtrack"]);
        }
        let mb = FakeMb::start_busy(busy, vec![("fake".into(), a)], vec![("fake".into(), cover)]);
        *fixmeta::MB_BASE.lock().unwrap() = Some(mb.base.clone());
        *fixmeta::CAA_BASE.lock().unwrap() = Some(mb.base.clone());
        *MB.lock().unwrap() = Some(mb);
    };
    let last_look = |a: &App| a.dl.snapshot().last().map(|j| a.dl.look(j.id)).unwrap_or_default();
    let has_album = |a: &App, file: &str| saved(a, file).is_some_and(|f| info(&f.to_string_lossy()).album == "The Fake Album");
    let mut v = Vec::new();
    let c = cover.clone();
    v.push(setup("a stand-in MusicBrainz that answers at once", move |_| mb(0, c.clone(), false)));
    v.push(Step::Click(t("Download music")));
    v.push(wait_for("the download dialog", 5, |a| a.dl.open));
    v.extend(get("https://example.com/fake-song", "Fake Song"));
    v.push(Step::Sees(t("Job running: Fake Song")));
    v.push(shot("looking-up"));
    v.push(wait_for("in the library", 40, |a| a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.push(check("right the first time: album, year, track and cover, same title, artist and file name, nothing to undo or to send", {
        let c = cover.clone();
        move |a| {
            let t = a.lib.tracks.values().find(|t| t.title == "Fake Song").unwrap();
            let i = info(&t.path);
            ensure((t.album.as_str(), i.year, i.track_no) == ("The Fake Album", Some(1999), Some(4)) && i.cover.as_ref() == Some(&c), || format!("{:?}", (&t.album, i.year, i.track_no)))?;
            ensure(t.artist == "Selftest Artist" && t.path.ends_with("Selftest Artist - Fake Song.mp3"), || t.path.clone())?;
            ensure(fixmeta::history(&a.dir).is_empty(), || "a fix was recorded".into())
        }
    }));
    v.push(Step::Sees(t("Job: Fake Song — Added to Unsorted • album: The Fake Album, 1999")));
    v.push(shot("album-found"));

    // Overloaded for about 15 s: the song does not wait for it.
    let c = cover.clone();
    v.push(setup("the file goes; MusicBrainz is overloaded for a while", move |a| {
        let f = saved(a, "Fake Song").unwrap();
        std::fs::remove_file(f).unwrap();
        a.rescan();
        mb(6, c.clone(), false);
    }));
    v.push(wait_for("read again", 20, |a| !a.scanning && !a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.extend(get("https://example.com/fake-song", "Fake Song"));
    v.push(wait_for("saved without waiting any longer", 20, move |a| last_look(a) == Look::Later && saved(a, "Fake Song").is_some()));
    v.push(check("as before for now, and remembered on disk", move |a| ensure(!has_album(a, "Fake Song") && a.dir.join("albums-later.json").exists(), || "already written, or not kept".into())));
    v.push(Step::Sees(t("Job: Fake Song — Added to Unsorted • album still being looked up")));
    v.push(shot("saved-still-looking"));
    v.push(wait_for("the album comes later on its own", 60, |a| a.lib.tracks.values().any(|t| t.title == "Fake Song" && t.album == "The Fake Album")));
    v.push(check("known to the phone sync, not offered to undo, nothing left waiting; one question a second", move |a| {
        ensure(fixmeta::history(&a.dir).len() == 1 && fixmeta::last_fix_size(&a.dir) == 0, || format!("{:?}", fixmeta::history(&a.dir)))?;
        ensure(!a.dir.join("albums-later.json").exists(), || "still on the list".into())?;
        let s = MB.lock().unwrap().as_ref().unwrap().searches();
        let gaps: Vec<u128> = s.windows(2).map(|w| w[1].duration_since(w[0]).as_millis()).collect();
        ensure(s.len() >= 7 && gaps.iter().all(|g| *g >= 1000), || format!("gaps {gaps:?} ms"))
    }));
    v.push(shot("album-came-later"));

    // A doubtful record, then the setting off: the source's album and picture stay.
    let c = cover.clone();
    v.push(setup("only a soundtrack has it", move |a| {
        std::fs::remove_file(saved(a, "Fake Song").unwrap()).unwrap();
        a.rescan();
        mb(0, c.clone(), true);
    }));
    v.push(wait_for("read again", 20, |a| !a.scanning && !a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.extend(get("https://example.com/fake-song", "Fake Song"));
    v.push(wait_for("in the library", 40, |a| a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.push(check("no album written, no question asked", move |a| ensure(!has_album(a, "Fake Song") && last_look(a) == Look::Nothing && !a.fix.open, || format!("{:?}", last_look(a)))));
    v.push(Step::Sees(t("Job: Fake Song — Added to Unsorted")));
    v.push(Step::Click(t("Close downloads")));
    v.push(setup("Settings", |a| a.open(Route::Settings)));
    v.push(Step::Scroll(t("Page"), 500.0));
    v.push(Step::Wait(secs(1)));
    v.push(shot("setting"));
    v.push(Step::Click(t("Album lookup")));
    v.push(check("switched off", |a| ensure(!a.prefs.album_lookup, || "still on".into())));
    v.push(setup("a new stand-in, the file gone", move |a| {
        std::fs::remove_file(saved(a, "Fake Song").unwrap()).unwrap();
        a.rescan();
        mb(0, cover.clone(), false);
    }));
    v.push(wait_for("read again", 20, |a| !a.scanning && !a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.push(Step::Click(t("Download music")));
    v.push(wait_for("the download dialog", 5, |a| a.dl.open));
    v.extend(get("https://example.com/fake-song", "Fake Song"));
    v.push(wait_for("in the library", 40, |a| a.lib.tracks.values().any(|t| t.title == "Fake Song")));
    v.push(check("nothing asked, nothing written", move |a| {
        let n = MB.lock().unwrap().as_ref().unwrap().searches().len();
        ensure(n == 0 && !has_album(a, "Fake Song"), || format!("{n} searches"))
    }));
    v.push(setup("the stand-in stops", |_| {
        *fixmeta::MB_BASE.lock().unwrap() = None;
        *fixmeta::CAA_BASE.lock().unwrap() = None;
        MB.lock().unwrap().take();
    }));
    Ok(v)
}
