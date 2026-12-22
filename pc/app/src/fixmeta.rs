//! "Fix metadata": each song is looked up in the background (a few songs per MusicBrainz request,
//! asked again while it is overloaded),
//! the user reviews old → new with a tick per song, and only the ticked songs are written. Title,
//! artist and file names never change (see `mediadrop_core::fixmeta`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use mediadrop_core::fixmeta::{self, Edit, Found, Info, Song};
use mediadrop_core::model::Track;

/// One song with something to change.
pub struct Row {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub old: Info,
    pub found: Found,
    pub new_cover: Option<Vec<u8>>,
    /// Which fields would change.
    pub album: bool,
    pub year: bool,
    pub track_no: bool,
    pub cover: bool,
    /// Ticked by default only when sure (see `ticked`).
    pub keep: bool,
    pub thumbs: [Option<egui::ColorImage>; 2],
    pub textures: [Option<egui::TextureHandle>; 2],
}

impl Row {
    pub fn edit(&self) -> Edit {
        Edit::from_found(
            self.album.then_some(self.found.album.as_str()),
            if self.year { self.found.year } else { None },
            if self.track_no { self.found.track_no } else { None },
            if self.cover { self.new_cover.as_deref() } else { None },
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Looking { done: usize, total: usize, current: String },
    Review,
    Writing { done: usize, total: usize },
    Finished(String),
}

enum Msg {
    Progress(usize, usize, String),
    Row(Box<Row>),
    Unmatched,
    Unchanged,
    Error(String),
    Busy(u32),
    /// MusicBrainz could not be asked: this many songs were not looked up, and why.
    GaveUp(usize, String),
    Looked,
    Wrote(usize, usize),
    Written(usize, Vec<String>),
    Undone(Result<(usize, Vec<String>), String>),
}

pub struct Fix {
    pub open: bool,
    /// What is being fixed ("Rock", "the whole library", a song's title).
    pub scope: String,
    pub stage: Stage,
    pub rows: Vec<Row>,
    pub unmatched: usize,
    pub unchanged: usize,
    pub errors: Vec<String>,
    /// MusicBrainz is overloaded: refusals so far for the current request.
    pub busy: Option<u32>,
    /// Files written by the last fix (for "Undo last fix").
    pub undo_size: usize,
    pub undoing: bool,
    rx: Option<mpsc::Receiver<Msg>>,
    cancel: Arc<AtomicBool>,
    ctx: egui::Context,
}

/// A small square picture for the table.
fn thumb(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let side = img.width().min(img.height());
    let sq = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side).thumbnail(96, 96).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([sq.width() as usize, sq.height() as usize], sq.as_raw()))
}

/// Only what is surely right is ticked: no doubt about the record, and no album name replaced.
fn ticked(old: &Info, found: &Found) -> bool {
    fixmeta::sure(&old.album, found)
}

/// Compares what was found with what the file holds.
fn compare(t: &Track, found: Found) -> Msg {
    let old = match fixmeta::read_info(Path::new(&t.path)) {
        Ok(i) => i,
        Err(e) => return Msg::Error(format!("{}: {e}", t.title)),
    };
    let new_cover = fixmeta::cover(&found);
    let album = !found.album.is_empty() && found.album != old.album;
    let year = found.year.is_some() && found.year != old.year;
    let track_no = found.track_no.is_some() && found.track_no != old.track_no;
    let cover = new_cover.is_some() && new_cover != old.cover;
    if !(album || year || track_no || cover) {
        return Msg::Unchanged;
    }
    let keep = ticked(&old, &found);
    let thumbs = [old.cover.as_deref().and_then(thumb), new_cover.as_deref().and_then(thumb)];
    Msg::Row(Box::new(Row {
        path: t.path.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        old,
        found,
        new_cover,
        album,
        year,
        track_no,
        cover,
        keep,
        thumbs,
        textures: [None, None],
    }))
}

impl Fix {
    pub fn new(ctx: egui::Context, data_dir: &Path) -> Fix {
        Fix {
            open: false,
            scope: String::new(),
            stage: Stage::Review,
            rows: Vec::new(),
            unmatched: 0,
            unchanged: 0,
            errors: Vec::new(),
            busy: None,
            undo_size: fixmeta::last_fix_size(data_dir),
            undoing: false,
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
            ctx,
        }
    }

    pub fn working(&self) -> bool {
        matches!(self.stage, Stage::Looking { .. } | Stage::Writing { .. }) || self.undoing
    }

