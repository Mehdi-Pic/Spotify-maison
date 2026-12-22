//! Player tests: play counting (the 30-second rule), the saved queue, the sleep timer.
//! The files don't exist: the output never plays them, time heard is added by hand.

use std::collections::{HashMap, HashSet};

use mediadrop_core::model::{Library, Playlist, Track};

use super::*;

/// The folder comes first: dropped last, once the player is gone.
fn player() -> (mediadrop_core::storage::TempDir, Player, Vec<String>) {
    let dir = mediadrop_core::storage::TempDir::new("player-test");
    let songs: Vec<Track> = ["One", "Two", "Three"]
        .iter()
        .map(|s| Track::new(format!("C:\\none\\{s}.mp3"), *s, "Artist", "", 200_000, None, 1, 1))
        .collect();
    let paths: Vec<String> = songs.iter().map(|t| t.path.clone()).collect();
    let playlist = Playlist { id: "C:\\none".into(), name: "none".into(), track_paths: paths.clone() };
    let tracks: HashMap<String, Track> = songs.into_iter().map(|t| (t.path.clone(), t)).collect();
    let mut p = Player::new(Engine::start(dir.join("cache")), &dir, 0.8);
    p.lib = Arc::new(Library::new("C:\\none", tracks, vec![playlist]));
    (dir, p, paths)
}

impl Player {
    /// Time heard, as if it played.
    fn hear(&mut self, ms: i64) {
        self.item_heard += ms;
        self.pending_ms += ms;
    }

    fn take_records(&mut self) -> Vec<Record> {
        self.commit();
        std::mem::take(&mut self.records)
    }
}

#[test]
fn a_play_counts_once_after_30_seconds() {
    let (_dir, mut p, paths) = player();
    p.play_paths(&paths, 0, "x", None, &HashSet::new());
    p.set_playing(false); // no wall-clock time from here
    p.take_records(); // the few ms it "played"
    p.hear(29_000);
    let r = p.take_records();
    assert_eq!(1, r.len());
    assert!(!r[0].counted, "29 s is not a play");
    assert_eq!(29_000, r[0].ms);
    p.hear(2_000);
    let r = p.take_records();
    assert!(r[0].counted, "30 s heard: it counts");
    p.hear(60_000);
    let r = p.take_records();
    assert!(!r[0].counted, "counted once per playing");
    let session = r[0].session;

    // The next song is a new listening.
    p.next();
    p.set_playing(false);
    p.take_records();
    p.hear(1_000);
    let r = p.take_records();
    assert_eq!(p.lib.tracks[&paths[1]].key, r[0].key);
    assert_ne!(session, r[0].session);
}

#[test]
fn the_queue_comes_back_paused_where_it_was() {
    let (dir, mut p, paths) = player();
    p.play_paths(&paths, 1, "from-here", None, &HashSet::new());
    p.seek(42_000);
    p.save_queue();
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("queue.json")).unwrap()).unwrap();
    assert_eq!(42_000, saved["pos"]);
    assert_eq!("mediadrop:from:from-here", saved["from"]);

    let mut q = Player::new(Engine::start(dir.join("cache2")), &dir, 0.8);
    q.lib = p.lib.clone();
    q.restore(&|p: &[String], s: usize| (0..p.len()).map(|i| (i + s) % p.len()).collect());
    assert_eq!(Some(paths[1].as_str()), q.current_path());
    assert_eq!(42_000, q.position_ms());
    assert!(!q.playing);
    assert_eq!("from-here", q.queue.from);
}

#[test]
fn sleep_timer_end_of_song_and_fade() {
    let (_dir, mut p, paths) = player();
    p.play_paths(&paths, 0, "x", None, &HashSet::new());
    assert!(p.preloaded.is_some(), "the next song is ready for a gapless start");
    p.set_sleep(Some(Sleep::EndOfSong));
    assert!(p.preloaded.is_none(), "end of song: nothing follows");
    p.set_sleep(None);
    assert!(p.preloaded.is_some());

    // The time is up: the fade starts, and after 8 seconds the music pauses.
    p.set_sleep(Some(Sleep::At(now_ms() - 1)));
    p.poll();
    assert!(p.fade < 1.0 && p.playing);
    p.fading = Some(Instant::now() - std::time::Duration::from_secs(9));
    p.poll();
    assert!(!p.playing);
    assert_eq!(None, p.sleep);
    assert_eq!(1.0, p.fade, "the volume is back for the next play");
}

#[test]
fn sleep_labels() {
    assert_eq!("End of song", Sleep::EndOfSong.label(0));
    assert_eq!("15 min", Sleep::At(15 * 60_000 - 1).label(0));
    assert_eq!("1 h 30 min", Sleep::At(90 * 60_000 - 1).label(0));
}

#[test]
fn media_keys_drive_the_player() {
    use souvlaki::{MediaControlEvent as E, MediaPosition};
    let (_dir, mut p, paths) = player();
    p.play_paths(&paths, 0, "x", None, &HashSet::new());
    assert!(p.playing);
    crate::media::apply(&mut p, E::Play); // already playing: no change
    assert!(p.playing);
    crate::media::apply(&mut p, E::Pause);
    assert!(!p.playing);
    crate::media::apply(&mut p, E::Pause); // already paused
    assert!(!p.playing);
    crate::media::apply(&mut p, E::Toggle);
    assert!(p.playing);
    crate::media::apply(&mut p, E::Next);
    assert_eq!(Some(paths[1].as_str()), p.current_path());
    crate::media::apply(&mut p, E::Previous);
    assert_eq!(Some(paths[0].as_str()), p.current_path());
    crate::media::apply(&mut p, E::SetPosition(MediaPosition(std::time::Duration::from_secs(42))));
    assert_eq!(42_000, p.position_ms());
    crate::media::apply(&mut p, E::Stop);
    assert!(!p.playing);
    crate::media::apply(&mut p, E::Raise); // not ours: nothing happens
    assert_eq!(Some(paths[0].as_str()), p.current_path());
}
