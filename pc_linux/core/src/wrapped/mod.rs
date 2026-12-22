//! The recap of a period ("Wrapped"), computed from the dated listening history.
//! Port of `Period` and `Wrapped` in History.kt.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, Months, NaiveDate, TimeZone, Timelike};

use crate::model::Track;
use crate::stats::{Listen, SongStats};
use crate::text::{normalize, split_artists};

pub const ALL_TIME: &str = "all";

/// A span of time a recap is made for: [from, to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    pub id: String,
    pub label: String,
    pub from: i64,
    pub to: i64,
}

fn start_of<Tz: TimeZone>(zone: &Tz, d: NaiveDate) -> i64 {
    let midnight = d.and_hms_opt(0, 0, 0).unwrap();
    zone.from_local_datetime(&midnight)
        .earliest()
        .map(|t| t.timestamp_millis())
        // A day that starts in a time-zone gap: take the UTC midnight.
        .unwrap_or_else(|| midnight.and_utc().timestamp_millis())
}

fn local<Tz: TimeZone>(zone: &Tz, ms: i64) -> chrono::DateTime<Tz> {
    zone.timestamp_millis_opt(ms).single().unwrap_or_else(|| zone.timestamp_millis_opt(0).unwrap())
}

impl Period {
    pub fn all_time(&self) -> bool {
        self.id == ALL_TIME
    }

    /// This year first, then the last weeks and months, the earlier years, and everything.
    pub fn list<Tz: TimeZone>(events: &[Listen], now: i64, zone: &Tz) -> Vec<Period> {
        let today = local(zone, now).date_naive();
        let year = |y: i32| Period {
            id: format!("y{y}"),
            label: y.to_string(),
            from: start_of(zone, NaiveDate::from_ymd_opt(y, 1, 1).unwrap()),
            to: start_of(zone, NaiveDate::from_ymd_opt(y + 1, 1, 1).unwrap()),
        };
        let end = start_of(zone, today.succ_opt().unwrap());
        let first_year = events
            .iter()
            .map(|e| e.start)
            .min()
            .map(|s| local(zone, s).year().min(today.year()))
            .unwrap_or(today.year());
        let mut out = vec![
            year(today.year()),
            Period {
                id: "w4".into(),
                label: "Last 4 weeks".into(),
                from: start_of(zone, today - chrono::Days::new(27)),
                to: end,
            },
            Period {
                id: "m6".into(),
                label: "Last 6 months".into(),
                from: start_of(zone, today.checked_sub_months(Months::new(6)).unwrap() + chrono::Days::new(1)),
                to: end,
            },
        ];
        for y in (first_year..today.year()).rev() {
            out.push(year(y));
        }
        out.push(Period { id: ALL_TIME.into(), label: "All time".into(), from: 0, to: i64::MAX });
        out
    }
}

#[derive(Debug, Clone)]
pub struct SongRank {
    pub key: String,
    /// None when the song is no longer in the library.
    pub track: Option<Track>,
    pub title: String,
    pub artist: String,
    pub plays: i64,
    pub ms: i64,
    pub first_day: Option<NaiveDate>,
    /// The day it was played the most.
    pub peak_day: Option<NaiveDate>,
    pub peak_plays: i64,
}

#[derive(Debug, Clone)]
pub struct ArtistRank {
    pub name: String,
    pub plays: i64,
    pub ms: i64,
    pub songs: i64,
}

#[derive(Debug, Clone)]
pub struct AlbumRank {
    pub name: String,
    pub artist: String,
    pub track: Option<Track>,
    pub plays: i64,
    pub ms: i64,
}

#[derive(Debug, Clone)]
pub struct MonthRank {
    pub year: i32,
    /// 1..=12
    pub month: u32,
    pub ms: i64,
    pub top_artist: Option<String>,
    pub top_song: Option<String>,
}

