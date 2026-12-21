//! Lists of songs ready for display — playlists, artists, albums, search — ported from the
//! pure parts of `ui/MainViewModel.kt`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::model::*;
use crate::playlists::UserPlaylist;
use crate::text::{normalize, split_artists};

/// How a playlist page orders its songs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortMode {
    #[default]
    Custom,
    Title,
    Artist,
    Album,
    Added,
}

impl SortMode {
    pub const ALL: [SortMode; 5] = [SortMode::Custom, SortMode::Title, SortMode::Artist, SortMode::Album, SortMode::Added];

    pub fn label(self) -> &'static str {
        match self {
            SortMode::Custom => "Custom order",
            SortMode::Title => "Title",
            SortMode::Artist => "Artist",
            SortMode::Album => "Album",
            SortMode::Added => "Recently added",
        }
    }

    /// Name as stored in the prefs (same as the Kotlin enum names).
    pub fn name(self) -> &'static str {
        match self {
            SortMode::Custom => "Custom",
            SortMode::Title => "Title",
            SortMode::Artist => "Artist",
            SortMode::Album => "Album",
            SortMode::Added => "Added",
        }
    }

    pub fn of(name: Option<&str>) -> SortMode {
        SortMode::ALL.into_iter().find(|m| Some(m.name()) == name).unwrap_or_default()
    }
}

pub fn sort_tracks(tracks: Vec<Track>, mode: SortMode) -> Vec<Track> {
    let mut t = tracks;
    match mode {
        SortMode::Custom => {}
        SortMode::Title => t.sort_by_cached_key(|x| normalize(&x.title)),
        SortMode::Artist => t.sort_by_cached_key(|x| (normalize(&x.artist), normalize(&x.album), normalize(&x.title))),
        SortMode::Album => t.sort_by_cached_key(|x| {
            let a = normalize(&x.album);
            (if a.is_empty() { "\u{ffff}".to_string() } else { a }, normalize(&x.title))
        }),
        SortMode::Added => t.sort_by_key(|x| std::cmp::Reverse(x.modified)),
    }
    t
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Liked,
    All,
    Smart,
    Folder,
    User,
    Artist,
    Album,
}

/// A list of songs ready for display: a playlist, an artist, an album…
#[derive(Debug, Clone)]
pub struct PlaylistView {
    pub id: String,
    pub name: String,
    /// Every song, hidden ones included, in the chosen order.
    pub tracks: Vec<Track>,
    pub kind: ViewKind,
    pub hidden: Arc<HashSet<String>>,
    pub show_hidden: bool,
    pub sort: SortMode,
    /// Under the name on artist and album pages.
    pub subtitle: Option<String>,
}

impl PlaylistView {
    /// Made by the app (Liked, All Songs, artists…), not a folder or a playlist of the user.
    pub fn is_virtual(&self) -> bool {
        self.kind != ViewKind::Folder && self.kind != ViewKind::User
    }

    /// The songs play and shuffle use.
    pub fn playable(&self) -> Vec<Track> {
        self.tracks.iter().filter(|t| !self.hidden.contains(&t.path)).cloned().collect()
    }

    /// The songs listed on the playlist page.
    pub fn rows(&self) -> Vec<Track> {
        if self.show_hidden { self.tracks.clone() } else { self.playable() }
    }

    pub fn hidden_count(&self) -> usize {
        self.tracks.iter().filter(|t| self.hidden.contains(&t.path)).count()
    }

    pub fn total_ms(&self) -> i64 {
        self.tracks.iter().filter(|t| !self.hidden.contains(&t.path)).map(|t| t.duration_ms).sum()
    }

    /// Up to four distinct covers (for a mosaic).
    pub fn cover_keys(&self) -> Vec<String> {
        let playable: Vec<&Track> = self.tracks.iter().filter(|t| !self.hidden.contains(&t.path)).collect();
        let src: Vec<&Track> = if playable.is_empty() { self.tracks.iter().collect() } else { playable };
        let mut seen = HashSet::new();
        src.iter().filter_map(|t| t.cover_key.clone()).filter(|k| seen.insert(k.clone())).take(4).collect()
    }
}

/// The queue for tapping `index` in `rows`: hidden songs are left out, except a tapped hidden
/// song, which plays first and is followed by the visible songs listed after it.
/// Returns the queue and the start index in it.
pub fn queue_for(rows: &[Track], index: usize, hidden: &HashSet<String>) -> (Vec<Track>, usize) {
    let tapped = &rows[index];
    if hidden.contains(&tapped.path) {
        let mut q = vec![tapped.clone()];
        q.extend(rows[index + 1..].iter().filter(|t| !hidden.contains(&t.path)).cloned());
        return (q, 0);
    }
    let q: Vec<Track> = rows.iter().filter(|t| !hidden.contains(&t.path)).cloned().collect();
    let start = rows[..index].iter().filter(|t| !hidden.contains(&t.path)).count();
    (q, start)
}

