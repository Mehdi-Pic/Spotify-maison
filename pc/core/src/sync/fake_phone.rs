//! A stand-in for the phone in tests: the protocol of `android/.../sync/SyncServer.kt`,
//! re-implemented line by line (same paths, header, JSON, status codes, skip on same size,
//! temporary upload file, deletion log and its acknowledgement, `/state` through the backup
//! merge), so the PC client is tested against the protocol as written. Differences, all on
//! purpose: it listens on 127.0.0.1 and on free ports (the discovery answer gives the real one),
//! keeps likes/playlists/stats in memory, and can cut a transfer short to test lost connections.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::{pair, AUDIO, DISCOVER};
use crate::backup;
use crate::fixmeta;
use crate::model::Library;
use crate::playlists::UserPlaylists;
use crate::prefs::Prefs;
use crate::stats::Stats;

const MAX_STATE: u64 = 64_000_000;

/// The phone's data. Tests reach in to set it up and check it.
pub struct PhoneData {
    /// The music folder.
    pub root: PathBuf,
    /// The app's external files folder, holding `deleted.txt`.
    pub files_dir: PathBuf,
    /// Where uploads are written before being saved.
    pub cache_dir: PathBuf,
    pub prefs: Prefs,
    pub users: UserPlaylists,
    pub stats: Stats,
    pub log: Vec<String>,
    pub rescans: usize,
    /// Answer 404 to /state, like the phone app before it existed.
    pub old_app: bool,
    /// A state without times or removals, and a merge that only adds, like the phone app before
    /// "the newest change wins".
    pub version_1: bool,
    /// Cuts the connection after this many bytes of a GET /file.
    pub cut_download_after: Option<u64>,
    /// Cuts the connection after this many bytes of a PUT /file.
    pub cut_upload_after: Option<u64>,
    /// This phone's id (sent when pairing, signed into its requests).
    pub phone_id: String,
    /// The PC it is paired with: (token, pc id, pc name).
    pub pairing: Option<(String, String, String)>,
    /// "Sync with PC now" was pressed: the signed request, sent in answer to the PC's poll.
    pub request: Option<String>,
    /// The nonce of the last request: `X-MediaDrop-Auth` holds for it only.
    pub nonce: String,
    /// Answer 404 to /tags, like the phone app before "Fix metadata" reached it.
    pub no_tags: bool,
    /// Path -> the fix it has.
    pub fixes: BTreeMap<String, String>,
    /// Path -> the file as it was before its first fix (the real app keeps the old ID3 tag).
    pub originals: HashMap<String, Vec<u8>>,
    /// Path -> (fix, body) kept until [`PhoneData::apply_waiting`].
    pub waiting: BTreeMap<String, (String, Vec<u8>)>,
    /// Songs Android asks the user about before they change (copied there by cable).
    pub not_ours: Vec<String>,
    pub playing: Option<String>,
}

/// What the PC's `tags::body` says.
struct TagsBody {
    rev: String,
    undo: bool,
    key: String,
    edit: fixmeta::Edit,
}

fn parse_tags_body(body: &[u8]) -> Option<TagsBody> {
    let nl = body.iter().position(|b| *b == b'\n')?;
    let v: Value = serde_json::from_slice(&body[..nl]).ok()?;
    let cover = &body[nl + 1..];
    let undo = v["undo"].as_bool()?;
    // A missing value is left alone by a fix, removed by an undo.
    fn field<T>(value: Option<T>, undo: bool) -> Option<Option<T>> {
        (value.is_some() || undo).then_some(value)
    }
    Some(TagsBody {
        rev: v["rev"].as_str()?.into(),
        undo,
        key: v["key"].as_str()?.into(),
        edit: fixmeta::Edit {
            album: field(v["album"].as_str().map(str::to_string), undo),
            date: field(v["date"].as_str().map(str::to_string), undo),
            track_no: field(v["track"].as_u64().map(|n| n as u32), undo),
            fronts: match cover.is_empty() {
                true => undo.then(Vec::new),
                false => Some(vec![(v["cover_mime"].as_str().unwrap_or("image/jpeg").into(), cover.to_vec())]),
            },
        },
    })
}

