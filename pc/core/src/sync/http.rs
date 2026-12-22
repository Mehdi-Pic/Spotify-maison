//! The few HTTP/1.1 requests the phone's sync server understands (`sync/SyncServer.kt`): one
//! request per connection, `Content-Length` bodies, `Connection: close`, and the code header.

use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use super::tags::{parse_tags, Applied, PhoneTags};
use crate::net::enc;

pub const CODE_HEADER: &str = "X-MediaDrop-Code";

#[derive(Debug, Clone, PartialEq)]
pub enum SyncError {
    /// 403: the code typed on the PC is not the one on the phone's screen.
    WrongCode,
    /// No connection at all (wrong address, screen closed, other network).
    Unreachable(String),
    /// The connection dropped or timed out in the middle of a request.
    Broken(String),
    /// The phone answered with an error.
    Refused(u16, String),
    Cancelled,
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SyncError::WrongCode => write!(f, "The phone refused the code. Type the 6 digits shown on its Sync with PC screen."),
            SyncError::Unreachable(e) => write!(
                f,
                "Can't reach the phone ({e}). Open Settings → Sync with PC over Wi-Fi on the phone, on the same Wi-Fi as this PC."
            ),
            SyncError::Broken(e) => write!(f, "Connection lost: {e}"),
            SyncError::Refused(code, e) => write!(f, "The phone answered {code}: {e}"),
            SyncError::Cancelled => write!(f, "Cancelled"),
        }
    }
}

const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct Client {
    pub addr: SocketAddr,
    pub code: String,
    /// `X-MediaDrop-Auth`, sent instead of the code by a sync the phone asked for (`pair`).
    pub auth: Option<String>,
    pub timeout: Duration,
}

pub struct Response {
    pub status: u16,
    pub length: Option<u64>,
    body: BufReader<TcpStream>,
}

/// What the phone said about an uploaded file.
#[derive(Debug, PartialEq)]
pub enum Sent {
    /// The phone already had a file of that size there.
    Skipped,
    /// Saved, under this path (another name if one was taken meanwhile).
    Saved(String),
}

fn broken(e: std::io::Error) -> SyncError {
    SyncError::Broken(e.to_string())
}

impl Client {
    pub fn new(addr: SocketAddr, code: &str) -> Client {
        Client { addr, code: code.trim().to_string(), auth: None, timeout: Duration::from_secs(60) }
    }

    /// A client for a sync the phone asked for: it proves the pairing instead of typing the code.
    pub fn paired(addr: SocketAddr, auth: String) -> Client {
        Client { addr, code: String::new(), auth: Some(auth), timeout: Duration::from_secs(60) }
    }

    fn open(&self, method: &str, target: &str, length: u64) -> Result<TcpStream, SyncError> {
        let s = super::lan::connect(&self.addr, Duration::from_secs(5)).map_err(|e| SyncError::Unreachable(e.to_string()))?;
        let _ = s.set_read_timeout(Some(self.timeout));
        let _ = s.set_write_timeout(Some(self.timeout));
        let _ = s.set_nodelay(true);
        let proof = match &self.auth {
            Some(a) => format!("{}: {a}", super::pair::AUTH_HEADER),
            None => format!("{CODE_HEADER}: {}", self.code),
        };
        let head = format!("{method} {target} HTTP/1.1\r\nHost: {}\r\n{proof}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n", self.addr);
        (&s).write_all(head.as_bytes()).map_err(broken)?;
        Ok(s)
    }