/// Everything the page builders need.
pub struct Base<'a> {
    pub lib: &'a Library,
    /// One path per liked song, most recently liked first.
    pub liked: &'a [String],
    pub hidden: Arc<HashSet<String>>,
    pub show_hidden: bool,
    pub sorts: &'a std::collections::BTreeMap<String, String>,
}

impl Base<'_> {
    fn view(&self, id: &str, name: &str, tracks: Vec<Track>, kind: ViewKind, subtitle: Option<String>) -> PlaylistView {
        let sort = SortMode::of(self.sorts.get(id).map(String::as_str));
        PlaylistView {
            id: id.to_string(),
            name: name.to_string(),
            tracks: sort_tracks(tracks, sort),
            kind,
            hidden: self.hidden.clone(),
            show_hidden: self.show_hidden,
            sort,
            subtitle,
        }
    }
}

fn distinct_by_key<'a>(it: impl Iterator<Item = &'a Track>) -> Vec<&'a Track> {
    let mut seen = HashSet::new();
    it.filter(|t| seen.insert(t.key.clone())).collect()
}

pub fn build_playlists(b: &Base, users: &[UserPlaylist], plays: &HashMap<String, i64>) -> Vec<PlaylistView> {
    let lib = b.lib;
    let first = |k: &String| lib.first_of(k).cloned();
    // Songs in a playlist made in the app are no longer "Unsorted".
    let in_user: HashSet<&String> = users.iter().flat_map(|u| u.keys.iter()).collect();
    let mut out = Vec::new();
    out.push(b.view(LIKED_ID, "Liked Songs", b.liked.iter().filter_map(|p| lib.tracks.get(p).cloned()).collect(), ViewKind::Liked, None));
    out.push(b.view(ALL_SONGS_ID, "All Songs", lib.all_tracks().cloned().collect(), ViewKind::All, None));
    let mut latest: Vec<&Track> = lib.all_tracks().collect();
    latest.sort_by_key(|t| std::cmp::Reverse(t.modified));
    let latest: Vec<Track> = distinct_by_key(latest.into_iter()).into_iter().take(50).cloned().collect();
    out.push(b.view(RECENT_ADDED_ID, "Latest songs", latest, ViewKind::Smart, None));
    let mut played: Vec<(&String, &i64)> = plays.iter().filter(|(_, p)| **p > 0).collect();
    played.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let most: Vec<Track> = played.into_iter().filter_map(|(k, _)| first(k)).take(50).collect();
    out.push(b.view(MOST_PLAYED_ID, "Most played", most, ViewKind::Smart, None));
    for u in users {
        out.push(b.view(&u.id, &u.name, u.keys.iter().filter_map(first).collect(), ViewKind::User, None));
    }
    for p in &lib.playlists {
        let mut tracks: Vec<Track> = lib.tracks_of(p).cloned().collect();
        if p.id.ends_with(UNSORTED_SUFFIX) {
            tracks.retain(|t| !in_user.contains(&t.key));
            if tracks.is_empty() {
                continue;
            }
        }
        out.push(b.view(&p.id, &p.name, tracks, ViewKind::Folder, None));
    }
    out
}

pub fn build_artists(b: &Base) -> Vec<PlaylistView> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, (String, Vec<Track>)> = HashMap::new();
    for t in distinct_by_key(b.lib.all_tracks()) {
        let mut names = split_artists(&t.artist);
        if names.is_empty() {
            names.push("Unknown artist".into());
        }
        for a in names {
            let id = format!("{ARTIST_PREFIX}{}", normalize(&a));
            groups
                .entry(id.clone())
                .or_insert_with(|| {
                    order.push(id);
                    (a, Vec::new())
                })
                .1
                .push(t.clone());
        }
    }
    let mut out: Vec<PlaylistView> = order
        .into_iter()
        .map(|id| {
            let (name, tracks) = groups.remove(&id).unwrap();
            b.view(&id, &name, sort_tracks(tracks, SortMode::Album), ViewKind::Artist, Some("Artist".into()))
        })
        .collect();
    out.sort_by_cached_key(|v| normalize(&v.name));
    out
}

