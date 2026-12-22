//! Sync with the phone over Wi-Fi. The phone runs the server (`sync/SyncServer.kt`) while its
//! "Sync with PC over Wi-Fi" screen is open; this is the client.
//!
//! Files are matched by their path relative to the music folder (case ignored, as on Windows):
//! what only the PC has is sent, what only the phone has is fetched, and the songs deleted in the
//! phone app (its deletion log) go to the PC's recycle bin, then the log is acknowledged. Paths
//! on both sides are left alone, whatever their sizes. Likes, playlists and stats travel in the
//! backup format: the PC merges the phone's into its own, then posts the result back, so both end
//! with the same, the newest change winning. Songs fixed here ("Fix metadata") get the same album
//! and cover on the phone (`tags`).

pub mod fake_phone;
pub mod http;
pub mod lan;
pub mod pair;
pub mod tags;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

pub use http::{Client, Sent, SyncError};

use crate::backup;
use crate::model::Library;
use crate::playlists::UserPlaylists;
use crate::prefs::Prefs;
use crate::stats::Stats;

pub const PORT: u16 = 47680;
pub const DISCOVERY_PORT: u16 = 47681;
pub const DISCOVER: &str = "MEDIADROP_DISCOVER";
/// The extensions the phone lists and accepts (`SyncServer.AUDIO`).
pub const AUDIO: [&str; 8] = ["mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "wma"];
/// The PC's own deletion log, in the data folder, same format as the phone's `deleted.txt`.
pub const PC_DELETED_LOG: &str = "deleted.txt";

fn is_audio(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| AUDIO.contains(&e.to_lowercase().as_str()))
}

// ---- Finding the phone -------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Phone {
    pub addr: SocketAddr,
    pub name: String,
}

/// Where to broadcast: everyone on the local network, and this PC's own /24 network (Windows
/// sends 255.255.255.255 on one adapter only).
pub fn broadcast_targets() -> Vec<SocketAddr> {
    let mut out = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), DISCOVERY_PORT)];
    // The address Windows would use to go out; nothing is sent by connect() on UDP.
    if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
        if s.connect("192.0.2.1:9").is_ok() {
            if let Ok(SocketAddr::V4(a)) = s.local_addr() {
                let o = a.ip().octets();
                out.push(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(o[0], o[1], o[2], 255)), DISCOVERY_PORT));
            }
        }
    }
    out
}

/// Sends `MEDIADROP_DISCOVER` and collects the "MEDIADROP <port> <model>" answers.
pub fn discover(targets: &[SocketAddr], wait: Duration) -> Vec<Phone> {
    let mut found: Vec<Phone> = Vec::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return found };
    let _ = sock.set_broadcast(true);
    for t in targets {
        let _ = sock.send_to(DISCOVER.as_bytes(), t);
    }
    let end = Instant::now() + wait;
    let mut buf = [0u8; 256];
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        let _ = sock.set_read_timeout(Some(left));
        let Ok((n, from)) = sock.recv_from(&mut buf) else { break };
        if let Some(p) = parse_reply(&String::from_utf8_lossy(&buf[..n]), from.ip()) {
            if !found.iter().any(|f| f.addr == p.addr) {
                found.push(p);
            }
        }
    }
    found
}

/// Asks every local network for phones with their sync screen open: from each of this PC's
/// network cards (so a VPN claiming the home network's addresses cannot swallow the question), to
/// that network's broadcast address and to 255.255.255.255; and to `extra` (a phone found before,
/// or the self-test's fake phone).
pub fn discover_lan(extra: &[SocketAddr], wait: Duration) -> Vec<Phone> {
    let mut found: Vec<Phone> = Vec::new();
    for (text, from) in ask_lan(DISCOVER, extra, wait) {
        if let Some(p) = parse_reply(&text, from.ip())
            && !found.iter().any(|f| f.addr == p.addr)
        {
            found.push(p);
        }
    }
    found
}

