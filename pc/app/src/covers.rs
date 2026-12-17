//! Cover textures, decoded on background threads and uploaded on first use.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use egui::{ColorImage, TextureHandle, TextureOptions};
use mediadrop_core::covers::CoverStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Size {
    /// The stored 128 px thumbnail (rows, small tiles).
    Thumb,
    /// Downscaled to [`MEDIUM_PX`] when decoded (cards on Home, artist and album grids).
    Medium,
    /// The full cover (Now playing panel, page headers).
    Large,
}

/// Longest side of a medium cover, in pixels: cards are drawn at up to ~200 points.
pub const MEDIUM_PX: u32 = 320;

/// The size to load for a cover drawn `px` physical pixels wide.
pub fn size_for(px: f32) -> Size {
    if px <= 140.0 {
        Size::Thumb
    } else if px <= MEDIUM_PX as f32 {
        Size::Medium
    } else {
        Size::Large
    }
}

/// Covers kept as textures, per size; the least recently drawn go first (one is reloaded from
/// disk when needed again). About 0.4 MB per medium cover and 1.4 MB per large one.
const KEEP_MEDIUM: usize = 60;
const KEEP_LARGE: usize = 6;
const KEEP_THUMB: usize = 600;

enum State {
    Loading,
    Ready(TextureHandle),
    Missing,
}

pub struct Covers {
    pub store: CoverStore,
    map: HashMap<(String, Size), (State, u64)>,
    /// Frames seen (for "least recently drawn").
    frame: u64,
    tx: Sender<(String, Size)>,
    rx: Receiver<(String, Size, Option<ColorImage>)>,
}

impl Covers {
    pub fn new(store: CoverStore, ctx: egui::Context) -> Self {
        let (req_tx, req_rx) = channel::<(String, Size)>();
        let (res_tx, res_rx) = channel();
        let req_rx = Arc::new(Mutex::new(req_rx));
        for _ in 0..3 {
            let req_rx = req_rx.clone();
            let res_tx = res_tx.clone();
            let store = store.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || loop {
                let msg = req_rx.lock().unwrap().recv();
                let Ok((key, size)) = msg else { break };
                let file = match size {
                    Size::Thumb => store.ensure_thumb(&key),
                    Size::Medium | Size::Large => Some(store.file(&key)),
                };
                let img = file.and_then(|f| image::open(f).ok()).map(|img| {
                    let img = if size == Size::Medium && img.width().max(img.height()) > MEDIUM_PX {
                        img.resize(MEDIUM_PX, MEDIUM_PX, image::imageops::FilterType::Triangle)
                    } else {
                        img
                    };
                    let rgba = img.to_rgba8();
                    ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
                });
                if res_tx.send((key, size, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            });
        }
        Covers { store, map: HashMap::new(), frame: 0, tx: req_tx, rx: res_rx }
    }

    /// Takes the decoded images in (call once per frame).
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        while let Ok((key, size, img)) = self.rx.try_recv() {
            let state = match img {
                Some(img) => State::Ready(ctx.load_texture(format!("cover-{key}-{size:?}"), img, TextureOptions::LINEAR)),
                None => State::Missing,
            };
            let used = self.map.get(&(key.clone(), size)).map_or(self.frame, |e| e.1);
            self.map.insert((key, size), (state, used));
        }
        for (size, keep) in [(Size::Thumb, KEEP_THUMB), (Size::Medium, KEEP_MEDIUM), (Size::Large, KEEP_LARGE)] {
            self.evict(size, keep);
        }
    }

    /// Drops the least recently drawn textures of a size beyond `keep` (never one drawn in the
    /// last two frames).
    fn evict(&mut self, size: Size, keep: usize) {
        let mut ready: Vec<(u64, String)> =
            self.map.iter().filter(|((_, s), (st, _))| *s == size && matches!(st, State::Ready(_))).map(|((k, _), (_, used))| (*used, k.clone())).collect();
        if ready.len() <= keep {
            return;
        }
        ready.sort();
        let extra = ready.len() - keep;
        for (used, key) in ready.into_iter().take(extra) {
            if used + 2 < self.frame {
                self.map.remove(&(key, size));
            }
        }
    }

    /// The texture of a cover, or None while it loads (or when there is none).
    pub fn get(&mut self, key: Option<&str>, size: Size) -> Option<TextureHandle> {
        let key = key?;
        let frame = self.frame;
        match self.map.get_mut(&(key.to_string(), size)) {
            Some((State::Ready(t), used)) => {
                *used = frame;
                Some(t.clone())
            }
            Some((State::Loading | State::Missing, _)) => {
                // A bigger cover still loading: show a smaller one meanwhile.
                for smaller in [Size::Medium, Size::Thumb] {
                    if smaller < size
                        && let Some((State::Ready(t), used)) = self.map.get_mut(&(key.to_string(), smaller))
                    {
                        *used = frame;
                        return Some(t.clone());
                    }
                }
                None
            }
            None => {
                self.map.insert((key.to_string(), size), (State::Loading, frame));
                let _ = self.tx.send((key.to_string(), size));
                None
            }
        }
    }

    /// Forgets covers no longer used (after a rescan).
    pub fn retain(&mut self, used: &std::collections::HashSet<String>) {
        self.map.retain(|(k, _), _| used.contains(k));
    }
}