pub fn build_albums(b: &Base) -> Vec<PlaylistView> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, (String, Vec<Track>)> = HashMap::new();
    for t in distinct_by_key(b.lib.all_tracks()).into_iter().filter(|t| !t.album.trim().is_empty()) {
        let id = format!("{ALBUM_PREFIX}{}", normalize(&t.album));
        groups
            .entry(id.clone())
            .or_insert_with(|| {
                order.push(id);
                (t.album.clone(), Vec::new())
            })
            .1
            .push(t.clone());
    }
    let mut out: Vec<PlaylistView> = order
        .into_iter()
        .map(|id| {
            let (name, tracks) = groups.remove(&id).unwrap();
            let mut counts: Vec<(String, usize)> = Vec::new();
            for t in &tracks {
                let a = split_artists(&t.artist).into_iter().next().unwrap_or_else(|| t.artist.clone());
                match counts.iter_mut().find(|(n, _)| *n == a) {
                    Some(c) => c.1 += 1,
                    None => counts.push((a, 1)),
                }
            }
            // maxByOrNull keeps the first of equal counts.
            let mut artist = String::new();
            let mut best = 0;
            for (n, c) in counts {
                if c > best {
                    best = c;
                    artist = n;
                }
            }
            let subtitle = ["Album".to_string(), artist].into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" • ");
            b.view(&id, &name, tracks, ViewKind::Album, Some(subtitle))
        })
        .collect();
    out.sort_by_cached_key(|v| normalize(&v.name));
    out
}

/// Songs whose title, artist or album hold every word of the query.
pub fn search_tracks(lib: &Library, query: &str, hidden: &HashSet<String>, show_hidden: bool) -> Vec<Track> {
    let q = normalize(query);
    let terms: Vec<&str> = q.split(' ').filter(|s| !s.is_empty()).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    lib.all_tracks()
        .filter(|t| {
            let hay = normalize(&format!("{} {} {}", t.title, t.artist, t.album));
            terms.iter().all(|w| hay.contains(w)) && (show_hidden || !hidden.contains(&t.path))
        })
        .cloned()
        .collect()
}

