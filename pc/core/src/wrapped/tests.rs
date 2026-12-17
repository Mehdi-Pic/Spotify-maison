//! Port of `WrappedTest.kt`.

use super::*;
use chrono::Utc;

fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
    Utc.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap().timestamp_millis()
}
fn t(title: &str, artist: &str, album: &str) -> Track {
    Track::new(format!("/m/{title}.mp3"), title, artist, album, 200_000, None, 1, 1)
}
const MIN: i64 = 60_000;

struct Fixture {
    lib: HashMap<String, Track>,
    a: Track,
    events: Vec<Listen>,
}

fn fixture() -> Fixture {
    let a = t("Alpha", "Daft Punk", "Discovery");
    let b = t("Beta", "Daft Punk & Stromae", "");
    let c = t("Gamma", "Angèle", "Brol");
    let events = vec![
        Listen::new(at(2025, 12, 30, 12), c.key.clone(), 3 * MIN, true),
        Listen::new(at(2026, 1, 5, 9), a.key.clone(), 3 * MIN, true),
        Listen::new(at(2026, 1, 5, 21), a.key.clone(), 3 * MIN, true),
        Listen::new(at(2026, 1, 6, 21), b.key.clone(), 2 * MIN, true),
        Listen::new(at(2026, 1, 7, 21), a.key.clone(), 1000, false),
        Listen::new(at(2026, 1, 9, 21), c.key.clone(), 3 * MIN, true),
        Listen::new(at(2026, 3, 1, 22), "gone|lost song|100", 4 * MIN, true),
    ];
    let lib = [&a, &b, &c].iter().map(|t| (t.key.clone(), (*t).clone())).collect();
    Fixture { lib, a, events }
}

fn year(f: &Fixture, y: i32) -> Period {
    Period::list(&f.events, at(2026, 6, 1, 12), &Utc).into_iter().find(|p| p.id == format!("y{y}")).unwrap()
}

fn compute(f: &Fixture, p: &Period, base: &HashMap<String, SongStats>, base_ms: i64) -> Wrapped {
    Wrapped::compute(&f.events, p, &Utc, &|k| f.lib.get(k), base, base_ms, Limits::default())
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

#[test]
fn history_lines_round_trip() {
    let f = fixture();
    for e in &f.events {
        assert_eq!(Some(e.clone()), Listen::parse(&e.line()));
    }
    assert_eq!(None, Listen::parse("garbage"));
}

#[test]
fn merging_keeps_each_listening_once() {
    let f = fixture();
    let mut longer = f.events[1].clone();
    longer.ms = 5 * MIN;
    let merged = Listen::merge(&f.events, &[longer.clone(), Listen::new(at(2024, 1, 1, 12), f.a.key.clone(), MIN, true)]);
    assert_eq!(f.events.len() + 1, merged.len());
    assert_eq!(at(2024, 1, 1, 12), merged[0].start);
    assert_eq!(5 * MIN, merged.iter().find(|e| e.start == longer.start).unwrap().ms);
}

#[test]
fn periods() {
    let f = fixture();
    let ids: Vec<String> = Period::list(&f.events, at(2026, 6, 1, 12), &Utc).into_iter().map(|p| p.id).collect();
    assert_eq!(vec!["y2026", "w4", "m6", "y2025", "all"], ids);
}

#[test]
fn recap_of_a_year() {
    let f = fixture();
    let w = compute(&f, &year(&f, 2026), &HashMap::new(), 0);
    assert_eq!(15 * MIN + 1000, w.total_ms);
    assert_eq!(5, w.plays);
    assert_eq!(4, w.songs);
    // One play each after Alpha: the longest listened first.
    let titles: Vec<&str> = w.top_songs.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(vec!["Alpha", "lost song", "Gamma", "Beta"], titles);
    let top = &w.top_songs[0];
    assert_eq!(2, top.plays);
    assert_eq!(Some(day(2026, 1, 5)), top.first_day);
    assert_eq!(Some(day(2026, 1, 5)), top.peak_day);
    assert_eq!(2, top.peak_plays);
    // Daft Punk: Alpha (6 min 1 s) and Beta (2 min).
    assert_eq!("Daft Punk", w.top_artists[0].name);
    assert_eq!(8 * MIN + 1000, w.top_artists[0].ms);
    assert_eq!(3, w.top_artists[0].plays);
    let names: HashSet<&str> = w.top_artists.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(HashSet::from(["Daft Punk", "Stromae", "Angèle", "gone"]), names);
    // Four artists only: every song is by one of the top five, Beta (two of them) counted once.
    assert!((w.top5_share - 1.0).abs() < 0.001);
    let albums: Vec<&str> = w.top_albums.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(vec!["Discovery", "Brol"], albums);
    // 5, 6, 7 January in a row, then the 9th and 1 March.
    assert_eq!(5, w.active_days);
    assert_eq!(3, w.streak);
    assert_eq!(Some(day(2026, 1, 5)), w.best_day);
    assert_eq!(6 * MIN, w.best_day_ms);
    assert_eq!(3 * MIN, w.hours[9]);
    assert_eq!(Some(3), w.day_part());
    // 5 January 2026 is a Monday.
    assert_eq!([6 * MIN, 2 * MIN], w.weekdays[..2]);
    assert_eq!(vec![1, 3], w.months.iter().map(|m| m.month).collect::<Vec<_>>());
    assert_eq!(Some("Daft Punk".to_string()), w.months[0].top_artist);
    assert_eq!(Some("Alpha".to_string()), w.months[0].top_song);
    // Gamma was already played in 2025.
    assert_eq!(Some(3), w.discoveries);
}

#[test]
fn all_time_includes_older_totals() {
    let f = fixture();
    let all = Period::list(&f.events, at(2026, 6, 1, 12), &Utc).pop().unwrap();
    let base: HashMap<String, SongStats> = HashMap::from([
        (f.a.key.clone(), SongStats { plays: 40, listened_ms: 120 * MIN, last_played: 0 }),
        ("old|song|10".to_string(), SongStats { plays: 7, listened_ms: 20 * MIN, last_played: 0 }),
    ]);
    let w = compute(&f, &all, &base, 500 * MIN);
    assert_eq!(500 * MIN, w.total_ms);
    assert_eq!(40, w.top_songs[0].plays);
    assert_eq!("song", w.top_songs[1].title);
    assert_eq!(None, w.discoveries);
    // With older plays than the history knows, Alpha is not a discovery of 2026.
    assert_eq!(Some(2), compute(&f, &year(&f, 2026), &base, 0).discoveries);
}

#[test]
fn empty_period() {
    let f = fixture();
    let mut p = year(&f, 2026);
    p.from = at(2030, 1, 1, 0);
    p.to = at(2031, 1, 1, 0);
    let w = compute(&f, &p, &HashMap::new(), 0);
    assert!(w.empty());
    assert_eq!(None, w.day_part());
    assert_eq!(None, w.best_day);
}
