//! F4: crossfade and gapless, on generated tones of 14 s (`prepare_tones`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mediadrop_core::model::{Track, ALL_SONGS_ID};
use mediadrop_core::queue::Repeat;
use mediadrop_core::view::SortMode;

use super::{open_all_songs, secs, start};
use crate::app::{App, Route};
use crate::selftest::{check, ensure, setup, shot, t, wait_for, Step};

fn tones(app: &App) -> Result<[Track; 3], String> {
    ensure(app.prefs.root.contains("mediadrop-selftest"), || "run through the driver: it prepares the tones".into())?;
    let f = |n: &str| app.lib.tracks.values().find(|t| t.title == format!("Tone {n}")).cloned().ok_or(format!("no tone {n} in {:?}", app.lib.tracks.values().map(|t| &t.title).collect::<Vec<_>>()));
    Ok([f("A")?, f("B")?, f("C")?])
}

fn page() -> Vec<Step> {
    let mut v = open_all_songs();
    v.push(setup("sorted by title: A, B, C", |a| a.set_sort(ALL_SONGS_ID, SortMode::Title)));
    v.push(Step::Wait(secs(1)));
    v
}

fn set(n: u8) -> Step {
    setup(format!("crossfade {n} s"), move |a| {
        a.prefs.crossfade_secs = n;
        a.player.set_crossfade(n);
    })
}

fn heard(a: &App, t: &Track) -> i64 {
    a.stats.data.songs.get(&t.key).map_or(0, |s| s.listened_ms)
}

pub(super) fn crossfade(app: &App) -> Result<Vec<Step>, String> {
    let s = tones(app)?;
    let on = |i: usize| {
        let p = s[i].path.clone();
        move |a: &App| a.player.current_path() == Some(p.as_str()) && a.player.playing
    };
    let mut v = vec![setup("Settings", |a| a.open(Route::Settings))];
    v.push(Step::Wait(secs(1)));
    v.push(Step::ClickAt(t("Crossfade"), 0.25));
    v.push(check("the slider changed the setting", |a| {
        println!("    crossfade {} s", a.prefs.crossfade_secs);
        ensure((1..=12).contains(&a.prefs.crossfade_secs) && a.player.crossfade_secs == a.prefs.crossfade_secs, || format!("{}", a.prefs.crossfade_secs))
    }));
    v.push(shot("setting"));
    v.push(set(4));
    v.extend(page());
    v.extend(start(&s[0]));
    v.push(setup("A at 8.5 s of 14", |a| a.player.seek(8_500)));
    let was = Arc::new(Mutex::new((0u64, 0i64)));
    let (w1, w2, a0) = (was.clone(), was.clone(), s[0].clone());
    v.push(wait_for("near the overlap", 5, move |a| {
        *w1.lock().unwrap() = (a.player.position_ms(), 0);
        a.player.current_path() != Some(a0.path.as_str()) || a.player.position_ms() > 9_700
    }));
    v.push(wait_for("B takes over", 5, {
        let (w, on, a0) = (was.clone(), on(1), s[0].clone());
        move |a| {
            if a.player.current_path() == Some(a0.path.as_str()) {
                w.lock().unwrap().0 = a.player.position_ms();
            }
            on(a)
        }
    }));
    v.push(check("4 s before the end of A", move |_| {
        let at = w2.lock().unwrap().0;
        println!("    last position seen in A: {at} ms");
        ensure((9_800..=10_050).contains(&at), || format!("{at} ms"))
    }));
    v.push(setup("pause during the fade", |a| a.player.toggle_play()));
    v.push(Step::Wait(secs(1)));
    let w = was.clone();
    v.push(setup("(where B is)", move |a| w.lock().unwrap().0 = a.player.position_ms()));
    v.push(Step::Wait(secs(2)));
    let w = was.clone();
    v.push(check("paused: B did not move", move |a| ensure(a.player.position_ms() == w.lock().unwrap().0 && !a.player.playing, || format!("{} ms", a.player.position_ms()))));
    v.push(setup("play again", |a| a.player.toggle_play()));
    v.push(Step::Wait(secs(1)));
    v.push(check("B goes on", on(1).then_ok("not B")));
    v.push(setup("next, still inside the fade", |a| a.player.next()));
    v.push(wait_for("C plays", 5, on(2)));

    // Listened time: A from its start to the overlap; nothing for the 4 s it fades out under B.
    let (a0, w) = (s[0].clone(), was.clone());
    v.push(check("the time heard of A stops where B starts", move |a| {
        let ms = heard(a, &a0);
        println!("    A heard {ms} ms; the fade is not in it");
        w.lock().unwrap().1 = ms;
        ensure(ms > 1_000 && ms < 4_500, || format!("{ms} ms"))
    }));

    // Repeat one: whole, then again.
    v.push(setup("repeat one, C at 9.5 s", |a| {
        a.player.queue.repeat = Repeat::One;
        a.player.update_preload();
        a.player.seek(9_500);
    }));
    v.push(Step::Wait(secs(2)));
    v.push(check("no overlap on repeat: C goes on past 10 s", |a| ensure((10_500..14_000).contains(&a.player.position_ms()), || format!("{} ms", a.player.position_ms()))));
    v.push(wait_for("then C again", 6, |a| a.player.position_ms() < 2_000));
    v.push(check("same song", on(2).then_ok("not C")));
    v.push(setup("Home", |a| {
        a.player.toggle_play();
        a.open(Route::Home);
    }));
    Ok(v)
}

/// A condition as a check.
trait ThenOk {
    fn then_ok(self, msg: &'static str) -> Box<dyn Fn(&App) -> Result<(), String>>;
}

impl<F: Fn(&App) -> bool + 'static> ThenOk for F {
    fn then_ok(self, msg: &'static str) -> Box<dyn Fn(&App) -> Result<(), String>> {
        Box::new(move |a| ensure(self(a), || msg.into()))
    }
}

