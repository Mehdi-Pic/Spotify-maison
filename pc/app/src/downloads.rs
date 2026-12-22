//! The download dialog's state and the download queue: one yt-dlp job at a time on a worker
//! thread (port of the Android download popup and `DownloadQueue`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mediadrop_core::download::links::{self, LinkContent};
use mediadrop_core::download::lookup::{Look, Lookup as AlbumLookup, Pending, Status};
use mediadrop_core::download::queue::{DownloadJob, DownloadTarget, JobState};
use mediadrop_core::download::ytdlp::{self, Tools};
use mediadrop_core::download::{ytmusic, DownloadItem, SongResult};

/// What the dialog shows above the downloads list.
#[derive(Debug, Clone, PartialEq)]
pub enum Preview {
    None,
    Reading(String),
    LinkFailed(String),
    Song { item: DownloadItem, from_link: bool },
    Collection { name: String, cover_url: String, items: Vec<DownloadItem>, total: usize },
}

enum Lookup {
    Search(Result<Vec<SongResult>, String>),
    Link(Result<LinkContent, String>),
}

pub struct Downloads {
    // ---- Dialog
    pub open: bool,
    pub query: String,
    pub results: Vec<SongResult>,
    pub preview: Preview,
    pub searching: bool,
    pub search_error: Option<String>,
    /// Key of the chosen target ([`DownloadTarget::key`]); None = the first one.
    pub target: Option<String>,
    pub focus: bool,
    /// The "Save to" list is open.
    pub picking: bool,
    pub covers: WebCovers,
    due: Option<(Instant, String, bool)>,
    generation: u64,
    lookup_tx: Sender<(u64, String, Lookup)>,
    lookup_rx: Receiver<(u64, String, Lookup)>,
    // ---- Queue
    pub jobs: Arc<Mutex<Vec<DownloadJob>>>,
    next_id: u64,
    running: Option<(u64, Arc<AtomicBool>)>,
    done_tx: Sender<(u64, Result<PathBuf, String>, Option<AlbumLookup>)>,
    done_rx: Receiver<(u64, Result<PathBuf, String>, Option<AlbumLookup>)>,
    /// How each job's album lookup goes.
    looks: std::collections::HashMap<u64, Status>,
    /// Songs saved before their album was found.
    pub late: Vec<(Pending, AlbumLookup)>,
    work: PathBuf,
    ctx: egui::Context,
}

impl Downloads {
    pub fn new(ctx: egui::Context, work: PathBuf) -> Self {
        let (lookup_tx, lookup_rx) = channel();
        let (done_tx, done_rx) = channel();
        Downloads {
            open: false,
            query: String::new(),
            results: Vec::new(),
            preview: Preview::None,
            searching: false,
            search_error: None,
            target: None,
            focus: false,
            picking: false,
            covers: WebCovers::default(),
            due: None,
            generation: 0,
            lookup_tx,
            lookup_rx,
            jobs: Arc::new(Mutex::new(Vec::new())),
            next_id: 1,
            running: None,
            done_tx,
            done_rx,
            looks: Default::default(),
            late: Vec::new(),
            work,
            ctx,
        }
    }

    // ---- Dialog --------------------------------------------------------------------------------

    /// Typing searches after a short pause; `now` searches at once (Enter, pasted links).
    pub fn set_query(&mut self, q: &str, now: bool) {
        self.query = q.to_string();
        self.generation += 1;
        let text = q.trim().to_string();
        let url = links::find_url(&text);
        if url.is_none() && text.chars().count() < 2 {
            self.searching = false;
            self.due = None;
            return;
        }
        let wait = if now || url.is_some() { Duration::ZERO } else { Duration::from_millis(500) };
        self.due = Some((Instant::now() + wait, text, url.is_some()));
        self.ctx.request_repaint_after(wait);
    }

