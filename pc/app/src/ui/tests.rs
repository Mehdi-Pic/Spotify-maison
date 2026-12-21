//! UI tests: the real `App::ui` driven by pointer events (egui_kittest), on a made-up library.
//! The files don't exist, so the audio output never plays them; these tests check what the UI
//! hands to the player (queue, index, play state), not sound.

use std::collections::HashMap;

use egui::vec2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use mediadrop_core::model::*;

use crate::app::{App, Route};
use crate::theme;

const ROOT: &str = "C:\\MediaDrop-ui-test";

fn song(name: &str, artist: &str, i: i64) -> Track {
    Track::new(format!("{ROOT}\\Rock\\{name}.mp3"), name, artist, "Album", 200_000 + i * 1000, None, 1, 1_700_000_000_000 + i)
}

/// The app under test, and its data folder, removed after the app is gone (fields drop in order).
struct Rig {
    h: Harness<'static, App>,
    _dir: mediadrop_core::storage::TempDir,
}

impl std::ops::Deref for Rig {
    type Target = Harness<'static, App>;
    fn deref(&self) -> &Self::Target {
        &self.h
    }
}

impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.h
    }
}

/// An app with three songs in one folder playlist, showing All Songs.
fn harness() -> Rig {
    let dir = mediadrop_core::storage::TempDir::new("ui-test");
    let mut app = App::load(egui::Context::default(), dir.to_path_buf());
    let songs = [song("Alpha", "Artist A", 1), song("Beta", "Artist B", 2), song("Gamma", "Artist C", 3)];
    let playlist = Playlist {
        id: format!("{ROOT}\\Rock"),
        name: "Rock".into(),
        track_paths: songs.iter().map(|t| t.path.clone()).collect(),
    };
    let tracks: HashMap<String, Track> = songs.into_iter().map(|t| (t.path.clone(), t)).collect();
    app.prefs.root = ROOT.into();
    app.prefs.sorts.insert(ALL_SONGS_ID.into(), "custom".into());
    app.set_library(Library::new(ROOT, tracks, vec![playlist]));
    app.tick();
    app.open(Route::Playlist(ALL_SONGS_ID.into()));
    let mut h = Harness::builder()
        .with_size(vec2(1400.0, 860.0))
        // One frame per input event: 50 ms frames keep two clicks inside the double-click delay.
        .with_step_dt(0.05)
        .with_context_setup(|ctx| {
            theme::fonts(ctx);
            theme::setup(ctx);
        })
        .build_ui_state(|ui, app: &mut App| app.ui(ui), app);
    h.run_steps(3);
    Rig { h, _dir: dir }
}

fn path(name: &str) -> String {
    format!("{ROOT}\\Rock\\{name}.mp3")
}

/// Clicks a row `times` times on its title, like a person would (its middle may be the album link).
fn click_title(h: &mut Harness<App>, label: &str, times: usize) {
    let r = h.get_by_label(label).rect();
    let pos = egui::pos2(r.left() + 130.0, r.center().y);
    h.hover_at(pos);
    for _ in 0..times {
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE });
        }
    }
    h.run_steps(2);
}

fn current(h: &Harness<App>) -> Option<String> {
    h.state().player.current_path().map(str::to_string)
}

#[test]
fn double_click_on_a_row_plays_the_page_from_that_song() {
    let mut h = harness();
    let rows: Vec<String> = h.state().find(ALL_SONGS_ID).unwrap().rows().into_iter().map(|t| t.path).collect();
    assert_eq!(vec![path("Alpha"), path("Beta"), path("Gamma")], rows);

    click_title(&mut h, "Beta — Artist B", 2);

    let p = &h.state().player;
    assert_eq!(Some(path("Beta")), current(&h));
    assert_eq!(rows, p.queue.paths(), "the queue is the page's songs");
    assert_eq!(ALL_SONGS_ID, p.queue.from);
    assert!(p.playing);
}