type Series = Vec<(f64, f64)>;

/// Seeks to `at_ms`, reads the app's level at the device for `len` seconds, then checks it.
fn measure(label: &'static str, at_ms: u64, len: u32, judge: impl Fn(&App, &Series) -> Result<(), String> + 'static) -> Vec<Step> {
    let dir: PathBuf = std::env::temp_dir().join(format!("mediadrop-meter-{}", std::process::id()));
    let (d1, d2, d3, d4) = (dir.clone(), dir.clone(), dir.clone(), dir.clone());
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
                    .args([std::process::id().to_string(), len.to_string()])
                    .arg(&dir)
                    .status();
            });
        }),
        wait_for(format!("the meter is ready ({label})"), 30, move |_| d2.join("ready").exists() || d2.join("peak.json").exists()),
        setup(format!("from {:.1} s, {len} s ({label})", at_ms as f32 / 1000.0), move |a| {
            a.player.seek(at_ms);
            let _ = std::fs::write(d3.join("go"), "go");
        }),
        wait_for(format!("the meter's readings ({label})"), 25, move |_| std::fs::read_to_string(d4.join("peak.json")).is_ok_and(|t| t.trim_end().ends_with('}'))),
        check(format!("the level at the device ({label})"), move |a| {
            let text = std::fs::read_to_string(dir.join("peak.json")).map_err(|e| e.to_string())?;
            let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&dir);
            ensure(v["error"].is_null(), || format!("meter: {}", v["error"]))?;
            let list = v["series"].as_array().or_else(|| v["series"]["value"].as_array()).ok_or("no series")?;
            let s: Series = list.iter().filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?))).collect();
            judge(a, &s)
        }),
    ]
}

/// Mean level between two times (ms).
fn mean(s: &Series, from: f64, to: f64) -> f64 {
    let v: Vec<f64> = s.iter().filter(|p| p.0 >= from && p.0 < to).map(|p| p.1).collect();
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

pub(super) fn crossfade_live(app: &App) -> Result<Vec<Step>, String> {
    let s = tones(app)?;
    const VOLUME: f32 = 0.02;
    let lufs = |t: &Track| crate::loudness::measure(&t.path, t.duration_ms as u64, None, &app.dir);
    let gain = |t: &Track| mediadrop_core::loudness::volume_for(lufs(t)) as f64;
    let (ga, gb) = (gain(&s[0]), gain(&s[1]));
    let (a, b) = (0.8 * ga * VOLUME as f64, 0.5 * gb * VOLUME as f64);
    println!("    gains: A {ga:.3}, B {gb:.3}; levels expected: A {a:.5}, B {b:.5}");
    let mut v = page();
    v.push(setup("“Same volume” on", |a| a.set_normalize(true)));
    v.push(set(4));
    v.extend(start(&s[0]));
    v.push(setup("volume at 2 %", |a| a.player.set_volume(VOLUME.sqrt())));
    v.push(wait_for("both gains known", 30, move |p| (p.player.norm_gain as f64 - ga).abs() < 0.01));
    // From 8 s: A alone until 10 s, the overlap until 14 s, then B alone.
    v.extend(measure("crossfade 4 s", 8_000, 9, move |_, s| {
        // The moment the fade starts, from the readings: B alone settles 4 s after it.
        let at = |ms: f64| mean(s, ms - 100.0, ms + 100.0);
        let line: Vec<String> = (2..18).map(|i| format!("{:.1}s {:.4}", i as f64 * 0.5, at(i as f64 * 500.0))).collect();
        println!("    {}", line.join("  "));
        let near = |x: f64, want: f64| (x / want - 1.0).abs() < 0.12;
        ensure(near(mean(s, 700.0, 1_700.0), a), || format!("A alone: {:.5}, wanted {a:.5}", mean(s, 700.0, 1_700.0)))?;
        ensure(near(mean(s, 7_000.0, 8_500.0), b), || format!("B alone: {:.5}, wanted {b:.5}", mean(s, 7_000.0, 8_500.0)))?;
        // Two tones: the peaks add up, each at its own gain times the curve.
        let mid = (a + b) * std::f64::consts::FRAC_1_SQRT_2;
        ensure(near(mean(s, 3_800.0, 4_500.0), mid), || format!("middle: {:.5}, wanted {mid:.5}", mean(s, 3_800.0, 4_500.0)))?;
        ensure(s.iter().filter(|p| p.0 > 700.0 && p.0 < 8_500.0).all(|p| p.1 > b * 0.8), || "a dip".into())
    }));
    v.push(set(0));
    v.extend(open_all_songs());
    v.extend(start(&s[0]));
    v.extend(measure("crossfade off", 12_000, 4, move |_, s| {
        let near = |x: f64, want: f64| (x / want - 1.0).abs() < 0.12;
        let low = s.iter().filter(|p| p.0 > 700.0 && p.0 < 3_800.0 && p.1 < b * 0.8).count();
        println!("    A {:.5}, then B {:.5}; {low} of {} readings under B's level", mean(s, 700.0, 1_700.0), mean(s, 2_800.0, 3_800.0), s.len());
        ensure(near(mean(s, 700.0, 1_700.0), a) && near(mean(s, 2_800.0, 3_800.0), b), || "levels".into())?;
        ensure(low == 0, || format!("{low} low readings: a gap"))?;
        ensure(s.iter().filter(|p| p.0 > 700.0).all(|p| p.1 < a * 1.12), || "louder than A: an overlap".into())
    }));
    v.push(setup("volume back to 0", |a| a.player.set_volume(0.0)));
    Ok(v)
}
