//! The "Sync with phone" screen's state: finding the phone, checking what would change, then
//! running the sync on a worker thread (`mediadrop_core::sync`). The merge of likes, playlists
//! and stats needs the app's data, so the worker asks the UI thread for it and waits.
//!
//! Only the code is typed: while the page is open the PC keeps asking the network for phones
//! with their sync screen open (and the phone used last time), and on Connect it tries the code
//! on each of them; the one that accepts it is the phone.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mediadrop_core::sync::pair::{self, Pairing};
use mediadrop_core::sync::{self, Added, Client, Phone, PhoneList, Plan, Report, SyncError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where the self-test's fake phone answers, instead of a broadcast.
pub static DISCOVERY_OVERRIDE: Mutex<Option<Vec<SocketAddr>>> = Mutex::new(None);
/// Whether a paired PC asks its phone for a sync request. Off in the self-test unless a scenario
/// turns it on (a copied profile must never talk to the real phone by itself).
pub static POLLING: AtomicBool = AtomicBool::new(true);
/// A paired PC asks this often.
const POLL_EVERY: Duration = Duration::from_secs(2);

/// A search lasts this long; the next one starts a little after.
const SEARCH: Duration = Duration::from_millis(1500);
const SEARCH_EVERY: Duration = Duration::from_secs(3);
/// A phone that stopped answering this long ago is no longer listed.
const FORGET: Duration = Duration::from_secs(10);
/// "Phone not found? Enter its address" appears after this long without a phone.
pub const MANUAL_AFTER: Duration = Duration::from_secs(5);

pub type MergeReply = Sender<Result<(Added, Value), String>>;

/// What this PC remembers of the phone between runs (`sync-phone.json` in the data folder; not
/// part of a backup).
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Memory {
    /// The phone that accepted the code last time ("192.168.1.20:47680").
    pub phone: String,
    pub name: String,
    /// The songs (paths under the music folder, with /) the phone had after the last sync that
    /// finished; empty: never synced from this PC.
    pub files: Vec<String>,
}

impl Memory {
    fn file(dir: &Path) -> PathBuf {
        dir.join("sync-phone.json")
    }

    pub fn load(dir: &Path) -> Memory {
        std::fs::read(Memory::file(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = mediadrop_core::storage::write_atomic(&Memory::file(dir), &b);
        }
    }

    pub fn address(&self) -> Option<SocketAddr> {
        sync::parse_address(&self.phone)
    }

    /// Songs in `paths` (relative, with /) the phone did not have after the last sync; None when
    /// this PC never finished a sync.
    pub fn not_on_phone<'a>(&self, paths: impl Iterator<Item = &'a str>) -> Option<usize> {
        if self.files.is_empty() {
            return None;
        }
        let known: std::collections::HashSet<&str> = self.files.iter().map(|s| s.as_str()).collect();
        Some(paths.filter(|p| !known.contains(p)).count())
    }
}

#[derive(Debug)]
pub enum Stage {
    /// Typing the code.
    Connect,
    Checking,
    /// What will happen, before anything does.
    Preview { phone: String, plan: Plan },
    Running { text: String, done: u64, total: u64 },
    Finished(Report),
}

enum Msg {
    Found(Vec<Phone>),
    /// Answers to the poll: a request from the phone, with its sender.
    Polled(Vec<(String, SocketAddr)>),
    Paired(Pairing),
    Checked(Result<(String, Plan, Client), String>),
    Progress(String, u64, u64),
    Merge(Value, MergeReply),
    Finished(Report),
}

/// What the app must do for the sync.
pub enum Event {
    Merge(Value, MergeReply),
    Finished(Report),
    /// Paired (or paired again) with the phone: keep it in prefs.
    Paired(Pairing),
    /// The phone asked for a sync; it runs (name of the phone).
    Started(String),
}

pub struct PhoneSync {
    pub stage: Stage,
    /// Phones that answered the search lately.
    pub phones: Vec<Phone>,
    seen: Vec<(Phone, Instant)>,
    pub searching: bool,
    /// When the page's first search started (None: not searched yet).
    pub first_search: Option<Instant>,
    last_search: Option<Instant>,
    /// Typed in the "Phone not found?" box; usually empty.
    pub address: String,
    pub manual_open: bool,
    pub code: String,
    pub error: Option<String>,
    client: Option<Client>,
    data_dir: PathBuf,
    /// The pairing from prefs (set by `tick`).
    pairing: Option<Pairing>,
    polling: bool,
    last_poll: Option<Instant>,
    replays: pair::Replays,
    /// The sync running (or last finished) was asked for by the phone: no preview, nobody at the PC.
    pub unattended: bool,
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,
}

impl PhoneSync {
    pub fn new(ctx: egui::Context) -> PhoneSync {
        let (tx, rx) = channel();
        PhoneSync {
            stage: Stage::Connect,
            phones: Vec::new(),
            seen: Vec::new(),
            searching: false,
            first_search: None,
            last_search: None,
            address: String::new(),
            manual_open: false,
            code: String::new(),
            error: None,
            client: None,
            data_dir: PathBuf::new(),
            pairing: None,
            polling: false,
            last_poll: None,
            replays: pair::Replays::default(),
            unattended: false,
            root: PathBuf::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            tx,
            rx,
            ctx,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.stage, Stage::Checking | Stage::Running { .. })
    }

    /// Called every frame: while the page is open on its first step, keeps looking for phones;
    /// when paired, asks the phone whether it wants a sync (wherever the app is).
    pub fn tick(&mut self, on_page: bool, data_dir: &Path, root: &str, pairing: Option<&Pairing>) {
        self.pairing = pairing.cloned();
        self.root = PathBuf::from(root);
        self.data_dir = data_dir.to_path_buf();
        self.poll_phone();
        if !on_page || !matches!(self.stage, Stage::Connect) {
            return;
        }
        if !self.searching && self.last_search.is_none_or(|t| t.elapsed() >= SEARCH_EVERY) {
            self.search(data_dir);
        }
        // The status line and the "Phone not found?" link change with time alone.
        self.ctx.request_repaint_after(Duration::from_millis(500));
    }

    /// Asks the local network for phones with their sync screen open, and the phone used last
    /// time directly.
    pub fn search(&mut self, data_dir: &Path) {
        if self.searching {
            return;
        }
        self.searching = true;
        self.first_search.get_or_insert_with(Instant::now);
        self.last_search = Some(Instant::now());
        let fixed = DISCOVERY_OVERRIDE.lock().unwrap().clone();
        let mut extra: Vec<SocketAddr> = Memory::load(data_dir).address().map(|a| SocketAddr::new(a.ip(), sync::DISCOVERY_PORT)).into_iter().collect();
        if let Some(a) = sync::parse_address(&self.address) {
            extra.push(SocketAddr::new(a.ip(), sync::DISCOVERY_PORT));
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let found = match fixed {
                // The self-test's fake phone only: a real phone nearby must not answer it.
                Some(targets) => sync::discover(&targets, SEARCH),
                None => sync::discover_lan(&extra, SEARCH),
            };
            let _ = tx.send(Msg::Found(found));
            ctx.request_repaint();
        });
    }

    fn poll_phone(&mut self) {
        let Some(p) = &self.pairing else { return };
        if !POLLING.load(Ordering::Relaxed) {
            return;
        }
        self.ctx.request_repaint_after(POLL_EVERY);
        if self.polling || self.busy() || matches!(self.stage, Stage::Checking | Stage::Preview { .. }) || self.last_poll.is_some_and(|t| t.elapsed() < POLL_EVERY) {
            return;
        }
        self.polling = true;
        self.last_poll = Some(Instant::now());
        let message = format!("{} {}", pair::POLL, p.pc_id);
        let fixed = DISCOVERY_OVERRIDE.lock().unwrap().clone();
        let extra: Vec<SocketAddr> = sync::parse_address(&p.phone_addr).map(|a| SocketAddr::new(a.ip(), sync::DISCOVERY_PORT)).into_iter().collect();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let got = match fixed {
                Some(targets) => ask_only(&message, &targets, Duration::from_millis(600)),
                None => sync::ask_lan(&message, &extra, Duration::from_millis(1200)),
            };
            let got: Vec<_> = got.into_iter().filter(|(t, _)| t.starts_with(pair::REQUEST)).collect();
            let _ = tx.send(Msg::Polled(got));
            ctx.request_repaint();
        });
    }

    /// A request answered the poll: checked, then the sync runs without a preview.
    fn phone_asked(&mut self, line: &str, from: SocketAddr) -> Option<String> {
        let p = self.pairing.clone()?;
        let req = pair::parse_request(line)?;
        if let Err(why) = pair::verify(&req, &p, pair::now_ms(), &mut self.replays) {
            // The phone answers every poll until the PC connects: the same request is expected.
            if why != pair::Refused::Replayed {
                crate::tools::timing(&format!("sync request refused: {why:?}"));
            }
            return None;
        }
        if self.busy() || matches!(self.stage, Stage::Checking | Stage::Preview { .. }) {
            return None;
        }
        let auth = pair::auth_value(&p.token, &req.nonce)?;
        let addr = SocketAddr::new(from.ip(), req.port);
        let client = Client::paired(addr, auth);
        self.client = Some(client.clone());
        self.unattended = true;
        self.error = None;
        self.cancel = Arc::new(AtomicBool::new(false));
        self.stage = Stage::Running { text: format!("{} asked for a sync: checking…", p.phone_name), done: 0, total: 0 };
        if p.phone_addr != addr.to_string() {
            let _ = self.tx.send(Msg::Paired(Pairing { phone_addr: addr.to_string(), ..p.clone() }));
        }
        let (tx, ctx, cancel) = (self.tx.clone(), self.ctx.clone(), self.cancel.clone());
        let (root, dir) = (self.root.clone(), self.data_dir.clone());
        let work = dir.join("cache").join("sync");
        std::thread::spawn(move || {
            let mut hooks = Worker { tx: tx.clone(), ctx: ctx.clone(), last: Instant::now() };
            let report = match client.hello().and_then(|_| check(&client, &root, &dir)) {
                Ok(plan) => sync::run(&client, &root, &work, &pair::unattended(plan), &mut hooks, &cancel),
                Err(e) => Report { error: Some(describe(e)), ..Report::default() },
            };
            if report.error.is_none() {
                remember_files(&dir, &root, &report);
            }
            let _ = tx.send(Msg::Finished(report));
            ctx.request_repaint();
        });
        Some(p.phone_name)
    }

    /// No phone answered since the page opened, for a few seconds.
    pub fn not_found(&self) -> bool {
        self.phones.is_empty() && self.first_search.is_some_and(|t| t.elapsed() >= MANUAL_AFTER)
    }

    pub fn code_ok(&self) -> bool {
        let c = self.code.trim();
        c.len() == 6 && c.chars().all(|c| c.is_ascii_digit())
    }

    /// Finds the phone that accepts the code, lists its songs and works out what a sync would do.
    pub fn connect(&mut self, root: PathBuf, data_dir: PathBuf) {
        self.error = None;
        if !self.code_ok() {
            self.error = Some("The code has 6 digits.".into());
            return;
        }
        let mut candidates: Vec<SocketAddr> = self.phones.iter().map(|p| p.addr).collect();
        if !self.address.trim().is_empty() {
            match sync::parse_address(&self.address) {
                Some(a) => candidates.insert(0, a),
                None => {
                    self.error = Some("That address does not look right: type it as the phone's sync screen shows it (for example 192.168.1.20).".into());
                    return;
                }
            }
        }
        if DISCOVERY_OVERRIDE.lock().unwrap().is_none() {
            candidates.extend(Memory::load(&data_dir).address());
        }
        if candidates.is_empty() {
            self.error = Some(NOT_FOUND.into());
            return;
        }
        self.data_dir = data_dir.clone();
        let code = self.code.trim().to_string();
        self.stage = Stage::Checking;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = sync::find_by_code(&candidates, &code)
                .and_then(|(client, name)| check(&client, &root, &data_dir).map(|plan| (name, plan, client)))
                .map_err(describe);
            let _ = tx.send(Msg::Checked(r));
            ctx.request_repaint();
        });
    }

    /// Checks again with the same phone and code (after a sync, or to refresh the preview).
    pub fn recheck(&mut self, root: PathBuf, data_dir: PathBuf) {
        let Some(client) = self.client.clone() else { return self.connect(root, data_dir) };
        self.error = None;
        self.data_dir = data_dir.clone();
        self.stage = Stage::Checking;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = client
                .hello()
                .map(|h| h["device"].as_str().unwrap_or("Phone").to_string())
                .and_then(|name| check(&client, &root, &data_dir).map(|plan| (name, plan, client)))
                .map_err(describe);
            let _ = tx.send(Msg::Checked(r));
            ctx.request_repaint();
        });
    }

    pub fn start(&mut self, root: PathBuf, work: PathBuf) {
        let Some(plan) = self.plan().cloned() else { return };
        self.run(root, work, plan, true);
    }

    /// Forgets the paired phone's requests (the app clears prefs).
    pub fn forget(&mut self) {
        self.pairing = None;
    }

    /// Runs `plan` as it is. `state`: false moves only the songs in it (the live self-test's
    /// single test file); the app always passes true.
    pub fn run(&mut self, root: PathBuf, work: PathBuf, plan: Plan, state: bool) {
        let Some(client) = self.client.clone() else { return };
        self.cancel = Arc::new(AtomicBool::new(false));
        self.unattended = false;
        self.stage = Stage::Running { text: "Starting…".into(), done: 0, total: plan.bytes() };
        let (tx, ctx, cancel, dir) = (self.tx.clone(), self.ctx.clone(), self.cancel.clone(), self.data_dir.clone());
        // A sync with the code pairs the phone (again), so it can start the next one itself.
        let pc_id = self.pairing.as_ref().map(|p| p.pc_id.clone());
        std::thread::spawn(move || {
            let mut hooks = Worker { tx: tx.clone(), ctx: ctx.clone(), last: Instant::now() };
            let report = if state {
                sync::run(&client, &root, &work, &plan, &mut hooks, &cancel)
            } else {
                sync::run_files_only(&client, &root, &work, &plan, &mut hooks, &cancel)
            };
            if state && report.error.is_none() {
                remember_files(&dir, &root, &report);
                if client.auth.is_none() {
                    let (token, id) = pair::new_secrets(pc_id.as_deref());
                    let name = pair::pc_name();
                    if let Ok(Some(v)) = client.pair(&token, &id, &name) {
                        let p = Pairing {
                            token,
                            pc_id: id,
                            pc_name: name,
                            phone_id: v["phone_id"].as_str().unwrap_or_default().to_string(),
                            phone_name: v["phone_name"].as_str().unwrap_or("Phone").to_string(),
                            phone_addr: client.addr.to_string(),
                        };
                        if !p.phone_id.is_empty() {
                            let _ = tx.send(Msg::Paired(p));
                        }
                    }
                }
            }
            let _ = tx.send(Msg::Finished(report));
            ctx.request_repaint();
        });
    }

    /// The plan on the preview screen.
    pub fn plan(&self) -> Option<&Plan> {
        match &self.stage {
            Stage::Preview { plan, .. } => Some(plan),
            _ => None,
        }
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if matches!(self.stage, Stage::Checking | Stage::Preview { .. }) {
            self.stage = Stage::Connect;
        }
    }

    pub fn back_to_start(&mut self) {
        self.stage = Stage::Connect;
        self.error = None;
    }

    pub fn poll(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Found(found) => {
                    self.searching = false;
                    let now = Instant::now();
                    for p in found {
                        self.seen.retain(|(q, _)| q.addr != p.addr);
                        self.seen.push((p, now));
                    }
                    self.seen.retain(|(_, t)| t.elapsed() < FORGET);
                    self.phones = self.seen.iter().map(|(p, _)| p.clone()).collect();
                }
                // A cancelled check still answers: ignore it.
                Msg::Checked(r) if matches!(self.stage, Stage::Checking) => match r {
                    Ok((phone, plan, client)) => {
                        let mut m = Memory::load(&self.data_dir);
                        if m.phone != client.addr.to_string() || m.name != phone {
                            m.phone = client.addr.to_string();
                            m.name = phone.clone();
                            m.save(&self.data_dir);
                        }
                        self.client = Some(client);
                        self.stage = Stage::Preview { phone, plan };
                    }
                    Err(e) => {
                        self.error = Some(e);
                        self.stage = Stage::Connect;
                    }
                },
                Msg::Checked(_) => {}
                Msg::Progress(text, done, total) => {
                    if matches!(self.stage, Stage::Running { .. }) {
                        self.stage = Stage::Running { text, done, total };
                    }
                }
                Msg::Merge(v, reply) => out.push(Event::Merge(v, reply)),
                Msg::Paired(p) => {
                    self.pairing = Some(p.clone());
                    out.push(Event::Paired(p));
                }
                Msg::Polled(got) => {
                    self.polling = false;
                    for (line, from) in got {
                        if let Some(name) = self.phone_asked(&line, from) {
                            out.push(Event::Started(name));
                        }
                    }
                }
                Msg::Finished(r) => {
                    self.stage = Stage::Finished(r.clone());
                    out.push(Event::Finished(r));
                }
            }
        }
        out
    }
}

