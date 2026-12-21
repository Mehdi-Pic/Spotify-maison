//! Scenarios about playing: the player bar, the queue, the sleep timer, the stats.

use std::time::Duration;

use egui::{Key, Modifiers};
use mediadrop_core::model::{Track, ALL_SONGS_ID};
use mediadrop_core::queue::Repeat;

use super::*;
use crate::app::{App, RightView, Route};
use crate::selftest::{check, ensure, shot, t, wait_for, Step};

pub(super) fn playback(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 3)?;
    let (p0, p1, p2) = (s[0].path.clone(), s[1].path.clone(), s[2].path.clone());
    let mut v = open_all_songs();
    v.push(Step::Click(t(row(&s[0]))));
    v.push(check("a single click only selects", {
        let p0 = p0.clone();
        move |a| ensure(a.selected.len() == 1 && a.selected.contains(&p0) && a.player.current_path() != Some(p0.as_str()), || "selected or playing wrong".into())
    }));
    v.push(Step::DoubleClick(t(row(&s[0]))));
    v.push(wait_for(format!("“{}” plays", s[0].title), 15, plays(&p0)));
    v.push(check("the queue is All Songs from that row", {
        let p1 = p1.clone();
        move |a| {
            ensure(a.player.queue.from == ALL_SONGS_ID, || format!("from = {}", a.player.queue.from))?;
            let next = up_next_paths(a);
            ensure(next.first() == Some(&p1), || format!("up next: {}", titles(a, &next)))
        }
    }));
    v.push(Step::Wait(secs(3)));
    v.push(check("the position advanced", |a| ensure(a.player.position_ms() >= 2000, || format!("position {} ms", a.player.position_ms()))));
    v.push(shot("playing"));
    v.push(Step::Click(t("Next (Ctrl+Right)")));
    v.push(wait_for("next song plays", 10, plays(&p1)));
    v.push(Step::Click(t("Previous (Ctrl+Left)")));
    v.push(wait_for("previous song plays again", 10, current_is(&p0)));
    v.push(Step::ClickAt(t("Seek bar"), 0.5));
    v.push(wait_for("seeked to the middle", 5, |a| {
        let (p, d) = (a.player.position_ms() as f64, a.player.duration_ms() as f64);
        d > 0.0 && (p / d - 0.5).abs() < 0.04
    }));
    v.push(Step::Wait(secs(1)));
    v.push(check("still playing after the seek", |a| {
        let (p, d) = (a.player.position_ms() as f64, a.player.duration_ms() as f64);
        ensure(a.player.playing && p / d > 0.49, || format!("playing {} at {:.0} %", a.player.playing, p / d * 100.0))
    }));
    v.push(shot("seeked"));
    v.push(Step::Hover(t(row(&s[2]))));
    v.push(Step::Click(t(format!("Play {}", s[2].title))));
    v.push(wait_for("the row's play button plays it", 10, plays(&p2)));
    v.push(Step::Click(t("Enable shuffle")));
    v.push(wait_for("shuffle on", 3, |a| a.player.queue.shuffle));
    v.push(check("the current song stays", current_is_check(&p2)));
    v.push(shot("shuffle-on"));
    v.push(Step::Click(t("Disable shuffle")));
    v.push(wait_for("shuffle off", 3, |a| !a.player.queue.shuffle));
    v.push(Step::Click(t("Enable repeat")));
    v.push(wait_for("repeat all", 3, |a| a.player.queue.repeat == Repeat::All));
    v.push(Step::Click(t("Enable repeat one")));
    v.push(wait_for("repeat one", 3, |a| a.player.queue.repeat == Repeat::One));
    v.push(shot("repeat-one"));
    v.push(Step::Click(t("Disable repeat")));
    v.push(wait_for("repeat off", 3, |a| a.player.queue.repeat == Repeat::Off));
    v.push(Step::Key(Key::Space, Modifiers::NONE));
    v.push(wait_for("space pauses", 3, |a| !a.player.playing));
    v.push(check("the position holds while paused", {
        move |a| ensure(!a.player.playing, || "playing".into())
    }));
    v.push(shot("paused"));
    v.push(Step::Click(t("Play (Space)")));
    v.push(wait_for("the bar's button plays again", 5, |a| a.player.playing));
    v.push(Step::Key(Key::ArrowRight, Modifiers::CTRL));
    v.push(wait_for("Ctrl+Right skips", 10, |a| a.player.current_path().is_some() && a.player.playing));
    Ok(v)
}