/// Sends `message` to the phones' discovery port on every local network (as [`discover_lan`])
/// and returns every answer with its sender.
pub fn ask_lan(message: &str, extra: &[SocketAddr], wait: Duration) -> Vec<(String, SocketAddr)> {
    let everyone = SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), DISCOVERY_PORT);
    let mut socks: Vec<UdpSocket> = Vec::new();
    if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
        let _ = s.set_broadcast(true);
        for t in extra.iter().chain([&everyone]) {
            let _ = s.send_to(message.as_bytes(), t);
        }
        socks.push(s);
    }
    let local = lan::local_addrs();
    for (ip, bcast) in lan::broadcasts(&local) {
        let Ok(s) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(ip), 0)) else { continue };
        let _ = s.set_broadcast(true);
        // A given address on this card's network goes out through this card too (a VPN may
        // route the home network's addresses into its tunnel).
        let card = local.iter().find(|l| l.ip == ip);
        let here = extra.iter().filter(|t| matches!(t.ip(), IpAddr::V4(d) if card.is_some_and(|c| c.same_network(d))));
        for t in [SocketAddr::new(IpAddr::V4(bcast), DISCOVERY_PORT), everyone].iter().chain(here) {
            let _ = s.send_to(message.as_bytes(), t);
        }
        socks.push(s);
    }
    for s in &socks {
        let _ = s.set_nonblocking(true);
    }
    let mut got_all: Vec<(String, SocketAddr)> = Vec::new();
    let end = Instant::now() + wait;
    let mut buf = [0u8; 512];
    while Instant::now() < end {
        let mut got = false;
        for s in &socks {
            while let Ok((n, from)) = s.recv_from(&mut buf) {
                got = true;
                got_all.push((String::from_utf8_lossy(&buf[..n]).trim().to_string(), from));
            }
        }
        if !got {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    got_all
}

/// Tries the code on every candidate phone at once: the one that accepts it is the phone.
/// Returns its client and its name; WrongCode when every phone that answered refused the code.
pub fn find_by_code(candidates: &[SocketAddr], code: &str) -> Result<(Client, String), SyncError> {
    let mut seen = Vec::new();
    let candidates: Vec<SocketAddr> = candidates.iter().copied().filter(|a| if seen.contains(a) { false } else { seen.push(*a); true }).collect();
    if candidates.is_empty() {
        return Err(SyncError::Unreachable("no phone found".into()));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    for addr in candidates.iter().copied() {
        let (tx, code) = (tx.clone(), code.to_string());
        std::thread::spawn(move || {
            let mut c = Client::new(addr, &code);
            c.timeout = Duration::from_secs(10);
            let r = c.hello().map(|h| h["device"].as_str().unwrap_or("Phone").to_string());
            let _ = tx.send((Client::new(addr, &code), r));
        });
    }
    drop(tx);
    let mut wrong = false;
    let mut last = None;
    for (client, r) in rx {
        match r {
            Ok(name) => return Ok((client, name)),
            Err(SyncError::WrongCode) => wrong = true,
            Err(e) => last = Some(e),
        }
    }
    Err(if wrong { SyncError::WrongCode } else { last.unwrap_or_else(|| SyncError::Unreachable("no answer".into())) })
}

pub fn parse_reply(text: &str, from: IpAddr) -> Option<Phone> {
    let mut parts = text.trim().splitn(3, ' ');
    if parts.next()? != "MEDIADROP" {
        return None;
    }
    let port: u16 = parts.next()?.parse().ok()?;
    let name = parts.next().unwrap_or("Phone").trim();
    Some(Phone { addr: SocketAddr::new(from, port), name: if name.is_empty() { "Phone".into() } else { name.into() } })
}

/// An address typed by the user: "192.168.1.20" or "192.168.1.20:47680".
pub fn parse_address(text: &str) -> Option<SocketAddr> {
    let t = text.trim();
    t.parse::<SocketAddr>().ok().or_else(|| t.parse::<IpAddr>().ok().map(|ip| SocketAddr::new(ip, PORT)))
}

// ---- What to do --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    /// Relative to the music folder, with '/'.
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhoneList {
    pub files: Vec<FileEntry>,
    pub deleted: Vec<String>,
}

pub fn parse_files(v: &Value) -> PhoneList {
    let files = v["files"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| Some(FileEntry { path: f["path"].as_str()?.to_string(), size: f["size"].as_u64().unwrap_or(0) }))
                .collect()
        })
        .unwrap_or_default();
    let mut deleted: Vec<String> = Vec::new();
    for d in v["deleted"].as_array().into_iter().flatten().filter_map(|d| d.as_str()) {
        let d = d.trim();
        if !d.is_empty() && !deleted.iter().any(|x| x == d) {
            deleted.push(d.to_string());
        }
    }
    PhoneList { files, deleted }
}

