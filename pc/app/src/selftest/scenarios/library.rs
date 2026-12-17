//! Scenarios about the library: likes, the song menu, playlists, search, persistence.

use std::time::Duration;

use egui::{Key, Modifiers};
use mediadrop_core::model::{ALL_SONGS_ID, LIKED_ID};
use mediadrop_core::view::SortMode;

use super::*;
use crate::app::{App, Route};
use crate::selftest::{check, dynamic, ensure, setup, shot, t, wait_for, Step};

pub(super) fn likes_menu(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 4)?;
    let (p0, p1, p2, p3) = (s[0].path.clone(), s[1].path.clone(), s[2].path.clone(), s[3].path.clone());
    let k1 = s[1].key.clone();
    let mut v = vec![setup("a playlist “Selftest mix”", |a| {
        a.create_playlist("Selftest mix", &[]);
    })];
    v.extend(open_all_songs());
    v.extend(start(&s[0]));
    v.push(Step::Hover(t(row(&s[1]))));
    v.push(Step::Click(t(format!("Like {}", s[1].title))));
    v.push(wait_for("liked from the row", 3, {
        let p1 = p1.clone();
        move |a| a.d.liked.contains(&p1)
    }));
    v.push(Step::Click(t("Add to Liked Songs")));
    v.push(wait_for("liked from the bar", 3, {
        let p0 = p0.clone();
        move |a| a.d.liked.contains(&p0)
    }));
    v.push(shot("liked"));
    v.push(Step::RightClick(t(row(&s[2]))));
    v.push(shot("menu"));
    v.push(Step::Click(t("Play next")));
    v.push(wait_for("play next puts it first in Up next", 3, {
        let p2 = p2.clone();
        move |a| up_next_paths(a).first() == Some(&p2)
    }));
    v.push(Step::RightClick(t(row(&s[3]))));
    v.push(Step::Click(t("Add to queue")));
    v.push(wait_for("add to queue puts it last", 3, {
        let p3 = p3.clone();
        move |a| up_next_paths(a).last() == Some(&p3)
    }));
    v.push(Step::RightClick(t(row(&s[1]))));
    v.push(Step::Hover(t("Add to playlist")));
    v.push(shot("menu-add-to-playlist"));
    v.push(Step::Click(t("Add to Selftest mix")));
    v.push(wait_for("added to the playlist", 3, move |a| a.users.all.iter().any(|p| p.name == "Selftest mix" && p.keys == [k1.clone()])));
    v.push(Step::RightClick(t(row(&s[3]))));
    v.push(Step::Click(t("Hide song")));
    v.push(wait_for("hidden", 3, {
        let p3 = p3.clone();
        move |a| a.d.hidden.contains(&p3)
    }));
    v.push(check("a hidden song leaves the upcoming queue", {
        let p3 = p3.clone();
        move |a| ensure(!up_next_paths(a).contains(&p3), || "still in Up next".into())
    }));
    v.push(shot("hidden-row"));
    v.push(Step::Click(t("Liked Songs")));
    v.push(wait_for("Liked Songs is shown", 5, |a| *a.route() == Route::Playlist(LIKED_ID.into())));
    v.push(check("Liked Songs lists both, last liked first", {
        move |a| {
            let v = a.find(LIKED_ID).ok_or("no Liked Songs")?;
            let paths: Vec<&str> = v.tracks.iter().map(|t| t.path.as_str()).collect();
            ensure(paths.first() == Some(&p0.as_str()) && paths.contains(&p1.as_str()), || format!("{paths:?}"))
        }
    }));
    v.push(shot("liked-songs"));
    v.push(Step::Click(t("Remove from Liked Songs")));
    v.push(wait_for("unliked from the bar", 3, |a| a.player.current_path().is_some_and(|p| !a.d.liked.contains(p))));
    Ok(v)
}

fn playlist_named(a: &App, name: &str) -> Option<(String, Vec<String>)> {
    a.users.all.iter().find(|p| p.name == name).map(|p| (p.id.clone(), p.keys.clone()))
}