    /// Looks up `tracks` in the background and opens the review.
    pub fn start(&mut self, scope: String, tracks: Vec<Track>) {
        if self.working() {
            self.open = true;
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let total = tracks.len();
        self.open = true;
        self.scope = scope;
        self.stage = Stage::Looking { done: 0, total, current: String::new() };
        self.rows.clear();
        (self.unmatched, self.unchanged, self.busy) = (0, 0, None);
        self.errors.clear();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            for (n, part) in tracks.chunks(fixmeta::BATCH).enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let say = |i: usize, t: &Track| {
                    let _ = tx.send(Msg::Progress(i, total, format!("{} — {}", t.artist, t.title)));
                    ctx.request_repaint();
                };
                let first = n * fixmeta::BATCH;
                say(first, &part[0]);
                let songs: Vec<Song> = part.iter().map(|t| Song { title: t.title.clone(), artist: t.artist.clone(), duration_ms: t.duration_ms }).collect();
                let answers = fixmeta::lookup_many(&songs, &|| cancel.load(Ordering::Relaxed), &|n| {
                    let _ = tx.send(Msg::Busy(n));
                    ctx.request_repaint();
                });
                let answers = match answers {
                    Ok(a) => a,
                    Err(e) => {
                        if !cancel.load(Ordering::Relaxed) {
                            let _ = tx.send(Msg::GaveUp(total - first, e));
                        }
                        break;
                    }
                };
                for (i, (t, found)) in part.iter().zip(answers).enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    say(first + i, t);
                    if tx.send(found.map_or(Msg::Unmatched, |f| compare(t, f))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }
            let _ = tx.send(Msg::Looked);
            ctx.request_repaint();
        });
    }

    /// Stops a lookup (what was found so far stays for review) or closes the dialog.
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn close(&mut self) {
        if matches!(self.stage, Stage::Looking { .. }) {
            self.cancel();
            self.rx = None;
            self.stage = Stage::Review;
        }
        if !matches!(self.stage, Stage::Writing { .. }) {
            self.open = false;
            self.rows.clear();
        }
    }

    /// Writes the ticked rows (old tags saved for undo first).
    pub fn apply(&mut self, data_dir: PathBuf) {
        let todo: Vec<(String, Edit)> = self.rows.iter().filter(|r| r.keep).map(|r| (r.path.clone(), r.edit())).collect();
        if todo.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.stage = Stage::Writing { done: 0, total: todo.len() };
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let mut errors = Vec::new();
            let mut batch = match fixmeta::Batch::start(&data_dir) {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(Msg::Written(0, vec![format!("cannot keep the old tags: {e}")]));
                    return;
                }
            };
            for (i, (path, edit)) in todo.iter().enumerate() {
                if let Err(e) = batch.apply(Path::new(path), edit) {
                    let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    errors.push(format!("{name}: {e}"));
                }
                let _ = tx.send(Msg::Wrote(i + 1, todo.len()));
                ctx.request_repaint();
            }
            let n = batch.finish();
            let _ = tx.send(Msg::Written(n, errors));
            ctx.request_repaint();
        });
    }

    pub fn undo(&mut self, data_dir: PathBuf) {
        if self.working() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.undoing = true;
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Undone(fixmeta::undo_last(&data_dir)));
            ctx.request_repaint();
        });
    }

    /// Handles the worker's news. Returns a message to show when files changed on disk (the
    /// library must be read again).
    pub fn poll(&mut self, data_dir: &Path) -> Option<String> {
        let msgs: Vec<Msg> = self.rx.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        let mut changed = None;
        for m in msgs {
            match m {
                Msg::Progress(done, total, current) => self.stage = Stage::Looking { done, total, current },
                Msg::Row(r) => self.rows.push(*r),
                Msg::Unmatched => self.unmatched += 1,
                Msg::Unchanged => self.unchanged += 1,
                Msg::Error(e) => self.errors.push(e),
                Msg::Busy(s) => self.busy = (s > 0).then_some(s),
                Msg::GaveUp(n, e) => self.errors.push(format!("{n} song{} not looked up. {e}", if n == 1 { "" } else { "s" })),
                Msg::Looked => {
                    self.busy = None;
                    self.stage = Stage::Review;
                }
                Msg::Wrote(done, total) => self.stage = Stage::Writing { done, total },
                Msg::Written(n, errors) => {
                    self.undo_size = fixmeta::last_fix_size(data_dir);
                    let mut text = format!("Fixed {n} song{}", if n == 1 { "" } else { "s" });
                    if !errors.is_empty() {
                        text += &format!("; {} left as they were", errors.len());
                    }
                    self.errors = errors;
                    self.rows.clear();
                    self.stage = Stage::Finished(text.clone());
                    changed = Some(text);
                }
                Msg::Undone(r) => {
                    self.undoing = false;
                    self.undo_size = fixmeta::last_fix_size(data_dir);
                    changed = Some(match r {
                        Ok((n, e)) if e.is_empty() => format!("Undone: {n} song{} as before", if n == 1 { "" } else { "s" }),
                        Ok((n, e)) => format!("Undone for {n} songs; {} could not be: {}", e.len(), e.join("; ")),
                        Err(e) => format!("Nothing undone: {e}"),
                    });
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(old_album: &str) -> Row {
        Row {
            path: "a.mp3".into(),
            title: "t".into(),
            artist: "a".into(),
            old: Info { album: old_album.into(), year: Some(1990), track_no: None, cover: None },
            found: Found { album: "Real Album".into(), year: Some(1990), track_no: Some(4), release: "r".into(), group: "g".into(), doubt: None },
            new_cover: Some(vec![1, 2, 3]),
            album: true,
            year: false,
            track_no: true,
            cover: true,
            keep: true,
            thumbs: [None, None],
            textures: [None, None],
        }
    }

    #[test]
    fn a_doubtful_record_or_a_replaced_album_is_not_ticked() {
        let r = row("");
        assert!(ticked(&r.old, &r.found));
        assert!(!ticked(&r.old, &Found { doubt: Some("a soundtrack".into()), ..r.found.clone() }));
        assert!(!ticked(&row("My Album").old, &r.found));
        assert!(ticked(&row("REAL ALBUM").old, &r.found));
    }

    #[test]
    fn only_changed_fields_are_written() {
        let e = row("").edit();
        assert_eq!(Some(Some("Real Album".to_string())), e.album);
        assert_eq!(None, e.date, "the year was already right");
        assert_eq!(Some(Some(4)), e.track_no);
        assert_eq!(1, e.fronts.unwrap().len());
    }
}