/// The songs of the music folder, as the phone lists its own (folders starting with '.' skipped).
pub fn local_files(root: &Path) -> Vec<FileEntry> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<FileEntry>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                if !name.starts_with('.') {
                    walk(&e.path(), &r, out);
                }
            } else if ft.is_file() && is_audio(&name) {
                out.push(FileEntry { path: r, size: e.metadata().map(|m| m.len()).unwrap_or(0) });
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out.sort_by(|a, b| a.path.to_lowercase().cmp(&b.path.to_lowercase()));
    out
}

fn key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// A relative path from the phone, made safe to use under the music folder on Windows.
pub fn local_path(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    if rel.trim().is_empty() || rel.starts_with('/') || parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return Err("not a path inside the music folder".into());
    }
    const BAD: &[char] = &['<', '>', ':', '"', '|', '?', '*'];
    if parts.iter().any(|p| p.contains(BAD) || p.chars().any(char::is_control) || p.ends_with(' ') || p.ends_with('.')) {
        return Err("this name is not allowed on Windows".into());
    }
    Ok(parts.iter().fold(root.to_path_buf(), |p, s| p.join(s)))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Only on the PC: sent to the phone.
    pub send: Vec<FileEntry>,
    /// Only on the phone: copied to the PC.
    pub fetch: Vec<FileEntry>,
    /// Deleted in the phone app and still on the PC: to the recycle bin.
    pub trash: Vec<String>,
    /// The rest of the phone's deletion log (already gone here, or back on the phone): just acknowledged.
    pub ack_only: Vec<String>,
    /// Deleted on this PC but still on the phone: not copied back.
    pub kept_off: Vec<String>,
    /// On both sides.
    pub same: usize,
    /// Deleted in the phone app, but not moved to the recycle bin by a sync started from the phone
    /// (too many: see `pair::unattended`).
    pub held_back: Vec<String>,
    /// Albums and covers fixed on this PC, for the phone's copies.
    pub tags: tags::TagPlan,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.send.is_empty() && self.fetch.is_empty() && self.trash.is_empty() && self.ack_only.is_empty() && self.tags.updates.is_empty()
    }

    pub fn bytes(&self) -> u64 {
        self.send.iter().chain(&self.fetch).map(|f| f.size).sum()
    }
}

pub fn plan(local: &[FileEntry], phone: &PhoneList, pc_deleted: &[String]) -> Plan {
    let here: HashSet<String> = local.iter().map(|f| key(&f.path)).collect();
    let there: HashSet<String> = phone.files.iter().map(|f| key(&f.path)).collect();
    let off: HashSet<String> = pc_deleted.iter().map(|p| key(p)).collect();
    let mut p = Plan::default();
    let mut gone = HashSet::new();
    for d in &phone.deleted {
        let k = key(d);
        // Back on the phone since (synced again): the deletion no longer holds.
        if here.contains(&k) && !there.contains(&k) {
            p.trash.push(d.clone());
            gone.insert(k);
        } else {
            p.ack_only.push(d.clone());
        }
    }
    for f in local {
        let k = key(&f.path);
        if there.contains(&k) {
            p.same += 1;
        } else if !gone.contains(&k) {
            p.send.push(f.clone());
        }
    }
    for f in &phone.files {
        let k = key(&f.path);
        if here.contains(&k) {
            continue;
        }
        if off.contains(&k) {
            p.kept_off.push(f.path.clone());
        } else {
            p.fetch.push(f.clone());
        }
    }
    p
}

