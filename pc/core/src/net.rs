//! Small HTTP helpers (blocking; call them from a worker thread).

use std::time::Duration;

/// Browser-like agent: some sites (Spotify embeds, YouTube Music) answer nothing else.
pub const BROWSER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(25)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// The status and the body as text.
pub fn get(url: &str, headers: &[(&str, &str)]) -> Result<(u16, String), String> {
    let mut req = agent().get(url);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.call().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().with_config().limit(20 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    Ok((status, body))
}

/// The body as bytes; an error unless the status is 2xx.
pub fn get_bytes(url: &str, user_agent: &str) -> Result<Vec<u8>, String> {
    let mut resp = agent().get(url).header("User-Agent", user_agent).call().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("the site answered {status}"));
    }
    resp.body_mut().with_config().limit(20 * 1024 * 1024).read_to_vec().map_err(|e| e.to_string())
}

/// POSTs JSON; the status and the body as text.
pub fn post_json(url: &str, headers: &[(&str, &str)], body: &serde_json::Value) -> Result<(u16, String), String> {
    let mut req = agent().post(url).header("Content-Type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let mut resp = req.send(body.to_string()).map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().with_config().limit(20 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())?;
    Ok((status, text))
}

/// `s` for a URL query (UTF-8, percent-encoded like Java's URLEncoder).
pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_like_java() {
        assert_eq!("AC%2FDC+%C3%A9t%C3%A9", super::enc("AC/DC été"));
    }
}
