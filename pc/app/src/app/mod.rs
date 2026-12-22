//! Application state and the actions the UI triggers.


pub mod edits;
mod extras;
mod library;
mod nav;
mod playing;
mod recap;
pub mod window;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

use mediadrop_core::covers::CoverStore;
use mediadrop_core::marks;
use mediadrop_core::model::*;
use mediadrop_core::playlists::UserPlaylists;
use mediadrop_core::prefs::Prefs;
use mediadrop_core::rng::Rng;
use mediadrop_core::scanner::{self, ScanResult};
use mediadrop_core::shuffle;
use mediadrop_core::stats::Stats;
use mediadrop_core::storage::now_ms;
use mediadrop_core::view::{self, PlaylistView, SortMode};

use crate::audio::Engine;
use crate::covers::Covers;
use crate::player::Player;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    /// A playlist, artist or album page by id.
    Playlist(String),
    Search,
    Settings,
    /// Listening stats and the recap.
    Stats,
    /// Sync with the phone over Wi-Fi.
    Sync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightView {
    NowPlaying,
    Queue,
    Lyrics,
}

pub enum Dialog {
    CreatePlaylist { name: String, add: Vec<String> },
    RenamePlaylist { id: String, name: String },
    DeletePlaylist { id: String },
    DeleteFiles { paths: Vec<String> },
}

enum ScanMsg {
    Progress(usize, usize),
    Done(ScanResult),
}

#[derive(Default)]
pub struct Derived {
    /// One path per liked song, most recently liked first.

    /// Every file of a liked song.
    pub liked: Arc<HashSet<String>>,
    pub hidden: Arc<HashSet<String>>,
    pub playlists: Vec<PlaylistView>,
    pub artists: Vec<PlaylistView>,
    pub albums: Vec<PlaylistView>,
}

pub struct App {
    pub dir: PathBuf,
    pub prefs: Prefs,
    pub lib: Arc<Library>,
    pub users: UserPlaylists,
    pub stats: Stats,
    pub player: Player,
    pub covers: Covers,
    pub d: Derived,
    dirty: bool,
    pub scanning: bool,
    pub scan_progress: (usize, usize),
    pub scan_problem: ScanProblem,
    pub scan_skipped: usize,
    /// True once the cache or a first scan filled the library.
    pub ready: bool,
    scan_rx: Option<Receiver<ScanMsg>>,
    rescan_after: bool,
    /// Files deleted from the app; a scan that started before may still list them.
    deleted: HashSet<String>,
    // Navigation (back / forward).
    pub history: Vec<Route>,
    pub hist_pos: usize,
    pub search: String,
    pub focus_search: bool,
    pub lib_filter: String,
    pub right: RightView,
    pub toasts: Vec<(String, Instant)>,
    /// "N new songs not on your phone yet": shown after a scan, when this PC synced before.
    pub sync_hint: Option<usize>,
    /// The count last shown (a hint closed stays closed until more songs come).
    pub sync_hint_seen: usize,
    pub dialog: Option<Dialog>,
    /// Selected row (path) on the current page.
    /// The selected rows of the page (paths), and the row a Shift+click extends from.
    pub selected: HashSet<String>,
    pub anchor: Option<String>,
    pub ctx: egui::Context,
    prefs_dirty: bool,
    prefs_saved: Instant,
    pub settings_root: String,
    /// Period the stats page shows (None: the current year).
    pub stats_period: Option<String>,
    /// Bumped whenever listening was recorded.
    pub stats_version: u64,
    recap: Option<recap::Recap>,
    pub lyrics: crate::lyrics::LyricsPane,
    pub loud: crate::loudness::Loudness,
    /// Key of the song last sent to be measured.
    norm_asked: HashSet<String>,
    pub dl: crate::downloads::Downloads,
    pub fix: crate::fixmeta::Fix,
    pub late: crate::late_albums::LateAlbums,
    /// Songs the last sync copied from the phone, until the library has read them.
    pub(crate) arrived: Vec<String>,
    /// The notification-area icon (None in the unit tests).
    pub tray: Option<crate::tray::Tray>,
    /// The big window is hidden (closed to the icon, or the mini player is showing).
    pub window_hidden: bool,
    pub mini_open: bool,
    /// Where the mini player opened (its place while dragged is Windows' business).
    pub mini_start: Option<[f32; 2]>,
    /// The app is really ending (Quit), not hiding.
    pub quitting: bool,
    pub phone: crate::phone_sync::PhoneSync,
    /// The window is too narrow for the full sidebar: it shows icons only (prefs unchanged).
    pub narrow: bool,
    /// Where the "Now playing" cover was last drawn (for the self-test), and the panel width.
    pub now_cover: Option<(egui::Rect, f32)>,
    /// Downloaded files to add to an app playlist once the scan lists them.
    pending_adds: Vec<(String, String)>,
    file_tx: std::sync::mpsc::Sender<(extras::FileTask, Option<PathBuf>)>,
    file_rx: Receiver<(extras::FileTask, Option<PathBuf>)>,
}