pub const NOT_FOUND: &str = "No phone found — open Sync with PC over Wi-Fi on the phone, same Wi-Fi as this PC.";

fn describe(e: SyncError) -> String {
    match e {
        SyncError::WrongCode => "Wrong code: the phone refused the code. Type the 6 digits shown on its Sync with PC screen.".into(),
        SyncError::Unreachable(_) => NOT_FOUND.into(),
        e => e.to_string(),
    }
}

/// What the phone has after a sync that finished: every song here but those that did not make it.
fn remember_files(dir: &Path, root: &Path, report: &Report) {
    let failed: std::collections::HashSet<&String> = report.failed.iter().map(|(p, _)| p).collect();
    let mut m = Memory::load(dir);
    m.files = sync::local_files(root).into_iter().map(|f| f.path).filter(|p| !failed.contains(p)).collect();
    m.save(dir);
}

/// `message` to these addresses only (the self-test's fake phone), with the answers.
fn ask_only(message: &str, targets: &[SocketAddr], wait: Duration) -> Vec<(String, SocketAddr)> {
    let Ok(s) = std::net::UdpSocket::bind("127.0.0.1:0") else { return vec![] };
    for t in targets {
        let _ = s.send_to(message.as_bytes(), t);
    }
    let _ = s.set_read_timeout(Some(Duration::from_millis(50)));
    let end = Instant::now() + wait;
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    while Instant::now() < end {
        if let Ok((n, from)) = s.recv_from(&mut buf) {
            out.push((String::from_utf8_lossy(&buf[..n]).trim().to_string(), from));
        }
    }
    out
}

