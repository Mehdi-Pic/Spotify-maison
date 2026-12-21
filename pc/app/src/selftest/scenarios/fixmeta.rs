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

fn jpeg(r: u8, g: u8, b: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([r, g.wrapping_add((x / 30) as u8 * 8), b.wrapping_add((y / 30) as u8 * 8)])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}

fn answer(title: &str, artist: &str, len: i64, release: &str, album: &str, date: &str, track: &str) -> serde_json::Value {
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

    // A playlist from the side bar, then Cancel: nothing written.
    let bytes_now: PathBuf = PathBuf::from(&rox.path);
    v.push(Step::RightClick(t("Rock")));
    v.push(Step::Click(t("Fix metadata…")));
    v.push(wait_for("Rock looked up", 30, |a| a.fix.stage == Stage::Review && a.fix.rows.len() == 2));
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