impl PhoneData {
    /// `TagFixer.receive`: "written", "same" or "waiting", or why not.
    fn receive_tags(&mut self, rel: &str, body: Vec<u8>, allowed: bool) -> Result<&'static str, String> {
        let t = parse_tags_body(&body).ok_or("bad tags")?;
        let file = resolve(&self.root, Some(&rel.to_string())).filter(|f| f.is_file()).ok_or("no such file")?;
        let song = |k: &str| k.rsplit_once('|').map(|(s, _)| s.to_string());
        if crate::scanner::identity(&file).and_then(|k| song(&k)) != song(&t.key) {
            return Err("the phone has another song under this name".into());
        }
        // Nothing to put back: the fix never got past waiting.
        if t.undo && !self.fixes.contains_key(rel) {
            self.waiting.remove(rel);
            return Ok("same");
        }
        if self.playing.as_deref() == Some(rel) || (!allowed && self.not_ours.iter().any(|p| p == rel)) {
            self.waiting.insert(rel.into(), (t.rev, body));
            return Ok("waiting");
        }
        // Sent whole with its fix: the values are there, and there is no older tag to keep.
        let now = fixmeta::raw_tags(&file)?;
        let same = t.edit.album.as_ref().is_none_or(|a| *a == now.album)
            && t.edit.date.as_ref().is_none_or(|d| *d == now.date)
            && t.edit.track_no.is_none_or(|n| n == now.track_no)
            && t.edit.fronts.as_ref().is_none_or(|f| f.first().map(|c| &c.1) == now.cover.as_ref().map(|c| &c.1));
        if same && !t.undo {
            self.waiting.remove(rel);
            self.fixes.insert(rel.into(), t.rev);
            return Ok("same");
        }
        let before = std::fs::read(&file).map_err(|e| e.to_string())?;
        let mtime = file.metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        match self.originals.get(rel).filter(|_| t.undo) {
            Some(old) => {
                std::fs::write(&file, old).map_err(|e| e.to_string())?;
                File::options().write(true).open(&file).and_then(|f| f.set_modified(mtime)).map_err(|e| e.to_string())?;
            }
            None => fixmeta::write(&file, &t.edit)?,
        }
        self.waiting.remove(rel);
        if t.undo {
            self.fixes.remove(rel);
            self.originals.remove(rel);
        } else {
            self.fixes.insert(rel.into(), t.rev);
            self.originals.entry(rel.into()).or_insert(before);
        }
        self.log(format!("New album and cover: {rel}"));
        Ok("written")
    }

    /// The user allowed the changes, and no song is playing.
    pub fn apply_waiting(&mut self) -> usize {
        self.playing = None;
        let all: Vec<(String, Vec<u8>)> = self.waiting.iter().map(|(p, (_, b))| (p.clone(), b.clone())).collect();
        all.into_iter().filter(|(p, b)| self.receive_tags(p, b.clone(), true).is_ok()).count()
    }
}

impl PhoneData {
    pub fn deleted_log(&self) -> PathBuf {
        self.files_dir.join("deleted.txt")
    }

    /// What `TrackDeleter.record` writes when a song is deleted in the app.
    pub fn record_deletion(&self, rel: &str) {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.deleted_log()).unwrap();
        writeln!(f, "{rel}").unwrap();
    }

    pub fn export(&self) -> Value {
        let mut v = backup::export(&self.prefs, &Library::default(), &self.users, &self.stats);
        if self.version_1 {
            v = as_version_1(v);
        }
        v
    }

    fn log(&mut self, line: impl Into<String>) {
        self.log.push(line.into());
    }
}

pub struct FakePhone {
    pub addr: SocketAddr,
    pub discovery: SocketAddr,
    pub code: String,
    pub data: Arc<Mutex<PhoneData>>,
    stop: Arc<AtomicBool>,
}

