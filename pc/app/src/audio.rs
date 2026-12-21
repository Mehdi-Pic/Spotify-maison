//! Audio output: one never-ending rodio source that plays the current track and moves on to a
//! preloaded next track without a gap, or overlapping it (crossfade). Files are opened and decoded on worker threads, never on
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
    /// The preloaded track (second token) took over: the first one ended, or fades out under it.
    Advanced { ended: u64, started: u64 },
    /// The track with this token ended and nothing was preloaded.
    Ended(u64),
    /// The track with this token could not be opened.
    Failed(u64, String),
}

/// A track's own volume (normalization), f32 bits: it stays with the track through a crossfade.
pub type TrackGain = Arc<AtomicU32>;

/// What to open.
#[derive(Clone)]
pub struct Track {
    pub token: u64,
    pub path: String,
    /// Length (ms), to know when a crossfade starts.
    pub dur_ms: u64,
    pub gain: TrackGain,
}

struct Loaded {
    token: u64,
    src: BoxSource,
    base_ms: u64,
    dur_ms: u64,
    gain: TrackGain,
}

impl Loaded {
    fn sample(&mut self) -> Option<f32> {
        self.src.next().map(|s| s * f32::from_bits(self.gain.load(Ordering::Relaxed)))
    }
}

/// A crossfade under way: the current track rises, `out` falls.
struct Fade {
    out: Option<Loaded>,
    done: u64,
    total: u64,
    /// Gains of this frame (out, in).
    gains: (f32, f32),
}

struct Shared {
    playing: AtomicBool,
    /// Volume and sleep-timer fade, for everything that plays (f32 bits).
    gain: AtomicU32,
    /// How long the next track overlaps the end of this one (0: gapless).
    overlap_ms: AtomicU64,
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
    fn new(tx: Sender<Event>) -> Shared {
        Shared {
            playing: AtomicBool::new(false),
            gain: AtomicU32::new(1.0f32.to_bits()),
            overlap_ms: AtomicU64::new(0),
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
        }
    }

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
    fade: Option<Fade>,
    channels: ChannelCount,
    rate: SampleRate,
    samples: u64,
}

impl Output {
    fn new(shared: Arc<Shared>, channels: ChannelCount, rate: SampleRate) -> Output {
        Output { shared, cur: None, fade: None, channels, rate, samples: 0 }
    }

    /// `n` becomes the current track, from its start.
    fn advance_to(&mut self, n: Loaded, ended: u64) {
        let sh = &self.shared;
        self.samples = 0;
        sh.frames.store(0, Ordering::Relaxed);
        sh.base_ms.store(n.base_ms, Ordering::Relaxed);
        sh.current_token.store(n.token, Ordering::Relaxed);
        let started = n.token;
        self.cur = Some(n);
        sh.send(Event::Advanced { ended, started });
    }

