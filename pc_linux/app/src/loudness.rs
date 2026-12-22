//! Measures songs' loudness on a worker thread: the song about to play first, then the whole
//! library in the background (port of `Loudness.measureNow` / `measureLibrary`).

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mediadrop_core::loudness::{segments, LoudnessStore, Meter};
use mediadrop_core::model::Track;
use rodio::{Decoder, Source};

enum Req {
    Now(Track),
    Library(Vec<Track>),
    Stop,
}

pub struct Loudness {
    pub store: Arc<Mutex<LoudnessStore>>,
    tx: Sender<Req>,
}

impl Loudness {
    pub fn start(dir: &Path, ffmpeg: Option<PathBuf>, cache: PathBuf, waker: impl Fn() + Send + 'static) -> Self {
        let store = Arc::new(Mutex::new(LoudnessStore::load(dir)));
        let (tx, rx) = channel::<Req>();
        {
            let store = store.clone();
            std::thread::Builder::new()
                .name("loudness".into())
                .spawn(move || {
                    let mut now: VecDeque<Track> = VecDeque::new();
                    let mut later: VecDeque<Track> = VecDeque::new();
                    loop {
                        let wait = if now.is_empty() && later.is_empty() { Duration::from_secs(3600) } else { Duration::ZERO };
                        match rx.recv_timeout(wait) {
                            Ok(Req::Now(t)) => now.push_back(t),
                            Ok(Req::Library(list)) => later = list.into(),
                            Ok(Req::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                            Err(RecvTimeoutError::Timeout) => {}
                        }
                        let (t, background) = match now.pop_front() {
                            Some(t) => (t, false),
                            None => match later.pop_front() {
                                Some(t) => (t, true),
                                None => {
                                    store.lock().unwrap().flush();
                                    continue;
                                }
                            },
                        };
                        if store.lock().unwrap().values.contains_key(&t.key) {
                            continue;
                        }
                        let lufs = measure(&t.path, t.duration_ms.max(0) as u64, ffmpeg.as_deref(), &cache);
                        let mut s = store.lock().unwrap();
                        s.insert(&t.key, lufs);
                        if !background {
                            s.flush();
                        }
                        drop(s);
                        waker();
                        if background {
                            // Leave room for the player.
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                    store.lock().unwrap().flush();
                })
                .expect("loudness thread");
        }
        Loudness { store, tx }
    }

    /// Volume for `t`, or None when not measured yet.
    pub fn volume(&self, t: &Track) -> Option<f32> {
        self.store.lock().unwrap().volume(&t.key)
    }

    pub fn measure_now(&self, t: &Track) {
        let _ = self.tx.send(Req::Now(t.clone()));
    }

    /// Measures every song not measured yet.
    pub fn measure_library<'a>(&self, tracks: impl Iterator<Item = &'a Track>) {
        let s = self.store.lock().unwrap();
        let mut todo: Vec<Track> = tracks.filter(|t| !s.values.contains_key(&t.key)).cloned().collect();
        drop(s);
        todo.sort_by(|a, b| a.path.cmp(&b.path));
        let _ = self.tx.send(Req::Library(todo));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Req::Stop);
    }
}

/// LUFS of the file (NaN when it can't be read).
pub fn measure(path: &str, duration_ms: u64, ffmpeg: Option<&Path>, cache: &Path) -> f32 {
    let Ok(real) = crate::audio::readable(path, cache, ffmpeg) else { return f32::NAN };
    let mut meter = Meter::new();
    for (start, len) in segments(duration_ms) {
        let Ok(file) = File::open(&real) else { return f32::NAN };
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let hint = real.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let Ok(mut dec) = Decoder::builder().with_data(BufReader::new(file)).with_byte_len(size).with_seekable(true).with_hint(&hint).build()
        else {
            return f32::NAN;
        };
        if start > 0 && dec.try_seek(Duration::from_millis(start)).is_err() {
            continue;
        }
        let channels = dec.channels().get() as usize;
        let rate = dec.sample_rate().get();
        let wanted = if len == u64::MAX { usize::MAX } else { (len as usize * rate as usize / 1000) * channels };
        meter.new_segment();
        let mut buf = Vec::with_capacity(8192);
        let mut taken = 0usize;
        for s in dec.by_ref() {
            buf.push(s);
            if buf.len() == 8192 {
                meter.feed(&buf, channels, rate);
                taken += buf.len();
                buf.clear();
                if taken >= wanted {
                    break;
                }
            }
        }
        meter.feed(&buf, channels, rate);
    }
    meter.loudness()
}

#[cfg(test)]
mod tests {
    /// The meter against ffmpeg's EBU R128 filter on a generated 30 s signal (needs ffmpeg on
    /// PATH): `cargo test -p mediadrop-music -- --ignored loudness_matches_ffmpeg`.
    #[test]
    #[ignore]
    fn loudness_matches_ffmpeg() {
        let ffmpeg = crate::tools::find("ffmpeg", "").expect("ffmpeg on PATH");
        let dir = std::env::temp_dir().join(format!("mediadrop-lufs-{}", mediadrop_core::storage::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, src) in [
            ("pink.wav", "anoisesrc=color=pink:amplitude=0.25:duration=30:sample_rate=44100"),
            ("tone.mp3", "sine=frequency=220:duration=30:sample_rate=44100,volume=0.4"),
        ] {
            let f = dir.join(name);
            let ok = std::process::Command::new(&ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", src, "-ac", "2"]).arg(&f).status().unwrap();
            assert!(ok.success());
            let ours = super::measure(f.to_str().unwrap(), 30_000, None, &dir);
            let out = std::process::Command::new(&ffmpeg).args(["-hide_banner", "-nostats", "-i"]).arg(&f).args(["-af", "ebur128", "-f", "null", "-"]).output().unwrap();
            let log = String::from_utf8_lossy(&out.stderr);
            let theirs: f32 = log.lines().rev().find_map(|l| l.trim().strip_prefix("I:")).and_then(|v| v.trim().trim_end_matches("LUFS").trim().parse().ok()).expect("ffmpeg's integrated loudness");
            println!("{name}: ours {ours:.2} LUFS, ffmpeg {theirs:.2} LUFS");
            assert!((ours - theirs).abs() < 0.5, "{name}: ours {ours}, ffmpeg {theirs}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
