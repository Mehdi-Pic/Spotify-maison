//! The main window, the notification-area icon and the mini player: closing the window keeps the
//! music playing (setting "Keep playing when the window is closed"), the icon's menu drives the
//! player, and the mini player replaces the big window while it is open.

use egui::{ViewportCommand, ViewportId};

use super::*;
use crate::tray::Cmd;

/// The mini player's viewport.
pub const MINI: &str = "mini-player";

pub fn mini_id() -> ViewportId {
    ViewportId::from_hash_of(MINI)
}

/// Self-tests: never take the keyboard from what the user is doing.
pub static NO_FOCUS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const TRAY_HINT: &str = "Still playing here. Click to open the window; right-click for play, pause, next or Quit.";

impl App {
    /// Once a pass, before the UI: close requests, the icon's commands, the icon's tooltip.
    pub fn tick_window(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.prefs.keep_playing_on_close && self.tray.as_ref().is_some_and(|t| t.can_hide()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_window(ctx);
            } else {
                self.quitting = true;
            }
        }
        let cmds: Vec<Cmd> = self.tray.as_ref().map(|t| t.rx.try_iter().collect()).unwrap_or_default();
        for c in cmds {
            self.tray_command(ctx, c);
        }
        let (tip, playing) = match self.player.current_track() {
            Some(t) => (format!("{} — {}", t.title, t.artist), self.player.playing),
            None => ("MediaDrop Music".to_string(), false),
        };
        if let Some(t) = self.tray.as_mut() {
            t.update(&tip, playing);
        }
    }

    pub fn tray_command(&mut self, ctx: &egui::Context, c: Cmd) {
        match c {
            Cmd::PlayPause => self.player.toggle_play(),
            Cmd::Next => self.player.next(),
            Cmd::Previous => self.player.previous(),
            Cmd::Open => self.show_window(ctx),
            Cmd::Mini => self.open_mini(ctx),
            Cmd::Quit => self.quit(ctx),
        }
    }

    /// Ends the app for real (the icon's Quit, or closing with the setting off).
    pub fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    }

    /// The window goes away; the music and the icon stay.
    pub fn hide_window(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
        self.window_hidden = true;
        if !self.prefs.tray_hint_shown
            && let Some(t) = &self.tray
            && t.icon_shown()
        {
            t.hint(TRAY_HINT);
            self.prefs.tray_hint_shown = true;
            self.prefs_changed();
        }
        // Saved now: the app may end hidden (Windows shutting down).
        self.save_prefs();
    }

    /// Brings the big window back (and closes the mini player).
    pub fn show_window(&mut self, ctx: &egui::Context) {
        self.mini_open = false;
        self.prefs.ui.mini_open = false;
        self.window_hidden = false;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
        if !NO_FOCUS.load(std::sync::atomic::Ordering::Relaxed) {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        }
        ctx.request_repaint();
    }

    /// The mini player instead of the big window.
    pub fn open_mini(&mut self, ctx: &egui::Context) {
        self.mini_open = true;
        // Its last place, unless that screen is gone.
        self.mini_start = self.prefs.ui.mini.filter(|p| crate::tray::on_a_screen(*p, ctx.pixels_per_point()));
        self.prefs.ui.mini_open = true;
        self.prefs_changed();
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
        self.window_hidden = true;
        ctx.request_repaint();
    }
}