    /// At the start of each frame: starts a crossfade when the current track's end is near
    /// enough and the next one is ready, and works out the frame's gains.
    fn step_fade(&mut self) {
        if self.fade.is_none() {
            let overlap = self.shared.overlap_ms.load(Ordering::Relaxed);
            let (Some(cur), true) = (&self.cur, overlap > 0) else { return };
            let rate = self.rate.get() as u64;
            let left = cur.dur_ms.saturating_sub(cur.base_ms + self.samples / self.channels.get() as u64 * 1000 / rate);
            // Under 50 ms there is nothing to fade: the gapless path takes over.
            if left > overlap || left < 50 {
                return;
            }
            let Some(next) = self.shared.next.try_lock().ok().and_then(|mut n| n.take()) else { return };
            let out = self.cur.take();
            let ended = out.as_ref().map_or(0, |o| o.token);
            self.advance_to(next, ended);
            self.fade = Some(Fade { out, done: 0, total: left * rate / 1000, gains: (1.0, 0.0) });
        }
        if let Some(f) = &mut self.fade {
            if f.done >= f.total {
                self.fade = None;
            } else {
                f.gains = mediadrop_core::crossfade::gains(f.done, f.total);
                f.done += 1;
            }
        }
    }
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
                    self.fade = None;
                    sh.current_token.store(0, Ordering::Relaxed);
                    return Some(0.0);
                }
                sh.base_ms.store(l.base_ms, Ordering::Relaxed);
                sh.frames.store(0, Ordering::Relaxed);
                sh.current_token.store(l.token, Ordering::Relaxed);
                self.samples = 0;
                self.cur = Some(l);
                // A seek or a skip during a crossfade ends it.
                self.fade = None;
                sh.send(Event::Started);
            }
        }
        if !sh.playing.load(Ordering::Relaxed) {
            return Some(0.0);
        }
        if self.samples % self.channels.get() as u64 == 0 {
            self.step_fade();
        }
        let Some(cur) = self.cur.as_mut() else { return Some(0.0) };
        let mut s = match cur.sample() {
            Some(s) => s,
            None => {
                let ended = cur.token;
                // Gapless: the preloaded track goes on right away.
                let next = self.shared.next.lock().unwrap().take();
                self.fade = None;
                match next {
                    Some(n) => {
                        self.advance_to(n, ended);
                        self.cur.as_mut().and_then(Loaded::sample).unwrap_or(0.0)
                    }
                    None => {
                        self.samples = 0;
                        self.shared.frames.store(0, Ordering::Relaxed);
                        self.cur = None;
                        self.shared.current_token.store(0, Ordering::Relaxed);
                        self.shared.send(Event::Ended(ended));
                        return Some(0.0);
                    }
                }
            }
        };
        if let Some(f) = &mut self.fade {
            s *= f.gains.1;
            match f.out.as_mut().map(Loaded::sample) {
                Some(Some(o)) => s += o * f.gains.0,
                // It ended a little before its announced length.
                Some(None) => f.out = None,
                None => {}
            }
        }
        self.samples += 1;
        if self.samples % self.channels.get() as u64 == 0 {
            self.shared.frames.fetch_add(1, Ordering::Relaxed);
        }
        Some(s * f32::from_bits(self.shared.gain.load(Ordering::Relaxed)))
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
        let shared = Arc::new(Shared::new(tx));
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
                        sink.mixer().add(Output::new(shared, channels, rate));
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

    #[cfg(test)]
    pub fn overlap(&self) -> u64 {
        self.shared.overlap_ms.load(Ordering::Relaxed)
    }

    /// As if the output had reported it.
    #[cfg(test)]
    pub fn push_event(&self, e: Event) {
        self.shared.send(e);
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
    pub fn load(&self, t: Track, pos_ms: u64) {
        self.shared.wanted_current.store(t.token, Ordering::SeqCst);
        // Whatever was preloaded belonged to the old current track.
        self.shared.wanted_next.store(0, Ordering::SeqCst);
        *self.shared.next.lock().unwrap() = None;
        self.spawn_open(t, pos_ms, false);
    }

    /// How long the next track overlaps the end of the current one (0: gapless).
    pub fn set_overlap(&self, ms: u64) {
        self.shared.overlap_ms.store(ms, Ordering::Relaxed);
    }

    /// Prepares a track to follow the current track without a gap (None: nothing follows).
    pub fn preload(&self, next: Option<Track>) {
        match next {
            None => {
                self.shared.wanted_next.store(0, Ordering::SeqCst);
                *self.shared.next.lock().unwrap() = None;
            }
            Some(t) => {
                self.shared.wanted_next.store(t.token, Ordering::SeqCst);
                *self.shared.next.lock().unwrap() = None;
                self.spawn_open(t, 0, true);
            }
        }
    }

    /// Stops output of the current track (nothing plays until the next load).
    pub fn unload(&self) {
        self.shared.wanted_current.store(0, Ordering::SeqCst);
        self.shared.wanted_next.store(0, Ordering::SeqCst);
        *self.shared.next.lock().unwrap() = None;
        *self.shared.pending_current.lock().unwrap() = Some(Loaded { token: 0, src: Box::new(rodio::source::Empty::new()), base_ms: 0, dur_ms: 0, gain: TrackGain::default() });
        self.shared.swap.store(true, Ordering::Release);
    }

    fn spawn_open(&self, t: Track, pos_ms: u64, as_next: bool) {
        let Track { token, path, dur_ms, gain } = t;
        let shared = self.shared.clone();
        let format = self.format.clone();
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
                    let l = Loaded { token, src, base_ms: pos_ms, dur_ms, gain };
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

    const RATE: u32 = 1000;

    fn unit() -> TrackGain {
        Arc::new(AtomicU32::new(1.0f32.to_bits()))
    }

    /// A stereo output without a device; 1000 frames a second, so a frame is a millisecond.
    fn output() -> (Output, Arc<Shared>, Receiver<Event>) {
        let (tx, rx) = channel();
        let sh = Arc::new(Shared::new(tx));
        sh.playing.store(true, Ordering::Relaxed);
        (Output::new(sh.clone(), ChannelCount::new(2).unwrap(), SampleRate::new(RATE).unwrap()), sh, rx)
    }

    /// `ms` of a constant level (left: `v`, right: `-v`), said to last `dur_ms`.
    fn tone(token: u64, v: f32, ms: usize, dur_ms: u64, gain: f32) -> Loaded {
        let data: Vec<f32> = (0..ms * 2).map(|i| if i % 2 == 0 { v } else { -v }).collect();
        let src = rodio::buffer::SamplesBuffer::new(ChannelCount::new(2).unwrap(), SampleRate::new(RATE).unwrap(), data);
        Loaded { token, src: Box::new(src), base_ms: 0, dur_ms, gain: Arc::new(AtomicU32::new(gain.to_bits())) }
    }

    fn play(sh: &Shared, l: Loaded) {
        *sh.pending_current.lock().unwrap() = Some(l);
        sh.swap.store(true, Ordering::Release);
    }

    /// The next `n` frames, left channel (the right one must mirror it).
    fn frames(o: &mut Output, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let (l, r) = (o.next().unwrap(), o.next().unwrap());
                assert_eq!(l, -r, "channels swapped at frame {i}");
                l
            })
            .collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn no_overlap_is_gapless() {
        let (mut o, sh, rx) = output();
        play(&sh, tone(1, 0.5, 1000, 1000, 1.0));
        *sh.next.lock().unwrap() = Some(tone(2, 0.25, 1000, 1000, 1.0));
        let s = frames(&mut o, 2100);
        assert!(s[..1000].iter().all(|x| *x == 0.5) && s[1000..2000].iter().all(|x| *x == 0.25), "no gap, no overlap");
        assert!(s[2000..].iter().all(|x| *x == 0.0));
        let ev: Vec<_> = rx.try_iter().collect();
        assert!(matches!(ev[..], [Event::Started, Event::Advanced { ended: 1, started: 2 }, Event::Ended(2)]), "{ev:?}");
    }

    #[test]
    fn a_crossfade_keeps_each_tracks_own_gain() {
        let (mut o, sh, rx) = output();
        sh.overlap_ms.store(400, Ordering::Relaxed);
        sh.gain.store(0.5f32.to_bits(), Ordering::Relaxed); // the volume, on both
        play(&sh, tone(1, 0.8, 1000, 1000, 0.5));
        *sh.next.lock().unwrap() = Some(tone(2, 0.6, 1000, 1000, 0.25));
        let s = frames(&mut o, 600);
        assert!(s.iter().all(|x| near(*x, 0.8 * 0.5 * 0.5)));
        assert_eq!(1, sh.current_token.load(Ordering::Relaxed));
        let s = frames(&mut o, 400);
        for (i, x) in s.iter().enumerate() {
            let (go, gi) = mediadrop_core::crossfade::gains(i as u64, 400);
            assert!(near(*x, 0.5 * (0.8 * 0.5 * go + 0.6 * 0.25 * gi)), "frame {i}: {x}");
        }
        assert!(matches!(rx.try_iter().last(), Some(Event::Advanced { ended: 1, started: 2 })));
        assert_eq!(400, sh.frames.load(Ordering::Relaxed), "the position is the new track's");
        // Then the new one alone, for the rest of its length: 1600 ms in all, not 2000.
        assert!(frames(&mut o, 600).iter().all(|x| near(*x, 0.5 * 0.6 * 0.25)));
        assert_eq!(0.0, frames(&mut o, 1)[0]);
        assert!(matches!(rx.try_iter().last(), Some(Event::Ended(2))));
    }

    #[test]
    fn pause_freezes_a_crossfade_and_a_seek_or_skip_ends_it() {
        let (mut o, sh, _rx) = output();
        sh.overlap_ms.store(400, Ordering::Relaxed);
        play(&sh, tone(1, 0.8, 1000, 1000, 1.0));
        *sh.next.lock().unwrap() = Some(tone(2, 0.6, 1000, 1000, 1.0));
        frames(&mut o, 700);
        sh.playing.store(false, Ordering::Relaxed);
        assert!(frames(&mut o, 500).iter().all(|x| *x == 0.0), "silent while paused");
        sh.playing.store(true, Ordering::Relaxed);
        let (go, gi) = mediadrop_core::crossfade::gains(100, 400);
        assert!(near(frames(&mut o, 1)[0], 0.8 * go + 0.6 * gi), "goes on where it was");
        play(&sh, tone(3, 0.3, 1000, 1000, 1.0));
        assert!(frames(&mut o, 300).iter().all(|x| near(*x, 0.3)), "nothing left of the two others");
    }

    #[test]
    fn a_late_next_track_or_a_wrong_length_still_plays_on() {
        // The next track is ready only 100 ms before the end: a shorter fade.
        let (mut o, sh, _rx) = output();
        sh.overlap_ms.store(400, Ordering::Relaxed);
        play(&sh, tone(1, 0.8, 1000, 1000, 1.0));
        frames(&mut o, 900);
        *sh.next.lock().unwrap() = Some(tone(2, 0.6, 1000, 1000, 1.0));
        let s = frames(&mut o, 101);
        assert!(near(s[0], 0.8) && near(s[100], 0.6), "{} {}", s[0], s[100]);
        // The file is 200 ms shorter than announced: the new track keeps rising alone.
        let (mut o, sh, rx) = output();
        sh.overlap_ms.store(400, Ordering::Relaxed);
        play(&sh, tone(1, 0.8, 800, 1000, 1.0));
        *sh.next.lock().unwrap() = Some(tone(2, 0.6, 1000, 1000, 1.0));
        frames(&mut o, 850);
        let (_, gi) = mediadrop_core::crossfade::gains(250, 400);
        assert!(near(frames(&mut o, 1)[0], 0.6 * gi));
        assert_eq!(2, rx.try_iter().count(), "started, advanced: nothing twice");
    }

    #[test]
    fn nothing_after_it_no_fade() {
        let (mut o, sh, rx) = output();
        sh.overlap_ms.store(400, Ordering::Relaxed);
        play(&sh, tone(1, 0.8, 1000, 1000, 1.0));
        assert!(frames(&mut o, 1000).iter().all(|x| near(*x, 0.8)), "full level to the end");
        frames(&mut o, 1);
        assert!(matches!(rx.try_iter().last(), Some(Event::Ended(1))));
    }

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
        let open = |token, t: &mediadrop_core::model::Track| Track { token, path: t.path.clone(), dur_ms: t.duration_ms as u64, gain: unit() };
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
        engine.load(open(1, a), 0);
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
        engine.load(open(1, a), a.duration_ms as u64 - 1500);
        wait(&|e| matches!(e, Event::Started));
        assert!(engine.position_ms() >= a.duration_ms as u64 - 1600, "seek: {}", engine.position_ms());
        engine.preload(Some(open(2, b)));
        wait(&|e| matches!(e, Event::Advanced { .. }));
        assert_eq!(engine.current_token(), 2);
        assert!(engine.position_ms() < 1000, "next starts at 0: {}", engine.position_ms());
    }
}