fn current_is_check(path: &str) -> impl Fn(&App) -> Result<(), String> + 'static {
    let p = path.to_string();
    move |a| ensure(a.player.current_path() == Some(p.as_str()), || format!("current is {:?}", a.player.current_path()))
}

pub(super) fn queue_edit(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 1)?;
    let mut v = open_all_songs();
    v.extend(start(&s[0]));
    let view = app.find(ALL_SONGS_ID).ok_or("no All Songs")?;
    let start_at = view.tracks.iter().position(|x| x.path == s[0].path).unwrap_or(0);
    let next: Vec<Track> = view.tracks.iter().skip(start_at + 1).filter(|x| !app.d.hidden.contains(&x.path)).take(4).cloned().collect();
    if next.len() < 4 || next.iter().any(|x| next.iter().filter(|y| y.title == x.title).count() > 1) {
        return Err("need 4 differently named songs after the first one".into());
    }
    let (u1, u2, u3) = (next[0].path.clone(), next[1].path.clone(), next[2].path.clone());
    v.push(Step::Click(t("pill:Queue")));
    v.push(wait_for("the queue panel is shown", 5, |a| a.right == RightView::Queue));
    v.push(shot("queue"));
    v.push(Step::Drag(t(format!("Queued: {}", next[0].title)), t(format!("Queued: {}", next[2].title))));
    v.push(wait_for("the first upcoming song moved down", 3, {
        let (u1, u2) = (u1.clone(), u2.clone());
        move |a| {
            let n = up_next_paths(a);
            n.first() == Some(&u2) && n.iter().position(|p| *p == u1).is_some_and(|i| i >= 1 && i <= 2)
        }
    }));
    v.push(shot("queue-dragged"));
    v.push(Step::Click(t(format!("Remove {}", next[2].title))));
    v.push(wait_for("removed from the queue", 3, {
        let u3 = u3.clone();
        move |a| !up_next_paths(a).contains(&u3)
    }));
    v.push(check("the song playing did not change", current_is_check(&s[0].path)));
    v.push(Step::Click(t("pill:Clear")));
    v.push(wait_for("Up next is empty", 3, |a| up_next_paths(a).is_empty()));
    v.push(check("the song keeps playing", |a| ensure(a.player.playing, || "stopped".into())));
    v.push(shot("queue-cleared"));
    Ok(v)
}

pub(super) fn sleep(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 1)?;
    let mut v = open_all_songs();
    v.extend(start(&s[0]));
    v.push(Step::Click(t("Sleep timer")));
    v.push(shot("menu"));
    v.push(Step::Click(t("5 minutes")));
    v.push(wait_for("timer set", 3, |a| matches!(a.player.sleep, Some(crate::player::Sleep::At(_)))));
    v.push(Step::Key(Key::Escape, Modifiers::NONE));
    v.push(shot("timer-on"));
    v.push(Step::Advance(Duration::from_secs(5 * 60 + 1)));
    v.push(wait_for("the fade starts", 3, |a| a.player.fade < 1.0 && a.player.playing));
    v.push(Step::Advance(Duration::from_secs(9)));
    v.push(wait_for("paused and timer off", 3, |a| !a.player.playing && a.player.sleep.is_none() && a.player.fade == 1.0));
    v.push(shot("stopped"));
    // End of song.
    v.push(Step::Click(t("Play (Space)")));
    v.push(wait_for("playing again", 5, |a| a.player.playing));
    v.push(Step::Click(t("Sleep timer")));
    v.push(Step::Click(t("End of song")));
    v.push(wait_for("end of song set", 3, |a| a.player.sleep == Some(crate::player::Sleep::EndOfSong)));
    v.push(Step::Key(Key::Escape, Modifiers::NONE));
    v.push(Step::ClickAt(t("Seek bar"), 0.985));
    let p0 = s[0].path.clone();
    v.push(wait_for("stops at the end of the song, without going on", 20, move |a| {
        !a.player.playing && a.player.sleep.is_none() && a.player.current_path() == Some(p0.as_str())
    }));
    v.push(shot("end-of-song"));
    Ok(v)
}

