//! Play counts and listening time (port of `data/Stats.kt`) and the dated listening history
//! (`Listen` of `data/History.kt`). A play counts once 30 seconds (or half of a shorter song,
//! at least 5 s) have been heard; the time listened always counts.
//!
//! Files: `stats.json`, `history.log` (one `start\tms\tcounted\tkey` line per listening) and
//! `history.open` (the listening going on).

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Local, TimeZone};
use serde_json::{json, Map, Value};

use crate::storage::write_atomic;

/// Resuming a song after a longer pause than this starts a new listening.
pub const SAME_LISTEN_MS: i64 = 30 * 60_000;

/// One listening of a song: when it started, how long was heard, whether it counts as a play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    pub start: i64,
    pub key: String,
    pub ms: i64,
    pub counted: bool,
}

impl Listen {
    pub fn new(start: i64, key: impl Into<String>, ms: i64, counted: bool) -> Self {
        Listen { start, key: key.into(), ms, counted }
    }

    /// One line of the history file (a song key never holds a tab or a line break).
    pub fn line(&self) -> String {
        format!("{}\t{}\t{}\t{}", self.start, self.ms, if self.counted { 1 } else { 0 }, self.key)
    }

    pub fn parse(line: &str) -> Option<Listen> {
        let p: Vec<&str> = line.splitn(4, '\t').collect();
        if p.len() < 4 || p[3].is_empty() {
            return None;
        }
        Some(Listen { start: p[0].parse().ok()?, key: p[3].to_string(), ms: p[1].parse().ok()?, counted: p[2] == "1" })
    }

    /// Both histories as one, by date; a listening found in both is kept once.
    pub fn merge(a: &[Listen], b: &[Listen]) -> Vec<Listen> {
        let mut order: Vec<(i64, String)> = Vec::new();
        let mut all: HashMap<(i64, String), Listen> = HashMap::new();
        for e in a.iter().chain(b.iter()) {
            let id = (e.start, e.key.clone());
            match all.get_mut(&id) {
                Some(old) => {
                    old.ms = old.ms.max(e.ms);
                    old.counted = old.counted || e.counted;
                }
                None => {
                    order.push(id.clone());
                    all.insert(id, e.clone());
                }
            }
        }
        let mut out: Vec<Listen> = order.into_iter().map(|id| all.remove(&id).unwrap()).collect();
        out.sort_by_key(|e| e.start);
        out
    }
}

/// Listening of one song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SongStats {
    pub plays: i64,
    pub listened_ms: i64,
    pub last_played: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StatsData {
    /// Per song key.
    pub songs: HashMap<String, SongStats>,
    /// Listening time per month, "2026-12" -> ms.
    pub months: BTreeMap<String, i64>,
}

pub fn month_key(time: i64) -> String {
    let d = Local.timestamp_millis_opt(time).single().unwrap_or_else(Local::now);
    format!("{:04}-{:02}", d.year(), d.month())
}

pub fn encode(d: &StatsData) -> Value {
    let mut songs: Vec<(&String, &SongStats)> = d.songs.iter().collect();
    songs.sort_by(|a, b| a.0.cmp(b.0));
    let mut s = Map::new();
    for (k, v) in songs {
        s.insert(k.clone(), json!({"p": v.plays, "ms": v.listened_ms, "last": v.last_played}));
    }
    json!({"songs": s, "months": d.months})
}

pub fn decode(o: &Value) -> StatsData {
    let mut songs = HashMap::new();
    if let Some(s) = o.get("songs").and_then(Value::as_object) {
        for (k, e) in s {
            let n = |f: &str| e.get(f).and_then(Value::as_i64).unwrap_or(0);
            songs.insert(k.clone(), SongStats { plays: n("p"), listened_ms: n("ms"), last_played: n("last") });
        }
    }
    let mut months = BTreeMap::new();
    if let Some(m) = o.get("months").and_then(Value::as_object) {
        for (k, v) in m {
            if let Some(ms) = v.as_i64() {
                months.insert(k.clone(), ms);
            }
        }
    }
    StatsData { songs, months }
}

/// What a play needs to be counted: 30 s, or half of a shorter song, at least 5 s.
pub fn needed_ms(duration_ms: i64) -> i64 {
    30_000i64.min(duration_ms / 2).max(5_000)
}