#[test]
fn single_click_only_selects() {
    let mut h = harness();
    click_title(&mut h, "Gamma — Artist C", 1);
    assert_eq!(std::collections::HashSet::from([path("Gamma")]), h.state().selected);
    assert!(h.state().player.queue.is_empty());
}

#[test]
fn hover_play_button_next_and_previous() {
    let mut h = harness();
    // The # column turns into a play button on hover.
    let alpha = h.get_by_label("Alpha — Artist A").rect();
    h.hover_at(alpha.center());
    h.run_steps(2);
    h.get_by_label("Play Alpha").click();
    h.run_steps(2);
    assert_eq!(Some(path("Alpha")), current(&h));

    h.get_by_label("Next (Ctrl+Right)").click();
    h.run_steps(2);
    assert_eq!(Some(path("Beta")), current(&h));
    // Within 3 seconds of the start, previous goes back a song.
    h.get_by_label("Previous (Ctrl+Left)").click();
    h.run_steps(2);
    assert_eq!(Some(path("Alpha")), current(&h));

    // Play / pause.
    assert!(h.state().player.playing);
    h.get_by_label("Pause").click();
    h.run_steps(2);
    assert!(!h.state().player.playing);
}

#[test]
fn drag_in_the_queue_reorders_it() {
    let mut h = harness();
    let alpha = h.get_by_label("Alpha — Artist A");
    alpha.click();
    alpha.click();
    h.run_steps(2);
    h.get_by_label("Queue").click();
    h.run_steps(3);

    let from = h.get_by_label("Queued: Beta").rect().center();
    let to = h.get_by_label("Queued: Gamma").rect().center();
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    for k in 1..=6 {
        h.hover_at(from + (to - from) * (k as f32 / 6.0));
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(3);

    let up: Vec<String> = h.state().player.queue.up_next(10).into_iter().map(|(_, p)| p).collect();
    assert_eq!(vec![path("Gamma"), path("Beta")], up);
    assert_eq!(Some(path("Alpha")), current(&h), "the playing song stays");
}

#[test]
fn context_menu_play_next() {
    let mut h = harness();
    let alpha = h.get_by_label("Alpha — Artist A");
    alpha.click();
    alpha.click();
    h.run_steps(2);
    // Gamma right after Alpha.
    h.get_by_label("Gamma — Artist C").click_secondary();
    h.run_steps(2);
    h.get_by_label("Play next").click();
    h.run_steps(2);
    let up: Vec<String> = h.state().player.queue.up_next(10).into_iter().map(|(_, p)| p).collect();
    assert_eq!(path("Gamma"), up[0]);
}


#[test]
fn album_link_in_a_row_opens_the_album() {
    let mut h = harness();
    h.get_all_by_label("Album: Album").next().unwrap().click();
    h.run_steps(2);
    assert_eq!(&Route::Playlist("album:album".into()), h.state().route());
    assert!(h.state().player.queue.is_empty(), "a link does not play");
}

#[test]
fn ctrl_shift_and_ctrl_a_select_rows() {
    let mut h = harness();
    let rows = [path("Alpha"), path("Beta"), path("Gamma")];
    let a = h.state_mut();
    let sel = |a: &App| {
        let mut v: Vec<String> = a.selected.iter().cloned().collect();
        v.sort();
        v
    };
    a.select(&rows, &rows[2], false, false);
    a.select(&rows, &rows[0], false, true);
    assert_eq!(rows.to_vec(), sel(a), "upwards too");
    a.select(&rows, &rows[1], false, true);
    assert_eq!(rows[1..].to_vec(), sel(a), "a second Shift+click starts from the same row");
    a.select(&rows, &rows[1], true, false);
    assert_eq!(rows[2..].to_vec(), sel(a));
    a.clear_selection();
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    assert_eq!(rows.to_vec(), sel(h.state()));
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert!(h.state().selected.is_empty());
}
