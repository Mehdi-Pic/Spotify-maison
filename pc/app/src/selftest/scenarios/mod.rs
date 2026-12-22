//! The self-test scenarios. Each picks its songs from the real library once it is loaded.
//!
//! Steps only act through the UI (clicks, keys, typing); `setup` is used for preconditions that
//! are not what the scenario tests (a playlist to add to, a song playing).

use std::time::Duration;

use egui::{Key, Modifiers};
use mediadrop_core::model::{Track, ALL_SONGS_ID};

mod extras;
mod crossfade;
mod fixmeta;
mod library;
mod playing;
mod select;
mod sync;
mod window;

use extras::{backup, download, download_live, lyrics, normalize};
use library::{likes_menu, persist_1, persist_2, playlists, search};
use playing::{media_keys, media_panel_live, playback, queue_edit, sleep, stats};
use sync::{sync, sync_from_phone, sync_late_album, sync_from_phone_real_live, sync_real_live, sync_send, sync_tags, sync_send_real_live};
use extras::{audio_live, download_album_live, download_real_live, empty};
use fixmeta::{download_album, fix_metadata};
use crossfade::{crossfade, crossfade_live};
use select::multi_select;
use window::tray_scenario;
use super::{check, ensure, setup, shot, t, wait_for, Scenario, Step};
use crate::app::{App, RightView, Route};

pub static ALL: &[Scenario] = &[
    Scenario { name: "tour", about: "every page and panel, for the screenshots", build: tour },
    Scenario { name: "playback", about: "play a row, next / previous, seek, shuffle, repeat, space", build: playback },
    Scenario { name: "likes-menu", about: "like from a row and from the bar, the song menu", build: likes_menu },
    Scenario { name: "queue-edit", about: "drag, remove and clear in the queue panel", build: queue_edit },
    Scenario { name: "playlists", about: "create, fill, reorder, rename and delete a playlist", build: playlists },
    Scenario { name: "search", about: "type a search, open an artist, then an album", build: search },
    Scenario { name: "media-panel-live", about: "the real Windows media panel: our session, its song and state, and its pause / play / next", build: media_panel_live },
    Scenario { name: "audio-live", about: "sound reaches the output device (Windows' peak meter, at 3 %), and normalization scales it", build: audio_live },
    Scenario { name: "download-album-live", about: "a real download of a Creative Commons song MusicBrainz knows: its album, year and cover are written", build: download_album_live },
    Scenario { name: "download-real-live", about: "a real download through the dialog (real yt-dlp, a Creative Commons video): file, tags, square cover, library, playback", build: download_real_live },
    Scenario { name: "media-keys", about: "media key events: play/pause, next, previous, seek, stop", build: media_keys },
    Scenario { name: "home-history", about: "with listening history, Home shows Recently played and Most played", build: home_history },
    Scenario { name: "sleep", about: "sleep timer: minutes (clock sped up) and end of song", build: sleep },
    Scenario { name: "stats", about: "a song counts after 30 s heard (clock sped up); the stats page", build: stats },
    Scenario { name: "lyrics", about: "synced lyrics: click a line to play from it, the view follows; none and plain", build: lyrics },
    Scenario { name: "normalize", about: "a loud song is measured and turned down; the Settings switch", build: normalize },
    Scenario { name: "download", about: "download from a link (stand-in yt-dlp), duplicates, playlists, failure, retry, cancel, missing yt-dlp", build: download },
    Scenario { name: "download-album", about: "album and cover looked up while a song downloads (stand-in MusicBrainz): written before it enters the library, later when MusicBrainz is overloaded, never when doubtful or switched off", build: download_album },
    Scenario { name: "download-live", about: "(needs the internet, not in `all`) search YouTube Music by name, pick another result", build: download_live },
    Scenario { name: "backup", about: "save a backup, restore it on an empty profile, twice, and a wrong file", build: backup },
    Scenario { name: "sync", about: "sync with a stand-in phone (SyncServer.kt's protocol): discovery, wrong code, preview, files both ways, deletions, likes and playlists, again, lost connection", build: sync },
    Scenario { name: "empty", about: "empty and error states: missing music folder, empty folder, empty playlists, no results, empty queue", build: empty },
    Scenario { name: "sync-tags", about: "albums and covers fixed here reach the stand-in phone: an old phone app, the preview, songs that wait, an undo, and a sync started by the phone", build: sync_tags },
    Scenario { name: "sync-send", about: "a song dropped in the music folder and one downloaded in the app: the hint, the preview, sent to the stand-in phone into the same folders", build: sync_send },
    Scenario { name: "crossfade", about: "the setting; the next song takes over that long before the end; pause, skip and repeat one around it; listened time counted once", build: crossfade },
    Scenario { name: "crossfade-live", about: "two steady tones at 2 %: the level Windows reads during a crossfade, each with its own gain, and no gap with the crossfade off", build: crossfade_live },
    Scenario { name: "multi-select", about: "Ctrl / Shift+click and Ctrl+A in a song table; the menu acts on the selection: queue, playlist, like, hide, fix metadata, one confirmation to delete", build: multi_select },
    Scenario { name: "tray", about: "closing keeps playing (no window left), the icon's menu through Windows, a second launch shows the window, the mini player on top and its place remembered, the setting", build: tray_scenario },
    Scenario { name: "fix-metadata", about: "album, year, track and cover from a stand-in MusicBrainz: one song from its menu, the whole library from Settings, review and ticks, undo twice, cancel from a playlist", build: fix_metadata },
    Scenario { name: "sync-late-album", about: "a song comes from the phone without its album: this PC finds it by itself (stand-in MusicBrainz), the next sync gives it to the phone, and the one after has nothing to do", build: sync_late_album },
    Scenario { name: "sync-from-phone", about: "a sync with the code pairs the stand-in phone; its “Sync with PC now” then starts a sync the app runs by itself; Forget stops it", build: sync_from_phone },
    Scenario { name: "sync-from-phone-real-live", about: "the real phone: dry check, a sync with the code pairs it, then its “Sync with PC now” (pressed on the phone) sends one test song; stops if anything real would move", build: sync_from_phone_real_live },
    Scenario { name: "sync-real-live", about: "the real phone over Wi-Fi (code in MEDIADROP_PHONE_CODE, found by itself) up to the preview, then Cancel: nothing is synced", build: sync_real_live },
    Scenario { name: "sync-send-real-live", about: "one test song (MEDIADROP_SYNCTEST_MP3) via the real music folder's _synctest to the real phone; only that file is sent; the PC copy is removed", build: sync_send_real_live },
    Scenario { name: "persist-1", about: "change a sort, play, seek, pause, quit", build: persist_1 },
    Scenario { name: "persist-2", about: "started again: same sort, same song, position and queue", build: persist_2 },
];