impl FakePhone {
    /// Starts the phone on `home` (music in `home/Music`). `discovery_port` 0 picks a free one.
    pub fn start(home: &Path, code: &str, discovery_port: u16) -> std::io::Result<FakePhone> {
        let root = home.join("Music");
        let files_dir = home.join("files");
        let cache_dir = home.join("cache");
        for d in [&root, &files_dir, &cache_dir] {
            std::fs::create_dir_all(d)?;
        }
        let data = Arc::new(Mutex::new(PhoneData {
            root,
            files_dir,
            cache_dir,
            prefs: Prefs::default(),
            users: UserPlaylists::in_memory(),
            stats: Stats::in_memory(),
            log: vec!["Waiting for the PC…".into()],
            rescans: 0,
            old_app: false,
            version_1: false,
            cut_download_after: None,
            cut_upload_after: None,
            phone_id: "fakephone-1".into(),
            pairing: None,
            request: None,
            nonce: String::new(),
            no_tags: false,
            fixes: BTreeMap::new(),
            originals: HashMap::new(),
            waiting: BTreeMap::new(),
            not_ours: Vec::new(),
            playing: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let server = TcpListener::bind("127.0.0.1:0")?;
        let addr = server.local_addr()?;
        let udp = UdpSocket::bind(("127.0.0.1", discovery_port))?;
        let discovery = udp.local_addr()?;
        let code = code.to_string();
        {
            let (data, stop, code) = (data.clone(), stop.clone(), code.clone());
            std::thread::spawn(move || {
                for sock in server.incoming() {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(sock) = sock else { continue };
                    let (data, code) = (data.clone(), code.clone());
                    std::thread::spawn(move || handle(sock, &data, &code));
                }
            });
        }
        {
            let (stop, data) = (stop.clone(), data.clone());
            let port = addr.port();
            std::thread::spawn(move || {
                let _ = udp.set_read_timeout(Some(Duration::from_millis(200)));
                let mut buf = [0u8; 256];
                while !stop.load(Ordering::Relaxed) {
                    let Ok((n, from)) = udp.recv_from(&mut buf) else { continue };
                    let text = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                    if text == DISCOVER {
                        let _ = udp.send_to(format!("MEDIADROP {port} Fake Phone").as_bytes(), from);
                    } else if let Some(pc) = text.strip_prefix(&format!("{} ", pair::POLL)) {
                        // The paired PC asks whether a sync was requested.
                        let d = data.lock().unwrap();
                        if let (Some(line), Some((_, id, _))) = (&d.request, &d.pairing)
                            && id == pc.trim()
                        {
                            let _ = udp.send_to(line.as_bytes(), from);
                        }
                    }
                }
            });
        }
        Ok(FakePhone { addr, discovery, code, data, stop })
    }

    /// "Sync with PC now": a new signed request, sent to the paired PC when it polls.
    pub fn request_sync(&self) -> bool {
        let mut d = self.data.lock().unwrap();
        let Some((token, _, name)) = d.pairing.clone() else { return false };
        let nonce = pair::random_hex(16);
        d.request = pair::sign_request(&token, &d.phone_id.clone(), pair::now_ms(), &nonce, self.addr.port());
        d.nonce = nonce;
        d.log(format!("Asking {name} to sync…"));
        true
    }

    pub fn root(&self) -> PathBuf {
        self.data.lock().unwrap().root.clone()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.addr);
    }
}

impl Drop for FakePhone {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---- HTTP, as in SyncServer.kt -----------------------------------------------------------------

struct Request {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
}

impl Request {
    fn length(&self) -> u64 {
        self.headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0)
    }
}

fn read_line(input: &mut impl Read) -> Option<String> {
    let mut sb = Vec::new();
    let mut b = [0u8; 1];
    loop {
        match input.read(&mut b) {
            Ok(1) => {}
            _ => return if sb.is_empty() { None } else { Some(String::from_utf8_lossy(&sb).to_string()) },
        }
        if b[0] == b'\n' {
            return Some(String::from_utf8_lossy(&sb).trim_end_matches('\r').to_string());
        }
        sb.push(b[0]);
        if sb.len() > 8192 {
            return None;
        }
    }
}

/// `java.net.URLDecoder.decode(s, "UTF-8")`.
fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                out.push(h.unwrap_or(b'?'));
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse(input: &mut impl Read) -> Option<Request> {
    let first = read_line(input)?;
    let parts: Vec<&str> = first.split(' ').collect();
    if parts.len() < 2 {
        return None;
    }
    let mut headers = HashMap::new();
    while let Some(line) = read_line(input) {
        if line.is_empty() {
            break;
        }
        if let Some(i) = line.find(':').filter(|&i| i > 0) {
            headers.insert(line[..i].trim().to_lowercase(), line[i + 1..].trim().to_string());
        }
    }
    let target = parts[1];
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    let query = q
        .split('&')
        .filter(|kv| kv.contains('='))
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap();
            (url_decode(k), url_decode(v))
        })
        .collect();
    Some(Request { method: parts[0].to_uppercase(), path: path.to_string(), query, headers })
}

