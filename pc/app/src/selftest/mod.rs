//! Self-test: the real app (window, audio output, files) driven by a script of input events.
//!
//! `mediadrop-music --selftest [all | <scenario>...]` runs each scenario in a fresh process, on a
//! throwaway copy of the data folder, with the real music folder read-only and the volume at 0
//! (the download scenario writes into a temp music folder of copied songs, with a stand-in
//! yt-dlp: see `fake_ytdlp`).
//! Each step injects pointer / keyboard events through `raw_input_hook`, then checks the app's
//! state; screenshots go to `pc/target/selftest/<scenario>/NN-name.png`, the log next to them.
//! Exit code 0 when every scenario passed.

mod driver;
pub mod monitor;
pub mod fake_ytdlp;
pub mod fake_mb;
mod scenarios;

pub use driver::{drive, names, watchdog};

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

use crate::app::App;
use crate::ui::probe;

/// Set when a step failed: the process exits with 1.
pub static FAILED: AtomicBool = AtomicBool::new(false);

/// Where a step acts: a widget by its label (see `ui::probe`), or a label known only when the
/// step runs.
pub enum Target {
    Label(String),
    Dyn(Box<dyn Fn(&App) -> String>),
}

impl Target {
    fn resolve(&self, app: &App) -> String {
        match self {
            Target::Label(l) => l.clone(),
            Target::Dyn(f) => f(app),
        }
    }
}

pub fn t(label: impl Into<String>) -> Target {
    Target::Label(label.into())
}

pub fn dynamic(f: impl Fn(&App) -> String + 'static) -> Target {
    Target::Dyn(Box::new(f))
}

type Check = Box<dyn Fn(&App) -> Result<(), String>>;
type Cond = Box<dyn Fn(&App) -> bool>;
type Action = Box<dyn FnMut(&mut App)>;

pub enum Step {
    Click(Target),
    /// Click at a fraction of the widget's width (a seek bar).
    ClickAt(Target, f32),
    DoubleClick(Target),
    RightClick(Target),
    /// A click with Ctrl / Shift held.
    ClickWith(Target, Modifiers),
    Hover(Target),
    Drag(Target, Target),
    Scroll(Target, f32),
    /// Waits until the widget is on screen.
    Sees(Target),
    Key(Key, Modifiers),
    Type(String),
    /// Waits in real time (the audio plays meanwhile).
    Wait(Duration),
    WaitFor(String, Cond, Duration),
    Check(String, Check),
    /// Direct change of state, for setup only (never to stand in for the UI under test).
    Setup(String, Action),
    /// Moves the app's clock forward.
    Advance(Duration),
    Shot(String),
    /// A picture of another window of the app, by its title, taken through Windows (eframe has no
    /// screenshots of immediate viewports: the mini player).
    ShotOf(String, String),
    /// Resizes the window (inner size, in points) and waits until the app has the new size.
    Resize(f32, f32),
}

pub fn check(what: impl Into<String>, f: impl Fn(&App) -> Result<(), String> + 'static) -> Step {
    Step::Check(what.into(), Box::new(f))
}

pub fn wait_for(what: impl Into<String>, secs: u64, f: impl Fn(&App) -> bool + 'static) -> Step {
    Step::WaitFor(what.into(), Box::new(f), Duration::from_secs(secs))
}

pub fn setup(what: impl Into<String>, f: impl FnMut(&mut App) + 'static) -> Step {
    Step::Setup(what.into(), Box::new(f))
}

pub fn shot(name: &str) -> Step {
    Step::Shot(name.into())
}

/// `Ok` when `cond`, else the message.
pub fn ensure(cond: bool, msg: impl FnOnce() -> String) -> Result<(), String> {
    if cond { Ok(()) } else { Err(msg()) }
}

/// A scenario: a name, and its steps built once the library is loaded.
pub struct Scenario {
    pub name: &'static str,
    pub about: &'static str,
    pub build: fn(&App) -> Result<Vec<Step>, String>,
}

/// Folder for a scenario's screenshots and log.
pub(super) fn out_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target").join("selftest").join(name)
}

