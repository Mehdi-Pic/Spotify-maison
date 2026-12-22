//! MediaDrop Music for Windows.
//!
//! `mediadrop-music [--data-dir <folder>]` runs the app; `--selftest [all | <scenario>...]` runs the
//! scripted self-test (see `selftest`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod covers;
mod downloads;
mod fixmeta;
mod icons;
mod late_albums;
mod loudness;
mod lyrics;
mod media;
mod phone_sync;
mod player;
mod selftest;
mod theme;
mod tools;
mod tray;
mod ui;

struct MusicApp {
    app: app::App,
    /// Media keys; started on the first frame (it needs the window handle).
    media: Option<media::Media>,
    media_tried: bool,
    frames: u32,
    tex_logged: u64,
    /// The script driving the app in self-test mode.
    selftest: Option<selftest::Runner>,
}

impl eframe::App for MusicApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(r) = &mut self.selftest {
            r.input_hook(raw_input);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app.tick_window(ctx);
        self.app.tick();
        if let Some(m) = &mut self.media {
            m.update(&mut self.app);
        }
        if let Some(r) = &mut self.selftest {
            r.update(&mut self.app, ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // No media keys under test: the script must not take over the system's media overlay.
        if !self.media_tried && self.selftest.as_ref().is_none_or(|r| r.wants_media()) {
            self.media_tried = true;
            self.media = media::Media::start(frame, ui.ctx());
        }
        self.app.track_window();
        ui::probe::begin_frame();
        self.app.ui(ui);
        self.app.mini_viewport(ui.ctx());
        tools::timing_textures(ui.ctx(), &mut self.tex_logged);
        if self.frames < 2 {
            self.frames += 1;
            // The second frame: the first one shown with its final layout.
            if self.frames == 2 {
                tools::timing(&format!("first_frame songs={}", self.app.lib.tracks.len()));
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.app.on_exit();
    }
}

/// The icon of the window and taskbar button (the exe's own comes from build.rs).
fn window_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).expect("icon").to_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}

/// The release exe has no console of its own (windows_subsystem): `--selftest` run from a
/// terminal writes to that terminal, unless its output is already redirected.
fn attach_console() {
    #[cfg(windows)]
    unsafe {
        unsafe extern "system" {
            fn AttachConsole(pid: u32) -> i32;
            fn GetStdHandle(which: u32) -> isize;
        }
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h == 0 || h == -1 {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    let _ = tools::STARTED.set(std::time::Instant::now());
    if selftest::fake_ytdlp::is_fake() {
        std::process::exit(selftest::fake_ytdlp::run());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut selftest_run = None;
    let mut monitor_spec: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--data-dir" if i + 1 < args.len() => {
                mediadrop_core::storage::set_data_dir(args[i + 1].clone().into());
                i += 1;
            }
            "--selftest" => {
                attach_console();
                std::process::exit(selftest::drive(&args[i + 1..]))
            }
            "--selftest-monitor" if i + 1 < args.len() => {
                monitor_spec = Some(args[i + 1].clone());
                i += 1;
            }
            "--selftest-run" if i + 1 < args.len() => {
                selftest_run = Some(args[i + 1].clone());
                i += 1;
            }
            other => {
                eprintln!("unknown argument {other}");
                eprintln!("usage: mediadrop-music [--data-dir <folder>] [--selftest [all | {}] [--selftest-monitor <index|primary>]]", selftest::names().join(" | "));
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let runner = match &selftest_run {
        Some(name) => {
            selftest::watchdog(std::time::Duration::from_secs(300));
            match selftest::Runner::new(name) {
                Some(r) => Some(r),
                None => {
                    eprintln!("unknown scenario {name}");
                    std::process::exit(2);
                }
            }
        }
        None => None,
    };
    let testing = runner.is_some();
    // One app per data folder: a second launch shows the first one's window and ends.
    let instance = tray::instance_name(&mediadrop_core::storage::data_dir());
    if !tray::claim(&instance) {
        return;
    }
    let prefs = mediadrop_core::prefs::Prefs::load(&mediadrop_core::storage::data_dir());
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("MediaDrop Music")
        .with_icon(std::sync::Arc::new(window_icon()))
        .with_min_inner_size([900.0, 600.0])
        .with_inner_size([1400.0, 860.0]);
    if testing {
        // Same size every run, and don't take the keyboard from whatever the user is doing.
        viewport = viewport.with_active(false);
        // On the screen the driver chose (by default not the main one), sized to fit it.
        if monitor_spec.is_some() {
            selftest::monitor::dpi_aware();
            match selftest::monitor::choose(monitor_spec.as_deref()) {
                Ok(_) => {
                    if let Some((pos, size)) = selftest::monitor::placement([1400.0, 860.0]) {
                        viewport = viewport.with_position(pos).with_inner_size(size);
                    }
                }
                Err(e) => eprintln!("{e}"),
            }
        }
    } else {
        if let Some([x, y, w, h]) = prefs.ui.window {
            viewport = viewport.with_inner_size([w.max(900.0), h.max(600.0)]);
            // A window left on a screen that is gone would open out of sight.
            if x > -200.0 && y > -50.0 && x < 10_000.0 && y < 10_000.0 {
                viewport = viewport.with_position([x, y]);
            }
        }
        if prefs.ui.maximized {
            viewport = viewport.with_maximized(true);
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let result = eframe::run_native(
        "MediaDrop Music",
        options,
        Box::new(move |cc| {
            theme::fonts(&cc.egui_ctx);
            theme::setup(&cc.egui_ctx);
            let mut app = app::App::new(cc.egui_ctx.clone());
            // The self-tests keep the user's notification area as it is (the hidden window that
            // receives the menu's commands is there all the same).
            app.tray = Some(tray::Tray::start(&instance, cc.egui_ctx.clone(), runner.as_ref().is_none_or(|r| r.wants_icon())));
            if app.prefs.ui.mini_open && !testing {
                app.open_mini(&cc.egui_ctx);
            }
            Ok(Box::new(MusicApp { app, media: None, media_tried: false, frames: 0, tex_logged: 0, selftest: runner }))
        }),
    );
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
    if testing {
        std::process::exit(if selftest::passed() { 0 } else { 1 });
    }
}