impl App {
    pub fn new(ctx: egui::Context) -> Self {
        let mut app = Self::load(ctx, mediadrop_core::storage::data_dir());
        app.rescan();
        app
    }

    /// The app with its data folder read, without scanning the music folder yet.
    pub fn load(ctx: egui::Context, dir: PathBuf) -> Self {
        let prefs = Prefs::load(&dir);
        let engine = Engine::start(dir.join("cache").join("audio"));
        {
            let ctx = ctx.clone();
            engine.set_waker(move || ctx.request_repaint());
        }
        engine.set_ffmpeg(crate::tools::find("ffmpeg", &prefs.ffmpeg_path));
        let mut player = Player::new(engine, &dir, prefs.volume);
        let covers = Covers::new(CoverStore::new(dir.join("covers")), ctx.clone());
        let users = UserPlaylists::load(&dir);
        let stats = Stats::load(&dir);
        let mut lib = Library::empty();
        let mut ready = false;
        if let Some(cached) = scanner::load_cache(&dir.join("library.json"))
            && cached.root == prefs.root
        {
            ready = !cached.tracks.is_empty();
            lib = cached;
        }
        let lib = Arc::new(lib);
        player.lib = lib.clone();
        let settings_root = prefs.root.clone();
        let loud = {
            let ctx = ctx.clone();
            crate::loudness::Loudness::start(&dir, crate::tools::find("ffmpeg", &prefs.ffmpeg_path), dir.join("cache").join("audio"), move || ctx.request_repaint())
        };
        let (file_tx, file_rx) = channel();
        let mut app = App {
            lyrics: crate::lyrics::LyricsPane::new(dir.clone()),
            loud,
            norm_asked: HashSet::new(),
            phone: crate::phone_sync::PhoneSync::new(ctx.clone()),
            narrow: false,
            now_cover: None,
            dl: crate::downloads::Downloads::new(ctx.clone(), dir.join("cache").join("download")),
            fix: crate::fixmeta::Fix::new(ctx.clone(), &dir),
            arrived: Vec::new(),
            late: crate::late_albums::LateAlbums::start(ctx.clone(), dir.clone(), prefs.album_lookup),
            pending_adds: Vec::new(),
            file_tx,
            file_rx,
            dir,
            prefs,
            lib,
            users,
            stats,
            player,
            covers,
            d: Derived::default(),
            dirty: true,
            scanning: false,
            scan_progress: (0, 0),
            scan_problem: ScanProblem::None,
            scan_skipped: 0,
            ready,
            scan_rx: None,
            rescan_after: false,
            deleted: HashSet::new(),
            history: vec![Route::Home],
            hist_pos: 0,
            search: String::new(),
            focus_search: false,
            lib_filter: String::new(),
            right: RightView::NowPlaying,
            toasts: Vec::new(),
            sync_hint: None,
            sync_hint_seen: 0,
            dialog: None,
            selected: HashSet::new(),
            anchor: None,
            ctx,
            prefs_dirty: false,
            prefs_saved: Instant::now(),
            settings_root,
            stats_period: None,
            stats_version: 0,
            recap: None,
            tray: None,
            window_hidden: false,
            mini_open: false,
            mini_start: None,
            quitting: false,
        };
        app.rebuild();
        // The last queue comes back, paused.
        app.restore_queue();
        app
    }

