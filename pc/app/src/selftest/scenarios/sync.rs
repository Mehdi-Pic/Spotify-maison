//! Milestone 4: sync with the phone, against the fake phone of `mediadrop_core::sync::fake_phone`
//! (the protocol of SyncServer.kt) on 127.0.0.1. The driver gave this scenario its own music
//! folder and a phone folder (see `prepare_sync`); the "recycle bin" is a folder of the data dir.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use egui::{Key, Modifiers};
use mediadrop_core::sync::fake_phone::FakePhone;
use mediadrop_core::sync::{self, Added};

use super::secs;
use crate::app::{App, Route};
use crate::phone_sync::Stage;
use crate::selftest::{check, ensure, setup, shot, t, wait_for, Step};

static PHONE: Mutex<Option<FakePhone>> = Mutex::new(None);
const CODE: &str = "482913";

fn with_phone<R>(f: impl FnOnce(&FakePhone) -> R) -> R {
    f(PHONE.lock().unwrap().as_ref().expect("the fake phone is running"))
}

fn files(root: &Path) -> Vec<String> {
    sync::local_files(root).into_iter().map(|f| f.path).collect()
}

fn name_in(dir: &Path) -> Result<String, String> {
    std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.file_name().to_string_lossy().to_string()).next().ok_or_else(|| format!("{} is empty", dir.display()))
}

fn finished(a: &App) -> Option<&sync::Report> {
    match &a.phone.stage {
        Stage::Finished(r) => Some(r),
        _ => None,
    }
}