/// Reads the request body (at most `max` bytes kept).
fn read_body(req: &Request, input: &mut impl Read, max: u64, keep: bool) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut left = req.length();
    let mut buf = vec![0u8; 64 * 1024];
    while left > 0 {
        let n = match input.read(&mut buf[..(64 * 1024u64).min(left) as usize]) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if keep && kept.len() as u64 + n as u64 <= max {
            kept.extend_from_slice(&buf[..n]);
        }
        left -= n as u64;
    }
    kept
}

fn send(out: &mut impl Write, code: u16, body: &[u8], ty: &str) {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let _ = out.write_all(format!("HTTP/1.1 {code} {reason}\r\nContent-Type: {ty}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
    let _ = out.write_all(body);
    let _ = out.flush();
}

fn json_out(out: &mut impl Write, o: &Value, code: u16) {
    send(out, code, o.to_string().as_bytes(), "application/json; charset=utf-8");
}

fn error(out: &mut impl Write, code: u16, msg: &str) {
    json_out(out, &json!({ "error": msg }), code);
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

/// A path relative to the music folder, or None when it leaves it.
fn resolve(root: &Path, rel: Option<&String>) -> Option<PathBuf> {
    let rel = rel?;
    if rel.trim().is_empty() || rel.starts_with('/') || rel.split(['/', '\\']).any(|p| p == "..") {
        return None;
    }
    Some(root.join(rel))
}

fn handle(sock: TcpStream, data: &Mutex<PhoneData>, code: &str) {
    let _ = sock.set_read_timeout(Some(Duration::from_secs(60)));
    let mut input = BufReader::new(sock.try_clone().unwrap());
    let mut out = sock;
    let Some(req) = parse(&mut input) else { return };
    let peer = out.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let by_code = req.headers.get("x-mediadrop-code").map(String::as_str) == Some(code);
    let by_pairing = {
        let d = data.lock().unwrap();
        match (req.headers.get("x-mediadrop-auth"), &d.pairing) {
            (Some(v), Some((token, _, _))) => pair::check_auth(v, token, &d.nonce),
            _ => false,
        }
    };
    if !by_code && !by_pairing {
        data.lock().unwrap().log(format!("Refused a connection from {peer}: wrong code"));
        return error(&mut out, 403, "wrong code");
    }
    if by_pairing && data.lock().unwrap().request.take().is_some() {
        data.lock().unwrap().log(format!("The PC answered ({peer})"));
    }
    let root = data.lock().unwrap().root.clone();
    match format!("{} {}", req.method, req.path).as_str() {
        "GET /hello" => {
            data.lock().unwrap().log(format!("PC connected ({peer})"));
            json_out(&mut out, &json!({ "app": "MediaDrop Music", "device": "Fake Phone", "root": root.to_string_lossy() }), 200);
        }
        "GET /files" => {
            let v = list_files(data);
            json_out(&mut out, &v, 200);
        }
        "GET /file" => {
            let f = resolve(&root, req.query.get("path"));
            let Some(f) = f.filter(|f| f.is_file()) else { return error(&mut out, 404, "no such file") };
            let len = f.metadata().map(|m| m.len()).unwrap_or(0);
            let _ = out.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n").as_bytes());
            let mut src = File::open(&f).unwrap();
            match data.lock().unwrap().cut_download_after {
                // The Wi-Fi drops in the middle of the file.
                Some(n) => {
                    let _ = std::io::copy(&mut (&mut src).take(n), &mut out);
                    let _ = out.flush();
                    let _ = out.shutdown(Shutdown::Both);
                    return;
                }
                None => {
                    let _ = std::io::copy(&mut src, &mut out);
                }
            }
            let _ = out.flush();
            data.lock().unwrap().log(format!("Sent to PC: {}", req.query.get("path").cloned().unwrap_or_default()));
        }
        "PUT /file" => receive(&req, &mut input, &mut out, data, &root),
        "POST /deleted/ack" => {
            let body = read_body(&req, &mut input, 4_000_000, true);
            let done: Vec<String> = String::from_utf8_lossy(&body).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
            ack_deleted(data, &done);
            json_out(&mut out, &json!({ "ok": true }), 200);
        }
        "GET /state" if !data.lock().unwrap().old_app => {
            let state = data.lock().unwrap().export();
            json_out(&mut out, &state, 200);
            data.lock().unwrap().log("Sent likes, playlists and stats to the PC");
        }
        "POST /state" if !data.lock().unwrap().old_app => {
            if req.length() > MAX_STATE {
                return error(&mut out, 400, "too large");
            }
            let body = read_body(&req, &mut input, MAX_STATE, true);
            let parsed: Result<Value, String> = serde_json::from_slice(&body).map_err(|e| e.to_string());
            let mut d = data.lock().unwrap();
            let d = &mut *d;
            let merge = if d.version_1 { backup::restore } else { backup::sync };
            let r = parsed.and_then(|o| merge(&o, &mut d.prefs, &mut d.users, &mut d.stats));
            match r {
                Ok(r) => {
                    d.log("Merged the PC's likes, playlists and stats");
                    json_out(&mut out, &json!({ "ok": true, "liked": r.liked, "playlists": r.playlists }), 200);
                }
                Err(e) => error(&mut out, 400, &e),
            }
        }
        "GET /tags" if !data.lock().unwrap().no_tags => {
            let d = data.lock().unwrap();
            let waiting: BTreeMap<&String, &String> = d.waiting.iter().map(|(p, (r, _))| (p, r)).collect();
            json_out(&mut out, &json!({ "songs": d.fixes, "waiting": waiting }), 200);
        }
        "POST /tags" if !data.lock().unwrap().no_tags => {
            let body = read_body(&req, &mut input, 32_000_000, true);
            let rel = req.query.get("path").cloned().unwrap_or_default();
            let r = data.lock().unwrap().receive_tags(&rel, body, false);
            match r {
                Ok(what) => json_out(&mut out, &json!({ "ok": true, "result": what }), 200),
                Err(e) => error(&mut out, 409, &e),
            }
        }
        // Pairing again needs the code on the screen: the token alone cannot change it.
        "POST /pair" if !by_code => error(&mut out, 403, "pairing needs the code"),
        "POST /pair" => {
            let body = read_body(&req, &mut input, 64_000, true);
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let (token, id, name) = (v["token"].as_str().unwrap_or(""), v["pc_id"].as_str().unwrap_or(""), v["pc_name"].as_str().unwrap_or("PC"));
            if pair::unhex(token).is_none_or(|t| t.len() != 32) || id.is_empty() {
                return error(&mut out, 400, "bad pairing");
            }
            let mut d = data.lock().unwrap();
            d.pairing = Some((token.into(), id.into(), name.into()));
            d.log(format!("Paired with {name}: next time, start the sync from here"));
            json_out(&mut out, &json!({ "phone_id": d.phone_id, "phone_name": "Fake Phone" }), 200);
        }
        "POST /done" => {
            let body = read_body(&req, &mut input, 64_000, true);
            json_out(&mut out, &json!({ "ok": true }), 200);
            let mut d = data.lock().unwrap();
            if let Some(summary) = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v["summary"].as_str().map(str::to_string)) {
                d.log(summary);
            }
            d.log("Sync finished. Updating the library…");
            d.rescans += 1;
            d.log("Library up to date");
        }
        _ => error(&mut out, 404, "unknown request"),
    }
}

fn list_files(data: &Mutex<PhoneData>) -> Value {
    let root = data.lock().unwrap().root.clone();
    let mut files = Vec::new();
    fn walk(dir: &Path, root: &Path, files: &mut Vec<Value>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with('.') {
                    walk(&p, root, files);
                }
            } else if p.is_file() && AUDIO.contains(&ext_of(&name).as_str()) {
                let m = e.metadata().unwrap();
                let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                files.push(json!({ "path": rel, "size": m.len(), "mtime": mtime }));
            }
        }
    }
    walk(&root, &root, &mut files);
    json!({ "files": files, "deleted": read_deleted(data) })
}

