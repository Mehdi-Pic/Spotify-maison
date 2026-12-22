//! Audio output: one never-ending rodio source that plays the current track and moves on to a
//! preloaded next track without a gap. Files are opened and decoded on worker threads, never on
//! the UI thread.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rodio::source::UniformSourceIterator;
use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, SampleRate, Source};

type BoxSource = Box<dyn Source + Send>;

/// What the output tells the player.
#[derive(Debug, Clone)]
pub enum Event {
    /// The track loaded with this token started (or restarted after a seek).
    Started,
    /// The track with this token ended and the preloaded one (second token) took over.
    Advanced { ended: u64, started: u64 },
    /// The track with this token ended and nothing was preloaded.
    Ended(u64),
    /// The track with this token could not be opened.
    Failed(u64, String),
}

struct Loaded {
    token: u64,
    src: BoxSource,
    base_ms: u64,
}

struct Shared {
    playing: AtomicBool,
    /// f32 bits.
    gain: AtomicU32,
    /// Frames played of the current track since `base_ms`.
    frames: AtomicU64,
    base_ms: AtomicU64,
    current_token: AtomicU64,
    swap: AtomicBool,
    pending_current: Mutex<Option<Loaded>>,
    next: Mutex<Option<Loaded>>,
    /// Token the latest load/preload asked for: older results are dropped.
    wanted_current: AtomicU64,
    wanted_next: AtomicU64,
    events: Mutex<Sender<Event>>,
    waker: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Shared {
    fn send(&self, e: Event) {
        let _ = self.events.lock().unwrap().send(e);
        if let Some(w) = self.waker.lock().unwrap().as_ref() {
            w();
        }
    }
}

/// The source handed to the output mixer.
struct Output {
    shared: Arc<Shared>,
    cur: Option<Loaded>,
    channels: ChannelCount,
    rate: SampleRate,
    samples: u64,
}

impl Iterator for Output {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        let sh = &self.shared;
        if sh.swap.load(Ordering::Acquire) {
            sh.swap.store(false, Ordering::Release);
            if let Some(l) = sh.pending_current.lock().unwrap().take() {
                if l.token == 0 {
                    // Unloaded: silence until the next load.
                    self.cur = None;
                    sh.current_token.store(0, Ordering::Relaxed);
                    return Some(0.0);
                }
                sh.base_ms.store(l.base_ms, Ordering::Relaxed);
                sh.frames.store(0, Ordering::Relaxed);
                sh.current_token.store(l.token, Ordering::Relaxed);
                self.samples = 0;
                self.cur = Some(l);
                sh.send(Event::Started);
            }
        }
        if !sh.playing.load(Ordering::Relaxed) {
            return Some(0.0);
        }
        let Some(cur) = self.cur.as_mut() else { return Some(0.0) };
        let s = match cur.src.next() {
            Some(s) => s,
            None => {
                let ended = cur.token;
                // Gapless: the preloaded track goes on right away.
                let next = sh.next.lock().unwrap().take();
                self.samples = 0;
                sh.frames.store(0, Ordering::Relaxed);
                match next {
                    Some(mut n) => {
                        sh.base_ms.store(n.base_ms, Ordering::Relaxed);
                        sh.current_token.store(n.token, Ordering::Relaxed);
                        let first = n.src.next().unwrap_or(0.0);
                        let started = n.token;
                        self.cur = Some(n);
                        sh.send(Event::Advanced { ended, started });
                        first
                    }
                    None => {
                        self.cur = None;
                        sh.current_token.store(0, Ordering::Relaxed);
                        sh.send(Event::Ended(ended));
                        return Some(0.0);
                    }
                }
            }
        };
        self.samples += 1;
        if self.samples % self.channels.get() as u64 == 0 {
            sh.frames.fetch_add(1, Ordering::Relaxed);
        }
        Some(s * f32::from_bits(sh.gain.load(Ordering::Relaxed)))
    }
}

impl Source for Output {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        self.channels
    }
    fn sample_rate(&self) -> SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Handle on the audio output.