/// The recap of a period, in the spirit of a streaming service's yearly summary.
#[derive(Debug, Clone)]
pub struct Wrapped {
    pub period: Period,
    pub total_ms: i64,
    pub plays: i64,
    /// Different songs, artists and albums played at least once.
    pub songs: i64,
    pub artists: i64,
    pub albums: i64,
    /// Songs played for the first time in the period; None where that means nothing (all time).
    pub discoveries: Option<i64>,
    pub active_days: i64,
    /// Longest run of days in a row with music.
    pub streak: i64,
    pub best_day: Option<NaiveDate>,
    pub best_day_ms: i64,
    /// Listening time by hour of the day (24) and by day of the week (Monday first).
    pub hours: [i64; 24],
    pub weekdays: [i64; 7],
    pub top_songs: Vec<SongRank>,
    pub top_artists: Vec<ArtistRank>,
    pub top_albums: Vec<AlbumRank>,
    pub months: Vec<MonthRank>,
    /// Share of the listening time that went to the five most heard artists, 0..1.
    pub top5_share: f32,
    /// Start of the dated history, None when it is empty.
    pub since: Option<i64>,
}

/// How many songs, artists and albums the recap keeps.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub songs: usize,
    pub artists: usize,
    pub albums: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { songs: 50, artists: 20, albums: 10 }
    }
}

struct Meta {
    track: Option<Track>,
    title: String,
    artist: String,
    artists: Vec<String>,
    album: String,
}

#[derive(Default)]
struct Song {
    plays: i64,
    ms: i64,
    first: i64,
    days: HashMap<i64, i64>,
}

#[derive(Default)]
struct Month {
    ms: i64,
    artists: HashMap<String, i64>,
    songs: HashMap<String, i64>,
}

#[derive(Default)]
struct Group {
    plays: i64,
    ms: i64,
    songs: i64,
    track: Option<Track>,
    artist: String,
}

fn epoch_day(d: NaiveDate) -> i64 {
    d.num_days_from_ce() as i64
}

fn from_epoch_day(n: i64) -> NaiveDate {
    NaiveDate::from_num_days_from_ce_opt(n as i32).unwrap()
}

impl Wrapped {
    pub fn empty(&self) -> bool {
        self.total_ms <= 0 && self.plays == 0
    }

    /// 0 night (0-6 h), 1 morning, 2 afternoon, 3 evening; None without data.
    pub fn day_part(&self) -> Option<usize> {
        let parts: Vec<i64> = (0..4).map(|p| self.hours[p * 6..p * 6 + 6].iter().sum()).collect();
        // maxByOrNull keeps the first of equal values.
        let mut best: Option<(usize, i64)> = None;
        for (i, v) in parts.into_iter().enumerate() {
            if best.is_none_or(|(_, b)| v > b) {
                best = Some((i, v));
            }
        }
        best.filter(|&(_, v)| v > 0).map(|(i, _)| i)
    }