pub(super) fn sync(app: &App) -> Result<Vec<Step>, String> {
    let music = PathBuf::from(&app.prefs.root);
    let home = app.dir.join("phone");
    let bin = app.dir.join("recycle-bin");
    ensure(music.starts_with(&app.dir) && home.join("Music").is_dir(), || "run through the driver: it prepares the folders".into())?;
    // The songs as the driver placed them.
    let shared = format!("Rock/{}", name_in(&home.join("Music").join("Rock"))?);
    let only_phone = format!("Phone downloads/{}", name_in(&home.join("Music").join("Phone downloads"))?);
    let deleted = std::fs::read_to_string(home.join("files").join("deleted.txt")).map_err(|e| e.to_string())?.trim().to_string();
    let only_pc = files(&music).into_iter().find(|p| *p != shared && *p != deleted).ok_or("no third song")?;
    let key_of = |rel: &str| app.lib.tracks.values().find(|t| t.path.replace('\\', "/").ends_with(rel)).map(|t| t.key.clone());
    let shared_key = key_of(&shared).ok_or("shared song not scanned")?;
    let pc_like = app.lib.tracks.values().find(|t| t.path.ends_with(only_pc.rsplit('/').next().unwrap())).map(|t| t.key.clone()).ok_or("song not scanned")?;

    let mut v = vec![];
    let (h, b, like, sk) = (home.clone(), bin.clone(), pc_like.clone(), shared_key.clone());
    v.push(setup("the fake phone runs (sync screen open, code 482913) with a like, a playlist and a listen; this PC likes another song", move |a| {
        let phone = FakePhone::start(&h, CODE, 0).expect("fake phone");
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = Some(vec![phone.discovery]);
        *crate::tools::TRASH_OVERRIDE.lock().unwrap() = Some(b.clone());
        {
            let mut d = phone.data.lock().unwrap();
            let d = &mut *d;
            d.prefs.set_liked(vec![sk.clone()]);
            d.users.create("Phone mix", std::slice::from_ref(&sk));
            d.stats.record(&sk, 90_000, true, 1_760_000_000_000, 1_760_000_090_000);
            d.stats.close_open();
        }
        *PHONE.lock().unwrap() = Some(phone);
        a.prefs.set_liked(vec![like.clone()]);
        a.prefs_changed();
        a.invalidate();
    }));

    // Found by UDP by itself: only the code is typed. A wrong code is refused.
    v.push(Step::Click(t("Sync with phone")));
    v.push(wait_for("the sync page", 5, |a| *a.route() == Route::Sync));
    v.push(wait_for("the phone found by its broadcast answer", 10, |a| a.phone.phones.len() == 1));
    v.push(Step::Sees(t("Phone status: Found Fake Phone")));
    v.push(check("no address box: nothing to choose or type but the code", |a| {
        ensure(crate::ui::probe::find("Phone address").is_none() && crate::ui::probe::find("Phone not found? Enter its address").is_none() && a.phone.address.is_empty(), || "an address box is shown".into())
    }));
    v.push(shot("phone-found"));
    v.push(Step::Click(t("Code")));
    v.push(Step::Type("12345".into()));
    v.push(Step::Key(Key::Enter, Modifiers::NONE));
    v.push(wait_for("five digits: not sent", 5, |a| a.phone.error.as_deref() == Some("The code has 6 digits.") && matches!(a.phone.stage, Stage::Connect)));
    v.push(Step::Click(t("Code")));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(Step::Type("111111".into()));
    // The sixth digit connects by itself.
    v.push(wait_for("the code refused", 10, |a| a.phone.error.as_deref().is_some_and(|e| e.starts_with("Wrong code"))));
    v.push(check("the phone logged the refusal", |_| {
        ensure(with_phone(|p| p.data.lock().unwrap().log.iter().any(|l| l.contains("wrong code"))), || "no refusal in the phone's log".into())
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("wrong-code"));

    // The preview lists everything before anything happens.
    v.push(Step::Click(t("Code")));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(Step::Type(CODE.into()));
    v.push(wait_for("the preview", 10, |a| matches!(a.phone.stage, Stage::Preview { .. })));
    let (op, opc, del) = (only_phone.clone(), only_pc.clone(), deleted.clone());
    v.push(check("preview: copy the phone's download, send the PC-only song, recycle the song deleted on the phone", move |a| {
        let Stage::Preview { plan, .. } = &a.phone.stage else { return Err("no preview".into()) };
        let paths = |f: &[sync::FileEntry]| f.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        ensure(paths(&plan.fetch) == vec![op.clone()], || format!("fetch {:?}", plan.fetch))?;
        ensure(paths(&plan.send) == vec![opc.clone()], || format!("send {:?}", plan.send))?;
        ensure(plan.trash == vec![del.clone()] && plan.same == 1, || format!("trash {:?}, same {}", plan.trash, plan.same))
    }));
    v.push(Step::Sees(t(format!("Move to this PC's recycle bin: 1 song: {deleted}"))));
    let (m, d, hm, opc2) = (music.clone(), deleted.clone(), home.clone(), only_pc.clone());
    v.push(check("nothing has happened yet", move |_| {
        ensure(m.join(&d).exists(), || "the deleted song is already gone".into())?;
        ensure(!hm.join("Music").join(&opc2).exists(), || "already sent".into())
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview"));

    // The sync.
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished", 30, |a| finished(a).is_some()));
    let (m, hm, b2, d, op, opc) = (music.clone(), home.clone(), bin.clone(), deleted.clone(), only_phone.clone(), only_pc.clone());
    v.push(check("files both ways; the deleted song in the recycle bin, its deletion acknowledged", move |a| {
        let r = finished(a).unwrap();
        ensure(r.error.is_none() && r.failed.is_empty(), || format!("{r:?}"))?;
        ensure(!m.join(&d).exists(), || "the song deleted on the phone is still here".into())?;
        ensure(b2.join(d.rsplit('/').next().unwrap()).exists(), || "not in the recycle bin".into())?;
        ensure(m.join(&op).exists(), || "the phone's song was not copied".into())?;
        ensure(hm.join("Music").join(&opc).exists(), || "the PC's song was not sent".into())?;
        let log = std::fs::read_to_string(hm.join("files").join("deleted.txt")).unwrap_or_default();
        ensure(log.trim().is_empty(), || format!("deletion log still holds {log:?}"))?;
        ensure(with_phone(|p| p.data.lock().unwrap().rescans) == 1, || "the phone was not told it is done".into())
    }));
    let like = pc_like.clone();
    v.push(check("likes, playlists and stats merged both ways: both sides the same", move |a| {
        let r = finished(a).unwrap();
        ensure(r.pc_gained == Some(Added { liked: 1, playlists: 1, listens: 1, ..Default::default() }), || format!("PC gained {:?}", r.pc_gained))?;
        ensure(r.phone_gained.is_some_and(|g| g.liked == 1), || format!("phone gained {:?}", r.phone_gained))?;
        ensure(a.users.all.iter().any(|p| p.name == "Phone mix"), || "no Phone mix here".into())?;
        let phone_state = with_phone(|p| p.data.lock().unwrap().export());
        ensure(phone_state["liked"].as_array().is_some_and(|l| l.iter().any(|x| x == like.as_str())), || "the PC's like is not on the phone".into())?;
        let here = mediadrop_core::backup::export(&a.prefs, &a.lib, &a.users, &a.stats);
        ensure(sync::digest(&here) == sync::digest(&phone_state), || "the two sides differ".into())
    }));
    let op = only_phone.clone();
    v.push(wait_for("the library lists the copied song", 20, move |a| !a.scanning && a.lib.tracks.keys().any(|p| p.replace('\\', "/").ends_with(&op))));
    v.push(Step::Sees(t("Phone mix")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("finished"));

    // Again: nothing to do, nothing changes.
    v.push(Step::Click(t("Sync again")));
    v.push(wait_for("the preview", 10, |a| matches!(a.phone.stage, Stage::Preview { .. })));
    v.push(check("nothing left to copy, send or delete", |a| {
        let Stage::Preview { plan, .. } = &a.phone.stage else { return Err("no preview".into()) };
        ensure(plan.is_empty() && plan.same == 3, || format!("{plan:?}"))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("nothing-to-do"));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the second sync finished", 30, |a| finished(a).is_some()));
    v.push(check("the second sync changed nothing on either side", |a| {
        let r = finished(a).unwrap();
        ensure(r.pc_gained == Some(Added::default()) && r.phone_gained == Some(Added::default()), || format!("{r:?}"))?;
        ensure(r.fetched.is_empty() && r.sent.is_empty() && r.trashed.is_empty(), || format!("{r:?}"))
    }));
    v.push(Step::Sees(t("Result: This PC gained: nothing new")));
    v.push(shot("second-sync"));

    // Removals carry over: on the phone an un-like and a deleted playlist; here an un-like, clicked.
    let (sk, like) = (shared_key.clone(), pc_like.clone());
    v.push(setup("on the phone, its song is un-liked and Phone mix deleted; here, the other song is un-liked", move |a| {
        with_phone(|p| {
            let mut d = p.data.lock().unwrap();
            let left = d.prefs.liked.iter().filter(|k| **k != sk).cloned().collect();
            d.prefs.set_liked(left);
            let id = d.users.all[0].id.clone();
            d.users.delete(&id);
        });
        let path = a.lib.by_key(&like)[0].clone();
        a.set_liked(&[path], false);
    }));
    v.push(Step::Click(t("Sync again")));
    v.push(wait_for("the preview", 10, |a| matches!(a.phone.stage, Stage::Preview { .. })));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the third sync finished", 30, |a| finished(a).is_some()));
    v.push(check("un-likes and the deleted playlist carried over: no like and no playlist left on either side", |a| {
        let r = finished(a).unwrap();
        ensure(r.pc_gained == Some(Added { unliked: 1, playlists_deleted: 1, ..Default::default() }), || format!("PC {:?}", r.pc_gained))?;
        ensure(r.phone_gained == Some(Added { unliked: 1, ..Default::default() }), || format!("phone {:?}", r.phone_gained))?;
        ensure(a.prefs.liked.is_empty() && a.users.all.is_empty(), || format!("{:?} {:?}", a.prefs.liked, a.users.all))?;
        with_phone(|p| {
            let d = p.data.lock().unwrap();
            ensure(d.prefs.liked.is_empty() && d.users.all.is_empty(), || format!("phone: {:?} {:?}", d.prefs.liked, d.users.all))
        })
    }));
    v.push(Step::Sees(t("Result: This PC gained: nothing new (removed: 1 like, 1 playlist)")));
    v.push(check("Phone mix has left the sidebar", |_| ensure(crate::ui::probe::find("Phone mix").is_none(), || "still shown".into())));
    v.push(Step::Wait(secs(1)));
    v.push(shot("removals"));

    // The Wi-Fi drops in the middle of a song: no partial file.
    let (hm, op) = (home.clone(), only_phone.clone());
    v.push(setup("a new song on the phone; the connection will drop after 20 kB of it", move |_| {
        let src = hm.join("Music").join(&op);
        std::fs::copy(&src, hm.join("Music").join("Phone downloads").join("Cut short.mp3")).unwrap();
        with_phone(|p| p.data.lock().unwrap().cut_download_after = Some(20_000));
    }));
    v.push(Step::Click(t("Sync again")));
    v.push(wait_for("the preview", 10, |a| matches!(a.phone.stage, Stage::Preview { .. })));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished", 30, |a| finished(a).is_some()));
    let (m, work) = (music.clone(), app.dir.join("cache").join("sync"));
    v.push(check("the song failed and left nothing behind", move |a| {
        let r = finished(a).unwrap();
        ensure(r.failed.len() == 1 && r.failed[0].0 == "Phone downloads/Cut short.mp3", || format!("{:?}", r.failed))?;
        ensure(!m.join("Phone downloads").join("Cut short.mp3").exists(), || "a partial file is in the music folder".into())?;
        ensure(!work.exists(), || "the work folder is left".into())
    }));
    v.push(Step::Sees(t("Failed: Phone downloads/Cut short.mp3")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("connection-lost"));
    v.push(Step::Click(t("Done")));
    v.push(Step::Sees(t("Connect")));
    v.push(setup("the phone's screen is closed; the phone used last is remembered", |a| {
        if let Some(p) = PHONE.lock().unwrap().take() {
            p.stop();
        }
        let m = crate::phone_sync::Memory::load(&a.dir);
        assert!(m.name == "Fake Phone" && m.address().is_some_and(|x| x.ip().is_loopback()) && m.files.len() >= 3, "{m:?}");
    }));
    v.push(wait_for("no phone answers any more: the address link appears", 20, |a| a.phone.not_found()));
    v.push(Step::Sees(t("Phone status: No phone found — open Sync with PC over Wi-Fi on the phone, same Wi-Fi as this PC.")));
    v.push(Step::Click(t("Phone not found? Enter its address")));
    v.push(Step::Sees(t("Phone address")));
    v.push(shot("not-found"));
    v.push(Step::Click(t("Phone not found? Enter its address")));
    v.push(setup("leave the page", |a| {
        a.open(Route::Home);
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = None;
    }));
    Ok(v)
}

// ---- A song added on this PC goes to the phone ---------------------------------------------------

/// The driver's `prepare_sync_send`: this PC and the fake phone have the same two songs in
/// "Rock"; yt-dlp is the stand-in. A song dropped into Rock and one downloaded in the app show up
/// after the rescan, the hint says so, and the next sync sends both into the same folders.
pub(super) fn sync_send(app: &App) -> Result<Vec<Step>, String> {
    let music = PathBuf::from(&app.prefs.root);
    let home = app.dir.join("phone");
    let new_song = app.dir.join("new-song.mp3");
    ensure(music.starts_with(&app.dir) && home.join("Music").join("Rock").is_dir() && new_song.is_file(), || "run through the driver: it prepares the folders".into())?;
    let dropped = "Rock/Selftest Dropped - New Song.mp3".to_string();
    let downloaded = "Selftest Artist - Fake Song.mp3".to_string();

    let mut v = vec![];
    let h = home.clone();
    v.push(setup("the fake phone runs with the same two songs (sync screen open, code 482913)", move |_| {
        let phone = FakePhone::start(&h, CODE, 0).expect("fake phone");
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = Some(vec![phone.discovery]);
        *PHONE.lock().unwrap() = Some(phone);
    }));
    // A first sync: nothing to move; from now on this PC knows what the phone has.
    v.push(Step::Click(t("Sync with phone")));
    v.push(wait_for("the phone found", 10, |a| a.phone.phones.len() == 1));
    v.push(Step::Click(t("Code")));
    v.push(Step::Type(CODE.into()));
    v.push(wait_for("the preview", 10, |a| a.phone.plan().is_some()));
    v.push(check("the same two songs on both sides", |a| {
        let p = a.phone.plan().unwrap();
        ensure(p.send.is_empty() && p.fetch.is_empty() && p.same == 2, || format!("{p:?}"))
    }));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the first sync finished", 30, |a| finished(a).is_some()));
    v.push(Step::Click(t("Done")));
    v.push(setup("back to Home", |a| a.open(Route::Home)));
    v.push(check("nothing new: no hint", |a| ensure(a.sync_hint.is_none(), || format!("{:?}", a.sync_hint))));

    // A song dropped into the music folder, then a rescan.
    let (src, m, d) = (new_song.clone(), music.clone(), dropped.clone());
    v.push(setup("a song is copied into the music folder's Rock folder, then Rescan", move |a| {
        std::fs::copy(&src, m.join(&d)).unwrap();
        a.rescan();
    }));
    let d = dropped.clone();
    v.push(wait_for("the dropped song in the library", 15, move |a| !a.scanning && a.lib.tracks.values().any(|t| t.path.replace('\\', "/").ends_with(&d))));
    v.push(wait_for("the hint: 1 new song", 5, |a| a.sync_hint == Some(1)));
    v.push(Step::Sees(t("Sync hint: 1 new song not on your phone yet")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("hint-dropped"));

    // A song downloaded in the app (stand-in yt-dlp).
    v.push(Step::Click(t("Download music")));
    v.push(wait_for("the download dialog", 5, |a| a.dl.open));
    v.push(Step::Click(t("Download search")));
    v.push(Step::Type("https://example.com/fake-song".into()));
    v.push(wait_for("the link is read", 10, |a| matches!(&a.dl.preview, crate::downloads::Preview::Song { .. })));
    // The dialog settles its layout first (as in the download scenario).
    v.push(Step::Sees(t("Save to")));
    v.push(Step::Wait(secs(1)));
    v.push(Step::Click(t("Download")));
    let dl = downloaded.clone();
    v.push(wait_for("downloaded and in the library", 30, move |a| !a.scanning && a.lib.tracks.values().any(|t| t.path.replace('\\', "/").ends_with(&dl))));
    v.push(Step::Click(t("Close downloads")));
    v.push(wait_for("the dialog closed", 5, |a| !a.dl.open));
    v.push(wait_for("the hint: 2 new songs", 5, |a| a.sync_hint == Some(2)));
    v.push(Step::Sees(t("Sync hint: 2 new songs not on your phone yet")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("hint-downloaded"));

    // The hint leads to the Sync page; the preview lists both under "Send to the phone".
    v.push(Step::Click(t("Sync")));
    v.push(wait_for("the sync page", 5, |a| *a.route() == Route::Sync && a.sync_hint.is_none()));
    v.push(wait_for("the phone found", 10, |a| a.phone.phones.len() == 1));
    v.push(Step::Click(t("Code")));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(Step::Type(CODE.into()));
    v.push(wait_for("the preview", 10, |a| a.phone.plan().is_some()));
    let (d, dl) = (dropped.clone(), downloaded.clone());
    v.push(check("to send: the dropped song (Rock) and the downloaded one (no folder); nothing else", move |a| {
        let p = a.phone.plan().unwrap();
        let mut send: Vec<String> = p.send.iter().map(|f| f.path.clone()).collect();
        send.sort();
        let mut want = vec![d.clone(), dl.clone()];
        want.sort();
        ensure(send == want && p.fetch.is_empty() && p.trash.is_empty() && p.same == 2, || format!("{p:?}"))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview-send"));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished", 30, |a| finished(a).is_some()));
    let (hm, d, dl, m) = (home.clone(), dropped.clone(), downloaded.clone(), music.clone());
    v.push(check("both sent, into the same folders on the phone, byte for byte; the phone lists them", move |a| {
        let r = finished(a).unwrap();
        ensure(r.error.is_none() && r.failed.is_empty() && r.sent.len() == 2, || format!("{r:?}"))?;
        for rel in [&d, &dl] {
            let (here, there) = (std::fs::read(m.join(rel)).unwrap(), std::fs::read(hm.join("Music").join(rel)).map_err(|e| format!("{rel} on the phone: {e}"))?);
            ensure(here == there, || format!("{rel} differs"))?;
        }
        let client = sync::Client::new(with_phone(|p| p.addr), CODE);
        let list = sync::parse_files(&client.files().map_err(|e| e.to_string())?);
        let paths: Vec<&str> = list.files.iter().map(|f| f.path.as_str()).collect();
        ensure(paths.contains(&d.as_str()) && paths.contains(&dl.as_str()), || format!("phone lists {paths:?}"))?;
        ensure(list.deleted.is_empty() && sync::read_pc_deleted(&a.dir).is_empty(), || "a deletion log is not empty".into())?;
        ensure(with_phone(|p| p.data.lock().unwrap().rescans) >= 2, || "the phone was not told to rescan".into())
    }));
    v.push(Step::Sees(t("Result: Sent to the phone: 2 songs")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("sent"));
    v.push(Step::Click(t("Done")));
    v.push(setup("Home; the phone's screen is closed", |a| {
        a.open(Route::Home);
        if let Some(p) = PHONE.lock().unwrap().take() {
            p.stop();
        }
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = None;
    }));
    v.push(check("no hint any more: the phone has everything", |a| ensure(a.sync_hint.is_none(), || format!("{:?}", a.sync_hint))));
    Ok(v)
}

// ---- A sync started from the phone ---------------------------------------------------------------

/// The driver's `prepare_sync` folders. A sync with the code pairs the PC and the fake phone; then
/// the phone's "Sync with PC now" starts a sync the app runs by itself (no preview, nobody at the
/// PC), from the Home page; after "Forget" on the PC, the phone's requests start nothing.
/// Albums and covers fixed here ("Fix metadata"), on the phone too.
pub(super) fn sync_tags(app: &App) -> Result<Vec<Step>, String> {
    use mediadrop_core::fixmeta::{self, Batch, Edit};
    let music = PathBuf::from(&app.prefs.root);
    let home = app.dir.join("phone");
    ensure(music.starts_with(&app.dir) && home.join("Music").is_dir(), || "run through the driver: it prepares the folders".into())?;
    fn song(i: usize) -> String {
        format!("Rock/Test Artist - Test Song {i:02}.mp3")
    }
    fn album(root: &Path, i: usize) -> String {
        fixmeta::read_info(&root.join(song(i))).map(|f| f.album).unwrap_or_else(|e| e)
    }
    let on_phone = home.join("Music");
    let before: Vec<Vec<u8>> = (1..=10).map(|i| std::fs::read(on_phone.join(song(i))).unwrap()).collect();

    let mut v = vec![];
    let h = home.clone();
    v.push(setup("the fake phone runs; song 9 is not the app's own there, song 10 is playing there", move |_| {
        let phone = FakePhone::start(&h, CODE, 0).expect("fake phone");
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = Some(vec![phone.discovery]);
        {
            let mut d = phone.data.lock().unwrap();
            d.no_tags = true;
            d.not_ours = vec![song(9)];
            d.playing = Some(song(10));
        }
        *PHONE.lock().unwrap() = Some(phone);
    }));
    let m = music.clone();
    v.push(setup("two fixes here: songs 2 to 10, then song 1", move |a| {
        for (songs, name) in [(2..=10, "The Second Album"), (1..=1, "The First Album")] {
            let mut cover = Vec::new();
            image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([90 + x as u8, 40, 120 + y as u8])))
                .write_to(&mut std::io::Cursor::new(&mut cover), image::ImageFormat::Jpeg)
                .unwrap();
            let mut b = Batch::start(&a.dir).unwrap();
            for i in songs {
                b.apply(&m.join(song(i)), &Edit::from_found(Some(name), Some(1990), Some(i as u32), Some(&cover))).unwrap();
            }
            b.finish();
        }
        a.rescan();
    }));
    let connect = |v: &mut Vec<Step>| {
        v.push(wait_for("the phone found", 10, |a| a.phone.phones.len() == 1));
        v.push(Step::Click(t("Code")));
        v.push(Step::Key(Key::A, Modifiers::CTRL));
        v.push(Step::Type(CODE.into()));
        v.push(wait_for("the preview", 10, |a| a.phone.plan().is_some()));
    };
    v.push(Step::Click(t("Sync with phone")));
    connect(&mut v);
    v.push(check("an old phone app: nothing planned, and said", |a| {
        let p = a.phone.plan().unwrap();
        ensure(p.tags.updates.is_empty() && p.tags.old_app == 10, || format!("{:?}", p.tags))
    }));
    v.push(Step::Sees(t("Phone app too old for albums")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("old-phone-app"));
    v.push(Step::Click(t("Cancel")));

    v.push(setup("the phone app is updated", |_| with_phone(|p| p.data.lock().unwrap().no_tags = false)));
    connect(&mut v);
    v.push(Step::Sees(t("Group: Update album and cover on the phone: 10 songs")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview"));
    v.push(Step::Resize(860.0, 600.0));
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview-small"));
    v.push(Step::Resize(1400.0, 860.0));
    v.push(Step::Wait(secs(1)));
    v.push(Step::Click(t("Show all 10")));
    v.push(Step::Sees(t("Show fewer")));
    let (p, b) = (on_phone.clone(), before.clone());
    v.push(check("nothing has happened yet", move |_| ensure((1..=10).all(|i| std::fs::read(p.join(song(i))).unwrap() == b[i - 1]), || "a file changed".into())));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished", 30, |a| finished(a).is_some()));
    let p = on_phone.clone();
    v.push(check("eight updated, no song sent, two waiting", move |a| {
        let r = finished(a).unwrap();
        ensure(r.error.is_none() && r.sent.is_empty() && r.tagged.len() == 8 && r.tags_waiting == 2 && r.tags_failed.is_empty(), || format!("{r:?}"))?;
        ensure(album(&p, 1) == "The First Album" && (2..=8).all(|i| album(&p, i) == "The Second Album"), || "albums not on the phone".into())?;
        ensure(album(&p, 9).is_empty() && album(&p, 10).is_empty(), || "a song that must wait changed".into())
    }));
    v.push(Step::Sees(t("Result: New album and cover waiting on the phone: 2 songs")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("finished"));

    v.push(setup("on the phone: allowed, and the song ends; here: the last fix is undone", |a| {
        with_phone(|p| assert_eq!(2, p.data.lock().unwrap().apply_waiting()));
        let dir = a.dir.clone();
        a.fix.undo(dir);
    }));
    v.push(wait_for("undone here", 10, |a| !a.fix.undoing));
    v.push(Step::Click(t("Sync again")));
    v.push(wait_for("the preview", 10, |a| a.phone.plan().is_some()));
    v.push(check("only the undone song is planned", |a| {
        let p = a.phone.plan().unwrap();
        ensure(p.tags.updates.len() == 1 && p.tags.updates[0].undo && p.tags.waiting == 0, || format!("{:?}", p.tags))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview-undo"));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished", 30, |a| finished(a).is_some() && a.prefs.pairing.is_some()));
    let (p, b) = (on_phone.clone(), before.clone());
    v.push(check("the phone has song 1's old file back, byte for byte", move |_| {
        ensure(std::fs::read(p.join(song(1))).unwrap() == b[0], || "not the old file".into())?;
        ensure(album(&p, 9) == "The Second Album" && album(&p, 10) == "The Second Album", || "the waiting songs did not follow".into())
    }));

    // The same without anybody at the PC.
    v.push(setup("the other fix is undone; Home", |a| {
        let dir = a.dir.clone();
        a.fix.undo(dir);
        a.open(Route::Home);
    }));
    v.push(wait_for("undone here", 10, |a| !a.fix.undoing));
    v.push(setup("the phone's “Sync with PC now”", |_| {
        crate::phone_sync::POLLING.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(with_phone(|p| p.request_sync()));
    }));
    v.push(wait_for("the PC syncs by itself", 15, |a| a.phone.unattended && finished(a).is_some()));
    let (p, b) = (on_phone.clone(), before.clone());
    v.push(check("eight put back by themselves, song 9 once allowed again; the summary says it", move |_| {
        let differ = || (1..=10).filter(|i| std::fs::read(p.join(song(*i))).unwrap() != b[i - 1]).collect::<Vec<_>>();
        ensure(differ() == vec![9], || format!("songs {:?} differ", differ()))?;
        let log = with_phone(|p| p.data.lock().unwrap().log.clone());
        ensure(log.iter().any(|l| l.contains("updated on the phone for 8 songs; 1 song waiting on the phone")), || format!("{log:?}"))?;
        with_phone(|p| p.data.lock().unwrap().apply_waiting());
        ensure(differ().is_empty(), || format!("songs {:?} differ", differ()))
    }));
    v.push(setup("the Sync page", |a| {
        crate::phone_sync::POLLING.store(false, std::sync::atomic::Ordering::Relaxed);
        a.open(Route::Sync);
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("from-the-phone"));
    Ok(v)
}

/// A song the phone saved, and sent, before its album was found.
pub(super) fn sync_late_album(app: &App) -> Result<Vec<Step>, String> {
    use super::fixmeta::{answer, jpeg};
    use mediadrop_core::fixmeta;
    let music = PathBuf::from(&app.prefs.root);
    let home = app.dir.join("phone");
    ensure(music.starts_with(&app.dir) && home.join("Music").is_dir() && app.prefs.album_lookup, || "run through the driver".into())?;
    const SONG: &str = "Phone downloads/Selftest Artist - Fake Song.mp3";
    const NAMED: &str = "Phone downloads/Selftest Artist - Other Song.mp3";
    static MB: std::sync::Mutex<Option<crate::selftest::fake_mb::FakeMb>> = std::sync::Mutex::new(None);
    let searches = || MB.lock().unwrap().as_ref().map_or(0, |m| m.searches().len());
    let cover = jpeg(30, 120, 200);
    let mut v = vec![];
    let (h, c) = (home.clone(), cover.clone());
    v.push(setup("two songs downloaded on the phone, one saved before its album was found; a stand-in MusicBrainz", move |_| {
        let dir = h.join("Music").join("Phone downloads");
        std::fs::create_dir_all(&dir).unwrap();
        let any = std::fs::read(h.join("Music").join("Rock").join("Test Artist - Test Song 01.mp3")).unwrap();
        let retag = |title: &str, album: &str| mediadrop_core::download::id3::retag(&any, title, "Selftest Artist", album, None);
        std::fs::write(h.join("Music").join(SONG), retag("Fake Song", "")).unwrap();
        std::fs::write(h.join("Music").join(NAMED), retag("Other Song", "Its Own Album")).unwrap();
        let ms = mediadrop_core::scanner::length_ms(&h.join("Music").join(SONG)).unwrap();
        let a = answer("Fake Song", "Selftest Artist", ms, "fake", "The Fake Album", "1999-05-01", "4");
        let mb = crate::selftest::fake_mb::FakeMb::start_busy(1, vec![("fake".into(), a)], vec![("fake".into(), c.clone())]);
        *fixmeta::MB_BASE.lock().unwrap() = Some(mb.base.clone());
        *fixmeta::CAA_BASE.lock().unwrap() = Some(mb.base.clone());
        *MB.lock().unwrap() = Some(mb);
        let phone = FakePhone::start(&h, CODE, 0).expect("fake phone");
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = Some(vec![phone.discovery]);
        *PHONE.lock().unwrap() = Some(phone);
    }));
    let connect = |v: &mut Vec<Step>| {
        v.push(wait_for("the phone found", 10, |a| a.phone.phones.len() == 1));
        v.push(Step::Click(t("Code")));
        v.push(Step::Key(Key::A, Modifiers::CTRL));
        v.push(Step::Type(CODE.into()));
        v.push(wait_for("the preview", 10, |a| a.phone.plan().is_some()));
    };
    v.push(Step::Click(t("Sync with phone")));
    connect(&mut v);
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished, both songs here", 30, |a| finished(a).is_some_and(|r| r.error.is_none() && r.fetched.len() == 2)));
    v.push(wait_for("this PC finds the album by itself", 40, |a| a.lib.tracks.values().any(|t| t.title == "Fake Song" && t.album == "The Fake Album")));
    let (m, c) = (music.clone(), cover.clone());
    v.push(check("album, year, track and cover; the song that had an album was not looked up", move |a| {
        let i = fixmeta::read_info(&m.join(SONG))?;
        ensure((i.year, i.track_no) == (Some(1999), Some(4)) && i.cover.as_ref() == Some(&c), || format!("{:?} {:?}", i.year, i.track_no))?;
        ensure(fixmeta::read_info(&m.join(NAMED))?.album == "Its Own Album", || "another album replaced".into())?;
        ensure(fixmeta::history(&a.dir).len() == 1 && fixmeta::last_fix_size(&a.dir) == 0, || format!("{:?}", fixmeta::history(&a.dir)))
    }));
    v.push(Step::Click(t("Done")));
    connect(&mut v);
    v.push(check("the next sync only gives the phone that album", |a| {
        let p = a.phone.plan().unwrap();
        ensure(p.tags.updates.len() == 1 && p.fetch.is_empty() && p.send.is_empty() && p.trash.is_empty(), || format!("{:?}", p.tags.updates.len()))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("album-for-the-phone"));
    let n = std::rc::Rc::new(std::cell::Cell::new(0));
    let n2 = n.clone();
    v.push(setup("(questions asked so far)", move |_| n2.set(searches())));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished", 30, |a| finished(a).is_some_and(|r| r.error.is_none() && r.tagged.len() == 1)));
    v.push(check("the phone has it", move |_| {
        let i = fixmeta::read_info(&home.join("Music").join(SONG))?;
        ensure(i.album == "The Fake Album" && i.cover.as_ref() == Some(&cover), || i.album.clone())
    }));
    v.push(Step::Click(t("Done")));
    connect(&mut v);
    v.push(Step::Wait(secs(3)));
    v.push(check("nothing left to do, nothing asked again: it does not go round", move |a| {
        let p = a.phone.plan().unwrap();
        ensure(p.is_empty() && p.tags.updates.is_empty(), || "still something".into())?;
        ensure(searches() == n.get(), || format!("{} searches, then {}", n.get(), searches()))
    }));
    v.push(setup("the stand-in stops", |_| {
        *fixmeta::MB_BASE.lock().unwrap() = None;
        *fixmeta::CAA_BASE.lock().unwrap() = None;
        MB.lock().unwrap().take();
    }));
    Ok(v)
}

pub(super) fn sync_from_phone(app: &App) -> Result<Vec<Step>, String> {
    let music = PathBuf::from(&app.prefs.root);
    let home = app.dir.join("phone");
    let bin = app.dir.join("recycle-bin");
    ensure(music.starts_with(&app.dir) && home.join("Music").is_dir(), || "run through the driver: it prepares the folders".into())?;
    let mut v = vec![];
    let (h, b) = (home.clone(), bin.clone());
    v.push(setup("the fake phone runs (sync screen open, code 482913); this PC asks paired phones for requests", move |a| {
        let phone = FakePhone::start(&h, CODE, 0).expect("fake phone");
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = Some(vec![phone.discovery]);
        *crate::tools::TRASH_OVERRIDE.lock().unwrap() = Some(b.clone());
        crate::phone_sync::POLLING.store(true, std::sync::atomic::Ordering::Relaxed);
        *PHONE.lock().unwrap() = Some(phone);
        assert!(a.prefs.pairing.is_none());
    }));
    v.push(check("not paired: the phone's button does nothing", |_| ensure(!with_phone(|p| p.request_sync()), || "a request without pairing".into())));
    // A sync with the code pairs them.
    v.push(Step::Click(t("Sync with phone")));
    v.push(wait_for("the phone found", 10, |a| a.phone.phones.len() == 1));
    v.push(Step::Click(t("Code")));
    v.push(Step::Type(CODE.into()));
    v.push(wait_for("the preview", 10, |a| a.phone.plan().is_some()));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the sync finished, and the phone paired", 30, |a| finished(a).is_some() && a.prefs.pairing.is_some()));
    v.push(check("both sides keep the pairing; the PC's token never left except in /pair", |a| {
        let p = a.prefs.pairing.as_ref().unwrap();
        let phone = with_phone(|f| f.data.lock().unwrap().pairing.clone()).ok_or("the phone is not paired")?;
        ensure(phone.0 == p.token && phone.1 == p.pc_id && p.phone_id == "fakephone-1" && p.phone_name == "Fake Phone", || format!("{p:?} / {phone:?}"))?;
        ensure(a.toasts.iter().any(|(t, _)| t.starts_with("Paired with Fake Phone")), || format!("{:?}", a.toasts))
    }));
    v.push(Step::Click(t("Done")));
    v.push(setup("Settings", |a| a.open(Route::Settings)));
    v.push(Step::Scroll(t("Page"), 900.0));
    v.push(Step::Sees(t("Paired with Fake Phone")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("settings-paired"));

    // New songs on both sides, then the phone's button, while the PC shows Home.
    let (hm, m) = (home.clone(), music.clone());
    v.push(setup("Home; a new song on the phone and one on this PC; the phone's “Sync with PC now”", move |a| {
        a.open(Route::Home);
        let any = std::fs::read_dir(m.join("Rock")).unwrap().flatten().next().unwrap().path();
        std::fs::create_dir_all(hm.join("Music").join("Phone downloads")).unwrap();
        std::fs::copy(&any, hm.join("Music").join("Phone downloads").join("Made on the phone.mp3")).unwrap();
        std::fs::copy(&any, m.join("Rock").join("Added on the PC.mp3")).unwrap();
        assert!(with_phone(|p| p.request_sync()));
    }));
    v.push(wait_for("the PC syncs by itself (no preview, nobody at the PC)", 15, |a| a.phone.unattended && finished(a).is_some()));
    let (hm, m) = (home.clone(), music.clone());
    v.push(check("songs both ways; the phone was told the result", move |a| {
        let r = finished(a).unwrap();
        ensure(r.error.is_none() && r.failed.is_empty(), || format!("{r:?}"))?;
        ensure(r.fetched == vec!["Phone downloads/Made on the phone.mp3".to_string()] && r.sent == vec!["Rock/Added on the PC.mp3".to_string()], || format!("{r:?}"))?;
        ensure(m.join("Phone downloads").join("Made on the phone.mp3").exists() && hm.join("Music").join("Rock").join("Added on the PC.mp3").exists(), || "files not moved".into())?;
        let log = with_phone(|p| p.data.lock().unwrap().log.clone());
        ensure(log.iter().any(|l| l.starts_with("Sync done: 1 song to the phone, 1 song to the PC")), || format!("phone log {log:?}"))?;
        ensure(a.toasts.iter().any(|(t, _)| t.starts_with("Fake Phone asked for a sync")) && a.toasts.iter().any(|(t, _)| t.starts_with("Sync done:")), || format!("{:?}", a.toasts))?;
        ensure(*a.route() == Route::Home, || "the app changed page".into())
    }));
    v.push(shot("synced-from-phone"));
    v.push(setup("the Sync page shows the result", |a| a.open(Route::Sync)));
    v.push(Step::Sees(t("Result: Copied to this PC: 1 song")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("sync-page-result"));

    // The same with no window at all: only the notification-area icon is left.
    v.push(Step::Click(t("Done")));
    v.push(setup("close the window, as its × does", |a| {
        a.open(Route::Home);
        a.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }));
    v.push(wait_for("the window is gone", 5, |a| a.window_hidden));
    let m = music.clone();
    v.push(setup("another new song on this PC; the phone's button", move |_| {
        std::fs::copy(m.join("Rock").join("Added on the PC.mp3"), m.join("Rock").join("Added while hidden.mp3")).unwrap();
        assert!(with_phone(|p| p.request_sync()));
    }));
    v.push(wait_for("the PC syncs by itself, still hidden", 20, |a| a.phone.unattended && finished(a).is_some() && a.window_hidden));
    let hm = home.clone();
    v.push(check("the song reached the phone, and no window opened", move |a| {
        let r = finished(a).unwrap();
        ensure(r.error.is_none() && r.sent == vec!["Rock/Added while hidden.mp3".to_string()], || format!("{r:?}"))?;
        ensure(hm.join("Music").join("Rock").join("Added while hidden.mp3").exists(), || "not on the phone".into())?;
        let shown: Vec<_> = crate::tray::visible_windows().into_iter().filter(|t| !t.is_empty()).collect();
        ensure(shown.is_empty(), || format!("{shown:?}"))
    }));
    v.push(setup("icon menu: Open", |_| crate::tray::post_command(crate::tray::Cmd::Open)));
    v.push(wait_for("the window is back", 5, |a| !a.window_hidden));
    v.push(setup("the Sync page", |a| a.open(Route::Sync)));

    // The same request again starts nothing; after Forget, new requests start nothing either.
    v.push(Step::Click(t("Done")));
    v.push(setup("Settings → Forget", |a| a.open(Route::Settings)));
    v.push(Step::Scroll(t("Page"), 900.0));
    v.push(Step::Click(t("Forget")));
    v.push(Step::Sees(t("Not paired")));
    v.push(setup("the phone's button again", |_| {
        assert!(with_phone(|p| p.request_sync()));
    }));
    v.push(Step::Wait(secs(5)));
    v.push(check("forgotten: no sync, the request is still waiting on the phone", |a| {
        ensure(a.prefs.pairing.is_none() && matches!(a.phone.stage, Stage::Connect) && with_phone(|p| p.data.lock().unwrap().request.is_some()), || format!("{:?}", a.phone.stage))
    }));
    v.push(shot("forgotten"));
    v.push(setup("the phone's screen is closed", |a| {
        if let Some(p) = PHONE.lock().unwrap().take() {
            p.stop();
        }
        *crate::phone_sync::DISCOVERY_OVERRIDE.lock().unwrap() = None;
        crate::phone_sync::POLLING.store(false, std::sync::atomic::Ordering::Relaxed);
        a.open(Route::Home);
    }));
    Ok(v)
}

// ---- The real phone ----------------------------------------------------------------------------

/// Types the code shown on the real phone (MEDIADROP_PHONE_CODE) and waits for the preview: the
/// phone is found by itself, no address typed.
fn real_connect(v: &mut Vec<Step>) -> Result<(), String> {
    let code = std::env::var("MEDIADROP_PHONE_CODE").map_err(|_| "set MEDIADROP_PHONE_CODE to the code on the phone's sync screen")?;
    v.push(Step::Click(t("Sync with phone")));
    v.push(wait_for("the sync page", 5, |a| *a.route() == Route::Sync));
    v.push(wait_for("the phone found by itself", 15, |a| !a.phone.phones.is_empty()));
    v.push(check("found (by broadcast on the home network)", |a| {
        println!("    phones found: {:?}", a.phone.phones.iter().map(|p| format!("{} {}", p.name, p.addr)).collect::<Vec<_>>());
        Ok(())
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("found"));
    v.push(Step::Click(t("Code")));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(Step::Type(code));
    v.push(wait_for("the preview", 90, |a| a.phone.plan().is_some() || a.phone.error.is_some()));
    v.push(check("connected, with a plan", |a| {
        let plan = a.phone.plan().ok_or_else(|| format!("error: {:?}", a.phone.error))?;
        println!(
            "    preview: to the phone {}, to the PC {}, to the recycle bin {}, acknowledged only {}, kept off {}, same {}, {:.1} MB",
            plan.send.len(),
            plan.fetch.len(),
            plan.trash.len(),
            plan.ack_only.len(),
            plan.kept_off.len(),
            plan.same,
            plan.bytes() as f64 / 1e6
        );
        println!("    to the phone: {:?}", plan.send.iter().map(|f| &f.path).take(10).collect::<Vec<_>>());
        Ok(())
    }));
    v.push(Step::Sees(t("Connected")));
    Ok(())
}

/// The real phone over Wi-Fi, the real music folder (only listed): up to the preview, then
/// Cancel. Nothing is sent, fetched, deleted or merged: "Start sync" is never pressed.
pub(super) fn sync_real_live(app: &App) -> Result<Vec<Step>, String> {
    let root = app.prefs.root.clone();
    let mut v = vec![check(format!("the music folder is the real one, only listed: {root}"), |a| {
        ensure(!a.prefs.root.contains("mediadrop-selftest"), || a.prefs.root.clone())
    })];
    real_connect(&mut v)?;
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview"));
    v.push(Step::Click(t("Cancel")));
    v.push(wait_for("back to the first step, nothing started", 5, |a| matches!(a.phone.stage, Stage::Connect)));
    v.push(shot("cancelled"));
    Ok(v)
}

/// One test song (MEDIADROP_SYNCTEST_MP3) put in the real music folder's `_synctest` folder, then
/// to the real phone: the preview is computed against the whole real library, but only that one
/// file is uploaded (no other song moves, no likes or stats merged, no deletion acknowledged).
/// The song stays on the phone for checking; the PC copy is removed at the end.
pub(super) fn sync_send_real_live(app: &App) -> Result<Vec<Step>, String> {
    let src = PathBuf::from(std::env::var("MEDIADROP_SYNCTEST_MP3").map_err(|_| "set MEDIADROP_SYNCTEST_MP3 to the test song")?);
    let name = src.file_name().ok_or("no file name")?.to_string_lossy().to_string();
    let rel = format!("_synctest/{name}");
    let root = PathBuf::from(&app.prefs.root);
    let folder = root.join("_synctest");
    ensure(!app.prefs.root.contains("mediadrop-selftest") && !folder.exists(), || format!("{} already exists", folder.display()))?;

    let mut v = vec![];
    let (f, s, n) = (folder.clone(), src.clone(), name.clone());
    v.push(setup(format!("the test song is put in {} and the library rescanned", folder.display()), move |a| {
        std::fs::create_dir_all(&f).unwrap();
        std::fs::copy(&s, f.join(&n)).unwrap();
        a.rescan();
    }));
    let r2 = rel.clone();
    v.push(wait_for("the test song in the library", 60, move |a| !a.scanning && a.lib.tracks.values().any(|t| t.path.replace('\\', "/").ends_with(&r2))));
    real_connect(&mut v)?;
    let r2 = rel.clone();
    v.push(check("the test song is under Send to the phone", move |a| {
        let p = a.phone.plan().unwrap();
        ensure(p.send.iter().any(|f| f.path == r2), || format!("send {:?}", p.send.iter().map(|f| &f.path).collect::<Vec<_>>()))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("preview"));
    let (r2, root2) = (rel.clone(), root.clone());
    v.push(setup("only the test song is sent (no other file, no merge, no deletion)", move |a| {
        let one = a.phone.plan().unwrap().send.iter().find(|f| f.path == r2).cloned().unwrap();
        let plan = sync::Plan { send: vec![one], ..sync::Plan::default() };
        let work = a.dir.join("cache").join("sync");
        a.phone.run(root2.clone(), work, plan, false);
    }));
    v.push(wait_for("sent", 60, |a| finished(a).is_some()));
    let r2 = rel.clone();
    v.push(check("sent, and nothing else moved", move |a| {
        let r = finished(a).unwrap();
        ensure(r.error.is_none() && r.failed.is_empty() && r.sent == vec![r2.clone()], || format!("{r:?}"))?;
        ensure(r.fetched.is_empty() && r.trashed.is_empty() && r.pc_gained.is_none() && r.phone_gained.is_none(), || format!("{r:?}"))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("sent"));
    v.push(Step::Click(t("Done")));
    let f = folder.clone();
    v.push(setup("the PC's copy is removed (the folder _synctest only), the library rescanned", move |a| {
        std::fs::remove_dir_all(&f).unwrap();
        a.rescan();
    }));
    let (r2, f) = (rel.clone(), folder.clone());
    v.push(wait_for("gone from the PC, not in this PC's deletion log", 60, move |a| {
        !a.scanning && !f.exists() && !a.lib.tracks.values().any(|t| t.path.replace('\\', "/").ends_with(&r2)) && !sync::read_pc_deleted(&a.dir).iter().any(|p| p.contains("_synctest"))
    }));
    v.push(setup("leave the page", |a| a.open(Route::Home)));
    Ok(v)
}

/// The real phone (code in MEDIADROP_PHONE_CODE) and a copy of the real profile with the real
/// music folder. First a dry check: if a sync would move, delete or merge anything into the phone,
/// the scenario stops there. Otherwise a sync with the code pairs them; a test song
/// (MEDIADROP_SYNCTEST_MP3) is put in the music folder's `_synctest`; then the scenario waits for
/// "Sync with PC now" on the phone (pressed by hand or adb, up to 3 minutes) and checks the app ran
/// the sync by itself and sent only that song. The PC copy is removed at the end; the phone's copy
/// is left for checking.
pub(super) fn sync_from_phone_real_live(app: &App) -> Result<Vec<Step>, String> {
    let src = PathBuf::from(std::env::var("MEDIADROP_SYNCTEST_MP3").map_err(|_| "set MEDIADROP_SYNCTEST_MP3 to the test song")?);
    let name = src.file_name().ok_or("no file name")?.to_string_lossy().to_string();
    let rel = format!("_synctest/{name}");
    let code = std::env::var("MEDIADROP_PHONE_CODE").map_err(|_| "set MEDIADROP_PHONE_CODE")?;
    let root = PathBuf::from(&app.prefs.root);
    let folder = root.join("_synctest");
    ensure(!app.prefs.root.contains("mediadrop-selftest") && !folder.exists() && app.prefs.pairing.is_none(), || "real music folder, no _synctest, not paired".into())?;
    let mut v = vec![setup("this PC asks a paired phone for requests (the real network)", |_| {
        crate::phone_sync::POLLING.store(true, std::sync::atomic::Ordering::Relaxed);
    })];
    real_connect(&mut v)?;
    // The dry check: nothing real moves, and the phone gains nothing from the merge.
    let c2 = code.clone();
    v.push(check("dry check: no song to move or delete, and the merge adds nothing to the phone", move |a| {
        let plan = a.phone.plan().unwrap();
        ensure(plan.is_empty(), || format!("STOP: the sync would move or delete songs: send {:?} fetch {:?} trash {:?} ack {:?}", plan.send.iter().map(|f| &f.path).collect::<Vec<_>>(), plan.fetch.iter().map(|f| &f.path).collect::<Vec<_>>(), plan.trash, plan.ack_only))?;
        let (client, _) = sync::find_by_code(&a.phone.phones.iter().map(|p| p.addr).collect::<Vec<_>>(), &c2).map_err(|e| e.to_string())?;
        let phone = client.get_state().map_err(|e| e.to_string())?.ok_or("old phone app")?;
        // The merge, on copies of this PC's data.
        let here = mediadrop_core::backup::export(&a.prefs, &a.lib, &a.users, &a.stats);
        let (mut prefs, mut users, mut stats) = (mediadrop_core::prefs::Prefs::default(), mediadrop_core::playlists::UserPlaylists::in_memory(), mediadrop_core::stats::Stats::in_memory());
        mediadrop_core::backup::sync(&here, &mut prefs, &mut users, &mut stats)?;
        let (pc_gains, merged) = sync::merge_into(&phone, &mut prefs, &a.lib, &mut users, &mut stats)?;
        let phone_gains = sync::added(&phone, &merged);
        println!("    dry merge: this PC (copy) would gain {}, the phone would gain {}", pc_gains.describe(), phone_gains.describe());
        ensure(phone_gains == Added::default(), || format!("STOP: the phone would gain {}", phone_gains.describe()))
    }));
    v.push(Step::Click(t("Start sync")));
    v.push(wait_for("the code sync finished and paired", 120, |a| finished(a).is_some() && a.prefs.pairing.is_some()));
    v.push(check("paired; nothing moved", |a| {
        let r = finished(a).unwrap();
        let p = a.prefs.pairing.as_ref().unwrap();
        println!("    paired: {} ({}) with {} at {}; report {}", p.phone_name, p.phone_id, p.pc_name, p.phone_addr, r.summary());
        ensure(r.error.is_none() && r.sent.is_empty() && r.fetched.is_empty() && r.trashed.is_empty(), || format!("{r:?}"))
    }));
    v.push(Step::Click(t("Done")));
    let (f, s, n) = (folder.clone(), src.clone(), name.clone());
    v.push(setup(format!("Home; the test song is put in {}", folder.display()), move |a| {
        a.open(Route::Home);
        std::fs::create_dir_all(&f).unwrap();
        std::fs::copy(&s, f.join(&n)).unwrap();
        a.rescan();
    }));
    v.push(check("READY: press “Sync with PC now” on the phone", |_| Ok(())));
    v.push(wait_for("the phone's request, then the sync the app runs by itself", 180, |a| a.phone.unattended && finished(a).is_some()));
    let r2 = rel.clone();
    v.push(check("synced by itself: only the test song sent, nothing else", move |a| {
        let r = finished(a).unwrap();
        println!("    report: {}", r.summary());
        println!("    toasts: {:?}", a.toasts.iter().map(|(t, _)| t).collect::<Vec<_>>());
        ensure(r.error.is_none() && r.failed.is_empty() && r.sent == vec![r2.clone()] && r.fetched.is_empty() && r.trashed.is_empty() && r.held_back.is_empty(), || format!("{r:?}"))?;
        ensure(r.phone_gained == Some(Added::default()), || format!("the phone gained {:?}", r.phone_gained))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("synced-from-phone"));
    v.push(setup("the Sync page", |a| a.open(Route::Sync)));
    v.push(Step::Wait(secs(1)));
    v.push(shot("sync-page"));
    let f = folder.clone();
    v.push(setup("the PC's copy is removed (the folder _synctest only)", move |a| {
        std::fs::remove_dir_all(&f).unwrap();
        crate::phone_sync::POLLING.store(false, std::sync::atomic::Ordering::Relaxed);
        a.open(Route::Home);
        a.rescan();
    }));
    Ok(v)
}