fn read_deleted(data: &Mutex<PhoneData>) -> Vec<String> {
    let f = data.lock().unwrap().deleted_log();
    let mut out: Vec<String> = Vec::new();
    for l in std::fs::read_to_string(f).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !out.iter().any(|x| x == l) {
            out.push(l.to_string());
        }
    }
    out
}

/// The PC has handled these deletions: drop them from the log.
fn ack_deleted(data: &Mutex<PhoneData>, done: &[String]) {
    let d = data.lock().unwrap();
    let f = d.deleted_log();
    if !f.exists() {
        return;
    }
    let text = std::fs::read_to_string(&f).unwrap_or_default();
    let left: String = text.lines().filter(|l| !l.trim().is_empty() && !done.iter().any(|x| x == l.trim())).map(|l| format!("{l}\n")).collect();
    std::fs::write(&f, left).unwrap();
}

fn receive(req: &Request, input: &mut impl Read, out: &mut TcpStream, data: &Mutex<PhoneData>, root: &Path) {
    let rel = req.query.get("path");
    let target = resolve(root, rel);
    let Some(target) = target.filter(|t| AUDIO.contains(&ext_of(&t.to_string_lossy()).as_str())) else {
        return error(out, 400, "bad path");
    };
    let rel = rel.unwrap().clone();
    if target.exists() && target.metadata().map(|m| m.len()).ok() == Some(req.length()) {
        read_body(req, input, u64::MAX, false);
        return json_out(out, &json!({ "ok": true, "skipped": true }), 200);
    }
    let (cache, cut) = {
        let d = data.lock().unwrap();
        (d.cache_dir.clone(), d.cut_upload_after)
    };
    let id = format!("{:?}", std::thread::current().id()).chars().filter(char::is_ascii_digit).collect::<String>();
    let tmp = cache.join(format!("sync-upload-{id}.{}", ext_of(&target.to_string_lossy())));
    let res: Result<PathBuf, String> = (|| {
        let mut o = File::create(&tmp).map_err(|e| e.to_string())?;
        let mut left = req.length();
        let mut got = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        while left > 0 {
            if cut.is_some_and(|c| got >= c) {
                // The Wi-Fi drops: the rest never arrives.
                let _ = out.shutdown(Shutdown::Both);
                return Err("upload cut short".into());
            }
            let n = input.read(&mut buf[..(64 * 1024u64).min(left) as usize]).unwrap_or(0);
            if n == 0 {
                return Err("upload cut short".into());
            }
            o.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            left -= n as u64;
            got += n as u64;
        }
        drop(o);
        // Downloader.save: a free name in the target's folder.
        let dir = target.parent().unwrap();
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let saved = super::free_path(dir, &target.file_name().unwrap().to_string_lossy());
        std::fs::copy(&tmp, &saved).map_err(|e| e.to_string())?;
        Ok(saved)
    })();
    match res {
        Ok(saved) => {
            data.lock().unwrap().log(format!("Received: {rel}"));
            let p = saved.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            json_out(out, &json!({ "ok": true, "path": p }), 200);
        }
        Err(e) => {
            data.lock().unwrap().log(format!("Could not save {rel}: {e}"));
            error(out, 500, &e);
        }
    }
    let _ = std::fs::remove_file(&tmp);
}

fn as_version_1(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.retain(|k, _| !["liked_at", "unliked_at", "hidden_at", "unhidden_at", "deleted_playlists"].contains(&k.as_str()));
        o.insert("version".into(), json!(1));
        for p in o.get_mut("playlists").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            p.remove("modified");
        }
    }
    v
}
