//! Several rows selected at once, on copies in a music folder of its own (`prepare_select`).

use std::path::Path;

use egui::{Key, Modifiers};
use mediadrop_core::view::SortMode;

use super::{open_all_songs, row, secs, up_next_paths};
use crate::app::App;
use crate::selftest::{check, ensure, setup, shot, t, wait_for, Step};

pub(super) fn multi_select(app: &App) -> Result<Vec<Step>, String> {
    ensure(app.prefs.root.contains("mediadrop-selftest"), || "run through the driver: it prepares the music folder".into())?;
    let song = |n: &str| app.lib.tracks.values().find(|t| t.title == n).cloned().ok_or(format!("no {n}"));
    // Title order: Five, Four, One, Three, Two.
    let s = [song("Five")?, song("Four")?, song("One")?, song("Three")?, song("Two")?];
    let p: Vec<String> = s.iter().map(|t| t.path.clone()).collect();
    let r = |i: usize| t(row(&s[i]));
    let is = |want: Vec<String>| move |a: &App| {
        let mut got: Vec<_> = a.selected.iter().cloned().collect();
        let mut want = want.clone();
        got.sort();
        want.sort();
        ensure(got == want, || format!("selected {got:?}, wanted {want:?}"))
    };
    let mut v = open_all_songs();
    let bin = app.dir.join("recycle-bin");
    v.push(setup("sorted by title; a stand-in recycle bin", move |a| {
        a.set_sort(mediadrop_core::model::ALL_SONGS_ID, SortMode::Title);
        *crate::tools::TRASH_OVERRIDE.lock().unwrap() = Some(bin.clone());
    }));
    v.push(Step::Wait(secs(1)));
    v.push(Step::Click(r(0)));
    v.push(check("one row", is(vec![p[0].clone()])));
    v.push(Step::Wait(secs(1)));
    v.push(Step::ClickWith(r(2), Modifiers::CTRL));
    v.push(check("Ctrl adds a row", is(vec![p[0].clone(), p[2].clone()])));
    v.push(Step::ClickWith(r(4), Modifiers::SHIFT));
    v.push(check("Shift selects from the last clicked row", is(p[2..=4].to_vec())));
    v.push(Step::ClickWith(r(3), Modifiers::CTRL));
    v.push(check("Ctrl takes a row out", is(vec![p[2].clone(), p[4].clone()])));
    v.push(Step::Key(Key::A, Modifiers::CTRL));
    v.push(check("Ctrl+A: all five", is(p.clone())));

    v.push(Step::RightClick(r(1)));
    v.push(Step::Sees(t("5 songs selected")));
    v.push(shot("menu-of-the-selection"));
    v.push(Step::Click(t("Add to Liked Songs")));
    v.push(check("all liked", |a| ensure(a.d.liked.len() == 5, || format!("{:?}", a.d.liked))));

    // Play next keeps the page's order.
    v.push(Step::Wait(secs(1)));
    v.push(Step::DoubleClick(r(4)));
    let last = p[4].clone();
    v.push(wait_for("“Two” plays", 15, move |a| a.player.current_path() == Some(last.as_str()) && a.player.playing));
    v.push(Step::Click(r(1)));
    v.push(Step::ClickWith(r(3), Modifiers::SHIFT));
    v.push(Step::RightClick(r(2)));
    v.push(Step::Click(t("Play next")));
    let want = p[1..=3].to_vec();
    v.push(check("Four, One, Three come next, in that order", move |a| ensure(up_next_paths(a).starts_with(&want), || format!("{:?}", up_next_paths(a)))));

    v.push(Step::RightClick(r(2)));
    v.push(Step::Click(t("Hide songs")));
    let hidden = p[1..=3].to_vec();
    v.push(check("the three are hidden", move |a| ensure(a.d.hidden.len() == 3 && hidden.iter().all(|h| a.d.hidden.contains(h)), || format!("{:?}", a.d.hidden))));
    v.push(Step::RightClick(r(2)));
    v.push(Step::Click(t("Show songs")));
    v.push(check("and shown again", |a| ensure(a.d.hidden.is_empty(), || format!("{:?}", a.d.hidden))));

    v.push(Step::RightClick(r(2)));
    v.push(Step::Click(t("Add to playlist")));
    v.push(Step::Click(t("+ New playlist…")));
    v.push(Step::Type("Three of them".into()));
    v.push(Step::Click(t("Create")));
    v.push(check("a playlist of the three, in order", {
        let keys: Vec<String> = s[1..=3].iter().map(|t| t.key.clone()).collect();
        move |a| ensure(a.users.all.iter().any(|u| u.name == "Three of them" && u.keys == keys), || format!("{:?}", a.users.all))
    }));

    // A right-click outside the selection is about that row alone.
    v.push(Step::RightClick(r(0)));
    v.push(Step::Sees(t("Delete file…")));
    v.push(Step::Key(Key::Escape, Modifiers::NONE));
    v.push(check("that row alone is selected", is(vec![p[0].clone()])));

    // Delete two: one confirmation; Cancel first.
    v.push(Step::Wait(secs(1)));
    v.push(Step::ClickWith(r(1), Modifiers::CTRL));
    v.push(Step::RightClick(r(1)));
    v.push(Step::Click(t("Delete 2 files…")));
    v.push(Step::Sees(t("Delete 2 files?")));
    v.push(shot("one-confirmation"));
    v.push(Step::Click(t("Cancel")));
    let two = p[0..=1].to_vec();
    v.push(check("Cancel deletes nothing", move |a| ensure(a.lib.tracks.len() == 5 && two.iter().all(|f| Path::new(f).exists()), || "something went".into())));
    v.push(Step::RightClick(r(1)));
    v.push(Step::Click(t("Delete 2 files…")));
    v.push(Step::Click(t("Confirm delete")));
    let (gone, kept) = (p[0..=1].to_vec(), p[2..=4].to_vec());
    v.push(check("two files in the (stand-in) recycle bin, three left, nothing selected", move |a| {
        ensure(gone.iter().all(|f| !Path::new(f).exists()) && kept.iter().all(|f| Path::new(f).exists()), || "wrong files on disk".into())?;
        ensure(std::fs::read_dir(a.dir.join("recycle-bin")).map(|d| d.count()).unwrap_or(0) == 2, || "not in the bin".into())?;
        ensure(a.lib.tracks.len() == 3 && a.d.liked.len() == 3 && a.selected.is_empty(), || format!("{} songs, {} liked, {} selected", a.lib.tracks.len(), a.d.liked.len(), a.selected.len()))
    }));
    v.push(Step::Wait(secs(1)));
    v.push(shot("after-delete"));
    Ok(v)
}
