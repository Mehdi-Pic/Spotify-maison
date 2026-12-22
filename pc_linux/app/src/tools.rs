//! External programs (ffmpeg, yt-dlp) and the deletion log shared with phone sync.

use std::path::{Path, PathBuf};

/// The configured path if it exists, else the executable found on PATH.
pub fn find(name: &str, configured: &str) -> Option<PathBuf> {
    let c = configured.trim().trim_matches('"');
    if !c.is_empty() {
        let p = PathBuf::from(c);
        return p.is_file().then_some(p);
    }
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).map(|d| d.join(&exe)).find(|p| p.is_file())
    })
}

/// Files deleted from the app, relative to the music folder ('/' separators), one per line:
/// the same log the phone keeps, so a sync can delete the other copy.
pub fn record_deletion(root: &str, path: &str) {
    mediadrop_core::sync::record_pc_deletion(&mediadrop_core::storage::data_dir(), Path::new(root), Path::new(path));
}

/// Where the self-test's "recycle bin" is: files are moved there instead.
pub static TRASH_OVERRIDE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Opens a folder in the system file manager.
pub fn open_folder(path: &Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

/// Reveals a file in the system file manager (opens its parent folder on Linux).
pub fn reveal_file(path: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
    #[cfg(not(windows))]
    {
        let p = Path::new(path);
        let target = p.parent().unwrap_or(p);
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

/// Moves a file to the Windows recycle bin (never a hard delete).
pub fn to_recycle_bin(path: &Path) -> Result<(), String> {
    if let Some(bin) = TRASH_OVERRIDE.lock().unwrap().clone() {
        std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
        let dest = mediadrop_core::sync::free_path(&bin, &path.file_name().unwrap_or_default().to_string_lossy());
        return std::fs::rename(path, dest).map_err(|e| e.to_string());
    }
    trash::delete(path).map_err(|e| e.to_string())
}

/// Shown when a download needs yt-dlp and it can't be found.
pub const YTDLP_MISSING: &str = "yt-dlp was not found. Install it (github.com/yt-dlp/yt-dlp) and add it to PATH, or set its path in Settings.";

/// A file the self-test gives instead of opening a file dialog.
pub static PICK_OVERRIDE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// Opens a Save or Open dialog on its own thread; the choice comes back through `tx`.
pub fn pick_file<T: Send + 'static>(
    save: bool,
    name: &str,
    task: T,
    tx: std::sync::mpsc::Sender<(T, Option<PathBuf>)>,
    ctx: egui::Context,
) {
    if let Some(p) = PICK_OVERRIDE.lock().unwrap().clone() {
        let _ = tx.send((task, Some(p)));
        ctx.request_repaint();
        return;
    }
    let name = name.to_string();
    std::thread::spawn(move || {
        #[cfg(windows)]
        let docs = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"));
        #[cfg(not(windows))]
        let docs = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents"));
        let mut d = rfd::FileDialog::new().add_filter("MediaDrop Music backup", &["json"]);
        if let Some(docs) = docs {
            d = d.set_directory(docs);
        }
        let picked = if save { d.set_file_name(name).save_file() } else { d.pick_file() };
        let _ = tx.send((task, picked));
        ctx.request_repaint();
    });
}

/// When the app started (set first thing in main).
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// With MEDIADROP_TIMING=<file>, notes how long after start something happened (startup
/// measurements; nothing is written otherwise).
pub fn timing(event: &str) {
    let Some(file) = std::env::var_os("MEDIADROP_TIMING") else { return };
    let ms = STARTED.get().map_or(0, |s| s.elapsed().as_millis());
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{event} {ms}");
    }
}

/// With MEDIADROP_TIMING: the textures egui holds (count and decoded size), a few times after start.
pub fn timing_textures(ctx: &egui::Context, last: &mut u64) {
    if std::env::var_os("MEDIADROP_TIMING").is_none() {
        return;
    }
    let s = STARTED.get().map_or(0, |s| s.elapsed().as_secs());
    if s >= 3 && s != *last && s % 3 == 0 && s <= 15 {
        *last = s;
        let mgr = ctx.tex_manager();
        let mgr = mgr.read();
        let (mut n, mut bytes) = (0usize, 0usize);
        for (_, meta) in mgr.allocated() {
            n += 1;
            bytes += meta.bytes_used();
        }
        timing(&format!("textures_{s}s count={n} mb={:.1}", bytes as f64 / 1e6));
    }
    if s <= 15 {
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }
}