pub(super) fn stats(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 1)?;
    let key = s[0].key.clone();
    let before = app.stats.data.songs.get(&key).map(|x| x.plays).unwrap_or(0);
    let mut v = open_all_songs();
    v.extend(start(&s[0]));
    v.push(Step::Advance(Duration::from_secs(20)));
    v.push(Step::Wait(secs(1)));
    v.push(check("not counted after 20 s", {
        let key = key.clone();
        move |a| {
            let n = a.stats.data.songs.get(&key).map(|x| x.plays).unwrap_or(0);
            ensure(n == before, || format!("{n} plays, {before} before"))
        }
    }));
    v.push(Step::Advance(Duration::from_secs(12)));
    v.push(wait_for("counted once past 30 s", 20, {
        let key = key.clone();
        move |a| a.stats.data.songs.get(&key).map(|x| x.plays).unwrap_or(0) == before + 1
    }));
    v.push(Step::Advance(Duration::from_secs(60)));
    v.push(Step::Wait(secs(1)));
    v.push(Step::Key(Key::Space, Modifiers::NONE));
    v.push(wait_for("paused", 3, |a| !a.player.playing));
    v.push(check("still one play, and the time heard recorded", move |a| {
        let x = a.stats.data.songs.get(&key).cloned().unwrap_or_default();
        ensure(x.plays == before + 1 && x.listened_ms >= 90_000, || format!("{x:?}"))
    }));
    v.push(check("stats.json written", |a| ensure(a.dir.join("stats.json").exists(), || "missing".into())));
    v.push(seed_history());
    v.push(Step::Click(t("Listening stats")));
    v.push(wait_for("the stats page", 3, |a| *a.route() == Route::Stats));
    v.push(Step::Wait(secs(1)));
    v.push(shot("stats"));
    for k in 1..=3 {
        v.push(Step::Scroll(t("Page"), 700.0));
        v.push(shot(&format!("stats-{k}")));
    }
    Ok(v)
}

/// Media keys, through the same function the Windows media service events go to.
pub(super) fn media_keys(app: &App) -> Result<Vec<Step>, String> {
    use souvlaki::{MediaControlEvent as E, MediaPosition};
    let s = songs(app, 2)?;
    let (p0, p1) = (s[0].path.clone(), s[1].path.clone());
    let key = |name: &str, e: E| {
        let e = std::cell::Cell::new(Some(e));
        crate::selftest::setup(format!("media key {name}"), move |a| {
            if let Some(e) = e.take() {
                crate::media::apply(&mut a.player, e);
            }
        })
    };
    let mut v = open_all_songs();
    v.extend(start(&s[0]));
    v.push(key("Play/Pause", E::Toggle));
    v.push(wait_for("paused", 3, |a| !a.player.playing));
    v.push(shot("paused-by-key"));
    v.push(key("Play", E::Play));
    v.push(wait_for("playing", 3, |a| a.player.playing));
    v.push(key("Next", E::Next));
    v.push(wait_for("next song plays", 10, plays(&p1)));
    v.push(key("Previous", E::Previous));
    v.push(wait_for("first song again", 10, current_is(&p0)));
    v.push(key("seek to 1:00 (overlay)", E::SetPosition(MediaPosition(Duration::from_secs(60)))));
    v.push(wait_for("at 1:00", 5, |a| (59_000..63_000).contains(&a.player.position_ms())));
    v.push(key("Stop", E::Stop));
    v.push(wait_for("stopped", 3, |a| !a.player.playing));
    v.push(shot("after-keys"));
    Ok(v)
}

