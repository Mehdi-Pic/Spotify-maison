//! Songs downloaded before their album was found (MusicBrainz overloaded, no internet…), and songs
//! that came from the phone without one: the
//! lookup goes on here, also after the app was closed, and what is sure is written with the same
//! safe writer as "Fix metadata".

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use mediadrop_core::download::lookup::{describe, edit_for, Look, Lookup, Match, Pending, Status};
use mediadrop_core::fixmeta;

/// Between two rounds over the songs that got no answer.
const AGAIN: Duration = Duration::from_secs(10 * 60);

type Item = (Pending, Option<Lookup>, Status);

pub struct LateAlbums {
    tx: Sender<Item>,
    changed: Receiver<String>,
    /// No file is written while a sync or a fix is at work.
    pub hold: Arc<AtomicBool>,
}

fn list_file(dir: &Path) -> PathBuf {
    dir.join("albums-later.json")
}

fn save(dir: &Path, items: &[Item]) {
    let list: Vec<&Pending> = items.iter().map(|i| &i.0).collect();
    if list.is_empty() {
        let _ = std::fs::remove_file(list_file(dir));
    } else if let Ok(b) = serde_json::to_vec_pretty(&list) {
        let _ = mediadrop_core::storage::write_atomic(&list_file(dir), &b);
    }
}

impl LateAlbums {
    pub fn start(ctx: egui::Context, dir: PathBuf, on: bool) -> LateAlbums {
        let (tx, rx) = channel::<Item>();
        let (changed_tx, changed) = channel();
        let hold = Arc::new(AtomicBool::new(false));
        let h = hold.clone();
        std::thread::Builder::new()
            .name("late-albums".into())
            .spawn(move || {
                let kept: Vec<Pending> = std::fs::read(list_file(&dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
                let mut items: Vec<Item> = if on { kept.into_iter().map(|p| (p, None, Status::default())).collect() } else { Vec::new() };
                loop {
                    let mut i = 0;
                    while i < items.len() {
                        // Newly downloaded songs join the round.
                        items.extend(rx.try_iter());
                        save(&dir, &items);
                        let (p, look, status) = &mut items[i];
                        match one(&dir, p, look.take(), &h) {
                            Ok(what) => {
                                if what.is_some() {
                                    let _ = changed_tx.send(p.path.clone());
                                }
                                status.set(what.map_or(Look::Nothing, Look::Written));
                                ctx.request_repaint();
                                items.remove(i);
                                save(&dir, &items);
                            }
                            // MusicBrainz cannot be asked now: the others would not do better.
                            Err(_) if items[i + 1..].iter().all(|x| x.1.is_none()) => break,
                            Err(_) => i += 1,
                        }
                    }
                    let next = if items.is_empty() { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(AGAIN) };
                    match next {
                        Ok(x) => items.push(x),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })
            .expect("late albums thread");
        LateAlbums { tx, changed, hold }
    }

    pub fn add(&self, p: Pending, look: Lookup) {
        let status = look.status.clone();
        status.set(Look::Later);
        let _ = self.tx.send((p, Some(look), status));
    }

    /// A song copied from the phone without its album: the phone may have saved it before the
    /// answer came, or have the lookup off. An album it finds itself is the same one.
    pub fn arrived(&self, p: Pending) {
        let _ = self.tx.send((p, None, Status::default()));
    }

    /// Files written since the last call.
    pub fn poll(&self) -> Vec<String> {
        self.changed.try_iter().collect()
    }
}

/// Finishes one song: what was written, None when there is nothing sure; an error to try later.
fn one(dir: &Path, p: &Pending, look: Option<Lookup>, hold: &AtomicBool) -> Result<Option<String>, String> {
    let path = Path::new(&p.path);
    if !path.exists() {
        return Ok(None);
    }
    let look = look.unwrap_or_else(|| {
        let mut l = Lookup::start(&p.title, &p.artist, 0);
        l.set_length(p.duration_ms);
        l
    });
    let m: Option<Match> = look.wait(Duration::from_secs(600), &|| false).unwrap_or_else(|| Err("no answer".into()))?;
    let Some(m) = m else { return Ok(None) };
    while hold.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(500));
    }
    // Read again now: the file may have been fixed or deleted meanwhile.
    if !path.exists() {
        return Ok(None);
    }
    let Some(edit) = edit_for(path, &m)? else { return Ok(None) };
    let mut batch = fixmeta::Batch::start_auto(dir)?;
    let r = batch.apply(path, &edit);
    batch.finish();
    r.map(|_| Some(describe(&m.found)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_survives_a_restart_and_goes_when_empty() {
        let dir = mediadrop_core::storage::TempDir::new("late-albums");
        let p = Pending { path: "a.mp3".into(), title: "T".into(), artist: "A".into(), duration_ms: 1 };
        save(&dir, &[(p.clone(), None, Status::default())]);
        let back: Vec<Pending> = serde_json::from_slice(&std::fs::read(list_file(&dir)).unwrap()).unwrap();
        assert_eq!(vec![p], back);
        save(&dir, &[]);
        assert!(!list_file(&dir).exists());
    }

    #[test]
    fn a_deleted_song_is_forgotten_without_asking() {
        let dir = mediadrop_core::storage::TempDir::new("late-gone");
        let p = Pending { path: dir.join("gone.mp3").to_string_lossy().into_owned(), title: "T".into(), artist: "A".into(), duration_ms: 1 };
        assert_eq!(Ok(None), one(&dir, &p, None, &AtomicBool::new(false)));
    }
}
