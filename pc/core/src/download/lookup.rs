//! Album, year, track number and cover for a song being downloaded, looked up while the audio
//! comes in, with the rules of "Fix metadata" (`crate::fixmeta`) and only when they are sure.
//! A download never fails because of it and waits at most [`SHORT_WAIT`] for it; what comes later
//! is written by [`Pending`]'s owner through the usual safe writer.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::fixmeta::{self, Edit, Found, Song};

/// How long a downloaded song waits for its album before it is saved as it is.
pub const SHORT_WAIT: Duration = Duration::from_secs(4);

/// Where the lookup of a song stands, for the downloads list.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Look {
    /// Switched off.
    #[default]
    Off,
    Looking,
    /// Saved without it: the lookup goes on.
    Later,
    /// Written: "Violator, 1990".
    Written(String),
    /// No sure match: the album and picture of the source stay.
    Nothing,
}

impl Look {
    /// The few words in the downloads list.
    pub fn text(&self) -> Option<String> {
        match self {
            Look::Off | Look::Nothing => None,
            Look::Looking => Some("looking up the album".into()),
            Look::Later => Some("album still being looked up".into()),
            Look::Written(what) => Some(format!("album: {what}")),
        }
    }
}

/// [`Look`], shared with the downloads list.
#[derive(Clone, Default)]
pub struct Status(Arc<Mutex<Look>>);

impl Status {
    pub fn get(&self) -> Look {
        self.0.lock().unwrap().clone()
    }
    pub fn set(&self, l: Look) {
        *self.0.lock().unwrap() = l;
    }
}

/// A sure match and its cover.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub found: Found,
    pub cover: Option<Vec<u8>>,
}

type Answer = Result<Option<Match>, String>;

/// A lookup going on in its own thread. Dropping it stops it.
pub struct Lookup {
    pub status: Status,
    length: Option<mpsc::Sender<i64>>,
    answer: mpsc::Receiver<Answer>,
    stop: Arc<AtomicBool>,
}

impl Drop for Lookup {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Lookup {
    /// `duration_ms`: the length the source announces (0: unknown); the file's own decides.
    pub fn start(title: &str, artist: &str, duration_ms: i64) -> Lookup {
        let (length, lengths) = mpsc::channel::<i64>();
        let (tx, answer) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let status = Status::default();
        status.set(Look::Looking);
        let (s, song) = (stop.clone(), Song { title: title.into(), artist: artist.into(), duration_ms });
        std::thread::spawn(move || {
            let stop = || s.load(Ordering::Relaxed);
            let early = (song.duration_ms > 0).then(|| fixmeta::ask(&song, &stop));
            let mut cover = None;
            if let Some(Ok(a)) = &early
                && let Some(f) = fixmeta::choose(&song, &a.answer, &a.details).filter(|f| f.doubt.is_none())
                && !stop()
            {
                cover = Some((f.release.clone(), fixmeta::cover(&f)));
            }
            let Ok(duration_ms) = lengths.recv() else { return };
            let song = Song { duration_ms, ..song };
            let found = match early {
                Some(Ok(a)) => fixmeta::settle(a, &song, &stop),
                // It gave up while the song downloaded: not again right now.
                Some(Err(e)) => Err(e),
                None => fixmeta::ask(&song, &stop).map(|a| fixmeta::choose(&song, &a.answer, &a.details)),
            };
            let _ = tx.send(found.map(|f| {
                f.filter(|f| f.doubt.is_none()).map(|f| Match {
                    cover: match cover {
                        Some((release, c)) if release == f.release => c,
                        _ => fixmeta::cover(&f),
                    },
                    found: f,
                })
            }));
        });
        Lookup { status, length: Some(length), answer, stop }
    }

    /// The file's own length, once the audio is there.
    pub fn set_length(&mut self, ms: i64) {
        if let Some(l) = self.length.take() {
            let _ = l.send(ms);
        }
    }

