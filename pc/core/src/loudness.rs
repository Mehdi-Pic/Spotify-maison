//! Loudness of each song (LUFS, per song key), measured once and kept in `loudness.json`, so
//! every song can play at the same level: louder songs are turned down to [`TARGET_LUFS`]
//! (port of `data/Loudness.kt`; the decoding is the app's).

use std::collections::HashMap;
use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// Same level as Spotify's "Normal" setting.
pub const TARGET_LUFS: f32 = -14.0;
/// Three parts of this length are measured in songs of a minute or more.
pub const SEGMENT_MS: u64 = 15_000;

/// Where to measure a song of `duration_ms`: (start, length) in ms; a short song whole.
pub fn segments(duration_ms: u64) -> Vec<(u64, u64)> {
    if duration_ms < 4 * SEGMENT_MS {
        vec![(0, u64::MAX)]
    } else {
        [0.2, 0.5, 0.75].iter().map(|f| ((duration_ms as f64 * f) as u64, SEGMENT_MS)).collect()
    }
}

/// The volume (0..1) that brings a song measured at `lufs` to the target (never louder).
pub fn volume_for(lufs: f32) -> f32 {
    if lufs.is_nan() {
        return 1.0;
    }
    let db = (TARGET_LUFS - lufs).clamp(-18.0, 0.0);
    10f32.powf(db / 20.0)
}

/// K-weighted mean square in 100 ms steps, gated as ITU-R BS.1770 says.
pub struct Meter {
    rate: u32,
    channels: usize,
    f1: [f64; 5],
    f2: [f64; 5],
    state: Vec<[f64; 4]>,
    sum: f64,
    count: usize,
    step_len: usize,
    /// Mean square (summed over channels) of each 100 ms step of the current segment.
    steps: Vec<f64>,
    blocks: Vec<f64>,
}

impl Default for Meter {
    fn default() -> Self {
        Meter { rate: 0, channels: 0, f1: [0.0; 5], f2: [0.0; 5], state: Vec::new(), sum: 0.0, count: 0, step_len: 0, steps: Vec::new(), blocks: Vec::new() }
    }
}