// ---- Listening data ----------------------------------------------------------------------------

/// What a merge added to one side.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Added {
    pub liked: usize,
    pub hidden: usize,
    pub playlists: usize,
    pub listens: usize,
    /// Removed because the other side removed them last.
    pub unliked: usize,
    pub unhidden: usize,
    pub playlists_deleted: usize,
}

impl Added {
    pub fn is_empty(&self) -> bool {
        *self == Added::default()
    }

    pub fn removed(&self) -> usize {
        self.unliked + self.unhidden + self.playlists_deleted
    }

    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        let n = |c: usize, one: &str, many: &str| format!("{c} {}", if c == 1 { one } else { many });
        if self.liked > 0 {
            parts.push(n(self.liked, "liked song", "liked songs"));
        }
        if self.hidden > 0 {
            parts.push(n(self.hidden, "hidden song", "hidden songs"));
        }
        if self.playlists > 0 {
            parts.push(n(self.playlists, "playlist", "playlists"));
        }
        if self.listens > 0 {
            parts.push(n(self.listens, "listen", "listens"));
        }
        let gained = if parts.is_empty() { "nothing new".to_string() } else { parts.join(", ") };
        let mut gone = Vec::new();
        if self.unliked > 0 {
            gone.push(n(self.unliked, "like", "likes"));
        }
        if self.unhidden > 0 {
            gone.push(n(self.unhidden, "hidden song shown again", "hidden songs shown again"));
        }
        if self.playlists_deleted > 0 {
            gone.push(n(self.playlists_deleted, "playlist", "playlists"));
        }
        if gone.is_empty() { gained } else { format!("{gained} (removed: {})", gone.join(", ")) }
    }
}

/// A state with its order and dates left out, to compare two of them.
pub fn digest(v: &Value) -> Value {
    let set = |name: &str| -> BTreeSet<String> {
        v[name].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
    };
    let mut lists: Vec<Value> = v["playlists"].as_array().cloned().unwrap_or_default();
    lists.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    lists.iter_mut().filter_map(Value::as_object_mut).for_each(|p| {
        p.remove("modified");
    });
    json!({
        "liked": set("liked"),
        "hidden": set("hidden"),
        "playlists": lists,
        "stats": v["stats"],
        "history": set("history"),
        "sorts": v["sorts"],
    })
}

/// What `after` has that `before` had not.
pub fn added(before: &Value, after: &Value) -> Added {
    let (b, a) = (digest(before), digest(after));
    // How many `x` holds that `y` does not.
    let only = |x: &Value, y: &Value, name: &str| {
        let set = |v: &Value| -> HashSet<String> { v[name].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect() };
        set(x).difference(&set(y)).count()
    };
    let ids = |v: &Value| -> HashMap<String, Value> {
        v["playlists"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?.to_string(), p.clone()))).collect()
    };
    let (pb, pa) = (ids(&b), ids(&a));
    Added {
        liked: only(&a, &b, "liked"),
        hidden: only(&a, &b, "hidden"),
        // New playlists, and playlists whose content changed.
        playlists: pa.iter().filter(|(id, p)| pb.get(*id) != Some(*p)).count(),
        listens: only(&a, &b, "history"),
        unliked: only(&b, &a, "liked"),
        unhidden: only(&b, &a, "hidden"),
        playlists_deleted: pb.keys().filter(|id| !pa.contains_key(*id)).count(),
    }
}

/// Merges the phone's state into the PC's (`backup::sync`: the newest change wins); returns what
/// the PC gained and the merged state, to post back.
pub fn merge_into(phone: &Value, prefs: &mut Prefs, lib: &Library, users: &mut UserPlaylists, stats: &mut Stats) -> Result<(Added, Value), String> {
    let before = backup::export(prefs, lib, users, stats);
    backup::sync(phone, prefs, users, stats)?;
    let after = backup::export(prefs, lib, users, stats);
    Ok((added(&before, &after), after))
}

// ---- Running it --------------------------------------------------------------------------------

