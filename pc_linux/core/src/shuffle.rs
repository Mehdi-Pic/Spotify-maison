//! The order songs play in when shuffle is on, ported from `playback/Shuffle.kt`:
//!
//! - "Standard": a purely random order ([`plain`]).
//! - Songs by the same artist spread over the whole queue ([`spread`]).
//! - "Fewer repeats": several artist-spread orders are made, each loses points for songs heard
//!   recently placed early, and the freshest one is kept ([`fewer_repeats`]).

use std::collections::HashMap;

use crate::model::Track;
use crate::rng::Rng;
use crate::text::{normalize, split_artists};

/// A song of the queue: the artist its spacing goes by, and when it was last played (0: never).
#[derive(Debug, Clone)]
pub struct Song {
    pub artist: String,
    pub last_played: i64,
}

impl Song {
    pub fn new(artist: impl Into<String>, last_played: i64) -> Self {
        Song { artist: artist.into(), last_played }
    }

    /// A song with several artists goes by the first; one without any stands alone.
    pub fn of(track: Option<&Track>, last_played: i64) -> Self {
        let artist = track
            .and_then(|t| split_artists(&t.artist).into_iter().next())
            .map(|a| normalize(&a))
            .unwrap_or_default();
        Song { artist, last_played }
    }
}

/// Orders compared by [`fewer_repeats`].
pub const CANDIDATES: usize = 10;
/// A song heard this long ago weighs half of one heard just now.
pub const HALF_LIFE_MS: i64 = 48 * 3_600_000;
/// Each song is moved by up to this share of the gap between two songs of its artist.
const JITTER: f64 = 0.2;

/// A random order of 0..n; `first`, if given, plays first.
pub fn plain(n: usize, first: Option<usize>, rng: &mut Rng) -> Vec<usize> {
    let mut rest: Vec<usize> = (0..n).filter(|&i| Some(i) != first).collect();
    rng.shuffle(&mut rest);
    let mut out = Vec::with_capacity(n);
    if let Some(f) = first.filter(|&f| f < n) {
        out.push(f);
    }
    out.extend(rest);
    out
}

/// A random order where the k songs of an artist are about 1/k of the queue apart: they are
/// laid at even gaps from a random start, each nudged a little, then all artists are merged by
/// position. The artist of `first` is laid out from the start of the queue.
pub fn spread(songs: &[Song], first: Option<usize>, rng: &mut Rng) -> Vec<usize> {
    let n = songs.len();
    let mut position = vec![0.0f64; n];
    let mut order_of_groups: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, s) in songs.iter().enumerate() {
        let id = if s.artist.is_empty() { format!("\u{0}{i}") } else { s.artist.clone() };
        groups
            .entry(id.clone())
            .or_insert_with(|| {
                order_of_groups.push(id);
                Vec::with_capacity(1)
            })
            .push(i);
    }
    for id in &order_of_groups {
        let group = groups.get_mut(id).unwrap();
        rng.shuffle(group);
        let gap = 1.0 / group.len() as f64;
        let leads = match first {
            Some(f) => match group.iter().position(|&x| x == f) {
                Some(p) => {
                    group.remove(p);
                    group.insert(0, f);
                    true
                }
                None => false,
            },
            None => false,
        };
        let start = if leads { 0.0 } else { rng.next_f64() * gap };
        for (i, &song) in group.iter().enumerate() {
            position[song] = start + i as f64 * gap + (rng.next_f64() - 0.5) * 2.0 * JITTER * gap;
        }
    }
    if let Some(f) = first.filter(|&f| f < n) {
        position[f] = -1.0;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&a, &b| position[a].total_cmp(&position[b]));
    idx
}

/// How stale an order feels: songs heard recently count, the more the earlier they come.
pub fn staleness(order: &[usize], songs: &[Song], now: i64) -> f64 {
    let n = order.len() as f64;
    let mut sum = 0.0;
    for (pos, &song) in order.iter().enumerate() {
        let last = songs[song].last_played;
        if last > 0 {
            let age = (now - last).max(0) as f64;
            sum += 0.5f64.powf(age / HALF_LIFE_MS as f64) * (1.0 - pos as f64 / n);
        }
    }
    sum
}