impl Meter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn new_segment(&mut self) {
        self.close_segment();
        for s in &mut self.state {
            *s = [0.0; 4];
        }
        self.sum = 0.0;
        self.count = 0;
    }

    fn close_segment(&mut self) {
        // 400 ms blocks overlapping by 75 %.
        let s = &self.steps;
        for i in 0..s.len().saturating_sub(3) {
            self.blocks.push((s[i] + s[i + 1] + s[i + 2] + s[i + 3]) / 4.0);
        }
        self.steps.clear();
    }

    fn setup(&mut self, rate: u32, channels: usize) {
        self.rate = rate;
        self.channels = channels;
        self.step_len = (rate / 10) as usize;
        self.state = vec![[0.0; 4]; channels];
        let r = rate as f64;
        let mut k = (PI * 1681.974450955533 / r).tan();
        let vh = 10f64.powf(3.999843853973347 / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let mut q = 0.7071752369554196;
        let mut a0 = 1.0 + k / q + k * k;
        self.f1 = [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
            2.0 * (k * k - 1.0) / a0,
            (1.0 - k / q + k * k) / a0,
        ];
        k = (PI * 38.13547087602444 / r).tan();
        q = 0.5003270373238773;
        a0 = 1.0 + k / q + k * k;
        self.f2 = [1.0, -2.0, 1.0, 2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0];
    }

    /// Interleaved samples in -1..1.
    pub fn feed(&mut self, samples: &[f32], channels: usize, rate: u32) {
        if channels == 0 || rate == 0 {
            return;
        }
        if rate != self.rate || channels != self.channels {
            self.setup(rate, channels);
        }
        let (f1, f2) = (self.f1, self.f2);
        for frame in samples.chunks_exact(channels) {
            let mut frame_sum = 0.0;
            for (c, &x) in frame.iter().enumerate() {
                let x = x as f64;
                let s = &mut self.state[c];
                // Direct form II transposed, two stages.
                let y1 = f1[0] * x + s[0];
                s[0] = f1[1] * x - f1[3] * y1 + s[1];
                s[1] = f1[2] * x - f1[4] * y1;
                let y2 = f2[0] * y1 + s[2];
                s[2] = f2[1] * y1 - f2[3] * y2 + s[3];
                s[3] = f2[2] * y1 - f2[4] * y2;
                frame_sum += y2 * y2;
            }
            self.sum += frame_sum;
            self.count += 1;
            if self.count == self.step_len {
                self.steps.push(self.sum / self.step_len as f64);
                self.sum = 0.0;
                self.count = 0;
            }
        }
    }

    /// Integrated loudness in LUFS (NaN for silence or too little sound).
    pub fn loudness(&mut self) -> f32 {
        self.close_segment();
        let lufs = |ms: f64| -0.691 + 10.0 * ms.log10();
        let abs: Vec<f64> = self.blocks.iter().copied().filter(|&b| b > 0.0 && lufs(b) > -70.0).collect();
        if abs.is_empty() {
            return f32::NAN;
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let rel_gate = lufs(mean(&abs)) - 10.0;
        let rel: Vec<f64> = abs.iter().copied().filter(|&b| lufs(b) > rel_gate).collect();
        lufs(mean(if rel.is_empty() { &abs } else { &rel })) as f32
    }
}

/// Measured songs: key -> LUFS (NaN: could not be measured), saved as `loudness.json` with the
/// numbers as strings, "nan" for NaN (the Android format).
pub struct LoudnessStore {
    file: Option<PathBuf>,
    pub values: HashMap<String, f32>,
    dirty: usize,
}

impl LoudnessStore {
    pub fn load(dir: &Path) -> Self {
        let file = dir.join("loudness.json");
        let values = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Map<String, Value>>(&t).ok())
            .map(|m| {
                m.into_iter()
                    .map(|(k, v)| {
                        let f = match &v {
                            Value::String(s) => s.parse().unwrap_or(f32::NAN),
                            Value::Number(n) => n.as_f64().unwrap_or(f64::NAN) as f32,
                            _ => f32::NAN,
                        };
                        (k, f)
                    })
                    .collect()
            })
            .unwrap_or_default();
        LoudnessStore { file: Some(file), values, dirty: 0 }
    }

    pub fn in_memory() -> Self {
        LoudnessStore { file: None, values: HashMap::new(), dirty: 0 }
    }

    /// Volume for the song `key`; None when not measured yet.
    pub fn volume(&self, key: &str) -> Option<f32> {
        self.values.get(key).map(|&l| volume_for(l))
    }

    /// Adds a measure; saved every 10 (and by [`Self::flush`]).
    pub fn insert(&mut self, key: &str, lufs: f32) {
        self.values.insert(key.to_string(), lufs);
        self.dirty += 1;
        if self.dirty >= 10 {
            self.flush();
        }
    }

    /// Writes the measures taken since the last write (nothing to do: no write).
    pub fn flush(&mut self) {
        if self.dirty == 0 {
            return;
        }
        self.dirty = 0;
        let Some(f) = &self.file else { return };
        // The data folder may have been removed (a test's, after its app ended): never create it
        // again just for this file.
        let m: Map<String, Value> =
            self.values.iter().map(|(k, v)| (k.clone(), Value::String(if v.is_nan() { "nan".into() } else { v.to_string() }))).collect();
        let _ = crate::storage::write_atomic_existing(f, Value::Object(m).to_string().as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(amp: f32, hz: f32, rate: u32, secs: f32, channels: usize) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        let mut v = Vec::with_capacity(n * channels);
        for i in 0..n {
            let x = amp * (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin();
            for _ in 0..channels {
                v.push(x);
            }
        }
        v
    }

    #[test]
    fn a_full_scale_997_hz_sine_reads_minus_3_lufs() {
        // The BS.1770 reference: 0 dBFS, 997 Hz, one channel -> -3.01 LUFS.
        let mut m = Meter::new();
        m.feed(&sine(1.0, 997.0, 48_000, 5.0, 1), 1, 48_000);
        assert!((m.loudness() + 3.01).abs() < 0.1);
        // Stereo adds both channels (+3 dB); -20 dB of amplitude takes 20 off.
        let mut m = Meter::new();
        m.feed(&sine(0.1, 997.0, 44_100, 5.0, 2), 2, 44_100);
        assert!((m.loudness() - (-3.01 + 3.01 - 20.0)).abs() < 0.15);
    }

    #[test]
    fn silence_cannot_be_measured_and_quiet_parts_are_gated() {
        let mut m = Meter::new();
        m.feed(&vec![0.0; 48_000 * 4], 1, 48_000);
        assert!(m.loudness().is_nan());
        // A loud segment and a near-silent one: the gate keeps the loud one.
        let mut m = Meter::new();
        m.feed(&sine(0.5, 997.0, 48_000, 3.0, 1), 1, 48_000);
        m.new_segment();
        m.feed(&sine(0.0005, 997.0, 48_000, 3.0, 1), 1, 48_000);
        assert!((m.loudness() - (-3.01 - 6.02)).abs() < 0.2);
    }

    #[test]
    fn volume_turns_loud_songs_down_only() {
        assert_eq!(1.0, volume_for(-20.0));
        assert!((volume_for(-8.0) - 0.501).abs() < 0.01, "6 dB down");
        assert!((volume_for(10.0) - 0.126).abs() < 0.01, "at most 18 dB down");
        assert_eq!(1.0, volume_for(f32::NAN));
        assert_eq!(vec![(0, u64::MAX)], segments(40_000));
        assert_eq!(vec![(40_000, SEGMENT_MS), (100_000, SEGMENT_MS), (150_000, SEGMENT_MS)], segments(200_000));
    }

    #[test]
    fn store_round_trips_in_the_android_format() {
        let dir = std::env::temp_dir().join(format!("mediadrop-loud-{}", crate::storage::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = LoudnessStore::load(&dir);
        s.insert("a", -9.5);
        s.insert("b", f32::NAN);
        s.flush();
        let text = std::fs::read_to_string(dir.join("loudness.json")).unwrap();
        assert!(text.contains("\"a\":\"-9.5\"") && text.contains("\"b\":\"nan\""), "{text}");
        let s = LoudnessStore::load(&dir);
        assert_eq!(Some(-9.5), s.values.get("a").copied());
        assert!(s.values["b"].is_nan());
        assert!(s.volume("zz").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
