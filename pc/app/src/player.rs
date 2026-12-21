//! The player: the queue (core), the audio output, and play counting
//! (port of `playback/PlaybackService.kt`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use mediadrop_core::model::Library;
use mediadrop_core::queue::{Effect, Queue};
use mediadrop_core::stats::needed_ms;
use mediadrop_core::storage::{instant, now_ms, write_atomic};

use crate::audio::{self, Engine, Event, TrackGain};

#[derive(Debug, Clone)]
struct Slot {
    token: u64,
    item: u64,
    path: String,
    /// This track's normalization gain (shared with the output).
    gain: TrackGain,
}

/// Listening to hand to the stats (song key, ms heard, counts as a play, session).
#[derive(Debug, Clone)]
pub struct Record {
    pub key: String,
    pub ms: i64,
    pub counted: bool,
    pub session: i64,
}

pub struct Player {
    pub engine: Engine,
    pub queue: Queue,
    /// Play when ready (the play/pause state the user sees).
    pub playing: bool,
    tokens: u64,
    loaded: Option<Slot>,
    preloaded: Option<Slot>,
    /// Position asked for by the last load (until the output reports it started).
    load_pos: u64,
    pub volume: f32,
    /// Normalization gain of the current track (1 = unchanged).
    pub norm_gain: f32,
    /// Seconds two songs overlap (the setting; 0: gapless).
    pub crossfade_secs: u8,
    /// Pairs of song keys that follow each other on an album: played in that order they never
    /// overlap.
    pub album_follows: HashSet<(String, String)>,
    /// Sleep-timer fade (1 = no fade).
    pub fade: f32,
    pub lib: Arc<Library>,
    pub error: Option<String>,
    queue_file: PathBuf,
    // Play counting: time heard of the current item.
    item_path: Option<String>,
    item_heard: i64,
    item_counted: bool,
    item_session: i64,
    pending_ms: i64,
    playing_since: Option<Instant>,
    last_commit: Instant,
    pub records: Vec<Record>,
    /// Sleep timer (port of `SleepTimer.kt`).
    pub sleep: Option<Sleep>,
    /// When the sleep timer's fade-out started.
    fading: Option<Instant>,
    /// The "end of song" sleep timer paused the player at the end of the current song: it stays
    /// the current one until play is pressed (ExoPlayer's `pauseAtEndOfMediaItems`).
    pub paused_at_end: bool,
}

/// Stops the music later: at a time (ms since the epoch), or when the current song ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sleep {
    At(i64),
    EndOfSong,
}

impl Sleep {
    /// "12 min", "1 h 5 min", "End of song" (as the phone shows it).
    pub fn label(&self, now: i64) -> String {
        match *self {
            Sleep::EndOfSong => "End of song".into(),
            Sleep::At(end) => {
                let left = ((end - now) / 60_000).max(0) + 1;
                if left >= 60 { format!("{} h {} min", left / 60, left % 60) } else { format!("{left} min") }
            }
        }
    }
}

impl Player {
    pub fn new(engine: Engine, data_dir: &std::path::Path, volume: f32) -> Self {
        let p = Player {
            engine,
            queue: Queue::new(),
            playing: false,
            tokens: 0,
            loaded: None,
            preloaded: None,
            load_pos: 0,
            volume,
            norm_gain: 1.0,
            crossfade_secs: 0,
            album_follows: HashSet::new(),
            fade: 1.0,
            lib: Arc::new(Library::empty()),
            error: None,
            queue_file: data_dir.join("queue.json"),
            item_path: None,
            item_heard: 0,
            item_counted: false,
            item_session: now_ms(),
            pending_ms: 0,
            playing_since: None,
            last_commit: instant(),
            records: Vec::new(),
            sleep: None,
            fading: None,
            paused_at_end: false,
        };
        p.apply_gain();
        p
    }

    fn token(&mut self) -> u64 {
        self.tokens += 1;
        self.tokens
    }

    pub fn apply_gain(&self) {
        let v = self.volume.clamp(0.0, 1.0);
        // Perceived loudness: a squared curve feels even across the slider.
        self.engine.set_gain(v * v * self.fade);
    }