    fn response(s: TcpStream) -> Result<Response, SyncError> {
        let mut r = BufReader::new(s);
        let mut line = String::new();
        if r.read_line(&mut line).map_err(broken)? == 0 {
            return Err(SyncError::Broken("the phone closed the connection".into()));
        }
        let status = line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| SyncError::Broken(format!("bad answer: {}", line.trim())))?;
        let mut length = None;
        loop {
            line.clear();
            if r.read_line(&mut line).map_err(broken)? == 0 {
                break;
            }
            let l = line.trim_end();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    length = v.trim().parse().ok();
                }
            }
        }
        Ok(Response { status, length, body: r })
    }

    fn read_all(mut resp: Response) -> Result<(u16, Vec<u8>), SyncError> {
        let mut body = Vec::new();
        match resp.length {
            Some(n) => {
                (&mut resp.body).take(n).read_to_end(&mut body).map_err(broken)?;
                if body.len() as u64 != n {
                    return Err(SyncError::Broken(format!("answer cut short ({} of {n} bytes)", body.len())));
                }
            }
            None => {
                resp.body.read_to_end(&mut body).map_err(broken)?;
            }
        }
        Ok((resp.status, body))
    }

    /// Checks the status, then reads the JSON answer.
    fn json(resp: Response) -> Result<Value, SyncError> {
        let (status, body) = Self::read_all(resp)?;
        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        match status {
            200 => Ok(v),
            403 => Err(SyncError::WrongCode),
            _ => Err(SyncError::Refused(status, v["error"].as_str().unwrap_or("error").to_string())),
        }
    }

    pub fn call(&self, method: &str, target: &str, body: &[u8]) -> Result<Value, SyncError> {
        let mut s = self.open(method, target, body.len() as u64)?;
        s.write_all(body).map_err(broken)?;
        Self::json(Self::response(s)?)
    }

    pub fn hello(&self) -> Result<Value, SyncError> {
        self.call("GET", "/hello", &[])
    }

    pub fn files(&self) -> Result<Value, SyncError> {
        self.call("GET", "/files", &[])
    }

    pub fn ack_deleted(&self, done: &[String]) -> Result<(), SyncError> {
        let body: String = done.iter().map(|l| format!("{l}\n")).collect();
        self.call("POST", "/deleted/ack", body.as_bytes()).map(|_| ())
    }

    /// The sync is over: the phone rescans its library and logs `summary`.
    pub fn done(&self, summary: &str) -> Result<(), SyncError> {
        self.call("POST", "/done", serde_json::json!({ "summary": summary }).to_string().as_bytes()).map(|_| ())
    }

    /// Pairs with the phone (allowed with the code only): sends the token, this PC's id and
    /// name; the answer has the phone's id and name. None for a phone app without pairing.
    pub fn pair(&self, token: &str, pc_id: &str, pc_name: &str) -> Result<Option<Value>, SyncError> {
        let body = serde_json::json!({ "token": token, "pc_id": pc_id, "pc_name": pc_name });
        match self.call("POST", "/pair", body.to_string().as_bytes()) {
            Ok(v) => Ok(Some(v)),
            Err(SyncError::Refused(404, _)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The phone's likes, playlists and stats (backup format), or None for a phone app from
    /// before `/state` existed.
    pub fn get_state(&self) -> Result<Option<Value>, SyncError> {
        match self.call("GET", "/state", &[]) {
            Ok(v) => Ok(Some(v)),
            Err(SyncError::Refused(404, _)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn post_state(&self, state: &Value) -> Result<Value, SyncError> {
        self.call("POST", "/state", state.to_string().as_bytes())
    }

    /// Which fix each song of the phone has, or None for a phone app from before `/tags`.
    pub fn get_tags(&self) -> Result<Option<PhoneTags>, SyncError> {
        match self.call("GET", "/tags", &[]) {
            Ok(v) => Ok(Some(parse_tags(&v))),
            Err(SyncError::Refused(404, _)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Sends the album, year, track number and cover of `rel` (`tags::body`), not the song.
    pub fn post_tags(&self, rel: &str, body: &[u8]) -> Result<Applied, SyncError> {
        let v = self.call("POST", &format!("/tags?path={}", enc(rel)), body)?;
        Ok(if v["result"].as_str() == Some("waiting") { Applied::Waiting } else { Applied::Done })
    }

    /// Downloads `rel` into `tmp`. On any failure `tmp` is removed: no partial file is left.
    pub fn fetch(&self, rel: &str, tmp: &Path, cancel: &AtomicBool, on_bytes: &mut dyn FnMut(u64)) -> Result<u64, SyncError> {
        let s = self.open("GET", &format!("/file?path={}", enc(rel)), 0)?;
        let mut resp = Self::response(s)?;
        if resp.status != 200 {
            return Err(Self::json(resp).err().unwrap_or(SyncError::Refused(500, "no file".into())));
        }
        let len = resp.length.ok_or_else(|| SyncError::Broken("no length given".into()))?;
        let res = (|| {
            let mut out = File::create(tmp).map_err(|e| SyncError::Broken(format!("can't write {}: {e}", tmp.display())))?;
            let mut buf = vec![0u8; CHUNK];
            let mut got = 0u64;
            while got < len {
                if cancel.load(Ordering::Relaxed) {
                    return Err(SyncError::Cancelled);
                }
                let want = CHUNK.min((len - got) as usize);
                let n = resp.body.read(&mut buf[..want]).map_err(broken)?;
                if n == 0 {
                    return Err(SyncError::Broken(format!("stopped after {got} of {len} bytes")));
                }
                out.write_all(&buf[..n]).map_err(|e| SyncError::Broken(e.to_string()))?;
                got += n as u64;
                on_bytes(n as u64);
            }
            out.sync_all().map_err(|e| SyncError::Broken(e.to_string()))?;
            Ok(len)
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        res
    }

    /// Uploads `file` as `rel`. A connection cut in the middle leaves nothing on the phone
    /// (it writes to a temporary file first).
    pub fn send(&self, rel: &str, file: &Path, cancel: &AtomicBool, on_bytes: &mut dyn FnMut(u64)) -> Result<Sent, SyncError> {
        let mut f = File::open(file).map_err(|e| SyncError::Broken(format!("can't read {}: {e}", file.display())))?;
        let len = f.metadata().map_err(broken)?.len();
        let mut s = self.open("PUT", &format!("/file?path={}", enc(rel)), len)?;
        let mut buf = vec![0u8; CHUNK];
        let mut left = len;
        while left > 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(SyncError::Cancelled);
            }
            let n = f.read(&mut buf[..CHUNK.min(left as usize)]).map_err(broken)?;
            if n == 0 {
                return Err(SyncError::Broken("the file got shorter while sending".into()));
            }
            s.write_all(&buf[..n]).map_err(|e| SyncError::Broken(format!("connection lost while sending: {e}")))?;
            left -= n as u64;
            on_bytes(n as u64);
        }
        let v = Self::json(Self::response(s)?)?;
        Ok(if v["skipped"].as_bool() == Some(true) { Sent::Skipped } else { Sent::Saved(v["path"].as_str().unwrap_or(rel).to_string()) })
    }
}