/// What the app provides while a sync runs.
pub trait Hooks {
    fn progress(&mut self, text: &str, bytes_done: u64, bytes_total: u64);
    /// To the recycle bin.
    fn trash(&mut self, path: &Path) -> Result<(), String>;
    /// Merges the phone's state into the PC's; returns what the PC gained and the merged state.
    fn merge_state(&mut self, phone: &Value) -> Result<(Added, Value), String>;
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub sent: Vec<String>,
    pub fetched: Vec<String>,
    pub trashed: Vec<String>,
    pub failed: Vec<(String, String)>,
    /// What each side gained; None when the phone app is too old for it, or it failed.
    pub pc_gained: Option<Added>,
    pub phone_gained: Option<Added>,
    pub state_note: Option<String>,
    /// Set when the sync stopped before the end.
    pub error: Option<String>,
    /// Deletions left for a sync from the PC (a sync started from the phone found too many).
    pub held_back: Vec<String>,
    /// Songs whose album and cover were updated (or put back) on the phone.
    pub tagged: Vec<String>,
    /// Sent, but kept by the phone for later: the user must allow it, or the song is playing.
    pub tags_waiting: usize,
    /// The phone refused or could not write these.
    pub tags_failed: Vec<(String, String)>,
    /// Fixed songs left alone: the phone app is too old.
    pub tags_old_app: usize,
}

impl Report {
    pub fn changed_files(&self) -> bool {
        !self.fetched.is_empty() || !self.trashed.is_empty()
    }

    /// One line for the phone's activity log and the PC's message.
    pub fn summary(&self) -> String {
        let n = |v: usize| format!("{v} {}", if v == 1 { "song" } else { "songs" });
        let mut s = match &self.error {
            Some(e) => format!("Sync stopped: {e}"),
            None => format!(
                "Sync done: {} to the phone, {} to the PC, {} to the PC's recycle bin",
                n(self.sent.len()),
                n(self.fetched.len()),
                n(self.trashed.len())
            ),
        };
        if !self.tagged.is_empty() {
            s.push_str(&format!("; album and cover updated on the phone for {}", n(self.tagged.len())));
        }
        if self.tags_waiting > 0 {
            s.push_str(&format!("; {} waiting on the phone for a new album and cover", n(self.tags_waiting)));
        }
        if !self.tags_failed.is_empty() {
            s.push_str(&format!("; album and cover not updated for {}", n(self.tags_failed.len())));
        }
        if self.tags_old_app > 0 {
            s.push_str(&format!("; update the phone app to get the new albums and covers ({})", n(self.tags_old_app)));
        }
        if let Some(g) = self.pc_gained {
            s.push_str(&format!("; the PC gained {}", g.describe()));
        }
        if let Some(g) = self.phone_gained {
            s.push_str(&format!("; the phone gained {}", g.describe()));
        }
        if !self.failed.is_empty() {
            s.push_str(&format!("; {} not done (try again)", n(self.failed.len())));
        }
        if !self.held_back.is_empty() {
            s.push_str(&format!(
                "; {} deleted on the phone not moved to the recycle bin (more than {}): sync from the PC to review them",
                n(self.held_back.len()),
                pair::MAX_UNATTENDED_TRASH
            ));
        }
        s.push('.');
        s
    }
}

/// A name not taken yet in `dir`: "name.ext", then "name (2).ext"…
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) => (b.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    (1..)
        .map(|i| dir.join(if i == 1 { format!("{base}{ext}") } else { format!("{base} ({i}){ext}") }))
        .find(|p| !p.exists())
        .unwrap()
}

/// Does what `plan` says: deletions first (then acknowledged), files from the phone, files to the
/// phone, then likes, playlists and stats, and tells the phone it is done.
pub fn run(client: &Client, root: &Path, work: &Path, plan: &Plan, hooks: &mut dyn Hooks, cancel: &AtomicBool) -> Report {
    run_with(client, root, work, plan, hooks, cancel, true)
}