#[derive(Debug)]
pub struct Stats {
    dir: Option<PathBuf>,
    pub data: StatsData,
    /// Finished listenings, oldest first.
    pub history: Vec<Listen>,
    /// The listening going on, not yet in `history`.
    pub open: Option<Listen>,
    open_session: i64,
    open_touched: i64,
}

impl Stats {
    pub fn load(dir: &Path) -> Stats {
        let data = fs::read_to_string(dir.join("stats.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| decode(&v))
            .unwrap_or_default();
        let mut s = Stats { dir: Some(dir.to_path_buf()), data, history: Vec::new(), open: None, open_session: 0, open_touched: 0 };
        s.history = s.load_history();
        s
    }

    pub fn in_memory() -> Stats {
        Stats { dir: None, data: StatsData::default(), history: Vec::new(), open: None, open_session: 0, open_touched: 0 }
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(name))
    }

    fn load_history(&self) -> Vec<Listen> {
        let mut list = Vec::new();
        if let Some(f) = self.file("history.log")
            && let Ok(text) = fs::read_to_string(&f)
        {
            list.extend(text.lines().filter_map(Listen::parse));
        }
        // The listening that was going on when the app last stopped.
        if let Some(of) = self.file("history.open")
            && of.exists()
        {
            if let Some(o) = fs::read_to_string(&of).ok().and_then(|t| Listen::parse(t.trim()))
                && !list.iter().any(|e| e.start == o.start && e.key == o.key)
            {
                self.append_history(&o);
                list.push(o);
            }
            let _ = fs::remove_file(of);
        }
        list
    }

    fn append_history(&self, e: &Listen) {
        if let Some(f) = self.file("history.log")
            && let Ok(mut h) = fs::OpenOptions::new().create(true).append(true).open(f)
        {
            let _ = writeln!(h, "{}", e.line());
        }
    }

    /// `session` changes with each queue item played: what is heard of one item, without a
    /// long break, is one listening in the history.
    pub fn record(&mut self, key: &str, listened_ms: i64, count_play: bool, session: i64, now: i64) {
        if listened_ms <= 0 && !count_play {
            return;
        }
        let old = self.data.songs.get(key).copied().unwrap_or_default();
        let song = SongStats {
            plays: old.plays + if count_play { 1 } else { 0 },
            listened_ms: old.listened_ms + listened_ms,
            last_played: if count_play { now } else { old.last_played },
        };
        self.data.songs.insert(key.to_string(), song);
        *self.data.months.entry(month_key(now)).or_insert(0) += listened_ms;
        self.save();
        self.log(key, listened_ms, count_play, session, now);
    }

    fn log(&mut self, key: &str, ms: i64, counted: bool, session: i64, now: i64) {
        let e = match &self.open {
            Some(o) if o.key == key && session == self.open_session && now - self.open_touched < SAME_LISTEN_MS => {
                Listen::new(o.start, key, o.ms + ms, o.counted || counted)
            }
            _ => {
                self.close_open();
                self.open_session = session;
                Listen::new(now - ms, key, ms, counted)
            }
        };
        self.open_touched = now;
        if let Some(f) = self.file("history.open") {
            let _ = fs::write(f, e.line());
        }
        self.open = Some(e);
    }

    /// Ends the listening going on (it joins the history).
    pub fn close_open(&mut self) {
        let Some(o) = self.open.take() else { return };
        self.append_history(&o);
        if let Some(f) = self.file("history.open") {
            let _ = fs::remove_file(f);
        }
        self.history.push(o);
    }

    /// Every listening, the current one included, as lines for a backup.
    pub fn history_lines(&self) -> Vec<String> {
        self.history.iter().chain(self.open.iter()).map(Listen::line).collect()
    }

    /// Every listening, the current one included.
    pub fn all_listens(&self) -> Vec<Listen> {
        self.history.iter().chain(self.open.iter()).cloned().collect()
    }

    /// A backup being restored: its listenings are added, those already here stay once.
    pub fn merge_history(&mut self, lines: &[String]) {
        let other: Vec<Listen> = lines.iter().filter_map(|l| Listen::parse(l)).collect();
        if other.is_empty() {
            return;
        }
        self.close_open();
        let all = Listen::merge(&self.history, &other);
        if let Some(f) = self.file("history.log") {
            let mut text = String::with_capacity(all.len() * 48);
            for e in &all {
                text.push_str(&e.line());
                text.push('\n');
            }
            let _ = write_atomic(&f, text.as_bytes());
        }
        self.history = all;
    }

    /// A backup being restored: each count keeps the larger value, so restoring twice changes nothing.
    pub fn merge(&mut self, other: &StatsData) {
        for (k, s) in &other.songs {
            let v = match self.data.songs.get(k) {
                None => *s,
                Some(o) => SongStats {
                    plays: o.plays.max(s.plays),
                    listened_ms: o.listened_ms.max(s.listened_ms),
                    last_played: o.last_played.max(s.last_played),
                },
            };
            self.data.songs.insert(k.clone(), v);
        }
        for (m, ms) in &other.months {
            let e = self.data.months.entry(m.clone()).or_insert(0);
            *e = (*e).max(*ms);
        }
        self.save();
    }

    fn save(&self) {
        if let Some(f) = self.file("stats.json") {
            let _ = write_atomic(&f, encode(&self.data).to_string().as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_lines_round_trip() {
        let e = Listen::new(1_700_000_000_000, "daft punk|one more time|320", 183_000, true);
        assert_eq!("1700000000000\t183000\t1\tdaft punk|one more time|320", e.line());
        assert_eq!(Some(e.clone()), Listen::parse(&e.line()));
        assert_eq!(None, Listen::parse("garbage"));
        assert_eq!(None, Listen::parse("1\t2\t1\t"));
    }

    #[test]
    fn needed_time() {
        assert_eq!(30_000, needed_ms(200_000));
        assert_eq!(20_000, needed_ms(40_000));
        assert_eq!(5_000, needed_ms(6_000));
    }

    #[test]
    fn same_listen_is_merged_and_new_session_splits() {
        let mut s = Stats::in_memory();
        let t0 = 1_000_000_000_000;
        s.record("k", 15_000, false, 1, t0);
        s.record("k", 15_000, true, 1, t0 + 15_000);
        assert_eq!(1, s.data.songs["k"].plays);
        assert_eq!(30_000, s.data.songs["k"].listened_ms);
        assert!(s.history.is_empty());
        assert_eq!(Some(Listen::new(t0 - 15_000, "k", 30_000, true)), s.open);
        // Another queue item: a new listening.
        s.record("k", 5_000, false, 2, t0 + 20_000);
        assert_eq!(1, s.history.len());
        // A long pause: a new listening even in the same session.
        s.record("k", 5_000, false, 2, t0 + 20_000 + SAME_LISTEN_MS + 1);
        assert_eq!(2, s.history.len());
        assert_eq!(3, s.history_lines().len());
    }

    #[test]
    fn merging_keeps_maxima_and_is_idempotent() {
        let mut s = Stats::in_memory();
        s.data.songs.insert("a".into(), SongStats { plays: 3, listened_ms: 100, last_played: 9 });
        s.data.months.insert("2026-01".into(), 50);
        let other = StatsData {
            songs: [("a".to_string(), SongStats { plays: 2, listened_ms: 200, last_played: 5 }), ("b".to_string(), SongStats { plays: 1, listened_ms: 1, last_played: 1 })].into(),
            months: [("2026-01".to_string(), 70), ("2025-12".to_string(), 10)].into(),
        };
        s.merge(&other);
        let once = s.data.clone();
        s.merge(&other);
        assert_eq!(once, s.data);
        assert_eq!(SongStats { plays: 3, listened_ms: 200, last_played: 9 }, s.data.songs["a"]);
        assert_eq!(70, s.data.months["2026-01"]);
        assert_eq!(once, decode(&encode(&once)));
    }

    #[test]
    fn files_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("md-stats-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut s = Stats::load(&dir);
        s.record("a", 40_000, true, 1, 1_000_000);
        s.record("b", 1_000, false, 2, 2_000_000);
        drop(s);
        // "b" was still open: it joins the history at the next start.
        let s = Stats::load(&dir);
        assert_eq!(2, s.history.len());
        assert_eq!("b", s.history[1].key);
        assert_eq!(1, s.data.songs["a"].plays);
        let _ = fs::remove_dir_all(dir);
    }
}
