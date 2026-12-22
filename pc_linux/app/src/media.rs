//! Media keys and the Windows media overlay (System Media Transport Controls), through souvlaki.

use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};

use crate::app::App;
use crate::player::Player;

/// What a media key (or the Windows media overlay) does to the player.
pub fn apply(p: &mut Player, e: MediaControlEvent) {
    match e {
        MediaControlEvent::Play if !p.playing => p.toggle_play(),
        MediaControlEvent::Pause if p.playing => p.toggle_play(),
        MediaControlEvent::Toggle => p.toggle_play(),
        MediaControlEvent::Next => p.next(),
        MediaControlEvent::Previous => p.previous(),
        MediaControlEvent::Stop if p.playing => p.toggle_play(),
        MediaControlEvent::SetPosition(MediaPosition(d)) => p.seek(d.as_millis() as u64),
        _ => {}
    }
}

pub struct Media {
    controls: MediaControls,
    events: Receiver<MediaControlEvent>,
    /// What Windows was last told: current file, playing, position bucket.
    shown: Option<(Option<String>, bool, u64)>,
}

impl Media {
    /// None when the window handle or the media service is not available.
    pub fn start(frame: &eframe::Frame, ctx: &egui::Context) -> Option<Media> {
        let hwnd = match frame.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
            _ => None,
        };
        let config = PlatformConfig { display_name: "MediaDrop Music", dbus_name: "mediadrop_music", hwnd };
        let mut controls = MediaControls::new(config).ok()?;
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        controls
            .attach(move |e| {
                let _ = tx.send(e);
                ctx.request_repaint();
            })
            .ok()?;
        Some(Media { controls, events: rx, shown: None })
    }

    /// Acts on the keys pressed, then tells Windows what is playing.
    pub fn update(&mut self, app: &mut App) {
        while let Ok(e) = self.events.try_recv() {
            apply(&mut app.player, e);
        }
        let p = &app.player;
        let path = p.current_path().map(str::to_string);
        // A seek shows as a jump of the 5-second bucket; playing time advances it slowly.
        let pos = p.position_ms();
        let bucket = pos / 5000;
        let state = (path.clone(), p.playing, bucket);
        let Some(old) = &self.shown else {
            self.show(app, state);
            return;
        };
        let jumped = old.2.abs_diff(bucket) > 1 || (!p.playing && old.2 != bucket);
        if old.0 != path || old.1 != p.playing || jumped {
            self.show(app, state);
        }
    }

    fn show(&mut self, app: &App, state: (Option<String>, bool, u64)) {
        let p = &app.player;
        let progress = Some(MediaPosition(Duration::from_millis(p.position_ms())));
        if self.shown.as_ref().map(|s| &s.0) != Some(&state.0) {
            match p.current_track() {
                Some(t) => {
                    let cover = t
                        .cover_key
                        .as_ref()
                        .map(|k| app.covers.store.file(k))
                        .filter(|f| f.exists())
                        .map(|f| format!("file://{}", f.display()));
                    let meta = MediaMetadata {
                        title: Some(&t.title),
                        artist: Some(&t.artist),
                        album: (!t.album.is_empty()).then_some(t.album.as_str()),
                        cover_url: cover.as_deref(),
                        duration: Some(Duration::from_millis(t.duration_ms.max(0) as u64)),
                    };
                    let _ = self.controls.set_metadata(meta);
                }
                None => {
                    let _ = self.controls.set_metadata(MediaMetadata::default());
                }
            }
        }
        let playback = match (&state.0, p.playing) {
            (None, _) => MediaPlayback::Stopped,
            (Some(_), true) => MediaPlayback::Playing { progress },
            (Some(_), false) => MediaPlayback::Paused { progress },
        };
        let _ = self.controls.set_playback(playback);
        self.shown = Some(state);
    }
}
