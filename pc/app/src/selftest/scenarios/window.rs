//! F2: closing keeps playing (notification-area icon), the icon's menu through Windows, one app
//! at a time, the mini player. Window visibility is checked as Windows sees it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::ViewportCommand;

use super::{open_all_songs, plays, secs, songs, start};
use crate::app::window::mini_id;
use crate::app::{App, Route};
use crate::selftest::{check, ensure, setup, shot, t, wait_for, Step};
use crate::tray::{self, Cmd};

const MAIN: &str = "MediaDrop Music";
const MINI: &str = "MediaDrop Music — mini player";

fn shown() -> Vec<String> {
    tray::visible_windows().into_iter().filter(|t| !t.is_empty()).collect()
}

pub(super) fn tray_scenario(app: &App) -> Result<Vec<Step>, String> {
    let s = songs(app, 2)?;
    let mut v = open_all_songs();
    v.extend(start(&s[0]));
    v.push(check("only the big window is on screen", |_| ensure(shown() == vec![MAIN.to_string()], || format!("{:?}", shown()))));
    v.push(check("Windows took the icon into the notification area", |a| ensure(a.tray.as_ref().is_some_and(|t| t.icon_shown()), || "Shell_NotifyIcon refused it".into())));
    v.push(setup("(no “still playing here” message over the user's work)", |a| a.prefs.tray_hint_shown = true));
    v.push(setup("close the window, as its × does", |a| a.ctx.send_viewport_cmd(ViewportCommand::Close)));
    v.push(wait_for("no window of the app left on screen", 5, |a| a.window_hidden && shown().is_empty()));
    let pos = Arc::new(Mutex::new(0u64));
    let p2 = pos.clone();
    v.push(setup("(where the song is)", move |a| *p2.lock().unwrap() = a.player.position_ms()));
    v.push(Step::Wait(secs(2)));
    v.push(check("the music goes on, hidden", move |a| {
        let before = *pos.lock().unwrap();
        ensure(a.player.playing && a.player.position_ms() >= before + 1200, || format!("{} → {} ms", before, a.player.position_ms()))
    }));

    // The icon's menu, as Windows delivers it to the app's hidden window.
    let first = s[0].path.clone();
    v.push(setup("menu: Next", |_| tray::post_command(Cmd::Next)));
    v.push(wait_for("the next song plays", 10, move |a| a.player.current_path().is_some_and(|p| p != first) && a.player.playing));
    v.push(setup("menu: Pause", |_| tray::post_command(Cmd::PlayPause)));
    v.push(wait_for("paused", 5, |a| !a.player.playing));
    v.push(setup("menu: Play", |_| tray::post_command(Cmd::PlayPause)));
    v.push(wait_for("playing again", 5, |a| a.player.playing));
    v.push(setup("menu: Previous", |_| tray::post_command(Cmd::Previous)));
    v.push(wait_for("back to the first song", 10, plays(&s[0].path)));
    v.push(check("the icon's tooltip names the song", |a| {
        let t = a.player.current_track().unwrap();
        ensure(a.tray.as_ref().is_some_and(|tr| tr.tip() == format!("{} — {}", t.title, t.artist)), || "tooltip not updated".into())
    }));

    // A second launch on the same data folder brings this window back and ends.
    let result: Arc<Mutex<Option<(bool, Duration)>>> = Arc::new(Mutex::new(None));
    let r2 = result.clone();
    v.push(setup("launch the app a second time (same data folder)", move |a| {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap()).arg("--data-dir").arg(&a.dir).spawn().expect("second launch");
        let started = Instant::now();
        let r3 = r2.clone();
        std::thread::spawn(move || {
            loop {
                if let Ok(Some(status)) = child.try_wait() {
                    *r3.lock().unwrap() = Some((status.success(), started.elapsed()));
                    return;
                }
                if started.elapsed() > Duration::from_secs(15) {
                    let _ = child.kill();
                    *r3.lock().unwrap() = Some((false, started.elapsed()));
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }));
    let r4 = result.clone();
    v.push(wait_for("the second launch ended by itself", 20, move |_| r4.lock().unwrap().is_some()));
    v.push(check("it ended cleanly, and this window is back", move |a| {
        let (ok, took) = result.lock().unwrap().unwrap();
        println!("    second launch ended in {} ms", took.as_millis());
        ensure(ok, || "the second launch failed or ran on".into())?;
        ensure(!a.window_hidden, || "still hidden".into())
    }));
    v.push(wait_for("Windows shows the big window again", 5, |_| shown() == vec![MAIN.to_string()]));
    v.push(Step::Wait(secs(1)));
    v.push(shot("shown-again"));

    // The mini player, next to where the big window was.
    v.push(setup("menu: Mini player (placed on this screen)", |a| {
        if let Some(r) = a.ctx.input(|i| i.viewport().outer_rect) {
            a.prefs.ui.mini = Some([r.min.x + 60.0, r.min.y + 60.0]);
        }
        tray::post_command(Cmd::Mini);
    }));
    v.push(wait_for("only the mini player on screen", 10, |a| a.mini_open && shown() == vec![MINI.to_string()]));
    v.push(Step::Wait(secs(1)));
    v.push(Step::ShotOf("mini-player".into(), MINI.into()));
    v.push(check("on top of the other windows", |_| ensure(tray::is_topmost(MINI), || "not on top".into())));
    let placed = Arc::new(Mutex::new([0f32; 2]));
    let p3 = placed.clone();
    v.push(setup("(where it was put)", move |a| *p3.lock().unwrap() = a.prefs.ui.mini.unwrap()));
    v.push(setup("the mini player is moved (as a drag ends)", |a| {
        let [x, y] = a.prefs.ui.mini.unwrap();
        a.ctx.send_viewport_cmd_to(mini_id(), ViewportCommand::OuterPosition(egui::pos2(x + 80.0, y + 40.0)));
    }));
    v.push(wait_for("its new place is remembered", 5, move |a| {
        let [x, y] = *placed.lock().unwrap();
        a.prefs.ui.mini.is_some_and(|[nx, ny]| (nx - x - 80.0).abs() < 2.0 && (ny - y - 40.0).abs() < 2.0)
    }));
    v.push(check("saved in the settings file", |a| {
        let saved = mediadrop_core::prefs::Prefs::load(&a.dir);
        ensure(saved.ui.mini_open, || "mini_open not saved".into())
    }));
    v.push(setup("menu: Open MediaDrop Music", |_| tray::post_command(Cmd::Open)));
    v.push(wait_for("the big window instead of the mini player", 10, |a| !a.mini_open && shown() == vec![MAIN.to_string()]));
    v.push(check("the music never stopped", |a| ensure(a.player.playing, || "stopped".into())));

    // The setting, from Settings.
    v.push(setup("Settings", |a| a.open(Route::Settings)));
    v.push(Step::Click(t("Keep playing when the window is closed")));
    v.push(check("off", |a| ensure(!a.prefs.keep_playing_on_close, || "still on".into())));
    v.push(Step::Click(t("Keep playing when the window is closed")));
    v.push(check("on again", |a| ensure(a.prefs.keep_playing_on_close, || "still off".into())));
    // Quit from the icon's menu, with no window: the app must end by itself.
    v.push(setup("close the window again", |a| a.ctx.send_viewport_cmd(ViewportCommand::Close)));
    v.push(wait_for("hidden", 5, |a| a.window_hidden && shown().is_empty()));
    v.push(setup("menu: Quit (the app must end here)", |_| tray::post_command(Cmd::Quit)));
    v.push(Step::Wait(secs(8)));
    v.push(check("the app ended (this line must never run)", |_| Err("still running 8 s after Quit".into())));
    Ok(v)
}