    // ---- Derived lists -----------------------------------------------------------------------

    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    fn rebuild(&mut self) {
        self.dirty = false;
        let lib = &self.lib;
        let liked_list = marks::liked_list(lib, &self.prefs);
        let liked = Arc::new(marks::liked_paths(lib, &self.prefs));
        let hidden = Arc::new(marks::hidden_paths(lib, &self.prefs));
        if *hidden != *self.d.hidden && self.ready {
            let before = self.d.hidden.clone();
            self.player.on_hidden_changed(&before, &hidden);
        }
        let plays: HashMap<String, i64> = self.stats.data.songs.iter().map(|(k, s)| (k.clone(), s.plays)).collect();
        let base = view::Base { lib, liked: &liked_list, hidden: hidden.clone(), show_hidden: self.prefs.show_hidden, sorts: &self.prefs.sorts };
        let playlists = view::build_playlists(&base, &self.users.all, &plays);
        let artists = view::build_artists(&base);
        let albums = view::build_albums(&base);
        self.player.album_follows = albums.iter().flat_map(|a| a.tracks.windows(2).map(|w| (w[0].key.clone(), w[1].key.clone()))).collect();
        // Also when only the crossfade setting or the albums changed.
        self.player.set_crossfade(self.prefs.crossfade_secs);
        self.d = Derived { liked, hidden, playlists, artists, albums };
    }

    /// Any page by id: playlist, artist or album.
    pub fn find(&self, id: &str) -> Option<&PlaylistView> {
        if id.starts_with(ARTIST_PREFIX) {
            self.d.artists.iter().find(|v| v.id == id)
        } else if id.starts_with(ALBUM_PREFIX) {
            self.d.albums.iter().find(|v| v.id == id)
        } else {
            self.d.playlists.iter().find(|v| v.id == id)
        }
    }

    pub fn track(&self, path: &str) -> Option<&Track> {
        self.lib.tracks.get(path)
    }

    // ---- Per-frame work ------------------------------------------------------------------------

    /// Runs every frame, even while the window is hidden.
    pub fn tick(&mut self) {
        self.covers.poll(&self.ctx);
        self.poll_scan();
        self.player.poll();
        self.tick_extras();
        if let Some(e) = self.player.error.take() {
            self.toast(e);
        }
        let engine_error = self.player.engine.error.lock().unwrap().take();
        if let Some(e) = engine_error {
            self.toast(e);
        }
        let records = std::mem::take(&mut self.player.records);
        let mut counted = false;
        for r in records {
            counted |= r.counted;
            self.stats_version += 1;
            self.stats.record(&r.key, r.ms, r.counted, r.session, now_ms());
        }
        if counted {
            self.invalidate();
        }
        if self.dirty {
            self.rebuild();
        }
        if self.prefs_dirty && self.prefs_saved.elapsed().as_millis() > 400 {
            self.save_prefs();
        }
        if self.player.playing {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.toasts.retain(|(_, t)| t.elapsed().as_secs() < 4);
        if !self.toasts.is_empty() {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    pub fn prefs_changed(&mut self) {
        self.prefs_dirty = true;
        self.prefs_saved = Instant::now();
        // The save waits for a frame: ask for one, or an idle app (a sync's merge, a pairing)
        // would only save when something else moves or when it quits.
        self.ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }

    pub fn save_prefs(&mut self) {
        self.prefs_dirty = false;
        self.prefs.volume = self.player.volume;
        if let Err(e) = self.prefs.save(&self.dir) {
            self.toast(format!("Couldn't save settings: {e}"));
        }
    }

    pub fn on_exit(&mut self) {
        self.player.commit();
        let records = std::mem::take(&mut self.player.records);
        for r in records {
            self.stats.record(&r.key, r.ms, r.counted, r.session, now_ms());
        }
        self.player.save_queue();
        self.save_prefs();
        self.dl.cancel_all();
        if self.phone.busy() {
            self.phone.cancel();
        }
        self.loud.stop();
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push((text.into(), Instant::now()));
        self.ctx.request_repaint();
    }

}

impl App {
    /// Remembers the window's place and size (restored at the next start).
    pub fn track_window(&mut self) {
        let (outer, inner, maximized, minimized) = self.ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false), v.minimized.unwrap_or(false))
        });
        if minimized {
            return;
        }
        let mut changed = maximized != self.prefs.ui.maximized;
        self.prefs.ui.maximized = maximized;
        if !maximized
            && let (Some(o), Some(r)) = (outer, inner)
        {
            let w = [o.min.x.round(), o.min.y.round(), r.width().round(), r.height().round()];
            if self.prefs.ui.window != Some(w) {
                self.prefs.ui.window = Some(w);
                changed = true;
            }
        }
        if changed {
            self.prefs_changed();
        }
    }
}