pub struct Engine {
    shared: Arc<Shared>,
    pub events: Receiver<Event>,
    format: Arc<Mutex<Option<(ChannelCount, SampleRate)>>>,
    /// Folder for files converted with ffmpeg (formats the decoder can't read).
    cache_dir: PathBuf,
    ffmpeg: Arc<Mutex<Option<PathBuf>>>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl Engine {
    pub fn start(cache_dir: PathBuf) -> Engine {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            playing: AtomicBool::new(false),
            gain: AtomicU32::new(1.0f32.to_bits()),
            frames: AtomicU64::new(0),
            base_ms: AtomicU64::new(0),
            current_token: AtomicU64::new(0),
            swap: AtomicBool::new(false),
            pending_current: Mutex::new(None),
            next: Mutex::new(None),
            wanted_current: AtomicU64::new(0),
            wanted_next: AtomicU64::new(0),
            events: Mutex::new(tx),
            waker: Mutex::new(None),
        });
        let format = Arc::new(Mutex::new(None));
        let error = Arc::new(Mutex::new(None));
        {
            let shared = shared.clone();
            let format = format.clone();
            let error = error.clone();
            std::thread::Builder::new()
                .name("audio-output".into())
                .spawn(move || match DeviceSinkBuilder::open_default_sink() {
                    Ok(mut sink) => {
                        sink.log_on_drop(false);
                        let channels = sink.config().channel_count();
                        let rate = sink.config().sample_rate();
                        *format.lock().unwrap() = Some((channels, rate));
                        sink.mixer().add(Output { shared, cur: None, channels, rate, samples: 0 });
                        // The sink must live as long as the app.
                        loop {
                            std::thread::park();
                        }
                    }
                    Err(e) => *error.lock().unwrap() = Some(format!("No audio output: {e}")),
                })
                .expect("audio thread");
        }
        Engine { shared, events: rx, format, cache_dir, ffmpeg: Arc::new(Mutex::new(None)), error }
    }

    /// Called from the output thread when an event is sent (to wake the UI).
    pub fn set_waker(&self, f: impl Fn() + Send + 'static) {
        *self.shared.waker.lock().unwrap() = Some(Box::new(f));
    }

    pub fn set_ffmpeg(&self, path: Option<PathBuf>) {
        *self.ffmpeg.lock().unwrap() = path;
    }

    pub fn set_playing(&self, on: bool) {
        self.shared.playing.store(on, Ordering::Relaxed);
    }

    pub fn set_gain(&self, gain: f32) {
        self.shared.gain.store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    /// Position in the current track (ms).
    pub fn position_ms(&self) -> u64 {
        let rate = self.format.lock().unwrap().map(|f| f.1.get()).unwrap_or(48_000) as u64;
        self.shared.base_ms.load(Ordering::Relaxed) + self.shared.frames.load(Ordering::Relaxed) * 1000 / rate
    }

    pub fn current_token(&self) -> u64 {
        self.shared.current_token.load(Ordering::Relaxed)
    }

    /// Opens `path` on a worker thread and plays it from `pos_ms` (replacing what plays).
    pub fn load(&self, token: u64, path: &str, pos_ms: u64) {
        self.shared.wanted_current.store(token, Ordering::SeqCst);
        // Whatever was preloaded belonged to the old current track.
        self.shared.wanted_next.store(0, Ordering::SeqCst);
        *self.shared.next.lock().unwrap() = None;
        self.spawn_open(token, path, pos_ms, false);
    }

    /// Prepares `path` to follow the current track without a gap (None: nothing follows).
    pub fn preload(&self, next: Option<(u64, &str)>) {
        match next {
            None => {
                self.shared.wanted_next.store(0, Ordering::SeqCst);
                *self.shared.next.lock().unwrap() = None;
            }
            Some((token, path)) => {
                self.shared.wanted_next.store(token, Ordering::SeqCst);
                *self.shared.next.lock().unwrap() = None;
                self.spawn_open(token, path, 0, true);
            }
        }
    }

    /// Stops output of the current track (nothing plays until the next load).
    pub fn unload(&self) {
        self.shared.wanted_current.store(0, Ordering::SeqCst);
        self.shared.wanted_next.store(0, Ordering::SeqCst);
        *self.shared.next.lock().unwrap() = None;
        *self.shared.pending_current.lock().unwrap() = Some(Loaded { token: 0, src: Box::new(rodio::source::Empty::new()), base_ms: 0 });
        self.shared.swap.store(true, Ordering::Release);
    }

    fn spawn_open(&self, token: u64, path: &str, pos_ms: u64, as_next: bool) {
        let shared = self.shared.clone();
        let format = self.format.clone();
        let path = path.to_string();
        let cache = self.cache_dir.clone();
        let ffmpeg = self.ffmpeg.lock().unwrap().clone();
        std::thread::spawn(move || {
            let wanted = |s: &Shared| {
                if as_next { s.wanted_next.load(Ordering::SeqCst) == token } else { s.wanted_current.load(Ordering::SeqCst) == token }
            };
            // Wait for the output format (first start only).
            let mut fmt = None;
            for _ in 0..100 {
                fmt = *format.lock().unwrap();
                if fmt.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            let (channels, rate) = fmt.unwrap_or((ChannelCount::new(2).unwrap(), SampleRate::new(48_000).unwrap()));
            if !wanted(&shared) {
                return;
            }
            match open(&path, pos_ms, channels, rate, &cache, ffmpeg.as_deref()) {
                Ok(src) => {
                    if !wanted(&shared) {
                        return;
                    }
                    let l = Loaded { token, src, base_ms: pos_ms };
                    if as_next {
                        *shared.next.lock().unwrap() = Some(l);
                    } else {
                        *shared.pending_current.lock().unwrap() = Some(l);
                        shared.swap.store(true, Ordering::Release);
                    }
                }
                Err(e) => {
                    if !as_next && wanted(&shared) {
                        shared.send(Event::Failed(token, e));
                    }
                }
            }
        });
    }
}

/// Extensions the built-in decoder reads; others are converted once with ffmpeg.
fn natively_decoded(path: &str) -> bool {
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mp3" | "m4a" | "aac" | "ogg" | "flac" | "wav" | "mp4")
}

/// A file the decoder reads: `path` itself, or its ffmpeg copy.
pub fn readable(path: &str, cache: &Path, ffmpeg: Option<&Path>) -> Result<PathBuf, String> {
    if natively_decoded(path) { Ok(PathBuf::from(path)) } else { transcoded(path, cache, ffmpeg) }
}

fn open(path: &str, pos_ms: u64, channels: ChannelCount, rate: SampleRate, cache: &Path, ffmpeg: Option<&Path>) -> Result<BoxSource, String> {
    let real = readable(path, cache, ffmpeg)?;
    let file = File::open(&real).map_err(|e| format!("Can't open the file: {e}"))?;
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let hint = real.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut dec = Decoder::builder()
        .with_data(BufReader::new(file))
        .with_byte_len(len)
        .with_seekable(true)
        .with_hint(&hint)
        .with_gapless(true)
        .build()
        .map_err(|e| format!("Can't decode the file: {e}"))?;
    if pos_ms > 0 {
        let _ = dec.try_seek(Duration::from_millis(pos_ms));
    }
    Ok(Box::new(UniformSourceIterator::new(dec, channels, rate)))
}

/// A copy the decoder can read (FLAC), made once with ffmpeg and kept in the cache.
fn transcoded(path: &str, cache: &Path, ffmpeg: Option<&Path>) -> Result<PathBuf, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Can't open the file: {e}"))?;
    let stamp = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in path.bytes().chain(stamp.to_le_bytes()).chain(meta.len().to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    let _ = std::fs::create_dir_all(cache);
    let out = cache.join(format!("{h:016x}.flac"));
    if out.exists() {
        return Ok(out);
    }
    let Some(ffmpeg) = ffmpeg else {
        return Err("This format needs ffmpeg (set it in Settings)".into());
    };
    let tmp = cache.join(format!("{h:016x}.part.flac"));
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.args(["-y", "-v", "error", "-i"]).arg(path).args(["-vn", "-c:a", "flac"]).arg(&tmp);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let status = cmd.status().map_err(|e| format!("ffmpeg failed: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err("ffmpeg could not convert this file".into());
    }
    std::fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Needs a sound device and the app's scan cache of the real music folder
    /// (run the app once): `cargo test -p mediadrop-music -- --ignored`.
    #[test]
    #[ignore]
    fn plays_seeks_pauses_and_hands_off() {
        let data = mediadrop_core::storage::data_dir();
        let lib = mediadrop_core::scanner::load_cache(&data.join("library.json")).expect("scan cache");
        let mp3: Vec<_> = lib.all_tracks().filter(|t| t.path.ends_with(".mp3") && t.duration_ms > 10_000).collect();
        assert!(mp3.len() >= 2);
        let (a, b) = (mp3[0], mp3[1]);
        let engine = Engine::start(std::env::temp_dir().join("mediadrop-audio-test"));
        engine.set_gain(0.0); // silent
        engine.set_playing(true);
        let wait = |want: &dyn Fn(&Event) -> bool| {
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                if let Ok(e) = engine.events.recv_timeout(Duration::from_millis(50)) {
                    if let Event::Failed(_, m) = &e {
                        panic!("failed: {m}");
                    }
                    if want(&e) {
                        return;
                    }
                }
            }
            panic!("timed out");
        };
        engine.load(1, &a.path, 0);
        wait(&|e| matches!(e, Event::Started));
        std::thread::sleep(Duration::from_millis(1500));
        let p = engine.position_ms();
        assert!((1000..3000).contains(&p), "position after 1.5 s: {p}");

        // Pause keeps the position.
        engine.set_playing(false);
        std::thread::sleep(Duration::from_millis(100));
        let before = engine.position_ms();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(engine.position_ms(), before, "paused position moved");
        engine.set_playing(true);

        // Seek near the end with the next track preloaded: it takes over without a stop.
        engine.load(1, &a.path, a.duration_ms as u64 - 1500);
        wait(&|e| matches!(e, Event::Started));
        assert!(engine.position_ms() >= a.duration_ms as u64 - 1600, "seek: {}", engine.position_ms());
        engine.preload(Some((2, &b.path)));
        wait(&|e| matches!(e, Event::Advanced { .. }));
        assert_eq!(engine.current_token(), 2);
        assert!(engine.position_ms() < 1000, "next starts at 0: {}", engine.position_ms());
    }
}
