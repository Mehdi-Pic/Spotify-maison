//! A stand-in for MusicBrainz's search and the Cover Art Archive on 127.0.0.1, for the
//! "fix-metadata" scenario: canned answers per title word, a picture per release, and a log of
//! the requests (to check the one-a-second rule).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::Value;

/// Searches refused before the first answer, usually.
const BUSY: usize = 2;

pub struct FakeMb {
    pub base: String,
    /// (when, path) of each request.
    pub log: Arc<Mutex<Vec<(Instant, String)>>>,
    stop: Arc<AtomicBool>,
}

impl FakeMb {
    /// `answers`: (word looked for in the query, lower case; MusicBrainz's JSON answer).
    /// `covers`: (release id, JPEG bytes).
    pub fn start(answers: Vec<(String, Value)>, covers: Vec<(String, Vec<u8>)>) -> FakeMb {
        Self::start_busy(BUSY, answers, covers)
    }

    /// The first `busy` searches are refused.
    pub fn start_busy(busy: usize, answers: Vec<(String, Value)>, covers: Vec<(String, Vec<u8>)>) -> FakeMb {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (l2, s2) = (log.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut searches = 0;
            while !s2.load(Ordering::Relaxed) {
                let Ok((mut c, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                };
                let _ = c.set_nonblocking(false);
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                l2.lock().unwrap().push((Instant::now(), path.clone()));
                let (status, ctype, body): (&str, &str, Vec<u8>) = if path.starts_with("/ws/2/recording") {
                    let q = path.to_lowercase();
                    let all: Vec<Value> = answers.iter().filter(|(w, _)| q.contains(w.as_str())).flat_map(|(_, v)| v["recordings"].as_array().cloned().unwrap_or_default()).collect();
                    // Overloaded at first, as the real one often is.
                    searches += 1;
                    if searches <= busy {
                        ("503 Service Unavailable", "application/json", br#"{"error": "busy"}"#.to_vec())
                    } else {
                        ("200 OK", "application/json", serde_json::json!({"count": all.len(), "recordings": all}).to_string().into_bytes())
                    }
                } else if let Some((_, img)) = covers.iter().find(|(id, _)| path == format!("/release/{id}/front-500")) {
                    ("200 OK", "image/jpeg", img.clone())
                } else {
                    ("404 Not Found", "text/plain", b"not found".to_vec())
                };
                let _ = c.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = c.write_all(&body);
            }
        });
        FakeMb { base, log, stop }
    }

    pub fn searches(&self) -> Vec<Instant> {
        self.log.lock().unwrap().iter().filter(|(_, p)| p.starts_with("/ws/2/")).map(|(t, _)| *t).collect()
    }
}

impl Drop for FakeMb {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