    /// Normalization gains of the current and the next track (None: not known yet).
    pub fn set_norms(&mut self, current: Option<f32>, next: Option<f32>) {
        if let Some(v) = current {
            self.norm_gain = v;
        }
        for (slot, v) in [(&self.loaded, current), (&self.preloaded, next)] {
            if let (Some(s), Some(v)) = (slot, v) {
                s.gain.store(v.to_bits(), std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    pub fn set_crossfade(&mut self, secs: u8) {
        self.crossfade_secs = secs;
        self.update_preload();
    }

    /// A track about to be opened, and its slot.
    fn slot(&mut self, item: u64, path: &str, gain: TrackGain) -> (Slot, audio::Track) {
        let token = self.token();
        let dur_ms = self.lib.tracks.get(path).map_or(0, |t| t.duration_ms.max(0) as u64);
        (Slot { token, item, path: path.to_string(), gain: gain.clone() }, audio::Track { token, path: path.to_string(), dur_ms, gain })
    }

    /// A gain of its own for a new track: the present level until its loudness is known.
    fn new_gain(&self) -> TrackGain {
        TrackGain::new(self.norm_gain.to_bits().into())
    }

    /// How long the item at `next` overlaps the end of the current one.
    fn overlap_to(&self, next: usize) -> u64 {
        let item = &self.queue.items()[next];
        let same = self.queue.current().map(|c| c.id) == Some(item.id);
        let (Some(a), Some(b)) = (self.current_track(), self.lib.tracks.get(&item.path)) else { return 0 };
        let follows = self.album_follows.contains(&(a.key.clone(), b.key.clone()));
        mediadrop_core::crossfade::overlap_ms(self.crossfade_secs, a.duration_ms, b.duration_ms, follows, same)
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        self.apply_gain();
    }

    pub fn current_path(&self) -> Option<&str> {
        self.queue.current_path()
    }

    pub fn current_track(&self) -> Option<&mediadrop_core::model::Track> {
        self.current_path().and_then(|p| self.lib.tracks.get(p))
    }

    pub fn position_ms(&self) -> u64 {
        match &self.loaded {
            Some(l) if self.engine.current_token() == l.token => self.engine.position_ms(),
            Some(_) => self.load_pos,
            None if self.queue.ended || self.paused_at_end => self.duration_ms(),
            None => self.load_pos,
        }
    }

    pub fn duration_ms(&self) -> u64 {
        self.current_track().map(|t| t.duration_ms.max(0) as u64).unwrap_or(0)
    }

    // ---- Loading ---------------------------------------------------------------------------

    fn load_current(&mut self, pos: u64) {
        self.paused_at_end = false;
        let Some(item) = self.queue.current().cloned() else {
            self.stop_output();
            return;
        };
        let same_item = self.loaded.as_ref().is_some_and(|l| l.item == item.id);
        // The same song again (a seek), or the one that was ready: its gain is known.
        let known = [&self.loaded, &self.preloaded].into_iter().flatten().find(|s| s.item == item.id && s.path == item.path).map(|s| s.gain.clone());
        let gain = known.unwrap_or_else(|| self.new_gain());
        let (slot, track) = self.slot(item.id, &item.path, gain);
        self.engine.load(track, pos);
        self.loaded = Some(slot);
        self.preloaded = None;
        self.load_pos = pos;
        if !same_item || pos == 0 {
            self.on_transition();
        }
        self.engine.set_playing(self.playing);
        self.update_preload();
    }

    fn stop_output(&mut self) {
        self.commit();
        self.engine.unload();
        self.loaded = None;
        self.preloaded = None;
        self.set_playing(false);
    }

    /// Keeps the gapless "next" in step with the queue.
    pub fn update_preload(&mut self) {
        if self.loaded.is_none() {
            return;
        }
        let next = if self.sleep == Some(Sleep::EndOfSong) {
            // The song plays to its end, then the player pauses: nothing follows it.
            None
        } else {
            self.queue.auto_next_index()
        };
        self.engine.set_overlap(next.map_or(0, |i| self.overlap_to(i)));
        let next = next.map(|i| self.queue.items()[i].clone());
        match next {
            None => {
                if self.preloaded.take().is_some() {
                    self.engine.preload(None);
                }
            }
            Some(item) => {
                if self.preloaded.as_ref().is_some_and(|p| p.item == item.id && p.path == item.path) {
                    return;
                }
                let (slot, track) = self.slot(item.id, &item.path, self.new_gain());
                self.engine.preload(Some(track));
                self.preloaded = Some(slot);
            }
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::None => self.update_preload(),
            Effect::PlayCurrent | Effect::Restart => self.load_current(0),
            Effect::Stop => self.stop_output(),
        }
        self.save_queue();
    }

    // ---- Commands --------------------------------------------------------------------------

    /// Replaces the queue. `order` is the shuffle order (start first), used when shuffle is on.
    pub fn play_paths(&mut self, paths: &[String], start: usize, from: &str, order: Option<Vec<usize>>, hidden: &HashSet<String>) {
        if paths.is_empty() {
            return;
        }
        self.queue.set(paths, start, from, order, hidden);
        self.playing = true;
        self.loaded = None;
        self.load_current(0);
        self.set_playing(true);
        self.save_queue();
    }

    pub fn set_playing(&mut self, on: bool) {
        self.commit();
        self.playing = on;
        self.playing_since = if on && self.loaded.is_some() { Some(instant()) } else { None };
        self.engine.set_playing(on);
    }

    pub fn toggle_play(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.loaded.is_none() && self.paused_at_end {
            // Paused by "end of song": now go on to what follows.
            self.paused_at_end = false;
            let e = self.queue.on_item_ended();
            if e == Effect::Stop {
                self.stop_output();
                self.save_queue();
                return;
            }
            self.playing = true;
            self.apply(if e == Effect::None { Effect::PlayCurrent } else { e });
            self.set_playing(true);
            return;
        }
        if self.loaded.is_none() {
            // Ended or just restored: (re)start the current item.
            let pos = if self.queue.ended { 0 } else { self.load_pos };
            self.queue.ended = false;
            self.playing = true;
            self.load_current(pos);
            self.set_playing(true);
            return;
        }
        let on = !self.playing;
        self.set_playing(on);
        self.save_queue();
    }

    pub fn next(&mut self) {
        let e = self.queue.skip_next();
        self.apply(e);
    }

    pub fn previous(&mut self) {
        let pos = self.position_ms() as i64;
        let e = self.queue.skip_previous(pos);
        self.apply(e);
    }

    pub fn seek(&mut self, ms: u64) {
        if self.queue.is_empty() {
            return;
        }
        self.queue.ended = false;
        self.commit();
        self.load_current(ms);
        self.set_playing(self.playing);
    }

    pub fn jump_to(&mut self, idx: usize) {
        let e = self.queue.jump_to(idx);
        self.playing = true;
        self.apply(e);
        self.set_playing(true);
    }

    pub fn set_shuffle(&mut self, on: bool, order: Option<Vec<usize>>) {
        self.queue.set_shuffle(on, order);
        self.update_preload();
        self.save_queue();
    }

    pub fn cycle_repeat(&mut self) {
        self.queue.repeat = self.queue.repeat.cycle();
        self.update_preload();
        self.save_queue();
    }

    pub fn enqueue(&mut self, path: &str, next: bool) {
        let e = self.queue.enqueue(path, next);
        if e == Effect::PlayCurrent {
            self.playing = true;
            self.loaded = None;
            self.load_current(0);
            self.set_playing(true);
            self.save_queue();
        } else {
            self.apply(e);
        }
    }

    pub fn move_upcoming(&mut self, from: usize, to: usize) {
        if self.queue.move_upcoming(from, to) {
            self.apply(Effect::None);
        }
    }

    pub fn remove_upcoming(&mut self, pos: usize) {
        if self.queue.remove_upcoming(pos) {
            self.apply(Effect::None);
        }
    }

    pub fn clear_upcoming(&mut self) {
        self.queue.clear_upcoming();
        self.apply(Effect::None);
    }

    /// A deleted file leaves the queue (skipping ahead if it is playing).
    pub fn remove_path(&mut self, path: &str) {
        let was = self.queue.current().map(|i| i.id);
        let e = self.queue.remove_path(path);
        if e == Effect::None && self.queue.current().map(|i| i.id) != was {
            self.apply(Effect::PlayCurrent);
        } else {
            self.apply(e);
        }
    }

    pub fn on_hidden_changed(&mut self, before: &HashSet<String>, hidden: &HashSet<String>) {
        self.queue.on_hidden_changed(before, hidden);
        self.apply(Effect::None);
    }

    // ---- Output events, play counting --------------------------------------------------------

    /// Handles what the output reported. Call often (each frame).
    pub fn poll(&mut self) {
        while let Ok(ev) = self.engine.events.try_recv() {
            match ev {
                Event::Started => {}
                Event::Advanced { ended, started } => {
                    if self.loaded.as_ref().map(|l| l.token) != Some(ended) {
                        continue;
                    }
                    let pre = self.preloaded.take();
                    let e = self.queue.on_item_ended();
                    let cur = self.queue.current().map(|i| i.id);
                    match (e, pre) {
                        (Effect::PlayCurrent | Effect::Restart, Some(p)) if p.token == started && Some(p.item) == cur => {
                            self.norm_gain = f32::from_bits(p.gain.load(std::sync::atomic::Ordering::Relaxed));
                            self.loaded = Some(p);
                            self.load_pos = 0;
                            self.on_transition();
                            self.update_preload();
                            self.save_queue();
                        }
                        (e, _) => self.apply(if e == Effect::None { Effect::PlayCurrent } else { e }),
                    }
                }
                Event::Ended(t) => {
                    if self.loaded.as_ref().map(|l| l.token) != Some(t) {
                        continue;
                    }
                    if self.sleep == Some(Sleep::EndOfSong) {
                        // The "end of song" sleep timer: paused at the end of this song.
                        self.commit();
                        self.loaded = None;
                        self.preloaded = None;
                        self.paused_at_end = true;
                        self.sleep = None;
                        self.set_playing(false);
                        self.save_queue();
                        continue;
                    }
                    self.loaded = None;
                    let e = self.queue.on_item_ended();
                    if e == Effect::Stop {
                        self.commit();
                        self.preloaded = None;
                        self.set_playing(false);
                        self.save_queue();
                    } else {
                        self.apply(e);
                    }
                }
                Event::Failed(t, msg) => {
                    if self.loaded.as_ref().map(|l| l.token) != Some(t) {
                        continue;
                    }
                    let name = self.current_track().map(|t| t.title.clone()).unwrap_or_default();
                    self.error = Some(format!("Can't play {name}: {msg}"));
                    // Skip unplayable (corrupt or missing) files instead of stopping.
                    if self.queue.has_next() {
                        self.next();
                    } else {
                        self.loaded = None;
                        self.set_playing(false);
                    }
                }
            }
        }
        self.tick_sleep();
        if instant().saturating_duration_since(self.last_commit).as_secs() >= 15 {
            self.commit();
            self.save_queue();
        }
    }

    // ---- Sleep timer ---------------------------------------------------------------------------

    pub fn set_sleep(&mut self, s: Option<Sleep>) {
        self.sleep = s;
        if self.fading.take().is_some() || self.fade != 1.0 {
            self.fade = 1.0;
            self.apply_gain();
        }
        self.update_preload();
    }

    /// The timer ran out: the music fades out over 8 seconds, then pauses.
    fn tick_sleep(&mut self) {
        if let Some(Sleep::At(end)) = self.sleep
            && self.fading.is_none()
            && now_ms() >= end
        {
            self.fading = Some(instant());
        }
        let Some(since) = self.fading else { return };
        let step = (instant().saturating_duration_since(since).as_millis() / 500 + 1).min(16) as f32;
        self.fade = 1.0 - step / 16.0;
        self.apply_gain();
        if step >= 16.0 {
            self.set_playing(false);
            self.save_queue();
            self.set_sleep(None);
        }
    }

    fn on_transition(&mut self) {
        self.commit();
        self.item_path = self.queue.current_path().map(str::to_string);
        self.item_heard = 0;
        self.item_counted = false;
        self.item_session += 1;
        if self.playing {
            self.playing_since = Some(instant());
        }
    }

    /// Moves the time heard into `records` (port of `commitStats`).
    pub fn commit(&mut self) {
        self.last_commit = instant();
        if let Some(since) = self.playing_since {
            let d = instant().saturating_duration_since(since).as_millis() as i64;
            self.playing_since = Some(instant());
            self.item_heard += d;
            self.pending_ms += d;
        }
        let Some(t) = self.item_path.as_ref().and_then(|p| self.lib.tracks.get(p)) else {
            self.pending_ms = 0;
            return;
        };
        let count = !self.item_counted && self.item_heard >= needed_ms(t.duration_ms);
        if count {
            self.item_counted = true;
        }
        if self.pending_ms > 0 || count {
            self.records.push(Record { key: t.key.clone(), ms: self.pending_ms, counted: count, session: self.item_session });
            self.pending_ms = 0;
        }
    }

    // ---- Saved queue -----------------------------------------------------------------------

    pub fn save_queue(&self) {
        if self.queue.is_empty() {
            return;
        }
        let v = self.queue.to_json(self.position_ms() as i64);
        let _ = write_atomic(&self.queue_file, v.to_string().as_bytes());
    }

    /// Puts the saved queue back, paused.
    pub fn restore(&mut self, fresh_order: &dyn Fn(&[String], usize) -> Vec<usize>) {
        let Some(v) = std::fs::read_to_string(&self.queue_file).ok().and_then(|t| serde_json::from_str(&t).ok()) else {
            return;
        };
        let lib = self.lib.clone();
        let exists = |p: &str| lib.tracks.contains_key(p) || std::path::Path::new(p).exists();
        if let Some(pos) = self.queue.restore(&v, &exists, fresh_order) {
            self.load_pos = pos.max(0) as u64;
            self.playing = false;
            self.item_path = self.queue.current_path().map(str::to_string);
        }
    }
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