// ---- Helpers ------------------------------------------------------------------------------------

pub(super) fn row(t: &Track) -> String {
    format!("{} — {}", t.title, t.artist)
}

/// `n` songs among the first rows of All Songs (on screen without scrolling), with distinct
/// labels and long enough to seek in.
pub(super) fn songs(app: &App, n: usize) -> Result<Vec<Track>, String> {
    let view = app.find(ALL_SONGS_ID).ok_or("no All Songs")?;
    let mut out: Vec<Track> = Vec::new();
    for t in view.tracks.iter().take(9) {
        if app.d.hidden.contains(&t.path) || t.duration_ms < 60_000 {
            continue;
        }
        if out.iter().any(|o| row(o) == row(t) || o.title == t.title) {
            continue;
        }
        out.push(t.clone());
        if out.len() == n {
            return Ok(out);
        }
    }
    Err(format!("need {n} songs of a minute or more in the first rows of All Songs, found {}", out.len()))
}

pub(super) fn open_all_songs() -> Vec<Step> {
    vec![
        Step::Click(t("All Songs")),
        wait_for("All Songs is shown", 5, |a| *a.route() == Route::Playlist(ALL_SONGS_ID.into())),
    ]
}

pub(super) fn current_is(path: &str) -> impl Fn(&App) -> bool + 'static {
    let p = path.to_string();
    move |a| a.player.current_path() == Some(p.as_str())
}

pub(super) fn plays(path: &str) -> impl Fn(&App) -> bool + 'static {
    let p = path.to_string();
    move |a| a.player.current_path() == Some(p.as_str()) && a.player.playing && a.player.position_ms() > 300
}

pub(super) fn up_next_paths(a: &App) -> Vec<String> {
    a.player.queue.up_next(1000).into_iter().map(|(_, p)| p).collect()
}

pub(super) fn titles(a: &App, paths: &[String]) -> String {
    paths.iter().take(5).map(|p| a.track(p).map(|t| t.title.clone()).unwrap_or_else(|| p.clone())).collect::<Vec<_>>().join(", ")
}

/// Plays `t` from All Songs (a precondition, not the thing tested).
pub(super) fn start(t: &Track) -> Vec<Step> {
    let label = row(t);
    let path = t.path.clone();
    vec![
        Step::DoubleClick(super::t(label)),
        wait_for(format!("“{}” plays", t.title), 15, plays(&path)),
    ]
}