/// Only the songs in `plan` (no merge of likes, playlists and stats), then the phone rescans:
/// for checking one file against a real phone without changing anything else. Not in the app.
pub fn run_files_only(client: &Client, root: &Path, work: &Path, plan: &Plan, hooks: &mut dyn Hooks, cancel: &AtomicBool) -> Report {
    run_with(client, root, work, plan, hooks, cancel, false)
}

fn run_with(client: &Client, root: &Path, work: &Path, plan: &Plan, hooks: &mut dyn Hooks, cancel: &AtomicBool, state: bool) -> Report {
    let mut r = Report { held_back: plan.held_back.clone(), tags_waiting: plan.tags.waiting, tags_old_app: plan.tags.old_app, ..Report::default() };
    if let Err(e) = steps(client, root, work, plan, hooks, cancel, &mut r, state) {
        r.error = Some(e.to_string());
    }
    let _ = std::fs::remove_dir_all(work);
    r
}

#[allow(clippy::too_many_arguments)]
fn steps(client: &Client, root: &Path, work: &Path, plan: &Plan, hooks: &mut dyn Hooks, cancel: &AtomicBool, r: &mut Report, state: bool) -> Result<(), SyncError> {
    let total = plan.bytes();
    let mut done = 0u64;
    let stop = || if cancel.load(std::sync::atomic::Ordering::Relaxed) { Err(SyncError::Cancelled) } else { Ok(()) };

    // 1. Songs deleted in the phone app.
    let mut acked: Vec<String> = plan.ack_only.clone();
    for rel in &plan.trash {
        stop()?;
        hooks.progress(&format!("Moving to the recycle bin: {rel}"), done, total);
        let res = local_path(root, rel).and_then(|p| if p.exists() { hooks.trash(&p) } else { Ok(()) });
        match res {
            Ok(()) => {
                r.trashed.push(rel.clone());
                acked.push(rel.clone());
            }
            Err(e) => r.failed.push((rel.clone(), e)),
        }
    }
    if !acked.is_empty() {
        client.ack_deleted(&acked)?;
    }

    // 2. From the phone: into a temporary file, moved into place once complete.
    std::fs::create_dir_all(work).map_err(|e| SyncError::Broken(e.to_string()))?;
    for (i, f) in plan.fetch.iter().enumerate() {
        stop()?;
        let target = match local_path(root, &f.path) {
            Ok(t) => t,
            Err(e) => {
                r.failed.push((f.path.clone(), e));
                done += f.size;
                continue;
            }
        };
        let text = format!("From the phone: {}", f.path);
        hooks.progress(&text, done, total);
        let tmp = work.join(format!("incoming-{i}.part"));
        let start = done;
        let mut moved = 0u64;
        let res = client.fetch(&f.path, &tmp, cancel, &mut |n| {
            moved += n;
            hooks.progress(&text, start + moved, total);
        });
        done = start + f.size;
        match res {
            Ok(_) => {
                let dir = target.parent().unwrap_or(root);
                let place = std::fs::create_dir_all(dir).and_then(|_| {
                    let dest = free_path(dir, &target.file_name().unwrap().to_string_lossy());
                    std::fs::rename(&tmp, &dest).or_else(|_| std::fs::copy(&tmp, &dest).map(|_| ())).map(|_| dest)
                });
                let _ = std::fs::remove_file(&tmp);
                match place {
                    Ok(_) => r.fetched.push(f.path.clone()),
                    Err(e) => r.failed.push((f.path.clone(), e.to_string())),
                }
            }
            Err(SyncError::Cancelled) => return Err(SyncError::Cancelled),
            Err(e @ (SyncError::Unreachable(_) | SyncError::WrongCode)) => return Err(e),
            Err(e) => r.failed.push((f.path.clone(), e.to_string())),
        }
    }

    // 3. To the phone.
    for f in &plan.send {
        stop()?;
        let text = format!("To the phone: {}", f.path);
        hooks.progress(&text, done, total);
        let start = done;
        let mut moved = 0u64;
        let local = root.join(&f.path);
        let res = client.send(&f.path, &local, cancel, &mut |n| {
            moved += n;
            hooks.progress(&text, start + moved, total);
        });
        done = start + f.size;
        match res {
            Ok(_) => r.sent.push(f.path.clone()),
            Err(SyncError::Cancelled) => return Err(SyncError::Cancelled),
            Err(e @ (SyncError::Unreachable(_) | SyncError::WrongCode)) => return Err(e),
            Err(e) => r.failed.push((f.path.clone(), e.to_string())),
        }
    }

    // 4. Albums and covers fixed on this PC: the tags only.
    for (i, u) in plan.tags.updates.iter().enumerate() {
        stop()?;
        hooks.progress(&format!("Updating album and cover on the phone ({} of {}): {}", i + 1, plan.tags.updates.len(), u.path), done, total);
        let res = match tags::body(&u.local, &u.rev, u.undo) {
            Ok(b) => client.post_tags(&u.path, &b),
            Err(e) => {
                r.tags_failed.push((u.path.clone(), e));
                continue;
            }
        };
        match res {
            Ok(tags::Applied::Done) => r.tagged.push(u.path.clone()),
            Ok(tags::Applied::Waiting) => r.tags_waiting += 1,
            Err(SyncError::Refused(_, e)) => r.tags_failed.push((u.path.clone(), e)),
            Err(e) => return Err(e),
        }
    }
    // A fixed song that was just sent whole has its new tags already: the phone only notes the fix,
    // so an undo here reaches it later. Nothing to say if that fails: the next sync does it.
    for k in plan.tags.known.iter().filter(|k| r.sent.iter().any(|s| key(s) == key(&k.path))) {
        if let Ok(b) = tags::body(&root.join(&k.path), &k.rev, false) {
            let _ = client.post_tags(&k.path, &b);
        }
    }

    // 5. Likes, playlists, stats.
    stop()?;
    hooks.progress("Merging likes, playlists and stats…", total, total);
    match if state { client.get_state()? } else { None } {
        None if !state => {}
        None => r.state_note = Some("The phone app is too old to share likes and playlists: update it.".into()),
        Some(phone) => match hooks.merge_state(&phone) {
            Ok((gained, merged)) => {
                client.post_state(&merged)?;
                r.pc_gained = Some(gained);
                let mut gained = added(&phone, &merged);
                if gained.removed() > 0 && phone["version"].as_i64().unwrap_or(1) < 2 {
                    (gained.unliked, gained.unhidden, gained.playlists_deleted) = (0, 0, 0);
                    r.state_note = Some("Un-likes and deleted playlists did not reach the phone: update the phone app.".into());
                }
                r.phone_gained = Some(gained);
            }
            Err(e) => r.state_note = Some(format!("Likes and playlists not merged: {e}")),
        },
    }

    // 6. The phone rescans its library (and shows the summary).
    client.done(&r.summary())?;
    hooks.progress("Done", total, total);
    Ok(())
}

// ---- The PC's own deletion log -----------------------------------------------------------------

pub fn read_pc_deleted(data_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(data_dir.join(PC_DELETED_LOG))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Notes a song deleted on the PC (path relative to the music folder), so a sync does not copy
/// it back from the phone.
pub fn record_pc_deletion(data_dir: &Path, root: &Path, file: &Path) {
    let Ok(rel) = file.strip_prefix(root) else { return };
    let rel = rel.to_string_lossy().replace('\\', "/");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir.join(PC_DELETED_LOG)) {
        let _ = writeln!(f, "{rel}");
    }
}

/// Forgets deletions the phone has caught up with (it no longer has the file).
pub fn prune_pc_deleted(data_dir: &Path, phone: &PhoneList) {
    let there: HashSet<String> = phone.files.iter().map(|f| key(&f.path)).collect();
    let all = read_pc_deleted(data_dir);
    let keep: Vec<&String> = all.iter().filter(|p| there.contains(&key(p))).collect();
    if keep.len() != all.len() {
        let text: String = keep.iter().map(|l| format!("{l}\n")).collect();
        let _ = crate::storage::write_atomic(&data_dir.join(PC_DELETED_LOG), text.as_bytes());
    }
}

#[cfg(test)]
mod tests;
