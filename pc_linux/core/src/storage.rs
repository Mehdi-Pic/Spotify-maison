//! Where the app keeps its files, and safe writes.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

static DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Uses `dir` instead of `%APPDATA%\MediaDrop Music` (self-tests: a throwaway copy). Call before any
/// [`data_dir`].
pub fn set_data_dir(dir: PathBuf) {
    let _ = DATA_DIR.set(dir);
}

/// `%APPDATA%\MediaDrop Music` (or a `MediaDrop Music` folder next to the temp dir as a last resort).
pub fn data_dir() -> PathBuf {
    if let Some(d) = DATA_DIR.get() {
        let _ = fs::create_dir_all(d);
        return d.clone();
    }
    data_dir_default()
}

/// `%APPDATA%\MediaDrop Music` on Windows, or `$XDG_DATA_HOME/mediadrop-music` /
/// `$HOME/.local/share/mediadrop-music` on Linux/Unix, whatever [`set_data_dir`] said.
pub fn data_dir_default() -> PathBuf {
    #[cfg(windows)]
    let dir = {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        base.join("MediaDrop Music")
    };
    #[cfg(not(windows))]
    let dir = {
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
            .unwrap_or_else(std::env::temp_dir);
        base.join("mediadrop-music")
    };
    let _ = fs::create_dir_all(&dir);
    dir
}

/// `%USERPROFILE%\Music\MediaDrop` on Windows, or `$HOME/Music/MediaDrop` (or `$HOME/Musique/MediaDrop`
/// when `Musique` exists) on Linux/Unix.
pub fn default_music_root() -> String {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    {
        let musique = home.join("Musique");
        let music = home.join("Music");
        if !music.exists() && musique.exists() {
            return musique.join("MediaDrop").to_string_lossy().into_owned();
        }
    }
    home.join("Music").join("MediaDrop").to_string_lossy().into_owned()
}

/// Writes through a temporary file so a crash never leaves half a file.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    write_atomic_existing(file, bytes)
}

/// Like [`write_atomic`], but fails instead of creating the folder (for writes from background
/// threads that may outlive their data folder, such as a test's).
pub fn write_atomic_existing(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = file.with_extension(format!(
        "{}.tmp",
        file.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, file)
}

/// Time moved forward by the self-tests (ms), so they need not wait for real.
static CLOCK_OFFSET_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Moves the app's clock forward (self-tests only).
pub fn advance_clock(ms: i64) {
    CLOCK_OFFSET_MS.fetch_add(ms, std::sync::atomic::Ordering::SeqCst);
}

fn clock_offset() -> i64 {
    CLOCK_OFFSET_MS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Milliseconds since the epoch, on the app's clock.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
        + clock_offset()
}

/// `Instant::now()` on the app's clock (time heard, sleep-timer fade).
pub fn instant() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_millis(clock_offset().max(0) as u64)
}

/// A folder of its own under %TEMP%, removed with everything in it when dropped (for tests).
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> TempDir {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("mediadrop-{prefix}-{}-{nanos}-{n}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        TempDir(dir)
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A file another thread just closed can stay locked a moment on Windows.
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