    /// Starts a lookup that is due. `tools` is None when yt-dlp is missing.
    pub fn poll_dialog(&mut self, tools: Option<&Tools>) {
        if let Some((at, text, is_link)) = self.due.clone()
            && Instant::now() >= at
        {
            self.due = None;
            self.searching = true;
            self.search_error = None;
            let generation = self.generation;
            let tx = self.lookup_tx.clone();
            let ctx = self.ctx.clone();
            if is_link {
                let url = links::find_url(&text).unwrap_or(text);
                self.results.clear();
                self.preview = Preview::Reading(url.clone());
                let tools = tools.cloned();
                std::thread::spawn(move || {
                    let probe = |u: &str| match &tools {
                        Some(t) => ytdlp::probe(t, u),
                        None => Err("yt-dlp is needed to read this link".to_string()),
                    };
                    let r = links::resolve(&url, &probe);
                    let _ = tx.send((generation, url, Lookup::Link(r)));
                    ctx.request_repaint();
                });
            } else {
                std::thread::spawn(move || {
                    let r = ytmusic::search(&text);
                    let _ = tx.send((generation, text, Lookup::Search(r)));
                    ctx.request_repaint();
                });
            }
        }
        while let Ok((generation, text, r)) = self.lookup_rx.try_recv() {
            if generation != self.generation {
                continue;
            }
            self.searching = false;
            match r {
                Lookup::Link(Ok(LinkContent::Single(item))) => {
                    self.preview = Preview::Song { item, from_link: true };
                    self.target = None;
                }
                Lookup::Link(Ok(LinkContent::Collection { name, cover_url, items, total })) => {
                    self.preview = Preview::Collection { name, cover_url, items, total };
                    self.target = None;
                }
                Lookup::Link(Err(e)) => self.preview = Preview::LinkFailed(e),
                Lookup::Search(Ok(found)) => {
                    self.preview = found.first().map(|s| Preview::Song { item: s.to_item(), from_link: false }).unwrap_or(Preview::None);
                    if found.is_empty() {
                        self.search_error = Some(format!("Nothing found for “{text}”"));
                    }
                    self.results = found;
                }
                Lookup::Search(Err(_)) => self.search_error = Some("Search failed. Check the internet connection.".into()),
            }
        }
    }

    pub fn select(&mut self, s: &SongResult) {
        self.preview = Preview::Song { item: s.to_item(), from_link: false };
    }

    /// Ready for the next song once a download is queued.
    pub fn reset_search(&mut self) {
        self.generation += 1;
        self.due = None;
        self.query.clear();
        self.results.clear();
        self.preview = Preview::None;
        self.search_error = None;
        self.searching = false;
        self.picking = false;
    }

    // ---- Queue ---------------------------------------------------------------------------------

    pub fn enqueue(&mut self, items: Vec<DownloadItem>, target: DownloadTarget, force: bool) {
        let mut jobs = self.jobs.lock().unwrap();
        for item in items {
            jobs.push(DownloadJob { id: self.next_id, item, target: target.clone(), force, state: JobState::Queued });
            self.next_id += 1;
        }
        self.ctx.request_repaint();
    }

    pub fn snapshot(&self) -> Vec<DownloadJob> {
        self.jobs.lock().unwrap().clone()
    }

    fn update(&self, id: u64, f: impl FnOnce(&mut DownloadJob)) {
        if let Some(j) = self.jobs.lock().unwrap().iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }

    pub fn cancel(&mut self, id: u64) {
        self.update(id, |j| {
            if !j.finished() {
                j.state = JobState::Cancelled;
            }
        });
        if let Some((rid, flag)) = &self.running
            && *rid == id
        {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel_all(&mut self) {
        let ids: Vec<u64> = self.jobs.lock().unwrap().iter().filter(|j| !j.finished()).map(|j| j.id).collect();
        ids.into_iter().for_each(|id| self.cancel(id));
    }

    /// Tries a failed download again.
    pub fn retry(&mut self, id: u64) {
        self.update(id, |j| {
            if matches!(j.state, JobState::Failed { .. }) {
                j.state = JobState::Queued;
            }
        });
        self.ctx.request_repaint();
    }

    pub fn clear_finished(&mut self) {
        self.jobs.lock().unwrap().retain(|j| !j.finished());
    }

    /// The next queued job, if none is running.
    pub fn next_queued(&self) -> Option<DownloadJob> {
        if self.running.is_some() {
            return None;
        }
        self.jobs.lock().unwrap().iter().find(|j| j.state == JobState::Queued).cloned()
    }

    pub fn skip(&self, id: u64, reason: String) {
        self.update(id, |j| j.state = JobState::Skipped { reason });
    }

    pub fn fail(&self, id: u64, reason: String) {
        self.update(id, |j| j.state = JobState::Failed { reason });
    }

    /// How the album lookup of a job goes.
    pub fn look(&self, id: u64) -> Look {
        self.looks.get(&id).map(Status::get).unwrap_or_default()
    }

    /// Runs `job` on a worker thread, into `folder`; `album`: look its album up meanwhile.
    pub fn start(&mut self, job: &DownloadJob, tools: Tools, folder: PathBuf, album: bool) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some((job.id, cancel.clone()));
        self.update(job.id, |j| j.state = JobState::Running { progress: 0.0, stage: "Preparing…".into() });
        let (jobs, tx, ctx, id, item) = (self.jobs.clone(), self.done_tx.clone(), self.ctx.clone(), job.id, job.item.clone());
        let work = self.work.join(format!("dl{id}"));
        let mut look = album.then(|| AlbumLookup::start(&item.title, &item.artist, item.duration_ms));
        self.looks.insert(id, look.as_ref().map(|l| l.status.clone()).unwrap_or_default());
        std::thread::Builder::new()
            .name("download".into())
            .spawn(move || {
                let mut last = Instant::now() - Duration::from_secs(1);
                let mut progress = |p: f32, stage: &str| {
                    if let Some(j) = jobs.lock().unwrap().iter_mut().find(|j| j.id == id)
                        && matches!(j.state, JobState::Running { .. })
                    {
                        j.state = JobState::Running { progress: p, stage: stage.to_string() };
                    }
                    if last.elapsed() > Duration::from_millis(100) || p >= 1.0 {
                        last = Instant::now();
                        ctx.request_repaint();
                    }
                };
                let r = ytdlp::download(&tools, &item, &folder, &work, &cancel, &mut look, &mut progress);
                let _ = tx.send((id, r, look));
                ctx.request_repaint();
            })
            .expect("download thread");
    }

    /// Jobs that just ended: Some(path) when a file was saved.
    pub fn poll_queue(&mut self) -> Vec<(DownloadJob, Option<String>)> {
        let mut out = Vec::new();
        while let Ok((id, r, look)) = self.done_rx.try_recv() {
            if self.running.as_ref().is_some_and(|(rid, _)| *rid == id) {
                self.running = None;
            }
            let cancelled = self.jobs.lock().unwrap().iter().any(|j| j.id == id && j.state == JobState::Cancelled);
            let saved = match r {
                Ok(p) if !cancelled => {
                    let path = p.to_string_lossy().into_owned();
                    let item = self.jobs.lock().unwrap().iter().find(|j| j.id == id).map(|j| j.item.clone());
                    if let (Some(l), Some(i), Some(ms)) = (look, item, mediadrop_core::scanner::length_ms(&p)) {
                        l.status.set(Look::Later);
                        self.late.push((Pending { path: path.clone(), title: i.title, artist: i.artist, duration_ms: ms }, l));
                    }
                    self.update(id, |j| j.state = JobState::Done { path: path.clone() });
                    Some(path)
                }
                Ok(p) => {
                    // Cancelled while saving: the file stays out of the library.
                    let _ = std::fs::remove_file(p);
                    None
                }
                Err(e) => {
                    if !cancelled {
                        self.fail(id, e);
                    }
                    None
                }
            };
            if let Some(j) = self.jobs.lock().unwrap().iter().find(|j| j.id == id) {
                out.push((j.clone(), saved));
            }
        }
        out
    }
}

/// Covers of search results and links, fetched once per URL.
pub struct WebCovers {
    map: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    tx: Sender<(String, Option<egui::ColorImage>)>,
    rx: Receiver<(String, Option<egui::ColorImage>)>,
}

impl Default for WebCovers {
    fn default() -> Self {
        let (tx, rx) = channel();
        WebCovers { map: Default::default(), tx, rx }
    }
}

impl WebCovers {
    /// The cover, or None while it loads (or when it can't).
    pub fn get(&mut self, ctx: &egui::Context, url: &str) -> Option<egui::TextureHandle> {
        while let Ok((u, img)) = self.rx.try_recv() {
            let tex = img.map(|i| ctx.load_texture(format!("web:{u}"), i, egui::TextureOptions::LINEAR));
            self.map.insert(u, tex);
        }
        if url.trim().is_empty() {
            return None;
        }
        if let Some(t) = self.map.get(url) {
            return t.clone();
        }
        self.map.insert(url.to_string(), None);
        let (tx, ctx, url) = (self.tx.clone(), ctx.clone(), url.to_string());
        std::thread::spawn(move || {
            let img = mediadrop_core::net::get_bytes(&url, mediadrop_core::net::BROWSER_AGENT).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
                let i = i.thumbnail(400, 400).to_rgba8();
                egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw())
            });
            let _ = tx.send((url, img));
            ctx.request_repaint();
        });
        None
    }
}