    /// The answer, or None when it takes longer than `wait` (or `cancel` says stop).
    pub fn wait(&self, wait: Duration, cancel: &dyn Fn() -> bool) -> Option<Answer> {
        let until = std::time::Instant::now() + wait;
        while !cancel() {
            match self.answer.recv_timeout(Duration::from_millis(50)) {
                Ok(a) => return Some(a),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Some(Err("the lookup stopped".into())),
                Err(mpsc::RecvTimeoutError::Timeout) if std::time::Instant::now() >= until => return None,
                Err(_) => {}
            }
        }
        None
    }
}

/// A song saved before its album was found, kept on disk so that closing the app or being
/// offline only delays it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
}

/// What to write into `path` for `m`, or None when nothing would change or it is not sure enough
/// (it would replace another album name).
pub fn edit_for(path: &Path, m: &Match) -> Result<Option<Edit>, String> {
    let old = fixmeta::read_info(path)?;
    if !fixmeta::sure(&old.album, &m.found) {
        return Ok(None);
    }
    let f = &m.found;
    let e = Edit::from_found(
        (!f.album.is_empty() && f.album != old.album).then_some(f.album.as_str()),
        f.year.filter(|_| f.year != old.year),
        f.track_no.filter(|_| f.track_no != old.track_no),
        m.cover.as_deref().filter(|_| m.cover != old.cover),
    );
    Ok((e.album.is_some() || e.date.is_some() || e.track_no.is_some() || e.fronts.is_some()).then_some(e))
}

/// "Violator, 1990".
pub fn describe(f: &Found) -> String {
    match f.year {
        Some(y) => format!("{}, {y}", f.album),
        None => f.album.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(album: &str, doubt: Option<&str>) -> Match {
        Match {
            found: Found { album: album.into(), year: Some(1990), track_no: Some(6), release: "r".into(), group: "g".into(), doubt: doubt.map(str::to_string) },
            cover: None,
        }
    }

    #[test]
    fn only_a_sure_album_is_written_and_only_what_changes() {
        let dir = crate::storage::TempDir::new("lookup");
        let p = dir.join("Depeche Mode - Enjoy the Silence.mp3");
        let mut mp3 = Vec::new();
        for _ in 0..190 {
            let mut frame = vec![0u8; 417];
            frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
            mp3.extend(frame);
        }
        let tagged = |album: &str| std::fs::write(&p, crate::download::id3::retag(&mp3, "Enjoy the Silence", "Depeche Mode", album, None)).unwrap();
        tagged("");
        let key = crate::scanner::identity(&p);
        let e = edit_for(&p, &m("Violator", None)).unwrap().unwrap();
        fixmeta::write(&p, &e).unwrap();
        let i = fixmeta::read_info(&p).unwrap();
        assert_eq!(("Violator", Some(1990), Some(6)), (i.album.as_str(), i.year, i.track_no));
        assert_eq!(key, crate::scanner::identity(&p));
        assert!(edit_for(&p, &m("Violator", None)).unwrap().is_none(), "nothing left to change: not offered again");
        assert!(edit_for(&p, &m("Violator", Some("a soundtrack"))).unwrap().is_none());
        tagged("The Best Of");
        assert!(edit_for(&p, &m("Violator", None)).unwrap().is_none(), "another album name is not replaced");
        tagged("VIOLATOR");
        assert!(edit_for(&p, &m("Violator", None)).unwrap().is_some());
    }

    #[test]
    fn an_unknown_artist_ends_at_once_and_a_dropped_lookup_stops() {
        let mut l = Lookup::start("Song", "", 0);
        assert_eq!(None, l.wait(Duration::from_millis(100), &|| false), "the length is not known yet");
        l.set_length(200_000);
        assert_eq!(Some(Ok(None)), l.wait(Duration::from_secs(5), &|| false));
        let stop = Lookup::start("Song", "", 0).stop.clone();
        assert!(stop.load(Ordering::Relaxed));
    }
}