    /// `track`: the library's song of a key, if it is still there. `base`: all-time totals per
    /// song kept from before the dated history existed (the all-time recap uses them where they
    /// are larger); `base_ms`: all-time listening time, same idea.
    pub fn compute<'a, Tz: TimeZone>(
        events: &[Listen],
        period: &Period,
        zone: &Tz,
        track: &dyn Fn(&str) -> Option<&'a Track>,
        base: &HashMap<String, SongStats>,
        base_ms: i64,
        limits: Limits,
    ) -> Wrapped {
        let mut metas: HashMap<String, Meta> = HashMap::new();
        let meta_of = |key: &str, metas: &mut HashMap<String, Meta>| {
            if !metas.contains_key(key) {
                let m = match track(key) {
                    Some(t) => Meta {
                        track: Some(t.clone()),
                        title: t.title.clone(),
                        artist: t.artist.clone(),
                        artists: split_artists(&t.artist),
                        album: t.album.clone(),
                    },
                    None => {
                        // A deleted song: its key still tells artist and title, in lower case.
                        let p: Vec<&str> = key.split('|').collect();
                        let artist = p[0].to_string();
                        Meta {
                            track: None,
                            title: p.get(1).map(|s| s.to_string()).unwrap_or_else(|| key.to_string()),
                            artists: if artist.trim().is_empty() { vec![] } else { vec![artist.clone()] },
                            artist,
                            album: String::new(),
                        }
                    }
                };
                metas.insert(key.to_string(), m);
            }
        };
        // The name of an artist as first written, by lower-case name.
        let mut names: HashMap<String, String> = HashMap::new();
        let artist_id = |name: &str, names: &mut HashMap<String, String>| {
            let id = name.to_lowercase();
            names.entry(id.clone()).or_insert_with(|| name.to_string());
            id
        };

        let mut songs: HashMap<String, Song> = HashMap::new();
        let mut first_ever: HashMap<&str, i64> = HashMap::new();
        let mut plays_ever: HashMap<&str, i64> = HashMap::new();
        let mut day_ms: HashMap<i64, i64> = HashMap::new();
        let mut hours = [0i64; 24];
        let mut weekdays = [0i64; 7];
        let mut months: HashMap<(i32, u32), Month> = HashMap::new();
        let mut event_ms = 0i64;

        for e in events {
            let f = first_ever.entry(&e.key).or_insert(i64::MAX);
            *f = (*f).min(e.start);
            if e.counted {
                *plays_ever.entry(&e.key).or_insert(0) += 1;
            }
            if e.start < period.from || e.start >= period.to {
                continue;
            }
            let at = local(zone, e.start);
            let day = epoch_day(at.date_naive());
            let s = songs.entry(e.key.clone()).or_insert_with(|| Song { first: i64::MAX, ..Default::default() });
            s.ms += e.ms;
            s.first = s.first.min(e.start);
            event_ms += e.ms;
            *day_ms.entry(day).or_insert(0) += e.ms;
            hours[at.hour() as usize] += e.ms;
            weekdays[at.weekday().num_days_from_monday() as usize] += e.ms;
            let m = months.entry((at.year(), at.month())).or_default();
            m.ms += e.ms;
            meta_of(&e.key, &mut metas);
            for a in &metas[&e.key].artists {
                let id = artist_id(a, &mut names);
                *m.artists.entry(id).or_insert(0) += e.ms;
            }
            if e.counted {
                s.plays += 1;
                *s.days.entry(day).or_insert(0) += 1;
                *m.songs.entry(e.key.clone()).or_insert(0) += 1;
            }
        }

        // Song totals; for all time, what was counted before the dated history is included.
        struct Total {
            key: String,
            plays: i64,
            ms: i64,
        }
        let mut totals: Vec<Total> = if period.all_time() {
            let keys: HashSet<&String> = songs.keys().chain(base.keys()).collect();
            keys.into_iter()
                .map(|k| Total {
                    key: k.clone(),
                    plays: songs.get(k).map_or(0, |s| s.plays).max(base.get(k).map_or(0, |b| b.plays)),
                    ms: songs.get(k).map_or(0, |s| s.ms).max(base.get(k).map_or(0, |b| b.listened_ms)),
                })
                .collect()
        } else {
            songs.iter().map(|(k, s)| Total { key: k.clone(), plays: s.plays, ms: s.ms }).collect()
        };
        totals.sort_by(|a, b| a.key.cmp(&b.key));
        let total_ms = if period.all_time() {
            event_ms.max(base_ms).max(totals.iter().map(|t| t.ms).sum())
        } else {
            event_ms
        };
        for t in &totals {
            meta_of(&t.key, &mut metas);
        }

        let mut ranked: Vec<&Total> = totals.iter().filter(|t| t.plays > 0).collect();
        ranked.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.ms.cmp(&a.ms)).then(a.key.cmp(&b.key)));
        let song_ranks: Vec<SongRank> = ranked
            .iter()
            .take(limits.songs)
            .map(|t| {
                let m = &metas[&t.key];
                let s = songs.get(&t.key);
                // Most plays; the earliest day of equal ones.
                let peak = s.and_then(|s| s.days.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))));
                SongRank {
                    key: t.key.clone(),
                    track: m.track.clone(),
                    title: m.title.clone(),
                    artist: m.artist.clone(),
                    plays: t.plays,
                    ms: t.ms,
                    first_day: s.filter(|s| s.first != i64::MAX).map(|s| local(zone, s.first).date_naive()),
                    peak_day: peak.map(|(d, _)| from_epoch_day(*d)),
                    peak_plays: peak.map_or(0, |(_, n)| *n),
                }
            })
            .collect();

        let mut artists: HashMap<String, Group> = HashMap::new();
        let mut albums: HashMap<String, Group> = HashMap::new();
        for t in &totals {
            let m = &metas[&t.key];
            for a in &m.artists {
                let g = artists.entry(artist_id(a, &mut names)).or_default();
                g.plays += t.plays;
                g.ms += t.ms;
                if t.plays > 0 {
                    g.songs += 1;
                }
            }
            if !m.album.trim().is_empty() {
                let g = albums.entry(normalize(&m.album)).or_insert_with(|| Group {
                    track: m.track.clone(),
                    artist: m.artists.first().cloned().unwrap_or_else(|| m.artist.clone()),
                    ..Default::default()
                });
                g.plays += t.plays;
                g.ms += t.ms;
            }
        }
        let mut artist_list: Vec<(&String, &Group)> =
            artists.iter().filter(|(_, g)| g.ms > 0 || g.plays > 0).collect();
        artist_list.sort_by(|a, b| b.1.ms.cmp(&a.1.ms).then(b.1.plays.cmp(&a.1.plays)).then(a.0.cmp(b.0)));
        let artist_ranks: Vec<ArtistRank> = artist_list
            .iter()
            .map(|(id, g)| ArtistRank {
                name: names.get(*id).cloned().unwrap_or_else(|| (*id).clone()),
                plays: g.plays,
                ms: g.ms,
                songs: g.songs,
            })
            .collect();
        let mut album_list: Vec<(&String, &Group)> = albums.iter().filter(|(_, g)| g.plays > 0).collect();
        album_list.sort_by(|a, b| b.1.ms.cmp(&a.1.ms).then(b.1.plays.cmp(&a.1.plays)).then(a.0.cmp(b.0)));
        let album_ranks: Vec<AlbumRank> = album_list
            .iter()
            .map(|(_, g)| AlbumRank {
                name: g.track.as_ref().map(|t| t.album.clone()).unwrap_or_default(),
                artist: g.artist.clone(),
                track: g.track.clone(),
                plays: g.plays,
                ms: g.ms,
            })
            .collect();

        let mut days: Vec<i64> = day_ms.keys().copied().collect();
        days.sort();
        let (mut streak, mut run, mut prev) = (0i64, 0i64, i64::MIN);
        for d in days {
            run = if prev != i64::MIN && d == prev + 1 { run + 1 } else { 1 };
            prev = d;
            streak = streak.max(run);
        }
        let best = day_ms.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)));

        let mut month_list: Vec<_> = months.into_iter().collect();
        month_list.sort_by_key(|(k, _)| *k);
        let month_ranks = month_list
            .into_iter()
            .map(|((year, month), m)| MonthRank {
                year,
                month,
                ms: m.ms,
                top_artist: m
                    .artists
                    .iter()
                    .max_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)))
                    .map(|(id, _)| names.get(id).cloned().unwrap_or_else(|| id.clone())),
                top_song: m
                    .songs
                    .iter()
                    .max_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)))
                    .map(|(k, _)| metas.get(k).map(|m| m.title.clone()).unwrap_or_else(|| k.clone())),
            })
            .collect();

        // A song by two of the top five counts once.
        let top: HashSet<String> = artist_ranks.iter().take(5).map(|a| a.name.to_lowercase()).collect();
        let top_ms: i64 = totals
            .iter()
            .filter(|t| metas[&t.key].artists.iter().any(|a| top.contains(&a.to_lowercase())))
            .map(|t| t.ms)
            .sum();

        Wrapped {
            period: period.clone(),
            total_ms,
            plays: totals.iter().map(|t| t.plays).sum(),
            songs: totals.iter().filter(|t| t.plays > 0).count() as i64,
            artists: artists.values().filter(|g| g.plays > 0).count() as i64,
            albums: album_ranks.len() as i64,
            discoveries: if period.all_time() {
                None
            } else {
                Some(
                    songs
                        .iter()
                        .filter(|(k, s)| {
                            // Not new if it had more plays than the history knows: heard before.
                            s.plays > 0
                                && first_ever.get(k.as_str()).copied().unwrap_or(0) >= period.from
                                && base.get(*k).map_or(0, |b| b.plays)
                                    <= plays_ever.get(k.as_str()).copied().unwrap_or(0)
                        })
                        .count() as i64,
                )
            },
            active_days: day_ms.len() as i64,
            streak,
            best_day: best.map(|(d, _)| from_epoch_day(*d)),
            best_day_ms: best.map_or(0, |(_, ms)| *ms),
            hours,
            weekdays,
            top_songs: song_ranks,
            top_artists: artist_ranks.iter().take(limits.artists).cloned().collect(),
            top_albums: album_ranks.into_iter().take(limits.albums).collect(),
            months: month_ranks,
            top5_share: if total_ms > 0 { (top_ms as f32 / total_ms as f32).clamp(0.0, 1.0) } else { 0.0 },
            since: events.iter().map(|e| e.start).min(),
        }
    }
}

#[cfg(test)]
mod tests;