fn check(client: &Client, root: &Path, data_dir: &Path) -> Result<Plan, SyncError> {
    let list: PhoneList = sync::parse_files(&client.files()?);
    sync::prune_pc_deleted(data_dir, &list);
    let local = sync::local_files(root);
    let mut plan = sync::plan(&local, &list, &sync::read_pc_deleted(data_dir));
    let fixed = sync::tags::revisions(data_dir, root);
    if !fixed.is_empty() {
        plan.tags = sync::tags::plan_tags(fixed, root, &local, &list, client.get_tags()?.as_ref());
    }
    Ok(plan)
}

struct Worker {
    tx: Sender<Msg>,
    ctx: egui::Context,
    last: Instant,
}

impl sync::Hooks for Worker {
    fn progress(&mut self, text: &str, done: u64, total: u64) {
        // At most 20 updates a second.
        if self.last.elapsed() < Duration::from_millis(50) && done < total {
            return;
        }
        self.last = Instant::now();
        let _ = self.tx.send(Msg::Progress(text.to_string(), done, total));
        self.ctx.request_repaint();
    }

    fn trash(&mut self, path: &Path) -> Result<(), String> {
        crate::tools::to_recycle_bin(path)
    }

    fn merge_state(&mut self, phone: &Value) -> Result<(Added, Value), String> {
        let (tx, rx) = channel();
        self.tx.send(Msg::Merge(phone.clone(), tx)).map_err(|e| e.to_string())?;
        self.ctx.request_repaint();
        rx.recv_timeout(Duration::from_secs(60)).map_err(|_| "the app did not answer".to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::Memory;

    #[test]
    fn counts_songs_the_phone_did_not_have() {
        let never = Memory::default();
        assert_eq!(None, never.not_on_phone(["a.mp3"].into_iter()));
        let m = Memory { files: vec!["Rock/a.mp3".into(), "b.mp3".into()], ..Memory::default() };
        assert_eq!(Some(2), m.not_on_phone(["Rock/a.mp3", "b.mp3", "new.mp3", "Rock/new.mp3"].into_iter()));
        assert_eq!(Some(0), m.not_on_phone(["b.mp3"].into_iter()));
    }

    #[test]
    fn memory_round_trips_and_tolerates_a_missing_file() {
        let dir = mediadrop_core::storage::TempDir::new("mediadrop-memory-test");
        assert_eq!(Memory::default(), Memory::load(&dir));
        let m = Memory { phone: "192.168.1.20:47680".into(), name: "Pixel".into(), files: vec!["a.mp3".into()] };
        m.save(&dir);
        assert_eq!(m, Memory::load(&dir));
        assert_eq!(Some("192.168.1.20:47680".parse().unwrap()), m.address());
    }
}