/// The freshest of `candidates` artist-spread orders.
pub fn fewer_repeats(songs: &[Song], first: Option<usize>, now: i64, rng: &mut Rng, candidates: usize) -> Vec<usize> {
    let mut best: Option<(f64, Vec<usize>)> = None;
    for _ in 0..candidates.max(1) {
        let o = spread(songs, first, rng);
        let s = staleness(&o, songs, now);
        if best.as_ref().is_none_or(|(b, _)| s < *b) {
            best = Some((s, o));
        }
    }
    best.map(|(_, o)| o).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    // Ported from ShuffleTest.kt
    use super::*;

    const NOW: i64 = 1_000 * 24 * 3_600_000;

    fn songs() -> Vec<Song> {
        (0..60).map(|i| Song::new(if i < 24 { format!("artist{}", i % 3) } else { String::new() }, 0)).collect()
    }

    fn neighbours(order: &[usize], songs: &[Song]) -> usize {
        order
            .windows(2)
            .filter(|w| !songs[w[0]].artist.is_empty() && songs[w[0]].artist == songs[w[1]].artist)
            .count()
    }

    fn sorted(mut v: Vec<usize>) -> Vec<usize> {
        v.sort();
        v
    }

    #[test]
    fn every_song_plays_once_and_the_chosen_one_first() {
        let songs = songs();
        let all: Vec<usize> = (0..60).collect();
        for seed in 0..50 {
            let mut r = Rng::new(seed);
            for o in [
                plain(60, Some(17), &mut r),
                spread(&songs, Some(17), &mut r),
                fewer_repeats(&songs, Some(17), NOW, &mut r, CANDIDATES),
            ] {
                assert_eq!(all, sorted(o.clone()));
                assert_eq!(17, o[0]);
            }
            assert_eq!(all, sorted(fewer_repeats(&songs, None, NOW, &mut r, CANDIDATES)));
        }
        assert_eq!(vec![0], fewer_repeats(&songs[..1], Some(0), NOW, &mut Rng::new(1), CANDIDATES));
        assert!(fewer_repeats(&[], None, NOW, &mut Rng::new(1), CANDIDATES).is_empty());
    }

    #[test]
    fn songs_of_an_artist_are_kept_apart() {
        let songs = songs();
        let (mut p, mut s) = (0, 0);
        for seed in 0..200 {
            p += neighbours(&plain(60, None, &mut Rng::new(seed)), &songs);
            s += neighbours(&spread(&songs, None, &mut Rng::new(seed)), &songs);
        }
        // By chance alone: about 2.8 such pairs per order.
        assert!(p > 400, "plain {p}");
        assert!(s * 4 < p, "spread {s}, plain {p}");
    }

    #[test]
    fn the_artist_of_the_first_song_does_not_follow_it() {
        let songs = songs();
        for seed in 0..200 {
            let o = spread(&songs, Some(0), &mut Rng::new(seed));
            let next = o[1..].iter().position(|&i| songs[i].artist == "artist0").unwrap() + 1;
            assert!(next >= 3, "next at {next}");
        }
    }

    #[test]
    fn recently_heard_songs_come_later() {
        let heard: Vec<Song> = (0..60)
            .map(|i| {
                Song::new(
                    "",
                    if i < 15 { NOW - 3_600_000 } else if i < 30 { NOW - 60 * 24 * 3_600_000 } else { 0 },
                )
            })
            .collect();
        let mean_place = |o: &[usize]| {
            let v: Vec<usize> = o.iter().enumerate().filter(|(_, s)| **s < 15).map(|(i, _)| i).collect();
            v.iter().sum::<usize>() as f64 / v.len() as f64
        };
        let (mut sp, mut fr) = (0.0, 0.0);
        for seed in 0..200 {
            sp += mean_place(&spread(&heard, None, &mut Rng::new(seed)));
            fr += mean_place(&fewer_repeats(&heard, None, NOW, &mut Rng::new(seed), CANDIDATES));
        }
        assert!((sp / 200.0 - 29.5).abs() <= 1.5, "spread {}", sp / 200.0);
        assert!(fr / 200.0 > 33.0, "fresh {}", fr / 200.0);
        assert!(staleness(&[20], &heard, NOW) < 1e-6);
        assert!(staleness(&[0], &heard, NOW) > 0.9);
    }
}