// ---- The real Windows media panel ---------------------------------------------------------------

static SMTC: std::sync::Mutex<Option<serde_json::Value>> = std::sync::Mutex::new(None);

/// Asks Windows' media session manager (what the volume overlay and media keys use) about our
/// session, or tells it to pause / play / skip (smtc.ps1, run with PowerShell).
fn smtc(action: &'static str) -> Vec<Step> {
    vec![
        crate::selftest::setup(format!("Windows media panel: {action}"), move |a| {
            *SMTC.lock().unwrap() = None;
            let script = a.dir.join("smtc.ps1");
            let out = a.dir.join(format!("smtc-{action}.json"));
            let _ = std::fs::write(&script, include_str!("../smtc.ps1"));
            std::thread::spawn(move || {
                let _ = std::process::Command::new("powershell")
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(&script)
                    .arg(action)
                    .arg(&out)
                    .status();
                let text = std::fs::read_to_string(&out).unwrap_or_default();
                let v = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or(serde_json::json!({ "error": text }));
                *SMTC.lock().unwrap() = Some(v);
            });
        }),
        wait_for(format!("the media panel answers ({action})"), 30, |_| SMTC.lock().unwrap().is_some()),
        check(format!("the media panel's answer ({action})"), move |_| {
            let v = SMTC.lock().unwrap().clone().unwrap_or_default();
            println!("    media panel ({action}): {v}");
            ensure(v["error"].is_null(), || format!("PowerShell: {}", v["error"]))?;
            ensure(v["found"] == true, || format!("no MediaDrop session among the media sessions; others: {}", v["others"]))?;
            ensure(action == "info" || v["done"] == true, || format!("Windows refused {action}"))
        }),
    ]
}

fn smtc_says(what: &'static str, f: impl Fn(&serde_json::Value, &App) -> Result<(), String> + 'static) -> Step {
    check(what, move |a| f(&SMTC.lock().unwrap().clone().unwrap_or_default(), a))
}

/// Through the real Windows media session: our session shows the song and its state, and
/// Windows' pause / skip commands (the ones media keys send) reach the player.
pub(super) fn media_panel_live(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 2)?;
    let (t0, p1) = (s[0].clone(), s[1].path.clone());
    let mut v = open_all_songs();
    v.extend(start(&s[0]));
    v.push(Step::Wait(Duration::from_secs(2)));
    v.extend(smtc("info"));
    let t = t0.clone();
    v.push(smtc_says("the session shows the song, playing", move |j, _| {
        ensure(j["title"] == t.title.as_str() && j["artist"] == t.artist.as_str() && j["status"] == "Playing", || {
            format!("expected {} / {} / Playing, got {} / {} / {}", t.title, t.artist, j["title"], j["artist"], j["status"])
        })
    }));
    v.extend(smtc("pause"));
    v.push(wait_for("the app paused", 5, |a| !a.player.playing));
    v.push(Step::Wait(Duration::from_secs(1)));
    v.extend(smtc("info"));
    v.push(smtc_says("the session says paused", |j, _| ensure(j["status"] == "Paused", || format!("status {}", j["status"]))));
    v.extend(smtc("play"));
    v.push(wait_for("the app plays again", 5, |a| a.player.playing));
    v.extend(smtc("next"));
    v.push(wait_for("the next song plays", 10, plays(&p1)));
    v.push(Step::Wait(Duration::from_secs(2)));
    v.extend(smtc("info"));
    let t1 = s[1].clone();
    v.push(smtc_says("the session shows the next song", move |j, _| {
        ensure(j["title"] == t1.title.as_str(), || format!("expected {}, got {}", t1.title, j["title"]))
    }));
    v.push(shot("after-media-panel"));
    Ok(v)
}
