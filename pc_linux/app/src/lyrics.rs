//! Lyrics of the song playing, looked up on a worker thread (cache first, then LRCLIB).

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

use mediadrop_core::lyrics::{Lyrics, LyricsStore};
use mediadrop_core::model::Track;

pub struct LyricsPane {
    dir: PathBuf,
    /// Key of the song the pane is for.
    pub key: String,
    /// None while looking.
    pub state: Option<Lyrics>,
    /// Line the view last scrolled to.
    pub scrolled: Option<usize>,
    tx: Sender<(String, Lyrics)>,
    rx: Receiver<(String, Lyrics)>,
}

impl LyricsPane {
    pub fn new(dir: PathBuf) -> Self {
        let (tx, rx) = channel();
        LyricsPane { dir, key: String::new(), state: None, scrolled: None, tx, rx }
    }

    /// Starts looking for `t`'s lyrics unless they are already shown.
    pub fn want(&mut self, t: &Track, ctx: &egui::Context) {
        if t.key == self.key {
            return;
        }
        self.key = t.key.clone();
        self.scrolled = None;
        let store = LyricsStore::new(&self.dir);
        self.state = store.cached(&t.key);
        if self.state.is_some() {
            return;
        }
        let (t, tx, ctx) = (t.clone(), self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let l = store.get(&t);
            let _ = tx.send((t.key, l));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        while let Ok((key, l)) = self.rx.try_recv() {
            if key == self.key {
                self.state = Some(l);
            }
        }
    }

    /// "Try again" after a failure.
    pub fn retry(&mut self) {
        self.key.clear();
    }
}