/// Artists matching the search, shown above the songs.
pub fn search_artists<'a>(artists: &'a [PlaylistView], query: &str) -> Vec<&'a PlaylistView> {
    let n = normalize(query);
    if n.chars().count() < 2 {
        return Vec::new();
    }
    artists.iter().filter(|a| normalize(&a.name).contains(&n)).take(8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(n: i64) -> Track {
        Track::new(format!("/m/p/{n}.mp3"), format!("t{n}"), "a", "", 1000 * n, None, 1, 1)
    }

    fn names(l: &[Track]) -> Vec<String> {
        l.iter().map(|t| t.path.rsplit('/').next().unwrap().trim_end_matches(".mp3").to_string()).collect()
    }

    fn view(rows: &[Track], hidden: HashSet<String>, show: bool) -> PlaylistView {
        PlaylistView {
            id: "p".into(),
            name: "P".into(),
            tracks: rows.to_vec(),
            kind: ViewKind::Folder,
            hidden: Arc::new(hidden),
            show_hidden: show,
            sort: SortMode::Custom,
            subtitle: None,
        }
    }

    // Ported from QueueTest.kt
    #[test]
    fn visible_tap_skips_hidden_songs() {
        let rows: Vec<Track> = (0..6).map(t).collect();
        let hidden: HashSet<String> = [rows[1].path.clone(), rows[4].path.clone()].into();
        let (q, start) = queue_for(&rows, 3, &hidden);
        assert_eq!(vec!["0", "2", "3", "5"], names(&q));
        assert_eq!(2, start);
    }

    #[test]
    fn hidden_tap_plays_it_then_visible_songs_after_it() {
        let rows: Vec<Track> = (0..6).map(t).collect();
        let hidden: HashSet<String> = [rows[1].path.clone(), rows[4].path.clone()].into();
        let (q, start) = queue_for(&rows, 1, &hidden);
        assert_eq!(vec!["1", "2", "3", "5"], names(&q));
        assert_eq!(0, start);
    }

    #[test]
    fn playlist_view_counts_and_rows() {
        let rows: Vec<Track> = (0..6).map(t).collect();
        let hidden: HashSet<String> = [rows[0].path.clone(), rows[5].path.clone()].into();
        let shown = view(&rows, hidden.clone(), true);
        assert_eq!(6, shown.rows().len());
        assert_eq!(4, shown.playable().len());
        assert_eq!(2, shown.hidden_count());
        assert_eq!((1..=4).map(|i| 1000 * i).sum::<i64>(), shown.total_ms());
        let not_shown = view(&rows, hidden, false);
        assert_eq!(vec!["1", "2", "3", "4"], names(&not_shown.rows()));
        assert_eq!(2, not_shown.hidden_count());
    }

    // Ported from FeaturesTest.sorting
    #[test]
    fn sorting() {
        let mk = |title: &str, artist: &str, album: &str, modified: i64| {
            Track::new(format!("/m/{title}.mp3"), title, artist, album, 1000, None, 1, modified)
        };
        let list = vec![mk("b", "Zed", "", 3), mk("a", "Abba", "Gold", 1), mk("c", "Abba", "Arrival", 2)];
        let titles = |m| sort_tracks(list.clone(), m).iter().map(|t| t.title.clone()).collect::<Vec<_>>();
        assert_eq!(vec!["a", "b", "c"], titles(SortMode::Title));
        assert_eq!(vec!["c", "a", "b"], titles(SortMode::Artist));
        assert_eq!(vec!["c", "a", "b"], titles(SortMode::Album));
        assert_eq!(vec!["b", "c", "a"], titles(SortMode::Added));
        assert_eq!(list, sort_tracks(list.clone(), SortMode::Custom));
        assert_eq!(SortMode::Added, SortMode::of(Some("Added")));
        assert_eq!(SortMode::Custom, SortMode::of(Some("nope")));
    }

    fn library() -> Library {
        let a = Track::new("C:\\m\\Road\\a.mp3", "Alpha", "Daft Punk & Stromae", "Discovery", 1000, None, 1, 5);
        let b = Track::new("C:\\m\\Road\\b.mp3", "Beta", "Daft Punk", "Discovery", 2000, None, 1, 9);
        let c = Track::new("C:\\m\\c.mp3", "Gamma", "Angèle", "", 3000, None, 1, 1);
        let d = Track::new("C:\\m\\d.mp3", "Delta", "Angèle", "", 4000, None, 1, 2);
        let all = [&a, &b, &c, &d];
        Library::new(
            "C:\\m",
            all.iter().map(|t| (t.path.clone(), (*t).clone())).collect(),
            vec![
                Playlist { id: "C:\\m\\Road".into(), name: "Road".into(), track_paths: vec![a.path.clone(), b.path.clone()] },
                Playlist { id: "C:\\m#unsorted".into(), name: "Unsorted".into(), track_paths: vec![c.path.clone(), d.path.clone()] },
            ],
        )
    }

    #[test]
    fn pages_are_built() {
        let lib = library();
        let sorts = Default::default();
        let liked = vec!["C:\\m\\c.mp3".to_string()];
        let b = Base { lib: &lib, liked: &liked, hidden: Arc::new(HashSet::new()), show_hidden: true, sorts: &sorts };
        let users = vec![UserPlaylist { id: "u:1".into(), name: "Mine".into(), keys: vec![lib.tracks["C:\\m\\c.mp3"].key.clone()], created: 0, modified: 0 }];
        let plays: HashMap<String, i64> = [(lib.tracks["C:\\m\\d.mp3"].key.clone(), 3), (lib.tracks["C:\\m\\Road\\a.mp3"].key.clone(), 5)].into();
        let pl = build_playlists(&b, &users, &plays);
        let ids: Vec<&str> = pl.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(vec![LIKED_ID, ALL_SONGS_ID, RECENT_ADDED_ID, MOST_PLAYED_ID, "u:1", "C:\\m\\Road", "C:\\m#unsorted"], ids);
        assert_eq!(vec!["Alpha", "Delta"], pl[3].tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>());
        assert_eq!(vec!["Beta", "Alpha", "Delta", "Gamma"], pl[2].tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>());
        // Gamma is in an app playlist: no longer unsorted.
        assert_eq!(vec!["Delta"], pl[6].tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>());

        let artists = build_artists(&b);
        assert_eq!(vec!["Angèle", "Daft Punk", "Stromae"], artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>());
        assert_eq!("artist:daft punk", artists[1].id);
        assert_eq!(2, artists[1].tracks.len());
        let albums = build_albums(&b);
        assert_eq!(1, albums.len());
        assert_eq!(Some("Album • Daft Punk".to_string()), albums[0].subtitle);

        let found = search_tracks(&lib, "angele del", &HashSet::new(), true);
        assert_eq!(vec!["Delta"], found.iter().map(|t| t.title.as_str()).collect::<Vec<_>>());
        assert!(search_tracks(&lib, " !! ", &HashSet::new(), true).is_empty());
        assert_eq!(1, search_artists(&artists, "stro").len());
        assert!(search_artists(&artists, "s").is_empty());
    }
}