/// A year of made-up listening (a fixture, so the stats pages have something to show).
pub(super) fn seed_history() -> Step {
    setup("a year of made-up listening history", |a| {
        let view = a.find(ALL_SONGS_ID).unwrap();
        let keys: Vec<(String, i64)> = view.tracks.iter().take(80).map(|t| (t.key.clone(), t.duration_ms)).collect();
        let now = mediadrop_core::storage::now_ms();
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let mut rnd = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        for i in 0..700_i64 {
            // Favourites come up more often; the time of day follows an evening curve.
            let k = (rnd(keys.len() as u64) * rnd(keys.len() as u64) / keys.len() as u64) as usize;
            let days = rnd(330) as i64;
            let hour = [8, 12, 13, 17, 18, 19, 20, 21, 21, 22, 22, 23][rnd(12) as usize];
            let at = now - days * 86_400_000 - ((now / 3_600_000) % 24 - hour).rem_euclid(24) * 3_600_000;
            let (key, dur) = &keys[k];
            a.stats.record(key, (*dur).max(60_000), true, 1_000_000 + i, at);
        }
        a.stats.close_open();
        a.stats_version += 1;
        a.invalidate();
    })
}

pub(super) fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

// ---- Scenarios ----------------------------------------------------------------------------------

fn tour(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 3)?;
    // The artist with the most albums, and one of them.
    let artist_view = app
        .d
        .artists
        .iter()
        .max_by_key(|v| v.tracks.iter().filter(|t| !t.album.trim().is_empty()).map(|t| t.album.clone()).collect::<std::collections::HashSet<_>>().len())
        .ok_or("no artist")?;
    let artist = artist_view.name.clone();
    let album = artist_view.tracks.iter().map(|t| t.album.clone()).find(|a| !a.trim().is_empty()).ok_or("no album in the library")?;
    let mut v = vec![Step::Wait(secs(1)), shot("home")];
    v.push(Step::Scroll(t("Page"), 600.0));
    v.push(shot("home-scrolled"));
    v.extend(open_all_songs());
    v.push(shot("all-songs"));
    v.push(Step::Hover(t(row(&s[1]))));
    v.push(shot("row-hover"));
    v.extend(start(&s[0]));
    v.push(Step::Wait(secs(2)));
    v.push(shot("playing"));
    v.push(Step::RightClick(t(row(&s[1]))));
    v.push(shot("context-menu"));
    v.push(Step::Hover(t("Add to playlist")));
    v.push(shot("context-menu-playlists"));
    v.push(Step::Key(Key::Escape, Modifiers::NONE));
    v.push(Step::Click(t("pill:Queue")));
    v.push(wait_for("the queue panel is shown", 5, |a| a.right == RightView::Queue));
    v.push(shot("queue-panel"));
    v.push(Step::Click(t("pill:Lyrics")));
    v.push(wait_for("the lyrics panel is shown", 5, |a| a.right == RightView::Lyrics));
    v.push(shot("lyrics-panel"));
    v.push(Step::Click(t("pill:Now playing")));
    v.push(wait_for("the now playing panel is shown", 5, |a| a.right == RightView::NowPlaying));
    v.push(shot("now-playing-panel"));
    v.push(now_cover_square());
    let a = artist.clone();
    v.push(setup(format!("open the artist page of {artist}"), move |app| app.open_artist(&a)));
    v.push(shot("artist"));
    let al = album.clone();
    v.push(setup(format!("open the album page of {album}"), move |app| app.open_album(&al)));
    v.push(shot("album"));
    v.push(Step::Click(t("Search")));
    let q: String = artist.split_whitespace().next().unwrap_or("a").to_string();
    v.push(Step::Type(q));
    v.push(wait_for("search results", 5, |a| *a.route() == Route::Search));
    v.push(shot("search"));
    v.push(Step::Click(t("Create playlist")));
    v.push(wait_for("the new playlist dialog", 5, |a| a.dialog.is_some()));
    v.push(shot("dialog-new-playlist"));
    v.push(Step::Click(t("Cancel")));
    v.push(wait_for("the dialog closed", 5, |a| a.dialog.is_none()));
    v.push(Step::Click(t("Settings")));
    v.push(wait_for("settings", 5, |a| *a.route() == Route::Settings));
    v.push(shot("settings"));
    v.push(seed_history());
    v.push(Step::Click(t("Listening stats")));
    v.push(wait_for("stats", 5, |a| *a.route() == Route::Stats));
    v.push(Step::Wait(secs(1)));
    v.push(shot("stats"));
    v.push(Step::Scroll(t("Page"), 700.0));
    v.push(shot("stats-scrolled"));
    v.push(Step::Click(t("Sleep timer")));
    v.push(shot("sleep-menu"));
    v.push(Step::Key(Key::Escape, Modifiers::NONE));
    // The main pages again in a small window and a large one.
    for (w, h, tag) in [(1000.0, 640.0, "small"), (1920.0, 1080.0, "large")] {
        v.push(Step::Resize(w, h));
        v.push(Step::Click(t("Home")));
        v.push(wait_for("Home", 3, |a| *a.route() == Route::Home));
        v.push(Step::Scroll(t("Page"), -5000.0));
        v.push(Step::Wait(secs(1)));
        v.push(shot(&format!("{tag}-home")));
        v.extend(open_all_songs());
        v.push(Step::Scroll(t("Page"), -5000.0));
        v.push(Step::Wait(secs(1)));
        v.push(shot(&format!("{tag}-all-songs")));
        v.push(Step::RightClick(t(row(&s[1]))));
        v.push(shot(&format!("{tag}-context-menu")));
        v.push(Step::Key(Key::Escape, Modifiers::NONE));
        for (pill, view, name) in [("pill:Queue", RightView::Queue, "queue"), ("pill:Lyrics", RightView::Lyrics, "lyrics"), ("pill:Now playing", RightView::NowPlaying, "now-playing")] {
            v.push(Step::Click(t(pill)));
            v.push(wait_for(format!("the {name} panel"), 5, move |a| a.right == view));
            v.push(shot(&format!("{tag}-{name}")));
        }
        v.push(now_cover_square());
        let a = artist.clone();
        v.push(setup("open the artist page", move |app| app.open_artist(&a)));
        v.push(shot(&format!("{tag}-artist")));
        v.push(setup("open the search page", |app| app.open(Route::Search)));
        v.push(shot(&format!("{tag}-search")));
        v.push(Step::Click(t("Settings")));
        v.push(wait_for("settings", 5, |a| *a.route() == Route::Settings));
        v.push(shot(&format!("{tag}-settings")));
        v.push(Step::Click(t("Listening stats")));
        v.push(wait_for("stats", 5, |a| *a.route() == Route::Stats));
        v.push(Step::Wait(secs(1)));
        v.push(shot(&format!("{tag}-stats")));
        v.push(Step::Click(t("Sync with phone")));
        v.push(wait_for("the sync page", 5, |a| *a.route() == Route::Sync));
        v.push(shot(&format!("{tag}-sync")));
        v.push(Step::Click(t("Download music")));
        v.push(wait_for("the download dialog", 5, |a| a.dl.open));
        v.push(shot(&format!("{tag}-download")));
        v.push(Step::Click(t("Close downloads")));
        v.push(wait_for("the dialog closed", 5, |a| !a.dl.open));
    }
    v.push(Step::Resize(1400.0, 860.0));
    Ok(v)
}