pub(super) fn playlists(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 3)?;
    let keys: Vec<String> = s.iter().map(|t| t.key.clone()).collect();
    let mut v = vec![Step::Click(t("Create playlist"))];
    v.push(wait_for("the dialog", 3, |a| a.dialog.is_some()));
    v.push(Step::Type("Road trip".into()));
    v.push(shot("dialog-new"));
    v.push(Step::Click(t("Create")));
    v.push(wait_for("“Road trip” exists and is shown", 3, |a| {
        playlist_named(a, "Road trip").is_some_and(|(id, _)| *a.route() == Route::Playlist(id))
    }));
    v.push(shot("empty-playlist"));
    v.extend(open_all_songs());
    for x in &s {
        v.push(Step::RightClick(t(row(x))));
        v.push(Step::Hover(t("Add to playlist")));
        v.push(Step::Click(t("Add to Road trip")));
    }
    v.push(wait_for("3 songs in it, in order", 3, {
        let keys = keys.clone();
        move |a| playlist_named(a, "Road trip").is_some_and(|(_, k)| k == keys)
    }));
    v.push(Step::Click(t("Road trip")));
    v.push(wait_for("its page", 3, |a| matches!(a.route(), Route::Playlist(id) if id.starts_with("u:"))));
    v.push(shot("playlist"));
    v.push(Step::Drag(t(row(&s[0])), t(row(&s[2]))));
    v.push(wait_for("the first song dragged to the end", 3, {
        let want = vec![keys[1].clone(), keys[2].clone(), keys[0].clone()];
        move |a| playlist_named(a, "Road trip").is_some_and(|(_, k)| k == want)
    }));
    v.push(shot("playlist-reordered"));
    v.push(Step::Click(t("Playlist menu")));
    v.push(Step::Click(t("Rename…")));
    v.push(wait_for("the rename dialog", 3, |a| a.dialog.is_some()));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(Step::Type("Night drive".into()));
    v.push(shot("dialog-rename"));
    v.push(Step::Click(t("Save")));
    v.push(wait_for("renamed", 3, |a| playlist_named(a, "Night drive").is_some() && playlist_named(a, "Road trip").is_none()));
    v.push(Step::Click(t("Playlist menu")));
    v.push(Step::Click(t("Delete…")));
    v.push(wait_for("the delete dialog", 3, |a| a.dialog.is_some()));
    v.push(shot("dialog-delete"));
    v.push(Step::Click(t("Delete")));
    v.push(wait_for("deleted, and its page left", 3, |a| {
        playlist_named(a, "Night drive").is_none() && !matches!(a.route(), Route::Playlist(id) if id.starts_with("u:"))
    }));
    v.push(check("playlists.json has none left", |a| {
        let text = std::fs::read_to_string(a.dir.join("playlists.json")).unwrap_or_default();
        ensure(!text.contains("Night drive") && !text.contains("Road trip"), || text.clone())
    }));
    v.push(shot("after-delete"));
    Ok(v)
}

pub(super) fn search(app: &App) -> Result<Vec<Step>, String> {
    // An artist with an album, found by the first word of their name.
    let (artist_id, name, album) = app
        .d
        .artists
        .iter()
        .find_map(|v| {
            let album = v.tracks.iter().map(|t| t.album.clone()).find(|a| !a.trim().is_empty())?;
            (v.name.chars().count() >= 4).then(|| (v.id.clone(), v.name.clone(), album))
        })
        .ok_or("no artist with an album")?;
    let query = name.clone();
    let mut v = vec![Step::Click(t("Search"))];
    v.push(Step::Type(query.clone()));
    v.push(wait_for("the search page", 3, |a| *a.route() == Route::Search));
    v.push(check("the field holds what was typed", move |a| ensure(a.search == query, || format!("“{}”", a.search))));
    v.push(Step::Wait(Duration::from_millis(500)));
    v.push(shot("results"));
    v.push(Step::Click(t(format!("Artist card: {name}"))));
    v.push(wait_for(format!("the page of {name}"), 3, {
        let id = artist_id.clone();
        move |a| *a.route() == Route::Playlist(id.clone())
    }));
    v.push(Step::Wait(Duration::from_millis(500)));
    v.push(shot("artist"));
    let album_id = format!("{}{}", mediadrop_core::model::ALBUM_PREFIX, mediadrop_core::text::normalize(&album));
    let album_name = app.find(&album_id).map(|v| v.name.clone()).ok_or("the album has no page")?;
    v.push(Step::Click(t(format!("Card: {album_name}"))));
    v.push(wait_for(format!("the album {album}"), 3, |a| matches!(a.route(), Route::Playlist(id) if id.starts_with("album:"))));
    v.push(Step::Wait(Duration::from_millis(500)));
    v.push(shot("album"));
    v.push(Step::Click(t("Go back")));
    v.push(wait_for("back to the artist", 3, move |a| *a.route() == Route::Playlist(artist_id.clone())));
    // The album link in a song row (search results show the album column).
    let with_album = app.lib.all_tracks().find(|t| !t.album.trim().is_empty() && !app.d.hidden.contains(&t.path)).cloned().ok_or("no song with an album")?;
    let (title, row_album) = (with_album.title.clone(), with_album.album.clone());
    v.push(Step::Click(t("Search")));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(Step::Type(title.clone()));
    v.push(Step::Sees(t(format!("Album: {row_album}"))));
    v.push(shot("results-with-album"));
    v.push(Step::Click(t(format!("Album: {row_album}"))));
    let want = format!("{}{}", mediadrop_core::model::ALBUM_PREFIX, mediadrop_core::text::normalize(&row_album));
    v.push(wait_for(format!("the row's album link opens {row_album}"), 3, move |a| *a.route() == Route::Playlist(want.clone())));
    v.push(Step::Click(t("Go back")));
    v.push(wait_for("back to the search", 3, |a| *a.route() == Route::Search));
    v.push(Step::Key(Key::Escape, Modifiers::NONE));
    Ok(v)
}