pub struct Runner {
    scenario: &'static Scenario,
    steps: VecDeque<Step>,
    built: bool,
    /// Events still to inject, one batch per frame.
    pending: VecDeque<Vec<Event>>,
    /// Frames to let pass after the last injected event.
    settle: u32,
    /// A step waiting for its widget or condition: since when.
    waiting_since: Option<Instant>,
    step_no: usize,
    shot_no: usize,
    resize_sent: bool,
    shots_pending: Arc<AtomicUsize>,
    log: std::fs::File,
    dir: PathBuf,
    closing: bool,
    started: Instant,
    /// Last click sent: clicks closer than egui's double-click delay would count as one.
    last_click: Instant,
}

impl Runner {
    pub fn new(name: &str) -> Option<Runner> {
        // A copied profile never asks the real phone for requests by itself: the scenarios that
        // test it turn it on.
        crate::app::window::NO_FOCUS.store(true, std::sync::atomic::Ordering::Relaxed);
        crate::phone_sync::POLLING.store(false, std::sync::atomic::Ordering::Relaxed);
        let scenario = scenarios::ALL.iter().find(|s| s.name == name)?;
        let dir = out_dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).ok()?;
        let log = std::fs::File::create(dir.join("log.txt")).ok()?;
        probe::enable();
        Some(Runner {
            scenario,
            steps: VecDeque::new(),
            built: false,
            pending: VecDeque::new(),
            settle: 0,
            waiting_since: None,
            step_no: 0,
            shot_no: 0,
            resize_sent: false,
            shots_pending: Arc::new(AtomicUsize::new(0)),
            log,
            dir,
            closing: false,
            started: Instant::now(),
            last_click: Instant::now(),
        })
    }

    /// Scenarios that start the real Windows media controls (others leave the system's media
    /// overlay alone).
    /// Only the tray scenario puts its (real) icon in the notification area.
    pub fn wants_icon(&self) -> bool {
        self.scenario.name == "tray"
    }

    pub fn wants_media(&self) -> bool {
        self.scenario.name == "media-panel-live"
    }

    fn say(&mut self, line: &str) {
        let t = self.started.elapsed().as_secs_f32();
        let line = format!("[{t:6.2}s] {line}");
        println!("{line}");
        let _ = writeln!(self.log, "{line}");
    }

    /// Replaces the real input with the script's (the user's mouse must not interfere).
    pub fn input_hook(&mut self, raw: &mut RawInput) {
        raw.events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_)
                    | Event::MouseMoved(_)
                    | Event::PointerButton { .. }
                    | Event::PointerGone
                    | Event::MouseWheel { .. }
                    | Event::Key { .. }
                    | Event::Text(_)
                    | Event::ModifiersChanged(_)
            )
        });
        raw.focused = true;
        if let Some(batch) = self.pending.pop_front() {
            raw.events.extend(batch);
        }
    }

    /// Logs where the window really is, and checks it is on the screen the driver chose.
    fn check_screen(&mut self) -> Result<(), String> {
        let Some((r, screen)) = monitor::our_window() else {
            self.say("window: not found");
            return Ok(());
        };
        let line = format!("window: outer {}×{} at ({}, {}) on {screen}", r[2] - r[0], r[3] - r[1], r[0], r[1]);
        self.say(&line);
        match monitor::chosen() {
            Some(m) if m.name != screen => Err(format!("the window opened on {screen} instead of {}", m.describe())),
            Some(m) => {
                let [l, t, rr, b] = m.area;
                if r[0] < l || r[1] < t || r[2] > rr || r[3] > b {
                    return Err(format!("the window goes past the edges of {}", m.describe()));
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn fail(&mut self, app: &App, msg: String) {
        self.say(&format!("FAIL: {msg}"));
        let state = format!(
            "state: page {:?}, current {:?}, playing {}, at {} ms, queue {} items, right panel {:?}, toasts {:?}",
            app.route(),
            app.player.current_path(),
            app.player.playing,
            app.player.position_ms(),
            app.player.queue.len(),
            app.right,
            app.toasts.iter().map(|t| t.0.clone()).collect::<Vec<_>>()
        );
        self.say(&state);
        FAILED.store(true, Ordering::SeqCst);
        self.steps.clear();
        self.steps.push_back(Step::Shot("FAIL".into()));
    }

    /// One frame of the script. Call from `logic`.
    pub fn update(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint();
        if !self.pending.is_empty() {
            return;
        }
        if self.settle > 0 {
            self.settle -= 1;
            return;
        }
        if self.closing {
            // A real end, not "keep playing in the notification area".
            app.quitting = true;
            if self.shots_pending.load(Ordering::SeqCst) == 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        if !self.built {
            // The library first (the cached scan, then the rescan of the real folder).
            if !(app.ready && !app.scanning) {
                if self.started.elapsed() > Duration::from_secs(60) {
                    self.fail(app, "the library did not load in 60 s".into());
                    self.built = true;
                }
                return;
            }
            // The app window itself (a fast scan can finish before it is on screen).
            let shown = monitor::our_window().is_some_and(|(r, _)| r[2] - r[0] >= 400 && r[3] - r[1] >= 300);
            if !shown && self.started.elapsed() < Duration::from_secs(5) {
                return;
            }
            self.built = true;
            app.player.set_volume(0.0);
            if let Err(e) = self.check_screen() {
                self.fail(app, e);
                return;
            }
            match (self.scenario.build)(app) {
                Ok(steps) => {
                    let name = self.scenario.name;
                    let about = self.scenario.about;
                    self.say(&format!("scenario {name}: {about} ({} steps)", steps.len()));
                    self.steps = steps.into();
                }
                Err(e) => self.fail(app, format!("can't build the scenario: {e}")),
            }
            return;
        }
        let Some(step) = self.steps.pop_front() else {
            if !FAILED.load(Ordering::SeqCst) {
                self.say("PASS");
            }
            self.closing = true;
            return;
        };
        match self.run(step, app, ctx) {
            Ok(None) => {
                self.waiting_since = None;
                self.step_no += 1;
            }
            Ok(Some(again)) => self.steps.push_front(again),
            Err(e) => {
                self.waiting_since = None;
                self.fail(app, e);
            }
        }
    }

    /// Runs a step; `Ok(Some(step))` when it has to try again next frame.
    fn run(&mut self, step: Step, app: &mut App, ctx: &egui::Context) -> Result<Option<Step>, String> {
        let since = *self.waiting_since.get_or_insert_with(Instant::now);
        // A widget may need a frame or two to appear (a menu opening, a page loading).
        let rect = |name: &str| -> Result<Option<Rect>, String> {
            match probe::find(name) {
                Some(r) => Ok(Some(r)),
                None if since.elapsed() < Duration::from_secs(5) => Ok(None),
                None => {
                    let mut names = probe::names();
                    names.dedup();
                    Err(format!("no widget “{name}” on screen; there are: {}", names.join(" | ")))
                }
            }
        };
        let is_click = matches!(step, Step::Click(_) | Step::ClickAt(..) | Step::DoubleClick(_) | Step::RightClick(_) | Step::ClickWith(..));
        if is_click && self.last_click.elapsed() < Duration::from_millis(400) {
            return Ok(Some(step));
        }
        macro_rules! find {
            ($t:expr, $step:expr) => {
                match rect(&$t)? {
                    Some(r) => r,
                    None => return Ok(Some($step)),
                }
            };
        }
        match step {
            Step::Click(ref target) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                self.say(&format!("click “{name}”"));
                self.click(aim(&name, r), PointerButton::Primary, 1);
            }
            Step::ClickAt(ref target, fx) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                self.say(&format!("click “{name}” at {:.0} %", fx * 100.0));
                self.click(Pos2::new(r.left() + r.width() * fx, r.center().y), PointerButton::Primary, 1);
            }
            Step::DoubleClick(ref target) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                self.say(&format!("double-click “{name}”"));
                self.click(aim(&name, r), PointerButton::Primary, 2);
            }
            Step::ClickWith(ref target, mut modifiers) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                modifiers.command |= modifiers.ctrl;
                self.say(&format!("click “{name}” with {modifiers:?}"));
                self.pending.push_back(vec![Event::ModifiersChanged(modifiers)]);
                self.click(aim(&name, r), PointerButton::Primary, 1);
                self.pending.push_back(vec![Event::ModifiersChanged(Modifiers::NONE)]);
            }
            Step::RightClick(ref target) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                self.say(&format!("right-click “{name}”"));
                self.click(aim(&name, r), PointerButton::Secondary, 1);
            }
            Step::Hover(ref target) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                self.say(&format!("hover “{name}”"));
                self.pending.push_back(vec![Event::PointerMoved(aim(&name, r))]);
                self.pending.push_back(vec![Event::PointerMoved(aim(&name, r))]);
                self.settle = 2;
            }
            Step::Drag(ref from, ref to) => {
                let (fname, tname) = (from.resolve(app), to.resolve(app));
                let a = aim(&fname, find!(fname, step));
                let b = find!(tname, step).center();
                self.say(&format!("drag “{fname}” onto “{tname}”"));
                self.pending.push_back(vec![Event::PointerMoved(a)]);
                self.pending.push_back(vec![press(a, PointerButton::Primary, true)]);
                for k in 1..=12 {
                    self.pending.push_back(vec![Event::PointerMoved(a + (b - a) * (k as f32 / 12.0))]);
                }
                self.pending.push_back(vec![Event::PointerMoved(b)]);
                self.pending.push_back(vec![press(b, PointerButton::Primary, false)]);
                self.settle = 3;
            }
            Step::Sees(ref target) => {
                let name = target.resolve(app);
                find!(name, step);
                self.say(&format!("sees “{name}”"));
            }
            Step::Scroll(ref target, dy) => {
                let name = target.resolve(app);
                let r = find!(name, step);
                self.say(&format!("scroll {dy} over “{name}”"));
                self.pending.push_back(vec![Event::PointerMoved(aim(&name, r))]);
                self.pending.push_back(vec![Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -dy),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: Modifiers::NONE,
                }]);
                self.settle = 4;
            }
            Step::Key(key, mut modifiers) => {
                // As winit sends them on Windows: Ctrl is also "command".
                modifiers.command |= modifiers.ctrl;
                self.say(&format!("key {key:?}{}", if modifiers.is_none() { String::new() } else { format!(" {modifiers:?}") }));
                let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                self.pending.push_back(vec![Event::ModifiersChanged(modifiers), ev(true)]);
                self.pending.push_back(vec![ev(false), Event::ModifiersChanged(Modifiers::NONE)]);
                self.settle = 2;
            }
            Step::Type(ref text) => {
                self.say(&format!("type “{text}”"));
                for c in text.chars() {
                    self.pending.push_back(vec![Event::Text(c.to_string())]);
                }
                self.settle = 2;
            }
            Step::Wait(d) => {
                if since.elapsed() < d {
                    return Ok(Some(step));
                }
                self.say(&format!("waited {:.1} s", d.as_secs_f32()));
            }
            Step::WaitFor(ref what, ref cond, timeout) => {
                if !cond(app) {
                    if since.elapsed() < timeout {
                        return Ok(Some(step));
                    }
                    return Err(format!("timed out after {} s waiting for: {what}", timeout.as_secs()));
                }
                self.say(&format!("ok: {what} (after {:.1} s)", since.elapsed().as_secs_f32()));
            }
            Step::Check(what, f) => {
                f(app).map_err(|e| format!("{what}: {e}"))?;
                self.say(&format!("ok: {what}"));
            }
            Step::Setup(what, mut f) => {
                f(app);
                self.say(&format!("setup: {what}"));
                self.settle = 2;
            }
            Step::Advance(d) => {
                mediadrop_core::storage::advance_clock(d.as_millis() as i64);
                self.say(&format!("clock +{} s", d.as_secs()));
                self.settle = 2;
            }
            Step::Resize(want_w, want_h) => {
                // On a smaller screen, the largest size that fits it.
                let (w, h) = match monitor::chosen() {
                    Some(m) => {
                        let max = monitor::fit_inner(m, [monitor::MARGIN, monitor::MARGIN]);
                        (want_w.min(max[0]).floor(), want_h.min(max[1]).floor())
                    }
                    None => (want_w, want_h),
                };
                if !self.resize_sent {
                    self.resize_sent = true;
                    if let Some(m) = monitor::chosen() {
                        let [x, y] = monitor::top_left(m);
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                    return Ok(Some(step));
                }
                let size = ctx.content_rect().size();
                if (size.x - w).abs() > 2.0 || (size.y - h).abs() > 2.0 {
                    if since.elapsed() < Duration::from_secs(5) {
                        return Ok(Some(step));
                    }
                    return Err(format!("the window stayed at {:.0}×{:.0} instead of {w}×{h}", size.x, size.y));
                }
                self.resize_sent = false;
                if (w, h) == (want_w, want_h) {
                    self.say(&format!("window resized to {w}×{h}"));
                } else {
                    self.say(&format!("window resized to {w}×{h} ({want_w}×{want_h} does not fit this screen)"));
                }
                self.settle = 4;
                self.check_screen()?;
            }
            Step::Shot(ref name) if since.elapsed() < Duration::from_millis(350) => {
                // Menus and hovers fade in: let them finish.
                let _ = name;
                return Ok(Some(step));
            }
            Step::Shot(ref name)
                if ctx.input(|i| i.viewport().minimized == Some(true) || i.viewport().inner_rect.is_none_or(|r| r.width() < 1.0 || r.height() < 1.0)) =>
            {
                // A window of no size (for a moment, while Windows moves it): egui_glow cannot
                // read a 0-pixel frame back. Wait for it.
                let _ = name;
                return Ok(Some(step));
            }
            Step::ShotOf(name, title) => {
                self.shot_no += 1;
                let file = self.dir.join(format!("{:02}-{name}.png", self.shot_no));
                self.say(&format!("screenshot {}", file.display()));
                let img = crate::tray::capture(&title).ok_or_else(|| format!("no picture of the window “{title}”"))?;
                img.save(&file).map_err(|e| e.to_string())?;
            }
            Step::Shot(name) => {
                self.shot_no += 1;
                let file = self.dir.join(format!("{:02}-{name}.png", self.shot_no));
                self.say(&format!("screenshot {}", file.display()));
                let pending = self.shots_pending.clone();
                pending.fetch_add(1, Ordering::SeqCst);
                let cb = egui::ScreenshotCallback::new(move |img| {
                    save_png(&img, &file);
                    pending.fetch_sub(1, Ordering::SeqCst);
                });
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
                // Let the frame with the screenshot render before going on.
                self.settle = 3;
            }
        }
        Ok(None)
    }

    fn click(&mut self, p: Pos2, button: PointerButton, count: usize) {
        self.last_click = Instant::now();
        // Move first and let a frame pass, so the widget is hovered like with a real mouse.
        self.pending.push_back(vec![Event::PointerMoved(p)]);
        self.pending.push_back(vec![Event::PointerMoved(p)]);
        for _ in 0..count {
            self.pending.push_back(vec![press(p, button, true)]);
            self.pending.push_back(vec![press(p, button, false)]);
        }
        self.settle = 3;
    }
}

/// Where a person would point: the middle, but on a song's row its title, since its middle may be
/// the link to its album.
fn aim(name: &str, r: Rect) -> Pos2 {
    if name.contains(" — ") && r.width() > 500.0 && r.height() < 80.0 {
        Pos2::new(r.left() + 110.0, r.top() + r.height() * 0.35)
    } else {
        r.center()
    }
}

fn press(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
}

fn save_png(img: &egui::ColorImage, file: &Path) {
    let [w, h] = img.resolution();
    let mut buf = Vec::with_capacity(w * h * 4);
    for c in img.pixels() {
        buf.extend_from_slice(&c.to_array());
    }
    if let Some(rgba) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
        let _ = rgba.save(file);
    }
}

/// Steps after a failure were dropped; was the run fine?
pub fn passed() -> bool {
    !FAILED.load(Ordering::SeqCst)
}