fn home_history(app: &App) -> Result<Vec<Step>, String> {
    let folder = app.d.playlists.iter().find(|p| p.kind == mediadrop_core::view::ViewKind::Folder).map(|p| p.name.clone()).ok_or("no folder playlist")?;
    let mut v = vec![check("a fresh Home has no history shelves", |a| {
        crate::selftest::ensure(a.prefs.recent.is_empty(), || format!("recent: {:?}", a.prefs.recent))
    })];
    v.push(seed_history());
    // Play a folder playlist from its page: it becomes "recently played".
    v.push(Step::Click(t(folder.clone())));
    v.push(Step::Click(t("Play")));
    v.push(wait_for("it plays", 15, |a| a.player.playing));
    v.push(Step::Click(t("Home")));
    v.push(wait_for("Home", 3, |a| *a.route() == Route::Home));
    v.push(Step::Sees(t("Section: Recently played")));
    v.push(Step::Sees(t("Section: Latest songs")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("home-with-history"));
    v.push(Step::Scroll(t("Page"), 500.0));
    v.push(Step::Sees(t("Section: Most played")));
    v.push(Step::Wait(secs(1)));
    v.push(shot("home-most-played"));
    v.push(Step::Click(t("Show all: Most played")));
    v.push(wait_for("the Most played page", 3, |a| *a.route() == Route::Playlist(mediadrop_core::model::MOST_PLAYED_ID.into())));
    v.push(shot("most-played-page"));
    Ok(v)
}

/// The "Now playing" cover is drawn square, as wide as the panel.
fn now_cover_square() -> Step {
    check("the Now playing cover is square and fills the panel width", |a| {
        let Some((r, w)) = a.now_cover else { return Err("the cover was not drawn".into()) };
        ensure((r.width() - r.height()).abs() < 0.5 && (r.width() - w).abs() < 0.5, || {
            format!("cover drawn {:.1}×{:.1}, panel {:.1} wide", r.width(), r.height(), w)
        })
    })
}