/// What phase 1 left for phase 2 to find.
fn expect_file(a: &App) -> std::path::PathBuf {
    a.dir.join("selftest-expect.json")
}

pub(super) fn persist_1(app: &App) -> Result<Vec<Step>, String> {
    let _ = songs(app, 1)?;
    let mut v = open_all_songs();
    v.push(Step::Click(t("Sort by")));
    v.push(shot("sort-menu"));
    v.push(Step::Click(t("Title")));
    v.push(wait_for("sorted by title", 3, |a| a.find(ALL_SONGS_ID).is_some_and(|v| v.sort == SortMode::Title)));
    v.push(shot("sorted"));
    // Play the third row of the sorted page.
    v.push(Step::DoubleClick(dynamic(|a| {
        let v = a.find(ALL_SONGS_ID).unwrap();
        v.tracks.iter().filter(|t| !a.d.hidden.contains(&t.path)).nth(2).map(row).unwrap_or_default()
    })));
    v.push(wait_for("the third sorted row plays", 10, |a| {
        let v = a.find(ALL_SONGS_ID).unwrap();
        let third = v.tracks.iter().filter(|t| !a.d.hidden.contains(&t.path)).nth(2).map(|t| t.path.as_str());
        a.player.playing && a.player.current_path() == third
    }));
    v.push(Step::ClickAt(t("Seek bar"), 0.4));
    v.push(Step::Wait(secs(2)));
    v.push(Step::Key(Key::Space, Modifiers::NONE));
    v.push(wait_for("paused", 3, |a| !a.player.playing));
    v.push(setup("write what phase 2 must find", |a| {
        let e = serde_json::json!({
            "path": a.player.current_path(),
            "position": a.player.position_ms(),
            "queue": a.player.queue.paths(),
            "current": a.player.queue.current_index(),
        });
        let _ = std::fs::write(expect_file(a), e.to_string());
    }));
    v.push(shot("before-quit"));
    Ok(v)
}

pub(super) fn persist_2(app: &App) -> Result<Vec<Step>, String> {
    let text = std::fs::read_to_string(expect_file(app)).map_err(|e| format!("phase 1 left nothing: {e}"))?;
    let e: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let path = e["path"].as_str().unwrap_or_default().to_string();
    let pos = e["position"].as_u64().unwrap_or(0);
    let queue: Vec<String> = e["queue"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let current = e["current"].as_u64().map(|c| c as usize);
    let mut v = vec![check("the same song, paused, at the same place", {
        let path = path.clone();
        move |a| {
            ensure(a.player.current_path() == Some(path.as_str()), || format!("current {:?}", a.player.current_path()))?;
            ensure(!a.player.playing, || "playing".into())?;
            let p = a.player.position_ms();
            ensure(p.abs_diff(pos) <= 1500, || format!("position {p} ms, was {pos} ms"))
        }
    })];
    v.push(check("the same queue", move |a| {
        ensure(a.player.queue.paths() == queue && a.player.queue.current_index() == current, || {
            format!("{} items (was {}), current {:?} (was {current:?})", a.player.queue.len(), queue.len(), a.player.queue.current_index())
        })
    }));
    v.push(shot("restored"));
    v.extend(open_all_songs());
    v.push(check("All Songs is still sorted by title", |a| {
        ensure(a.find(ALL_SONGS_ID).is_some_and(|v| v.sort == SortMode::Title), || "sort lost".into())
    }));
    v.push(shot("sort-kept"));
    v.push(Step::Click(t("Play (Space)")));
    v.push(wait_for("resumes from there", 10, move |a| a.player.playing && a.player.position_ms() > pos && a.player.current_path() == Some(path.as_str())));
    Ok(v)
}
